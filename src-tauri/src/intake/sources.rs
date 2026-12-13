use super::{
    store::{Attachments, Item},
    MAX_BYTES,
};
use crate::shell::Runtime;
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use order_core::{assets::AssetInput, catalog::Attachment};
use std::{
    fs::{self, File},
    io::{BufReader, Cursor, Read},
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

pub(crate) struct ClipboardReader(pub fn() -> Result<order_win::clipboard::Contents>);

fn png_data(image: DynamicImage) -> Result<String> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png)?;
    Ok(format!(
        "data:image/png;base64,{}",
        STANDARD.encode(bytes.into_inner())
    ))
}
fn preview_png(image: DynamicImage, width: u32, height: u32) -> Result<String> {
    png_data(if image.width() <= width && image.height() <= height {
        image
    } else {
        image.thumbnail(width, height)
    })
}
pub(super) fn decoded(path: &Path) -> Result<(DynamicImage, ImageFormat)> {
    let reader = ImageReader::new(BufReader::new(File::open(path)?)).with_guessed_format()?;
    let format = reader.format().context("Unrecognised image format")?;
    let decoder = reader.into_decoder()?;
    // Enough for a full 8K screen capture (RGBA), still a bound against
    // decompression bombs from downloaded images.
    ensure!(
        decoder.total_bytes() <= 192 * 1024 * 1024,
        "Image is too large to preview"
    );
    Ok((DynamicImage::from_decoder(decoder)?, format))
}

pub(super) fn inspect(
    path: PathBuf,
    mut name: String,
    require_image: bool,
) -> Result<(AssetInput, Attachment)> {
    let metadata = fs::metadata(&path)?;
    ensure!(
        metadata.is_file() || metadata.is_dir(),
        "Unsupported attachment"
    );
    let mut media = mime_guess::from_path(&name)
        .first_or_octet_stream()
        .to_string();
    let thumbnail = if metadata.is_file() {
        match decoded(&path) {
            Ok((image, fmt)) => {
                media = fmt.to_mime_type().to_owned();
                let compatible = Path::new(&name)
                    .extension()
                    .and_then(ImageFormat::from_extension)
                    == Some(fmt);
                if !compatible {
                    name = format!("{}.{}", name, fmt.extensions_str()[0]);
                }
                Some(preview_png(image, 144, 96)?)
            }
            Err(e) if require_image => return Err(e),
            Err(_) => None,
        }
    } else {
        media = "inode/directory".into();
        None
    };
    let id = Uuid::new_v4().to_string();
    let source = AssetInput {
        id: id.clone(),
        path,
        name: name.clone(),
        image: media.starts_with("image/"),
        directory: metadata.is_dir(),
    };
    let chip = Attachment {
        id,
        name,
        media_type: media,
        size: metadata.len(),
        thumbnail,
        directory: source.directory,
    };
    Ok((source, chip))
}

impl Attachments {
    pub(super) fn file(&self, path: PathBuf, temporary: Option<File>) -> Result<Item> {
        let name = path
            .file_name()
            .context("Missing attachment name")?
            .to_string_lossy()
            .into_owned();
        if let Some(f) = temporary {
            return self.staged(f, name, false);
        }
        Self::item(path, name, None, false)
    }
    fn paths(&self, paths: Vec<PathBuf>) -> Result<Vec<Attachment>> {
        let items = paths
            .into_iter()
            .map(|p| {
                let (p, f) = open_reference(p)?;
                self.file(p, f)
            })
            .collect::<Result<_>>()?;
        Ok(self.insert(items))
    }
    pub(crate) fn search_file(&self, path: PathBuf) -> Result<Attachment> {
        let canonical = path.canonicalize()?;
        ensure!(
            dunce::simplified(&canonical) == dunce::simplified(&path),
            "Search result changed or is unavailable. Search again."
        );
        let file = open_temporary_reference(&canonical)?;
        let item = self.file(canonical, file)?;
        ensure!(
            !item.chip.directory,
            "Search result changed or is unavailable. Search again."
        );
        Ok(self.insert(vec![item]).pop().unwrap())
    }
}

pub(super) fn open_reference(path: PathBuf) -> Result<(PathBuf, Option<File>)> {
    let path = path.canonicalize()?;
    let opened = open_temporary_reference(&path)?;
    Ok((path, opened))
}
fn open_temporary_reference(path: &Path) -> Result<Option<File>> {
    let temporary = std::env::temp_dir()
        .canonicalize()
        .is_ok_and(|temp| path.starts_with(temp));
    (temporary && path.is_file())
        .then(|| File::open(path))
        .transpose()
        .map_err(Into::into)
}
pub(super) fn generated_name(runtime: &Runtime) -> String {
    let cfg = runtime.config();
    let pattern = cfg.image_name();
    let name = pattern.replace(
        "{timestamp}",
        &chrono::Local::now().format("%Y%m%d%H%M%S").to_string(),
    );
    if name.to_lowercase().ends_with(".png") {
        name
    } else {
        format!("{name}.png")
    }
}

#[tauri::command]
pub async fn attach_bytes(
    app: AppHandle,
    request: tauri::ipc::Request<'_>,
) -> Result<Attachment, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Expected file bytes".into());
    };
    if bytes.len() > MAX_BYTES {
        return Err("Virtual file exceeds 20 MiB".into());
    }
    let bytes = bytes.clone();
    let require_image = request
        .headers()
        .get("x-order-image")
        .is_some_and(|v| v == "1");
    let name = request
        .headers()
        .get("x-order-name")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| String::from_utf8(STANDARD.decode(s).ok()?).ok())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if require_image {
                generated_name(&app.state::<Runtime>())
            } else {
                "attachment".into()
            }
        });
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<Attachments>()
            .bytes(&bytes, name, require_image)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn attach_clipboard(app: AppHandle) -> Result<Vec<Attachment>, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<Vec<Attachment>> {
        let attachments = app.state::<Attachments>();
        match (app.state::<ClipboardReader>().0)()? {
            order_win::clipboard::Contents::Files(paths) => attachments.paths(paths),
            order_win::clipboard::Contents::Image(bytes) => Ok(vec![attachments.bytes(
                &bytes,
                generated_name(&app.state::<Runtime>()),
                true,
            )?]),
            order_win::clipboard::Contents::Other => Ok(vec![]),
        }
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn attachment_preview(app: AppHandle, id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<String> {
        let item = app.state::<Attachments>().get(&id)?;
        if item.chip.thumbnail.is_some() {
            return preview_png(decoded(&item.source.path)?.0, 960, 500);
        }
        if item.chip.media_type.starts_with("text/") {
            let mut bytes = vec![];
            File::open(&item.source.path)?
                .take(4096)
                .read_to_end(&mut bytes)?;
            return Ok(String::from_utf8_lossy(&bytes).into_owned());
        }
        Ok(format!(
            "{}\n{}",
            item.chip.media_type,
            if item._file.is_some() {
                "Staged file".into()
            } else {
                item.source.path.display().to_string()
            }
        ))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}
