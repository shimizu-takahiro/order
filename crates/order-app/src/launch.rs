use anyhow::{ensure, Context, Result};
use order_core::document;
use std::path::{Path, PathBuf};
use url::Url;

/// The platform performs one explicit handoff. Shell arguments and their
/// quoting are owned by the platform and never built from launcher text here.
#[derive(Debug)]
pub enum NativeOperation<'a> {
    Show(&'a Path),
    Code {
        executable: &'a Path,
        workspace: &'a Path,
    },
    CodeFile {
        executable: &'a Path,
        path: &'a Path,
        line: Option<usize>,
    },
    RevealFile(&'a Path),
    OpenDocument(&'a Path),
    OpenWeb(&'a Url),
    OpenMailto(&'a Url),
    OpenNote(&'a str),
}

pub trait NativeLauncher {
    fn launch(&self, operation: NativeOperation<'_>) -> Result<()>;
}

#[derive(Debug)]
pub enum NativeRequest {
    Show,
    Code,
    Open {
        input: OpenInput,
        confirmed_target: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenInput {
    Text(String),
    Attachment,
}

#[derive(Debug)]
pub enum OpenTarget {
    Document(PathBuf),
    Web(Url),
}

pub enum NativeCommand {
    Show,
    Code(PathBuf),
    Open(OpenTarget),
}

impl NativeCommand {
    pub fn execute(self, launcher: &impl NativeLauncher, workspace: &Path) -> Result<()> {
        match self {
            Self::Show => show(launcher, workspace),
            Self::Code(executable) => code(launcher, workspace, &executable),
            Self::Open(target) => target.launch(launcher),
        }
    }
}

#[derive(PartialEq, Eq)]
pub struct PreviewKey {
    pub epoch: u64,
    pub revision: u64,
    pub input: OpenInput,
    pub attachments: Vec<String>,
}

/// Keep one issued preview, and invalidate it whenever a newer preview starts.
#[derive(Default)]
pub struct OpenPreviews {
    generation: u64,
    issued: Option<(PreviewKey, String)>,
}

impl OpenPreviews {
    pub fn start(&mut self) -> u64 {
        self.clear();
        self.generation
    }

    pub fn clear(&mut self) {
        self.generation += 1;
        self.issued = None;
    }

    pub fn publish(&mut self, generation: u64, key: PreviewKey, display: String) -> bool {
        if self.generation != generation {
            return false;
        }
        self.issued = Some((key, display));
        true
    }

    pub fn consume(&mut self, key: &PreviewKey, display: &str) -> Result<()> {
        ensure!(
            self.issued
                .as_ref()
                .is_some_and(|(issued, target)| issued == key && target == display),
            "Preview the OPEN target before confirming"
        );
        self.clear();
        Ok(())
    }
}

impl OpenTarget {
    pub fn resolve(input: &OpenInput, root: &Path, attached: Option<&Path>) -> Result<Self> {
        let target = match input {
            OpenInput::Attachment => {
                let path = attached.context("Attach a local file to open it")?;
                document::check_path(path)?;
                checked_document(path)?
            }
            OpenInput::Text(text) => {
                let text = text.trim();
                ensure!(
                    !text.chars().any(char::is_control),
                    "Enter one URL or file path"
                );
                if let Some(url) = parse_web(text)? {
                    return Ok(Self::Web(url));
                }
                let path = Path::new(text);
                document::check_syntax(path)?;
                document::check_syntax(root)?;
                let workspace = directory(root)?;
                let workspace =
                    dunce::canonicalize(workspace).context("Resolve workspace directory")?;
                document::check_syntax(&workspace)?;
                let candidate = if path.is_absolute() {
                    path.to_owned()
                } else {
                    workspace.join(path)
                };
                document::check_path(&candidate)?;
                let canonical = checked_document(&candidate)?;
                ensure!(
                    canonical.starts_with(&workspace),
                    "File is outside the selected workspace"
                );
                canonical
            }
        };
        Ok(Self::Document(target))
    }

    pub fn display(&self) -> Result<String> {
        match self {
            Self::Document(path) => Ok(path.to_str().context("Unsupported file name")?.to_owned()),
            Self::Web(url) => Ok(url.as_str().to_owned()),
        }
    }

    /// Verify the display string against the freshly resolved target. The
    /// string supplied by the client is never the value sent to an opener.
    pub fn confirm(&self, expected: &str) -> Result<()> {
        ensure!(
            self.display()? == expected,
            "OPEN target changed. Preview it again."
        );
        Ok(())
    }

    pub fn launch(&self, launcher: &impl NativeLauncher) -> Result<()> {
        launcher.launch(match self {
            Self::Document(path) => NativeOperation::OpenDocument(path),
            Self::Web(url) => NativeOperation::OpenWeb(url),
        })
    }
}

pub fn show(launcher: &impl NativeLauncher, workspace: &Path) -> Result<()> {
    launcher.launch(NativeOperation::Show(directory(workspace)?))
}

pub fn code(launcher: &impl NativeLauncher, workspace: &Path, executable: &Path) -> Result<()> {
    launcher.launch(NativeOperation::Code {
        executable,
        workspace: directory(workspace)?,
    })
}

pub fn chat_link(launcher: &impl NativeLauncher, text: &str) -> Result<()> {
    if let Some(url) = parse_web(text)? {
        return launcher.launch(NativeOperation::OpenWeb(&url));
    }
    let url = Url::parse(text).context("Expected a web URL")?;
    ensure!(url.scheme() == "mailto", "Expected a web URL");
    launcher.launch(NativeOperation::OpenMailto(&url))
}

fn directory(path: &Path) -> Result<&Path> {
    ensure!(
        path.is_absolute() && path.is_dir(),
        "Workspace directory is unavailable: {}",
        path.display()
    );
    Ok(path)
}

fn parse_web(text: &str) -> Result<Option<Url>> {
    let Some((scheme, rest)) = text.split_once(':') else {
        return Ok(None);
    };
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")) {
        return Ok(None);
    }
    ensure!(
        rest.strip_prefix("//")
            .is_some_and(|authority| !authority.starts_with('/'))
            && !text.contains('\\')
            && !text.chars().any(char::is_control),
        "Enter a full http or https URL"
    );
    let url = Url::parse(text).context("Enter a valid web URL")?;
    ensure!(
        url.host().is_some() && url.username().is_empty() && url.password().is_none(),
        "Use a web URL with a host and no embedded credentials"
    );
    Ok(Some(url))
}

fn checked_document(path: &Path) -> Result<PathBuf> {
    let canonical = dunce::canonicalize(path).context("Find the document")?;
    document::check_path(&canonical)?;
    ensure!(canonical.is_file(), "Choose a local document file");
    Ok(canonical)
}
