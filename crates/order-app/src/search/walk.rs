use super::{
    target::{hidden_or_link, is_link, text_contents, FileStamp, MatchedLine, SearchRoot},
    validate_query, SearchMode, SearchRow, SearchStatus, SearchTarget, SearchVerb,
};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use order_core::{document, settings::SearchSettings};
use regex::{Regex, RegexBuilder};
use std::{
    fs::{self, File, Metadata},
    io::Read,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Debug)]
pub struct SearchHit {
    pub row: SearchRow,
    pub target: SearchTarget,
}

#[derive(Debug)]
pub struct SearchSummary {
    pub status: SearchStatus,
    pub skipped: usize,
    pub message: Option<String>,
}

/// Run on a disk worker. Cancellation is checked before each entry and read
/// chunk. A single filesystem call can still block after cancellation.
pub fn scan(
    root: &Path,
    mode: SearchMode,
    query: &str,
    limits: &SearchSettings,
    cancelled: impl Fn() -> bool,
    mut emit: impl FnMut(Vec<SearchHit>),
) -> SearchSummary {
    let started = Instant::now();
    let mut summary = SearchSummary {
        status: SearchStatus::Complete,
        skipped: 0,
        message: None,
    };
    let prepare = || -> anyhow::Result<_> {
        limits.validate()?;
        validate_query(query)?;
        let matcher = RegexBuilder::new(&regex::escape(query))
            .case_insensitive(true)
            .build()?;
        if cancelled() {
            anyhow::bail!("Search cancelled");
        }
        let root = SearchRoot::resolve(root)?;
        anyhow::ensure!(
            root.path
                .file_name()
                .is_none_or(|name| allowed_name(name.to_str(), false)),
            "Choose a visible workspace directory"
        );
        Ok((matcher, root))
    };
    if cancelled() {
        summary.status = SearchStatus::Cancelled;
        return summary;
    }
    let (matcher, root) = match prepare() {
        Ok(prepared) => prepared,
        Err(error) => {
            if cancelled() {
                summary.status = SearchStatus::Cancelled;
            } else {
                summary.status = SearchStatus::Failed;
                summary.message = Some(error.to_string());
            }
            return summary;
        }
    };
    let root = Arc::new(root);
    let mut scanner = Scanner {
        root: root.clone(),
        mode,
        limits,
        matcher,
        deadline: started + Duration::from_millis(limits.time_budget_ms),
        last_flush: started,
        cancelled: &cancelled,
        emit: &mut emit,
        pending: Vec::with_capacity(limits.batch_size),
        entries: 0,
        hits: 0,
        skipped: 0,
        bytes_remaining: limits.max_total_bytes,
    };
    let outcome = scanner.walk_dir(&root.path, &mut Vec::new());
    summary.skipped = scanner.skipped;
    if cancelled() {
        summary.status = SearchStatus::Cancelled;
        return summary;
    }
    if let Err(stop) = outcome {
        (summary.status, summary.message) = match stop {
            Stop::Cancelled => (SearchStatus::Cancelled, None),
            Stop::Truncated(reason) => (SearchStatus::Truncated, Some(reason.into())),
            Stop::Failed(reason) => (SearchStatus::Failed, Some(reason.into())),
        };
    }
    if summary.status != SearchStatus::Cancelled {
        scanner.flush();
    }
    if cancelled() {
        summary.status = SearchStatus::Cancelled;
        summary.message = None;
    }
    summary
}

enum Stop {
    Cancelled,
    Truncated(&'static str),
    Failed(&'static str),
}

type ScanResult<T = ()> = Result<T, Stop>;

struct Scanner<'a> {
    root: Arc<SearchRoot>,
    mode: SearchMode,
    limits: &'a SearchSettings,
    matcher: Regex,
    deadline: Instant,
    last_flush: Instant,
    cancelled: &'a dyn Fn() -> bool,
    emit: &'a mut dyn FnMut(Vec<SearchHit>),
    pending: Vec<SearchHit>,
    entries: usize,
    hits: usize,
    skipped: usize,
    bytes_remaining: u64,
}

struct IgnoreRules {
    common: Option<Gitignore>,
    git: Option<Gitignore>,
}

impl Scanner<'_> {
    fn check_time(&mut self) -> ScanResult {
        if (self.cancelled)() {
            return Err(Stop::Cancelled);
        }
        let now = Instant::now();
        if now >= self.deadline {
            return Err(Stop::Truncated("Search time limit reached"));
        }
        if now.duration_since(self.last_flush) >= Duration::from_millis(50) {
            self.flush();
        }
        Ok(())
    }

    fn walk_dir(&mut self, dir: &Path, rules: &mut Vec<IgnoreRules>) -> ScanResult {
        self.check_time()?;
        if rules.len() >= 64 {
            return Err(Stop::Truncated("Folder depth limit reached"));
        }
        let still_directory = fs::symlink_metadata(dir)
            .is_ok_and(|metadata| metadata.is_dir() && !hidden_or_link(&metadata))
            && dunce::canonicalize(dir).is_ok_and(|current| current == dir);
        if !still_directory && rules.is_empty() {
            return Err(Stop::Failed("Workspace directory is unavailable"));
        }
        if !still_directory {
            self.skipped += 1;
            return Ok(());
        }
        self.check_time()?;
        let Ok(mut entries) = fs::read_dir(dir) else {
            return if rules.is_empty() {
                Err(Stop::Failed("Workspace directory could not be read"))
            } else {
                self.skipped += 1;
                Ok(())
            };
        };
        let (Ok(common), Ok(git)) = (
            self.ignore_file(dir, ".ignore")?,
            self.ignore_file(dir, ".gitignore")?,
        ) else {
            // Missing ignore files are fine. A subtree with unreadable rules
            // is excluded to preserve its ignore policy.
            self.skipped += 1;
            return Ok(());
        };
        rules.push(IgnoreRules { common, git });
        loop {
            self.check_time()?;
            let Some(entry) = entries.next() else { break };
            if self.entries == self.limits.max_entries {
                return Err(Stop::Truncated("Workspace entry limit reached"));
            }
            self.entries += 1;
            let Ok(entry) = entry else {
                self.skipped += 1;
                continue;
            };
            let Ok(metadata) = entry.metadata() else {
                self.skipped += 1;
                continue;
            };
            if hidden_or_link(&metadata)
                || !allowed_name(entry.file_name().to_str(), metadata.is_dir())
            {
                continue;
            }
            let path = entry.path();
            if ignored(rules, &path, metadata.is_dir()) {
                continue;
            }
            if metadata.is_dir() {
                self.walk_dir(&path, rules)?;
            } else if metadata.is_file() {
                self.search_file(&path, &metadata)?;
            }
        }
        rules.pop();
        self.check_time()
    }

    fn ignore_file(&mut self, dir: &Path, name: &str) -> ScanResult<Result<Option<Gitignore>, ()>> {
        self.check_time()?;
        let path = dir.join(name);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() && !is_link(&metadata) => metadata,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Ok(None)),
            _ => return Ok(Err(())),
        };
        let Some(contents) = self.read_file(&path, &metadata, 64 * 1024)? else {
            return Ok(Err(()));
        };
        let Some(text) = text_contents(&contents) else {
            return Ok(Err(()));
        };
        let mut builder = GitignoreBuilder::new(dir);
        for line in text.lines() {
            self.check_time()?;
            if builder.add_line(None, line).is_err() {
                return Ok(Err(()));
            }
        }
        Ok(builder.build().map(Some).map_err(|_| ()))
    }

    fn search_file(&mut self, path: &Path, metadata: &Metadata) -> ScanResult {
        let relative = path
            .strip_prefix(&self.root.path)
            .expect("workspace walker path");
        let filename = relative
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if self.mode == SearchMode::Find && !self.matcher.is_match(filename) {
            return Ok(());
        }
        let Some(display) = relative.to_str().filter(|name| name.len() <= 4096) else {
            self.skipped += 1;
            return Ok(());
        };
        if document::check_syntax(relative).is_err() {
            self.skipped += 1;
            return Ok(());
        }
        let stamp = FileStamp::capture(metadata);
        if self.mode == SearchMode::Find {
            return self.add_hit(path, display, stamp, None, None);
        }
        let contents = self.read_file(path, metadata, self.limits.max_file_bytes)?;
        let Some(text) = contents.as_deref().and_then(text_contents) else {
            self.skipped += 1;
            return Ok(());
        };
        let mut skipped_line = false;
        for (index, line) in text.lines().enumerate() {
            self.check_time()?;
            if line.len() > self.limits.max_line_bytes {
                if !skipped_line {
                    self.skipped += 1;
                    skipped_line = true;
                }
                continue;
            }
            if let Some(found) = self.matcher.find(line) {
                let snippet = snippet(line, found.start(), self.limits.snippet_chars);
                self.add_hit(
                    path,
                    display,
                    stamp,
                    Some(MatchedLine::new(index + 1, line)),
                    Some(snippet),
                )?;
            }
        }
        Ok(())
    }

    fn read_file(
        &mut self,
        path: &Path,
        metadata: &Metadata,
        max_len: u64,
    ) -> ScanResult<Option<Vec<u8>>> {
        self.check_time()?;
        let stamp = FileStamp::capture(metadata);
        if stamp.len > max_len {
            return Ok(None);
        }
        if stamp.len > self.bytes_remaining {
            return Err(Stop::Truncated("Search byte limit reached"));
        }
        // Reject paths that have started resolving through a renamed directory
        // or a reparse point since their directory entry was inspected.
        if !dunce::canonicalize(path).is_ok_and(|current| current == path) {
            return Ok(None);
        }
        self.check_time()?;
        let Ok(mut file) = File::open(path) else {
            return Ok(None);
        };
        if !file
            .metadata()
            .is_ok_and(|current| current.is_file() && FileStamp::capture(&current) == stamp)
        {
            return Ok(None);
        }
        let mut contents = Vec::with_capacity(stamp.len as usize);
        let mut buffer = [0; 16 * 1024];
        while (contents.len() as u64) < stamp.len {
            self.check_time()?;
            let remaining = (stamp.len - contents.len() as u64).min(buffer.len() as u64) as usize;
            let Ok(read) = file.read(&mut buffer[..remaining]) else {
                return Ok(None);
            };
            if read == 0 {
                return Ok(None);
            }
            self.bytes_remaining -= read as u64;
            if buffer[..read].contains(&0) {
                return Ok(None);
            }
            contents.extend_from_slice(&buffer[..read]);
        }
        self.check_time()?;
        Ok(file
            .metadata()
            .is_ok_and(|current| FileStamp::capture(&current) == stamp)
            .then_some(contents))
    }

    fn add_hit(
        &mut self,
        path: &Path,
        display: &str,
        file: FileStamp,
        line: Option<MatchedLine>,
        snippet: Option<String>,
    ) -> ScanResult {
        self.check_time()?;
        let hit = SearchHit {
            row: SearchRow {
                id: uuid::Uuid::new_v4().to_string(),
                path: display.to_owned(),
                line: line.as_ref().map(|line| line.number),
                snippet,
                verbs: row_verbs(path, self.mode),
            },
            target: SearchTarget {
                root: self.root.clone(),
                relative: Path::new(display).to_owned(),
                file,
                line,
            },
        };
        self.pending.push(hit);
        self.hits += 1;
        if self.hits == 1 || self.pending.len() == self.limits.batch_size {
            self.flush();
        }
        if self.hits == self.limits.max_hits {
            return Err(Stop::Truncated("Search result limit reached"));
        }
        Ok(())
    }

    fn flush(&mut self) {
        if !self.pending.is_empty() && !(self.cancelled)() {
            self.last_flush = Instant::now();
            (self.emit)(std::mem::replace(
                &mut self.pending,
                Vec::with_capacity(self.limits.batch_size),
            ));
        }
    }
}

fn ignored(rules: &[IgnoreRules], path: &Path, is_dir: bool) -> bool {
    let common = rules.iter().rev().filter_map(|rules| rules.common.as_ref());
    let git = rules.iter().rev().filter_map(|rules| rules.git.as_ref());
    common
        .chain(git)
        .map(|rule| rule.matched(path, is_dir))
        .find(|result| !result.is_none())
        .is_some_and(|result| result.is_ignore())
}

fn allowed_name(name: Option<&str>, is_dir: bool) -> bool {
    name.is_some_and(|name| {
        !name.starts_with('.')
            && (!is_dir
                || ![
                    "node_modules",
                    "target",
                    "dist",
                    "build",
                    "out",
                    "obj",
                    "coverage",
                    "__pycache__",
                ]
                .iter()
                .any(|candidate| name.eq_ignore_ascii_case(candidate)))
    })
}

fn row_verbs(path: &Path, mode: SearchMode) -> Vec<SearchVerb> {
    use SearchVerb::*;
    let open = document::check_path(path).is_ok();
    if mode == SearchMode::Grep {
        let mut verbs = vec![Code, Reveal, Copy, Attach];
        if open {
            verbs.push(Open);
        }
        return verbs;
    }
    if open {
        return vec![Open, Reveal, Code, Copy, Attach];
    }
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        extension.as_str(),
        "rs" | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "mjs"
            | "cjs"
            | "svelte"
            | "vue"
            | "py"
            | "rb"
            | "go"
            | "java"
            | "kt"
            | "cs"
            | "fs"
            | "c"
            | "cpp"
            | "h"
            | "hpp"
            | "swift"
            | "sh"
            | "ps1"
            | "sql"
            | "html"
            | "css"
            | "scss"
            | "xml"
            | "ini"
    ) {
        vec![Code, Reveal, Copy, Attach]
    } else {
        vec![Reveal, Copy, Attach]
    }
}

fn snippet(line: &str, offset: usize, max_chars: usize) -> String {
    // Keep up to one quarter of the allowance before the match, measured in
    // characters so Japanese and other multibyte content can be cut safely.
    let start = line[..offset]
        .char_indices()
        .rev()
        .nth(max_chars / 4)
        .map_or(0, |(idx, c)| idx + c.len_utf8());
    let mut snippet = String::new();
    let leading_ellipsis = start != 0 && max_chars > 1;
    if leading_ellipsis {
        snippet.push('…');
    }
    let available = max_chars - usize::from(leading_ellipsis);
    let mut chars = line[start..].chars();
    for ch in chars.by_ref().take(available) {
        snippet.push(if ch.is_control() { ' ' } else { ch });
    }
    if chars.next().is_some() && available > 1 {
        snippet.pop();
        snippet.push('…');
    }
    snippet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_expired_deadline_stops_before_walking() {
        let directory = tempfile::Builder::new()
            .prefix("order-search-")
            .tempdir()
            .unwrap();
        let root = Arc::new(SearchRoot::resolve(directory.path()).unwrap());
        let mut scanner = Scanner {
            root: root.clone(),
            mode: SearchMode::Find,
            limits: &SearchSettings::default(),
            matcher: Regex::new("hit").unwrap(),
            deadline: Instant::now(),
            last_flush: Instant::now(),
            cancelled: &|| false,
            emit: &mut |_| panic!("expired search emitted a batch"),
            pending: Vec::new(),
            entries: 0,
            hits: 0,
            skipped: 0,
            bytes_remaining: 0,
        };
        assert!(matches!(
            scanner.walk_dir(&root.path, &mut Vec::new()),
            Err(Stop::Truncated("Search time limit reached"))
        ));
        assert_eq!(scanner.entries, 0);
    }
}
