//! Vault asset placement runs under the same per-vault lock as the note writer.
use crate::{
    settings::{ImageEmbed, LinkStyle},
    vault::{settings, within, ResolvedVaultKind},
    DailyNote,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Write},
    path::{Component, Path, PathBuf},
};

const MAX_BASE64_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn encode_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(B64_TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub(crate) fn detect_image_mime(bytes: &[u8], name: &str) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "image/png";
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return "image/jpeg";
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return "image/gif";
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "image/webp";
    }
    if bytes.starts_with(b"BM") {
        return "image/bmp";
    }
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "tif" | "tiff" => "image/tiff",
        _ => "image/png",
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Phase {
    Plan,
    Publish,
}
#[derive(Debug)]
pub(crate) struct Collision;
impl std::fmt::Display for Collision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("An attachment name was taken before publication")
    }
}
impl std::error::Error for Collision {}

#[derive(Debug, Clone, Serialize)]
pub struct AssetInput {
    pub id: String,
    pub path: PathBuf,
    pub name: String,
    pub image: bool,
    pub directory: bool,
}
#[derive(Debug, Clone, Default, Serialize)]
pub struct AssetOptions {
    pub folder: Option<String>,
    pub style: Option<LinkStyle>,
    #[serde(default, skip_serializing_if = "ImageEmbed::is_file")]
    pub image_embed: ImageEmbed,
}
#[derive(Serialize, Deserialize)]
struct Placement {
    relative: PathBuf,
    digest: String,
    name: String,
}
#[derive(Serialize, Deserialize)]
struct InlineImage {
    digest: String,
    name: String,
    mime: String,
}
#[derive(Serialize, Deserialize)]
enum PlannedAsset {
    File(Placement),
    InlineImage(InlineImage),
    Directory,
}
#[derive(Serialize, Deserialize)]
struct Receipt {
    intent: String,
    files: Vec<PlannedAsset>,
    style: LinkStyle,
    format: String,
}
impl Receipt {
    fn save(&self, path: &Path) -> Result<()> {
        let mut f = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        f.write_all(&serde_json::to_vec(self)?)?;
        f.as_file().sync_all()?;
        f.persist(path)?;
        Ok(())
    }
}
pub fn receipt_path(record: &Path) -> PathBuf {
    record.with_extension("assets.json")
}
fn digest(path: &Path) -> Result<String> {
    let mut h = Sha256::new();
    io::copy(
        &mut File::open(path).with_context(|| format!("Read attachment {}", path.display()))?,
        &mut h,
    )?;
    Ok(format!("{:x}", h.finalize()))
}
fn digest_bytes(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn read_inline_image(path: &Path, name: &str) -> Result<Vec<u8>> {
    let meta = fs::metadata(path).with_context(|| format!("Read attachment {}", path.display()))?;
    ensure!(
        meta.len() <= MAX_BASE64_IMAGE_BYTES,
        "Image '{name}' is larger than 10 MiB and cannot be embedded as Base64. Switch Image embedding to Attachment folder in Notes & Vault settings."
    );
    fs::read(path).with_context(|| format!("Read attachment {}", path.display()))
}
fn clean_name(name: &str) -> String {
    let leaf = name.rsplit(['\\', '/']).next().unwrap_or("");
    let clean = leaf.replace(
        |ch: char| ch.is_control() || r#"<>:"/\|?*"#.contains(ch),
        "_",
    );
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    if clean.is_empty() {
        "attachment".into()
    } else if crate::windows_path::reserved(clean) {
        format!("_{clean}")
    } else {
        clean.to_owned()
    }
}
fn available(
    note: &DailyNote,
    folder: &Path,
    name: &str,
    taken: &HashSet<String>,
) -> Result<PathBuf> {
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("attachment");
    let ext = Path::new(name)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| format!(".{s}"))
        .unwrap_or_default();
    for n in 0..u32::MAX {
        let leaf = if n == 0 {
            name.to_owned()
        } else {
            format!("{stem} {n}{ext}")
        };
        let rel = folder.join(leaf);
        let key = slash(&rel).to_lowercase();
        if key != slash(&note.relative).to_lowercase()
            && !taken.contains(&key)
            && !within(&note.vault, &rel)?.try_exists()?
        {
            return Ok(rel);
        }
    }
    anyhow::bail!("No free attachment filename")
}
fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}
fn relative(from: &Path, to: &Path) -> String {
    let a: Vec<_> = from.components().collect();
    let b: Vec<_> = to.components().collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts = vec!["..".to_string(); a.len() - common];
    parts.extend(
        b[common..]
            .iter()
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    parts.join("/")
}
/// Resolve shortest links in one walk for the whole submission. If a directory
/// cannot be inspected, or the vault is too large to walk quickly while the
/// writer holds the vault lock, use explicit paths for the batch.
fn ambiguous_names(root: &Path, files: &[&Placement]) -> HashSet<String> {
    ambiguous_within(root, files, std::time::Duration::from_millis(300), 50_000)
}
fn ambiguous_within(
    root: &Path,
    files: &[&Placement],
    budget: std::time::Duration,
    max_entries: usize,
) -> HashSet<String> {
    let deadline = std::time::Instant::now() + budget;
    let mut seen = 0usize;
    use std::collections::HashMap;
    let targets: HashMap<_, _> = files
        .iter()
        .map(|p| {
            (
                p.relative
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .to_lowercase(),
                root.join(&p.relative),
            )
        })
        .collect();
    let mut ambiguous = HashSet::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            return targets.into_keys().collect();
        };
        for entry in entries {
            seen += 1;
            if seen > max_entries
                || (seen.is_multiple_of(256) && std::time::Instant::now() > deadline)
            {
                return targets.into_keys().collect();
            }
            let Ok(entry) = entry else {
                return targets.into_keys().collect();
            };
            let Ok(kind) = entry.file_type() else {
                return targets.into_keys().collect();
            };
            // On Windows this is true for name-surrogate reparse points only
            // (symbolic links and junctions). OneDrive placeholders carry cloud
            // reparse tags and are ordinary folders that Obsidian indexes.
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                dirs.push(entry.path());
            } else {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if targets.get(&name).is_some_and(|p| *p != entry.path()) {
                    ambiguous.insert(name);
                }
            }
        }
    }
    ambiguous
}
fn label(name: &str) -> String {
    name.replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace(']', "\\]")
        .replace(['\r', '\n'], " ")
}
fn encode_path(p: &str) -> String {
    p.split('/')
        .map(|part| {
            url::form_urlencoded::byte_serialize(part.as_bytes())
                .collect::<String>()
                .replace('+', "%20")
        })
        .collect::<Vec<_>>()
        .join("/")
}
fn link(
    note: &DailyNote,
    p: &Placement,
    image: bool,
    style: LinkStyle,
    format: &str,
    ambiguous: &HashSet<String>,
) -> String {
    let vault_path = slash(&p.relative);
    let name = p.relative.file_name().unwrap().to_string_lossy();
    let rel = relative(note.relative.parent().unwrap_or(Path::new("")), &p.relative);
    let embed = if image { "!" } else { "" };
    if style == LinkStyle::Wikilink {
        let path = match format {
            "relative" => rel.clone(),
            "absolute" => vault_path.clone(),
            _ if !ambiguous.contains(&name.to_lowercase()) => name.to_string(),
            _ => vault_path.clone(),
        };
        if !path.contains(['#', '^', '[', ']', '|', '\n', '\r']) {
            return format!("{embed}[[{path}]]");
        }
        return format!("{embed}[{}]({})", label(&name), encode_path(&rel));
    }
    // Standard Markdown links resolve relative to the note file unless vault-root absolute is requested.
    let path = if format == "absolute" {
        &vault_path
    } else {
        &rel
    };
    format!("{embed}[{}]({})", label(&name), encode_path(path))
}

pub(crate) fn links(
    note: &DailyNote,
    record: &Path,
    intent: &str,
    assets: &[AssetInput],
    options: &AssetOptions,
    phase: Phase,
) -> Result<Vec<String>> {
    let receipt = receipt_path(record);
    let mut plan: Receipt = match fs::read(&receipt) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let (default_folder, default_style, default_format) =
                if note.kind == ResolvedVaultKind::Obsidian {
                    let app = settings(&within(&note.vault, Path::new(".obsidian/app.json"))?)?;
                    (
                        app["attachmentFolderPath"]
                            .as_str()
                            .unwrap_or(note.attachment_folder.as_str())
                            .to_owned(),
                        if app["useMarkdownLinks"] == true {
                            LinkStyle::Markdown
                        } else {
                            LinkStyle::Wikilink
                        },
                        app["newLinkFormat"]
                            .as_str()
                            .unwrap_or("shortest")
                            .to_owned(),
                    )
                } else {
                    (
                        note.attachment_folder.clone(),
                        note.link_style,
                        note.link_format.clone(),
                    )
                };
            let folder = options.folder.as_deref().unwrap_or(&default_folder);
            let folder = if folder == "/" {
                PathBuf::new()
            } else if Path::new(folder).components().next() == Some(Component::CurDir) {
                note.relative
                    .parent()
                    .unwrap_or(Path::new(""))
                    .join(Path::new(folder).components().skip(1).collect::<PathBuf>())
            } else {
                PathBuf::from(folder)
            };
            let style = options.style.unwrap_or(default_style);
            let mut used = HashSet::new();
            let mut files = vec![];
            for a in assets {
                if a.directory {
                    ensure!(a.path.is_dir(), "Attachment folder disappeared: {}", a.name);
                    files.push(PlannedAsset::Directory);
                    continue;
                }
                let name = clean_name(&a.name);
                if a.image && options.image_embed == ImageEmbed::Base64 {
                    let bytes = read_inline_image(&a.path, &a.name)?;
                    let mime = detect_image_mime(&bytes, &name).to_owned();
                    files.push(PlannedAsset::InlineImage(InlineImage {
                        digest: digest_bytes(&bytes),
                        name,
                        mime,
                    }));
                    continue;
                }
                let dest = available(note, &folder, &name, &used)?;
                used.insert(slash(&dest).to_lowercase());
                files.push(PlannedAsset::File(Placement {
                    relative: dest,
                    digest: digest(&a.path)?,
                    name,
                }));
            }
            let plan = Receipt {
                intent: intent.into(),
                files,
                style,
                format: default_format,
            };
            plan.save(&receipt)?;
            plan
        }
        Err(e) => return Err(e.into()),
    };
    ensure!(
        plan.intent == intent && plan.files.len() == assets.len(),
        "Submission belongs to different attachments"
    );
    let mut links = vec![];
    for (i, a) in assets.iter().enumerate() {
        match &plan.files[i] {
            PlannedAsset::Directory => {
                ensure!(a.path.is_dir(), "Attachment folder disappeared: {}", a.name);
                continue;
            }
            PlannedAsset::InlineImage(_) => {
                // Base64 images are embedded directly inside the staged note candidate.
                continue;
            }
            PlannedAsset::File(_) => {}
        }
        loop {
            let PlannedAsset::File(p) = &plan.files[i] else {
                unreachable!()
            };
            let dest = within(&note.vault, &p.relative)?;
            if dest.try_exists()? {
                if dest.is_file() && digest(&dest)? == p.digest {
                    break;
                }
                if phase == Phase::Publish {
                    return Err(Collision.into());
                }
                let taken = plan
                    .files
                    .iter()
                    .filter_map(|item| match item {
                        PlannedAsset::File(p) => Some(slash(&p.relative).to_lowercase()),
                        _ => None,
                    })
                    .collect();
                let next = available(note, p.relative.parent().unwrap(), &p.name, &taken)?;
                if let PlannedAsset::File(p) = &mut plan.files[i] {
                    p.relative = next;
                }
                plan.save(&receipt)?;
                continue;
            }
            if phase == Phase::Plan {
                break;
            }
            let parent = dest.parent().unwrap();
            fs::create_dir_all(parent)?;
            within(&note.vault, &p.relative)?;
            let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
            io::copy(&mut File::open(&a.path)?, &mut tmp)?;
            tmp.flush()?;
            ensure!(
                digest(tmp.path())? == p.digest,
                "Attachment changed since submission: {}",
                a.name
            );
            tmp.as_file().sync_all()?;
            match tmp.persist_noclobber(&dest) {
                Ok(_) => break,
                Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
    }
    if phase == Phase::Plan {
        let placed: Vec<&Placement> = plan
            .files
            .iter()
            .filter_map(|item| match item {
                PlannedAsset::File(p) => Some(p),
                _ => None,
            })
            .collect();
        let ambiguous = if plan.style == LinkStyle::Wikilink
            && !matches!(plan.format.as_str(), "relative" | "absolute")
            && !placed.is_empty()
        {
            ambiguous_names(&note.vault, &placed)
        } else {
            HashSet::new()
        };
        for (a, planned) in assets.iter().zip(&plan.files) {
            match planned {
                PlannedAsset::File(p) => {
                    links.push(link(note, p, a.image, plan.style, &plan.format, &ambiguous));
                }
                PlannedAsset::InlineImage(inline) => {
                    let bytes = read_inline_image(&a.path, &a.name)?;
                    ensure!(
                        digest_bytes(&bytes) == inline.digest,
                        "Attachment changed since submission: {}",
                        a.name
                    );
                    links.push(format!(
                        "![{}](data:{};base64,{})",
                        label(&inline.name),
                        inline.mime,
                        encode_base64(&bytes)
                    ));
                }
                PlannedAsset::Directory => {
                    let uri = url::Url::from_directory_path(dunce::simplified(&a.path))
                        .map_err(|_| anyhow::anyhow!("Invalid folder path"))?;
                    links.push(format!("[{}](<{}>)", label(&a.name), uri));
                }
            }
        }
    }
    Ok(links)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn base64_matches_rfc4648_and_detects_image_mime() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foob"), "Zm9vYg==");
        assert_eq!(encode_base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(detect_image_mime(b"\x89PNG\r\n\x1a\n...", "clip.bin"), "image/png");
        assert_eq!(detect_image_mime(&[0xff, 0xd8, 0xff, 0xe0], "photo.png"), "image/jpeg");
        assert_eq!(detect_image_mime(b"RIFF\x00\x00\x00\x00WEBP", "shot.bin"), "image/webp");
        assert_eq!(detect_image_mime(b"<svg></svg>", "icon.svg"), "image/svg+xml");
    }

    #[test]
    fn device_names_and_large_vaults_fall_back_safely() {
        assert_eq!(clean_name("CON.png"), "_CON.png");
        assert_eq!(clean_name("a\u{1}b.png"), "a_b.png");
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("x/y")).unwrap();
        fs::write(root.path().join("x/y/pic.png"), "1").unwrap();
        let placement = Placement {
            relative: PathBuf::from("assets/pic.png"),
            digest: String::new(),
            name: "pic.png".into(),
        };
        let files = vec![&placement];
        let found = ambiguous_names(root.path(), &files);
        assert!(found.contains("pic.png"));
        fs::remove_file(root.path().join("x/y/pic.png")).unwrap();
        assert!(ambiguous_names(root.path(), &files).is_empty());
        // Over budget: every planned name is treated as ambiguous (explicit path).
        let bounded = ambiguous_within(root.path(), &files, std::time::Duration::ZERO, 0);
        assert!(bounded.contains("pic.png"));
    }
}
