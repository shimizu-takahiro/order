use anyhow::{ensure, Context, Result};
use std::path::{Component, Path};

/// Validate the spelling and type of a local document before handing it to
/// the system. The caller separately resolves the path and checks file type.
pub fn check_path(path: &Path) -> Result<()> {
    ensure!(path.is_absolute(), "Use an absolute local document path");
    check_syntax(path)?;
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    ensure!(
        matches!(
            extension.as_str(),
            "txt"
                | "md"
                | "markdown"
                | "pdf"
                | "csv"
                | "tsv"
                | "json"
                | "toml"
                | "yaml"
                | "yml"
                | "log"
                | "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "webp"
                | "bmp"
                | "tif"
                | "tiff"
                | "docx"
                | "xlsx"
                | "pptx"
                | "odt"
                | "ods"
                | "odp"
        ),
        "Choose a supported local document"
    );
    Ok(())
}

/// Check an unresolved relative or full local path before normalization.
pub fn check_syntax(path: &Path) -> Result<()> {
    ensure!(
        !path.has_root() || path.is_absolute(),
        "Use a relative path or a full local path"
    );
    for component in path.components() {
        match component {
            #[cfg(windows)]
            Component::Prefix(prefix) => ensure!(
                matches!(prefix.kind(), std::path::Prefix::Disk(_)) && path.is_absolute(),
                "Use a local drive path without a device or network prefix"
            ),
            Component::ParentDir => anyhow::bail!("Parent-directory traversal is unavailable"),
            Component::Normal(name) => {
                let name = name.to_str().context("Unsupported document file name")?;
                ensure!(
                    !name.contains([':', '*', '?', '"', '<', '>', '|'])
                        && !name.ends_with([' ', '.'])
                        && !name.chars().any(char::is_control)
                        && !crate::windows_path::reserved(name),
                    "Invalid document path"
                );
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn accepts_documents_and_rejects_executable_or_ambiguous_paths() {
        for path in [
            r"C:\資料\概要.PDF",
            r"C:\Drafts\plan.md",
            r"D:\Images\example.webp",
        ] {
            assert!(check_path(Path::new(path)).is_ok(), "{path}");
        }
        for path in [
            r"C:\Docs\program.exe",
            r"C:\Docs\script.ps1",
            r"C:\Docs\shortcut.lnk",
            r"C:\Docs\website.url",
            r"C:\Docs\file.txt:run.ps1",
            r"C:\Docs\CON .txt",
            r"C:\Docs\file.txt ",
            r"C:\Docs\..\private.txt",
            r"C:private.txt",
            r"\Docs\report.txt",
            r"\\server\Docs\report.txt",
            r"\\?\C:\Docs\report.txt",
            r"\\.\C:\Docs\report.txt",
        ] {
            assert!(check_path(Path::new(path)).is_err(), "{path}");
        }
    }
}
