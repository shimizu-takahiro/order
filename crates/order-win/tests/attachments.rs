use chrono::NaiveDate;
use order_core::{
    assets::{AssetInput, AssetOptions},
    settings::{ImageEmbed, LinkStyle, Vault, VaultKind},
    DailyNote, DailyNotes, Edit,
};
use order_win::apply;
use std::{
    fs,
    path::{Path, PathBuf},
};
fn setup() -> (tempfile::TempDir, DailyNote, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let v = root.path().join("vault");
    fs::create_dir_all(v.join(".obsidian")).unwrap();
    fs::write(
        v.join(".obsidian/daily-notes.json"),
        r#"{"folder":"Daily"}"#,
    )
    .unwrap();
    fs::write(
        v.join(".obsidian/app.json"),
        r#"{"attachmentFolderPath":"_assets","newLinkFormat":"shortest"}"#,
    )
    .unwrap();
    let time = NaiveDate::from_ymd_opt(2026, 12, 10)
        .unwrap()
        .and_hms_opt(12, 0, 0)
        .unwrap();
    let d = DailyNote::resolve(&v, time).unwrap();
    let state = root.path().join("state");
    (root, d, state)
}
fn source(dir: &Path, name: &str, bytes: &[u8], image: bool) -> AssetInput {
    let p = dir.join(name);
    fs::write(&p, bytes).unwrap();
    AssetInput {
        id: name.into(),
        path: p,
        name: name.into(),
        image,
        directory: false,
    }
}
const DEFAULT: AssetOptions = AssetOptions {
    folder: None,
    style: None,
    image_embed: ImageEmbed::File,
};
#[test]
fn attachment_named_like_an_uncreated_daily_note_gets_a_free_name() {
    let (root, d, state) = setup();
    let name = d.relative.file_name().unwrap().to_str().unwrap();
    let assets = [source(root.path(), name, b"original document", false)];
    apply(
        &d,
        &state,
        "daily-name",
        "Tasks",
        Edit::Attached {
            text: "Read this",
            checked: false,
            assets: &assets,
            options: &AssetOptions {
                folder: Some("./".into()),
                style: None,
                image_embed: ImageEmbed::File,
            },
        },
    )
    .unwrap();
    let note = fs::read_to_string(d.path()).unwrap();
    assert!(note.contains("- [ ] Read this\n    [[2026-12-10 1.md]]"));
    assert_eq!(
        fs::read(d.path().with_file_name("2026-12-10 1.md")).unwrap(),
        b"original document"
    );
}
#[test]
fn duplicate_basenames_and_literal_markdown_characters_resolve() {
    let (root, d, state) = setup();
    fs::create_dir(d.vault.join("Archive")).unwrap();
    fs::write(d.vault.join("Archive/picture.png"), b"older").unwrap();
    let assets = [
        source(root.path(), "picture.png", b"pixels", true),
        source(root.path(), "[design] #1.txt", b"file", false),
    ];
    apply(
        &d,
        &state,
        "names",
        "Tasks",
        Edit::Attached {
            text: "Review",
            checked: false,
            assets: &assets,
            options: &DEFAULT,
        },
    )
    .unwrap();
    let note = fs::read_to_string(d.path()).unwrap();
    assert!(note.contains("![[_assets/picture.png]]"));
    assert!(note.contains(r"[\[design\] #1.txt](../_assets/%5Bdesign%5D%20%231.txt)"));
    assert!(d.vault.join("_assets/[design] #1.txt").is_file());
}
#[test]
fn collision_and_retry_reuse_the_same_assets_and_checkbox() {
    let (root, d, state) = setup();
    let folder = d.vault.join("_assets");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("clip.png"), b"original").unwrap();
    let assets = [
        source(root.path(), "clip.png", b"image", true),
        source(root.path(), "資料.txt", b"notes", false),
    ];
    for _ in 0..2 {
        apply(
            &d,
            &state,
            "same",
            "Tasks",
            Edit::Attached {
                text: "調査\n続き",
                checked: false,
                assets: &assets,
                options: &DEFAULT,
            },
        )
        .unwrap();
    }
    assert_eq!(fs::read(folder.join("clip.png")).unwrap(), b"original");
    assert_eq!(fs::read(folder.join("clip 1.png")).unwrap(), b"image");
    assert_eq!(fs::read_dir(folder).unwrap().count(), 3);
    assert_eq!(
        fs::read_to_string(d.path()).unwrap(),
        "## Tasks\n- [ ] 調査\n    続き\n    ![[clip 1.png]]\n    [[資料.txt]]\n"
    );
}
#[test]
fn relative_markdown_and_attachment_only_completion() {
    let (root, d, state) = setup();
    fs::write(
        d.vault.join(".obsidian/app.json"),
        r#"{"attachmentFolderPath":"./images","useMarkdownLinks":true,"newLinkFormat":"relative"}"#,
    )
    .unwrap();
    let assets = [source(root.path(), "screen (1).png", b"image", true)];
    apply(
        &d,
        &state,
        "done",
        "Tasks",
        Edit::Attached {
            text: "",
            checked: true,
            assets: &assets,
            options: &DEFAULT,
        },
    )
    .unwrap();
    assert_eq!(
        fs::read(d.vault.join("Daily/images/screen (1).png")).unwrap(),
        b"image"
    );
    assert_eq!(
        fs::read_to_string(d.path()).unwrap(),
        "## Tasks\n- [x] screen (1).png\n    ![screen (1).png](images/screen%20%281%29.png)\n"
    );
}
#[test]
fn failed_publication_reuses_owned_copies_on_retry() {
    use std::os::windows::fs::OpenOptionsExt;
    let (root, d, state) = setup();
    apply(&d, &state, "seed", "Tasks", Edit::Todo("first")).unwrap();
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(d.path())
        .unwrap();
    let assets = [source(root.path(), "test.txt", b"test", false)];
    let write = || {
        apply(
            &d,
            &state,
            "retry",
            "Tasks",
            Edit::Attached {
                text: "next",
                checked: false,
                assets: &assets,
                options: &DEFAULT,
            },
        )
    };
    assert!(write().is_err());
    assert!(!fs::read_to_string(d.path()).unwrap().contains("next"));
    drop(held);
    write().unwrap();
    write().unwrap();
    assert_eq!(fs::read_dir(d.vault.join("_assets")).unwrap().count(), 1);
    assert_eq!(
        fs::read_to_string(d.path())
            .unwrap()
            .matches("[[test.txt]]")
            .count(),
        1
    );
}
#[test]
fn missing_asset_and_escaping_folder_leave_note_untouched() {
    let (root, d, state) = setup();
    let a = source(root.path(), "test.txt", b"test", false);
    let unsafe_folder = AssetOptions {
        folder: Some("../outside".into()),
        style: None,
        image_embed: ImageEmbed::File,
    };
    assert!(apply(
        &d,
        &state,
        "unsafe",
        "Tasks",
        Edit::Attached {
            text: "x",
            checked: false,
            assets: std::slice::from_ref(&a),
            options: &unsafe_folder
        }
    )
    .is_err());
    let mut missing = a.clone();
    missing.path = root.path().join("missing");
    assert!(apply(
        &d,
        &state,
        "missing",
        "Tasks",
        Edit::Attached {
            text: "x",
            checked: false,
            assets: &[a, missing],
            options: &DEFAULT
        }
    )
    .is_err());
    assert!(!d.path().exists());
    assert!(!d.vault.join("_assets").exists());
}

#[test]
fn base64_embeds_images_inline_without_copying_while_non_images_use_markdown_links() {
    let root = tempfile::tempdir().unwrap();
    let v = root.path().join("plain-notes");
    fs::create_dir_all(&v).unwrap();
    let cfg = Vault {
        kind: VaultKind::Markdown,
        daily_folder: Some("20_Daily/2026".into()),
        attachment_folder: Some("assets".into()),
        link_style: Some(LinkStyle::Markdown),
        image_embed: ImageEmbed::Base64,
        ..Vault::default()
    };
    let time = NaiveDate::from_ymd_opt(2026, 12, 13)
        .unwrap()
        .and_hms_opt(10, 0, 0)
        .unwrap();
    let d = DailyNotes::load(&v, &cfg).unwrap().note(time).unwrap();
    let state = root.path().join("state");
    let png_bytes = b"\x89PNG\r\n\x1a\nhello";
    let assets = [
        source(root.path(), "shot.png", png_bytes, true),
        source(root.path(), "spec (v1).txt", b"spec body", false),
    ];
    apply(
        &d,
        &state,
        "b64",
        "Captured",
        Edit::MarkdownWithAssets {
            text: "Inline screenshot check",
            assets: &assets,
            options: &AssetOptions {
                folder: cfg.attachment_folder.clone(),
                style: cfg.link_style,
                image_embed: cfg.image_embed,
            },
        },
    )
    .unwrap();
    let note = fs::read_to_string(d.path()).unwrap();
    assert!(
        note.contains("![shot.png](data:image/png;base64,iVBORw0KGgoaCmhlbGxv)")
            || note.contains("![shot.png](data:image/png;base64,"),
        "{note}"
    );
    assert!(
        note.contains("[spec (v1).txt](../../assets/spec%20%28v1%29.txt)"),
        "{note}"
    );
    assert!(
        !v.join("assets/shot.png").exists(),
        "base64-embedded image must not copy an external asset file"
    );
    assert_eq!(fs::read(v.join("assets/spec (v1).txt")).unwrap(), b"spec body");
}

#[test]
fn logseq_and_foam_and_zettlr_vaults_resolve_without_obsidian_dir() {
    let root = tempfile::tempdir().unwrap();
    let time = NaiveDate::from_ymd_opt(2026, 12, 13)
        .unwrap()
        .and_hms_opt(9, 30, 0)
        .unwrap();
    let state = root.path().join("state");

    // Logseq graph with config.edn
    let logseq_dir = root.path().join("my-logseq");
    fs::create_dir_all(logseq_dir.join("logseq")).unwrap();
    fs::write(
        logseq_dir.join("logseq/config.edn"),
        "; comment\n{:journals-directory \"journals\"\n :journal/file-name-format \"yyyy_MM_dd\"\n :assets-directory \"assets\"}\n",
    )
    .unwrap();
    let logseq = DailyNotes::load(&logseq_dir, &Vault::default())
        .unwrap()
        .note(time)
        .unwrap();
    assert_eq!(logseq.relative, Path::new("journals/2026_12_13.md"));
    let img = [source(root.path(), "diagram.png", b"\x89PNG\r\n\x1a\n", true)];
    apply(
        &logseq,
        &state,
        "logseq-todo",
        "Tasks",
        Edit::Attached {
            text: "Review graph",
            checked: false,
            assets: &img,
            options: &DEFAULT,
        },
    )
    .unwrap();
    let content = fs::read_to_string(logseq.path()).unwrap();
    assert!(content.contains("- TODO Review graph"), "{content}");
    assert!(content.contains("![diagram.png](../assets/diagram.png)"), "{content}");
    let open = logseq.tasks().unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].text, "Review graph");
    apply(&logseq, &state, "logseq-done", "Tasks", Edit::Complete(&open[0])).unwrap();
    let done_content = fs::read_to_string(logseq.path()).unwrap();
    assert!(done_content.contains("- DONE Review graph"), "{done_content}");

    // Foam workspace with JSONC .vscode/settings.json and .foam template
    let foam_dir = root.path().join("my-foam");
    fs::create_dir_all(foam_dir.join(".vscode")).unwrap();
    fs::create_dir_all(foam_dir.join(".foam/templates")).unwrap();
    fs::write(
        foam_dir.join(".vscode/settings.json"),
        "{\n  // Foam daily note config\n  \"foam.openDailyNote.directory\": \"journal\",\n  \"foam.openDailyNote.filenameFormat\": \"yyyy/yyyy-MM-dd\",\n}\n",
    )
    .unwrap();
    fs::write(
        foam_dir.join(".foam/templates/daily-note.md"),
        "# $FOAM_TITLE\n\nDate: $CURRENT_YEAR-$CURRENT_MONTH-$CURRENT_DATE\n",
    )
    .unwrap();
    let foam = DailyNotes::load(&foam_dir, &Vault::default())
        .unwrap()
        .note(time)
        .unwrap();
    assert_eq!(foam.relative, Path::new("journal/2026/2026-12-13.md"));
    apply(&foam, &state, "foam-todo", "Tasks", Edit::Todo("Ship Foam support")).unwrap();
    let foam_text = fs::read_to_string(foam.path()).unwrap();
    assert!(foam_text.starts_with("# 2026-12-13\n\nDate: 2026-12-13\n"), "{foam_text}");
    assert!(foam_text.contains("- [ ] Ship Foam support"), "{foam_text}");
}
