use anyhow::Result;
use order_app::launch::{self, NativeLauncher, NativeOperation, OpenInput, OpenTarget};
use std::{cell::RefCell, fs, path::PathBuf};

#[derive(Debug, PartialEq, Eq)]
enum Handoff {
    Folder(PathBuf),
    Code(PathBuf, PathBuf),
    Document(PathBuf),
    Web(String),
}

#[derive(Default)]
struct Recorder(RefCell<Vec<Handoff>>);

impl NativeLauncher for Recorder {
    fn launch(&self, operation: NativeOperation<'_>) -> Result<()> {
        let handoff = match operation {
            NativeOperation::Show(workspace) => Handoff::Folder(workspace.into()),
            NativeOperation::Code {
                executable,
                workspace,
            } => Handoff::Code(executable.into(), workspace.into()),
            NativeOperation::OpenDocument(path) => Handoff::Document(path.into()),
            NativeOperation::OpenWeb(url) => Handoff::Web(url.to_string()),
            other => panic!("Unexpected handoff: {other:?}"),
        };
        self.0.borrow_mut().push(handoff);
        Ok(())
    }
}

#[test]
fn show_and_code_pass_one_workspace_argument_each() -> Result<()> {
    let fixture = tempfile::tempdir()?;
    let workspace = fixture.path().join("作業, Reports & plans");
    fs::create_dir(&workspace)?;
    let executable = fixture.path().join("VS Code").join("Code.exe");
    let recorder = Recorder::default();
    launch::show(&recorder, &workspace)?;
    launch::code(&recorder, &workspace, &executable)?;
    assert!(launch::show(&recorder, &fixture.path().join("missing")).is_err());
    assert_eq!(
        recorder.0.into_inner(),
        [
            Handoff::Folder(workspace.clone()),
            Handoff::Code(executable, workspace)
        ]
    );
    Ok(())
}

#[test]
fn open_resolves_and_confirms_workspace_document_or_explicit_attachment() -> Result<()> {
    let fixture = tempfile::tempdir()?;
    let workspace = fixture.path().join("workspace");
    let other = fixture.path().join("other workspace");
    fs::create_dir(&workspace)?;
    fs::create_dir(&other)?;
    let name = "月次 review.md";
    let path = workspace.join(name);
    let outside = other.join(name);
    fs::write(&path, "report")?;
    fs::write(&outside, "different report")?;

    let input = OpenInput::Text(name.into());
    let preview = OpenTarget::resolve(&input, &workspace, None)?.display()?;
    let document = OpenTarget::resolve(&input, &workspace, None)?;
    document.confirm(&preview)?;
    assert!(OpenTarget::resolve(&input, &other, None)?
        .confirm(&preview)
        .is_err());

    let absolute_outside = OpenInput::Text(outside.to_str().unwrap().into());
    assert!(OpenTarget::resolve(&absolute_outside, &workspace, None).is_err());
    let attachment = OpenTarget::resolve(&OpenInput::Attachment, &workspace, Some(&outside))?;
    let recorder = Recorder::default();
    document.launch(&recorder)?;
    attachment.confirm(&attachment.display()?)?;
    attachment.launch(&recorder)?;
    assert_eq!(
        recorder.0.into_inner(),
        [
            Handoff::Document(dunce::canonicalize(path)?),
            Handoff::Document(dunce::canonicalize(outside)?)
        ]
    );
    Ok(())
}

#[test]
fn open_allows_http_and_https_and_rejects_unsupported_urls_or_documents() -> Result<()> {
    let fixture = tempfile::tempdir()?;
    let workspace = fixture.path();
    let recorder = Recorder::default();
    for web in [
        "https://example.invalid/?q=%22note%22",
        "http://example.invalid/",
    ] {
        let target = OpenTarget::resolve(&OpenInput::Text(web.into()), workspace, None)?;
        target.confirm(web)?;
        target.launch(&recorder)?;
    }
    fs::write(workspace.join("shortcut.lnk"), "fixture")?;
    for invalid in [
        "mailto:someone@example.invalid",
        "file:///C:/file.txt",
        "https://user:password@example.invalid/file.txt",
        "https:///example.invalid/",
        "shortcut.lnk",
        "../outside.txt",
    ] {
        assert!(
            OpenTarget::resolve(&OpenInput::Text(invalid.into()), workspace, None).is_err(),
            "{invalid}"
        );
    }
    assert_eq!(
        recorder.0.into_inner(),
        [
            Handoff::Web("https://example.invalid/?q=%22note%22".into()),
            Handoff::Web("http://example.invalid/".into())
        ]
    );
    Ok(())
}
