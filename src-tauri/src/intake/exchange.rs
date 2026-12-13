use super::{
    sources::decoded,
    store::{Batch, Item},
    MAX_BYTES,
};
use anyhow::{ensure, Context, Result};
use image::ImageFormat;
use order_core::{assets::AssetInput, catalog::Attachment};
use std::{
    fs::{self, File},
    io::Cursor,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct SavedAsset {
    pub chip: Attachment,
    original: PathBuf,
    copied: bool,
}

impl Batch {
    pub(crate) fn descriptors(&self, cwd: &Path) -> Vec<SavedAsset> {
        self.0
            .iter()
            .map(|item| {
                let path = item.original.as_ref().unwrap_or(&item.source.path);
                let external = !dunce::simplified(path).starts_with(dunce::simplified(cwd));
                // Staged files vanish with the session and are always kept. A large
                // file elsewhere is referenced by path, not copied into history.
                let staged = item._file.is_some();
                let small = item.chip.size <= MAX_BYTES as u64;
                SavedAsset {
                    chip: item.chip.clone(),
                    original: path.clone(),
                    copied: !item.source.directory
                        && (staged || (small && (external || item.source.image))),
                }
            })
            .collect()
    }
    fn archived_path(dir: &Path, asset: &SavedAsset) -> Result<PathBuf> {
        let uuid = Uuid::parse_str(&asset.chip.id).context("Invalid archived attachment ID")?;
        let folder = if asset.chip.media_type.starts_with("image/") {
            "attachments"
        } else {
            "staging"
        };
        Ok(dir.join(folder).join(uuid.to_string()))
    }
    pub(crate) fn restore(dir: &Path, assets: &[SavedAsset]) -> Result<Self> {
        let mut items = vec![];
        for a in assets {
            let path = if a.copied {
                let archived = Self::archived_path(dir, a)?;
                if archived.is_file() {
                    archived
                } else {
                    a.original.clone()
                }
            } else {
                a.original.clone()
            };
            let chip = a.chip.clone();
            // Only host-generated PNG previews can become image sources in the popup.
            ensure!(
                chip.thumbnail
                    .as_deref()
                    .is_none_or(|s| s.starts_with("data:image/png;base64,")),
                "Invalid archived image preview"
            );
            let source = AssetInput {
                id: chip.id.clone(),
                name: chip.name.clone(),
                image: chip.media_type.starts_with("image/"),
                directory: chip.directory,
                path,
            };
            items.push(Arc::new(Item {
                source,
                chip,
                original: Some(a.original.clone()),
                _file: None,
                _stage: None,
            }));
        }
        Ok(Self(items))
    }
    pub(crate) fn archive(&self, dir: &Path, assets: &[SavedAsset]) -> Result<Self> {
        for (item, a) in self.0.iter().zip(assets).filter(|(_, a)| a.copied) {
            let dest = Self::archived_path(dir, a)?;
            if dest.is_file() {
                continue;
            }
            fs::create_dir_all(dest.parent().unwrap())?;
            let mut file = tempfile::NamedTempFile::new_in(dest.parent().unwrap())?;
            std::io::copy(
                &mut File::open(&item.source.path)
                    .with_context(|| format!("Archive {}", item.chip.name))?,
                &mut file,
            )?;
            file.as_file().sync_all()?;
            if let Err(e) = file.persist_noclobber(&dest) {
                if e.error.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(e.into());
                }
            }
        }
        Self::restore(dir, assets)
    }
    pub fn image_preview(&self, target: &str) -> Option<String> {
        let file = reqwest::Url::parse(target)
            .ok()
            .and_then(|u| u.to_file_path().ok());
        self.0
            .iter()
            .find(|i| {
                i.source.name == target
                    || file.as_deref() == Some(dunce::simplified(&i.source.path))
                    || i.original
                        .as_ref()
                        .is_some_and(|p| file.as_deref() == Some(dunce::simplified(p)))
            })
            .and_then(|i| i.chip.thumbnail.clone())
    }

    pub fn prompt(&self, text: String, edge: u32) -> Result<Vec<order_agent::Part>> {
        use order_agent::Part;
        let mut parts = vec![];
        if !text.is_empty() {
            parts.push(Part::Text(text))
        }
        for item in &self.0 {
            let s = &item.source;
            ensure!(
                s.path.exists(),
                "Attachment is no longer available: {}",
                s.name
            );
            if item.chip.thumbnail.is_some() {
                let (mut image, _) = decoded(&s.path)?;
                if image.width() > edge || image.height() > edge {
                    image = image.thumbnail(edge, edge)
                }
                let mut out = Cursor::new(vec![]);
                image.write_to(&mut out, ImageFormat::Png)?;
                parts.push(Part::Image {
                    mime: "image/png".into(),
                    bytes: out.into_inner(),
                });
            } else {
                if let Some(origin) = &item.original {
                    if origin != &s.path {
                        parts.push(Part::Text(format!(
                            "Original path of {}: {}",
                            s.name,
                            dunce::simplified(origin).display()
                        )));
                    }
                }
                parts.push(Part::File {
                    name: s.name.clone(),
                    path: s.path.clone(),
                    mime: item.chip.media_type.clone(),
                });
            }
        }
        Ok(parts)
    }
}
