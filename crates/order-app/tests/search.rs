use order_app::search::{scan, SearchHit, SearchMode, SearchStatus, SearchSummary, SearchVerb};
use order_core::settings::SearchSettings;
use std::{
    cell::Cell,
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};
use tempfile::{Builder, TempDir};

fn workspace() -> TempDir {
    Builder::new().prefix("order-search-").tempdir().unwrap()
}

fn write(root: &Path, relative: &str, contents: impl AsRef<[u8]>) -> PathBuf {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, contents).unwrap();
    path
}

fn collect(
    root: &Path,
    mode: SearchMode,
    text: &str,
    limits: &SearchSettings,
) -> (SearchSummary, Vec<SearchHit>) {
    let mut hits = Vec::new();
    let summary = scan(
        root,
        mode,
        text,
        limits,
        || false,
        |batch| hits.extend(batch),
    );
    (summary, hits)
}

#[test]
fn both_searches_respect_root_and_nested_rules_and_skip_hidden_and_generated_entries() {
    let dir = workspace();
    let root = dir.path().join("build");
    write(dir.path(), ".ignore", "hit-*");
    write(
        &root,
        ".gitignore",
        "*.tmp\n!hit-kept.tmp\n/hit-anchored.txt\npattern-directory/\n",
    );
    write(&root, ".ignore", "hit-note.txt\n!node_modules/\n");
    write(
        &root,
        "docs/.ignore",
        "!hit-reintroduced.tmp\nhit-nested-ignore.txt\n",
    );
    for file in [
        "hit-kept.tmp",
        "docs/hit-reintroduced.tmp",
        "docs/hit-anchored.txt",
        "hit-drop.tmp",
        "hit-anchored.txt",
        "hit-note.txt",
        "docs/hit-nested-ignore.txt",
        "pattern-directory/hit-hidden.txt",
        ".git/hit-in-git.txt",
        ".private/hit-private.txt",
        "node_modules/hit-package.txt",
        "TARGET/hit-build.txt",
        ".hit-hidden.txt",
    ] {
        write(&root, file, "a hit here");
    }
    let expected = [
        "hit-kept.tmp",
        "docs/hit-reintroduced.tmp",
        "docs/hit-anchored.txt",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect::<HashSet<_>>();
    for mode in [SearchMode::Find, SearchMode::Grep] {
        let (summary, hits) = collect(&root, mode, "hit", &SearchSettings::default());
        assert_eq!(summary.status, SearchStatus::Complete, "{summary:?}");
        assert_eq!(summary.skipped, 0);
        let actual = hits
            .into_iter()
            .map(|hit| PathBuf::from(hit.row.path))
            .collect::<HashSet<_>>();
        assert_eq!(actual, expected);
    }
    let (summary, hits) = collect(
        &root.join(".private"),
        SearchMode::Find,
        "hit",
        &SearchSettings::default(),
    );
    assert_eq!(summary.status, SearchStatus::Failed);
    assert!(hits.is_empty());
}

#[test]
fn finds_only_filenames_and_prefers_document_editor_or_reveal_by_file_type() {
    let dir = workspace();
    let root = dir.path();
    for file in [
        "日本語/Ärea.MD",
        "Ärea.rs",
        "Ärea.exe",
        "Ärea.lnk",
        "Ärea/inner.txt",
    ] {
        write(root, file, "text");
    }
    let (summary, hits) = collect(root, SearchMode::Find, "ärea", &SearchSettings::default());
    assert_eq!(summary.status, SearchStatus::Complete);
    assert_eq!(hits.len(), 4);
    let ids = hits
        .iter()
        .map(|hit| hit.row.id.as_str())
        .collect::<HashSet<_>>();
    assert_eq!(ids.len(), hits.len());
    for hit in hits {
        let actual = hit.target.revalidate().unwrap();
        assert_eq!(
            actual.path,
            dunce::canonicalize(root.join(&hit.row.path)).unwrap()
        );
        assert!(actual.line.is_none());
        assert!(hit.row.snippet.is_none());
        match actual.path.extension().unwrap().to_str().unwrap() {
            "MD" => assert_eq!(hit.row.verbs[0], SearchVerb::Open),
            "rs" => assert_eq!(hit.row.verbs[0], SearchVerb::Code),
            "exe" | "lnk" => assert_eq!(
                hit.row.verbs,
                [SearchVerb::Reveal, SearchVerb::Copy, SearchVerb::Attach]
            ),
            ext => panic!("unexpected extension {ext}"),
        }
    }
}

#[test]
fn grep_matches_literal_unicode_with_bounded_snippets_and_one_hit_per_line() {
    let dir = workspace();
    write(
        dir.path(),
        "資料.txt",
        "\u{feff}Ä [*] Ä [*]\r\nordinary text\r\n".to_owned() + &"遠".repeat(80) + " ä [*] end\n",
    );
    let limits = SearchSettings {
        snippet_chars: 18,
        ..SearchSettings::default()
    };
    let (summary, hits) = collect(dir.path(), SearchMode::Grep, "ä [*]", &limits);
    assert_eq!(summary.status, SearchStatus::Complete);
    assert_eq!(
        hits.iter().map(|hit| hit.row.line).collect::<Vec<_>>(),
        [Some(1), Some(3)]
    );
    for hit in &hits {
        assert_eq!(hit.row.verbs[0], SearchVerb::Code);
        let snippet = hit.row.snippet.as_ref().unwrap();
        assert!(snippet.chars().count() <= 18);
        assert!(snippet.to_lowercase().contains("ä [*]"), "{snippet}");
        assert_eq!(hit.target.revalidate().unwrap().line, hit.row.line);
    }
    assert!(hits[1].row.snippet.as_ref().unwrap().starts_with('…'));
    let (summary, empty) = collect(dir.path(), SearchMode::Grep, "absent", &limits);
    assert_eq!(summary.status, SearchStatus::Complete);
    assert!(empty.is_empty());
}

#[test]
fn grep_skips_binary_oversized_and_non_utf8_files_and_keeps_other_lines_in_long_files() {
    let dir = workspace();
    write(dir.path(), "binary", b"hit\n\0");
    write(dir.path(), "non-utf8", b"hit\n\xff");
    write(dir.path(), "too-large", "hit\n".repeat(20));
    write(
        dir.path(),
        "long-line.txt",
        "hit ".repeat(6) + "\nshort hit\n",
    );
    let limits = SearchSettings {
        max_file_bytes: 40,
        max_line_bytes: 12,
        ..SearchSettings::default()
    };
    let (summary, hits) = collect(dir.path(), SearchMode::Grep, "hit", &limits);
    assert_eq!(summary.status, SearchStatus::Complete);
    assert_eq!(summary.skipped, 4);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].row.path, "long-line.txt");
    assert_eq!(hits[0].row.line, Some(2));
}

#[test]
fn trims_work_at_hit_entry_and_content_budgets() {
    let dir = workspace();
    write(dir.path(), "hit.txt", "hit\n".repeat(12));
    let limits = SearchSettings {
        batch_size: 2,
        max_hits: 6,
        ..SearchSettings::default()
    };
    let mut batches = Vec::new();
    let summary = scan(
        dir.path(),
        SearchMode::Grep,
        "hit",
        &limits,
        || false,
        |batch| batches.push(batch),
    );
    assert_eq!(summary.status, SearchStatus::Truncated);
    assert_eq!(batches[0].len(), 1);
    assert!(batches.iter().all(|batch| batch.len() <= 2));
    assert_eq!(
        batches
            .into_iter()
            .flatten()
            .map(|hit| hit.row.line.unwrap())
            .collect::<Vec<_>>(),
        [1, 2, 3, 4, 5, 6]
    );

    let limits = SearchSettings {
        max_total_bytes: 20,
        ..SearchSettings::default()
    };
    let (summary, hits) = collect(dir.path(), SearchMode::Grep, "hit", &limits);
    assert_eq!(summary.status, SearchStatus::Truncated);
    assert!(summary.message.unwrap().contains("byte"));
    assert!(hits.is_empty());

    write(dir.path(), ".ignore", "*.txt\n");
    for i in 0..3 {
        write(dir.path(), &format!("ignored-{i}.txt"), "hit");
    }
    let limits = SearchSettings {
        max_entries: 2,
        ..SearchSettings::default()
    };
    let (summary, hits) = collect(dir.path(), SearchMode::Find, "absent", &limits);
    assert_eq!(summary.status, SearchStatus::Truncated);
    assert!(summary.message.unwrap().contains("entry"));
    assert!(hits.is_empty());
}

#[test]
fn cancellation_stops_incremental_batches_and_is_checked_inside_ignored_sets() {
    let dir = workspace();
    write(dir.path(), "hit.txt", "hit\n".repeat(100));
    let cancelled = Cell::new(false);
    let mut hits = Vec::new();
    let summary = scan(
        dir.path(),
        SearchMode::Grep,
        "hit",
        &SearchSettings::default(),
        || cancelled.get(),
        |batch| {
            hits.extend(batch);
            cancelled.set(true);
        },
    );
    assert_eq!(summary.status, SearchStatus::Cancelled);
    assert_eq!(hits.len(), 1);

    write(dir.path(), ".gitignore", "*.txt\n");
    for i in 0..32 {
        write(dir.path(), &format!("ignored-{i}.txt"), "hit");
    }
    let checkpoints = Cell::new(0);
    let summary = scan(
        dir.path(),
        SearchMode::Find,
        "hit",
        &SearchSettings::default(),
        || {
            checkpoints.set(checkpoints.get() + 1);
            checkpoints.get() >= 24
        },
        |_| panic!("ignored entries must not be emitted"),
    );
    assert_eq!(summary.status, SearchStatus::Cancelled);
}

#[test]
fn activation_rejects_deleted_files_and_line_changes_even_with_the_original_size_and_mtime() {
    let dir = workspace();
    let path = write(dir.path(), "a.txt", "start\noriginal");
    let limits = SearchSettings::default();
    let (_, mut grep) = collect(dir.path(), SearchMode::Grep, "original", &limits);
    let (_, mut find) = collect(dir.path(), SearchMode::Find, "a.txt", &limits);
    let grep = grep.pop().unwrap().target;
    let find = find.pop().unwrap().target;
    assert_eq!(grep.revalidate().unwrap().line, Some(2));
    assert!(find.revalidate().is_ok());

    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, "start\nmodified").unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert!(find.revalidate().is_ok());
    assert!(grep.revalidate().is_err());
    fs::remove_file(path).unwrap();
    assert!(find.revalidate().is_err());
}

#[cfg(any(unix, windows))]
struct DirectoryLink(PathBuf);

#[cfg(any(unix, windows))]
impl DirectoryLink {
    #[cfg(unix)]
    fn new(target: &Path, link: PathBuf) -> Self {
        std::os::unix::fs::symlink(target, &link).unwrap();
        Self(link)
    }

    #[cfg(windows)]
    fn new(target: &Path, link: PathBuf) -> Self {
        use std::os::windows::{fs::MetadataExt, process::CommandExt};

        let output = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "New-Item -ItemType Junction -Path $env:ORDER_TEST_SEARCH_LINK -Target $env:ORDER_TEST_SEARCH_TARGET -ErrorAction Stop | Out-Null",
            ])
            .env("ORDER_TEST_SEARCH_LINK", &link)
            .env("ORDER_TEST_SEARCH_TARGET", target)
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .output()
            .unwrap();
        let fixture = Self(link);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_ne!(
            fs::symlink_metadata(&fixture.0).unwrap().file_attributes() & 0x0400,
            0
        );
        fixture
    }
}

#[cfg(any(unix, windows))]
impl Drop for DirectoryLink {
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = fs::remove_file(&self.0);
        #[cfg(windows)]
        let _ = fs::remove_dir(&self.0);
    }
}

#[cfg(any(unix, windows))]
#[test]
fn directory_links_are_not_walked_and_cannot_replace_a_scanned_directory() {
    let dir = workspace();
    let outside = workspace();
    let source = write(dir.path(), "child/match.txt", "hit");
    write(outside.path(), "match.txt", "hit");
    let _outside = DirectoryLink::new(outside.path(), dir.path().join("outside"));
    let _loop = DirectoryLink::new(dir.path(), dir.path().join("loop"));
    let mut targets = Vec::new();
    for (mode, text) in [(SearchMode::Find, "match"), (SearchMode::Grep, "hit")] {
        let (summary, mut hits) = collect(dir.path(), mode, text, &SearchSettings::default());
        assert_eq!(summary.status, SearchStatus::Complete, "{summary:?}");
        assert_eq!(hits.len(), 1);
        let hit = hits.pop().unwrap();
        assert_eq!(Path::new(&hit.row.path), Path::new("child/match.txt"));
        assert!(hit.target.revalidate().is_ok());
        targets.push(hit.target);
    }

    // The original file stays inside the workspace with its metadata intact.
    let parent = source.parent().unwrap();
    let moved = dir.path().join("previous");
    fs::rename(parent, &moved).unwrap();
    let _swapped = DirectoryLink::new(&moved, parent.to_owned());
    assert_eq!(fs::read(&source).unwrap().as_slice(), b"hit");
    assert!(targets.iter().all(|target| target.revalidate().is_err()));
}
