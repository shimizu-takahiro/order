use crate::{
    settings::{LinkStyle, TaskStyle, Vault, VaultKind},
    windows_path::reserved,
};
use anyhow::{bail, ensure, Context, Result};
use chrono::{Datelike, NaiveDateTime, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolvedVaultKind {
    Obsidian,
    Logseq,
    Zettlr,
    Foam,
    Markdown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolvedTaskStyle {
    Checkbox,
    Logseq,
}

/// Strip `//` and `/* */` comments plus trailing commas from VS Code JSONC files.
fn strip_jsonc(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut no_comments = String::with_capacity(src.len());
    let mut i = 0;
    let mut in_str = false;
    while i < bytes.len() {
        if in_str {
            let ch = src[i..].chars().next().unwrap();
            no_comments.push(ch);
            i += ch.len_utf8();
            if ch == '\\' && i < bytes.len() {
                let next = src[i..].chars().next().unwrap();
                no_comments.push(next);
                i += next.len_utf8();
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        if bytes[i] == b'"' {
            in_str = true;
            no_comments.push('"');
            i += 1;
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            let ch = src[i..].chars().next().unwrap();
            no_comments.push(ch);
            i += ch.len_utf8();
        }
    }
    // Remove trailing commas before `}` or `]` outside strings.
    let mut out = String::with_capacity(no_comments.len());
    let chars: Vec<char> = no_comments.chars().collect();
    let mut j = 0;
    in_str = false;
    while j < chars.len() {
        let ch = chars[j];
        if in_str {
            out.push(ch);
            j += 1;
            if ch == '\\' && j < chars.len() {
                out.push(chars[j]);
                j += 1;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        if ch == '"' {
            in_str = true;
            out.push(ch);
            j += 1;
        } else if ch == ',' {
            let mut k = j + 1;
            while k < chars.len() && chars[k].is_whitespace() {
                k += 1;
            }
            if k < chars.len() && matches!(chars[k], '}' | ']') {
                j += 1;
                continue;
            }
            out.push(ch);
            j += 1;
        } else {
            out.push(ch);
            j += 1;
        }
    }
    out
}

fn read_jsonc(file: &Path) -> Result<Value> {
    match fs::read_to_string(file) {
        Ok(s) => {
            let cleaned = strip_jsonc(s.trim_start_matches('\u{feff}'));
            Ok(serde_json::from_str(&cleaned).unwrap_or(Value::Null))
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Value::Null),
        Err(e) => Err(e.into()),
    }
}

/// Extract a string value associated with a top-level EDN keyword such as
/// `:journal/file-name-format "yyyy_MM_dd"` in `logseq/config.edn`.
fn read_edn_string(src: &str, key: &str) -> Option<String> {
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b';' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'"' => {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i = (i + 2).min(bytes.len());
                    } else if bytes[i] == b'"' {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b':' if src[i..].starts_with(key) => {
                let after = i + key.len();
                let boundary = after == bytes.len()
                    || bytes[after].is_ascii_whitespace()
                    || matches!(bytes[after], b',' | b'}' | b']');
                if boundary {
                    let mut j = after;
                    while j < bytes.len() {
                        if bytes[j].is_ascii_whitespace() || bytes[j] == b',' {
                            j += 1;
                        } else if bytes[j] == b';' {
                            while j < bytes.len() && bytes[j] != b'\n' {
                                j += 1;
                            }
                        } else {
                            break;
                        }
                    }
                    if j < bytes.len() && bytes[j] == b'"' {
                        j += 1;
                        let mut value = String::new();
                        while j < bytes.len() {
                            if bytes[j] == b'\\' && j + 1 < bytes.len() {
                                let esc = bytes[j + 1] as char;
                                value.push(match esc {
                                    'n' => '\n',
                                    'r' => '\r',
                                    't' => '\t',
                                    other => other,
                                });
                                j += 2;
                            } else if bytes[j] == b'"' {
                                return Some(value);
                            } else {
                                let ch = src[j..].chars().next()?;
                                value.push(ch);
                                j += ch.len_utf8();
                            }
                        }
                    }
                    i = after;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    None
}

fn has_foam_vscode_settings(vault: &Path) -> bool {
    let Ok(path) = within(vault, Path::new(".vscode/settings.json")) else {
        return false;
    };
    let Ok(value) = read_jsonc(&path) else {
        return false;
    };
    value
        .as_object()
        .is_some_and(|map| map.keys().any(|k| k.starts_with("foam.")))
}

pub fn detect_kind(vault: &Path, configured: VaultKind) -> ResolvedVaultKind {
    match configured {
        VaultKind::Obsidian => ResolvedVaultKind::Obsidian,
        VaultKind::Logseq => ResolvedVaultKind::Logseq,
        VaultKind::Zettlr => ResolvedVaultKind::Zettlr,
        VaultKind::Foam => ResolvedVaultKind::Foam,
        VaultKind::Markdown => ResolvedVaultKind::Markdown,
        VaultKind::Auto => {
            if vault.join(".obsidian").is_dir() {
                ResolvedVaultKind::Obsidian
            } else if vault.join("logseq").join("config.edn").is_file()
                || vault.join("logseq").is_dir()
            {
                ResolvedVaultKind::Logseq
            } else if vault.join(".foam").is_dir() || has_foam_vscode_settings(vault) {
                ResolvedVaultKind::Foam
            } else {
                ResolvedVaultKind::Markdown
            }
        }
    }
}

fn resolve_task_style(kind: ResolvedVaultKind, configured: TaskStyle) -> ResolvedTaskStyle {
    match configured {
        TaskStyle::Checkbox => ResolvedTaskStyle::Checkbox,
        TaskStyle::Logseq => ResolvedTaskStyle::Logseq,
        TaskStyle::Auto => match kind {
            ResolvedVaultKind::Logseq => ResolvedTaskStyle::Logseq,
            _ => ResolvedTaskStyle::Checkbox,
        },
    }
}

fn clean_foam_attachment_path(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed
        .strip_prefix("${projectRoot}")
        .or_else(|| trimmed.strip_prefix("${workspaceFolder}"))
    {
        return Some(vault_relative(rest));
    }
    if let Some(rest) = trimmed.strip_prefix("${currentFileDir}") {
        let rest = rest.trim_start_matches(['/', '\\']);
        if rest.is_empty() {
            return Some("./");
        }
        return None;
    }
    if trimmed.contains("${") {
        return None;
    }
    Some(vault_relative(trimmed))
}

pub(crate) fn settings(file: &Path) -> Result<Value> {
    match fs::read_to_string(file) {
        Ok(s) => Ok(serde_json::from_str(s.trim_start_matches('\u{feff}'))
            .with_context(|| file.display().to_string())?),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Value::Null),
        Err(e) => Err(e.into()),
    }
}
fn setting<'a>(v: &'a Value, k: &str, default: &'a str) -> &'a str {
    v[k].as_str().filter(|s| !s.is_empty()).unwrap_or(default)
}

/// Obsidian accepts "/folder", "./folder" and "folder" for vault-relative settings.
fn vault_relative(s: &str) -> &str {
    let mut s = s.trim();
    loop {
        let t = s.trim_start_matches(['/', '\\']);
        let t = t
            .strip_prefix("./")
            .or_else(|| t.strip_prefix(".\\"))
            .unwrap_or(t);
        if t.len() == s.len() {
            return s;
        }
        s = t;
    }
}
pub(crate) fn within(root: &Path, rel: &Path) -> Result<PathBuf> {
    let mut p = root.to_owned();
    let mut last_existing = None;
    for part in rel.components() {
        let Component::Normal(name) = part else {
            bail!("expected a vault-relative path")
        };
        let name = name.to_str().context("invalid vault path")?;
        ensure!(
            !name.contains([':', '*', '?', '"', '<', '>', '|'])
                && !name.chars().any(|c| c.is_ascii_control())
                && !name.ends_with([' ', '.']),
            "invalid Windows path component"
        );
        ensure!(!reserved(name), "reserved Windows device name");
        p.push(name);
        match fs::symlink_metadata(&p) {
            Ok(metadata) => {
                // Plain children inherit their parent's location. Resolve each redirect,
                // including Windows junctions, even if a later redirect leads back inside.
                #[cfg(windows)]
                let redirect = {
                    use std::os::windows::fs::MetadataExt;
                    metadata.file_attributes() & 0x400 != 0
                };
                #[cfg(not(windows))]
                let redirect = metadata.file_type().is_symlink();
                if redirect {
                    ensure!(p.canonicalize()?.starts_with(root), "path leaves vault");
                }
                last_existing = Some((p.clone(), redirect));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    // Also resolve the deepest existing component once, including for a missing leaf.
    if let Some((path, false)) = last_existing {
        ensure!(path.canonicalize()?.starts_with(root), "path leaves vault");
    }
    Ok(p)
}

pub(crate) fn moment(mut fmt: &str, t: NaiveDateTime) -> Result<String> {
    let mut out = String::new();
    while !fmt.is_empty() {
        if let Some(rest) = fmt.strip_prefix('[') {
            let (literal, tail) = rest.split_once(']').context("unclosed Moment literal")?;
            out.push_str(literal);
            fmt = tail;
            continue;
        }
        let first = fmt.chars().next().unwrap();
        let count = fmt.chars().take_while(|c| *c == first).count();
        // Numeric tokens only: names, ordinals, AM/PM and locale weeks depend on
        // display language, which Order cannot see. Accepts Moment tokens (YYYY, DD)
        // as well as Java/Logseq/Foam lowercase numeric date tokens (yyyy, yy, dd).
        let token = [
            "YYYY", "yyyy", "GGGG", "DDDD", "SSS", "DDD", "YY", "yy", "GG", "MM", "DD", "dd", "HH",
            "hh", "kk", "mm", "ss", "WW", "SS", "M", "D", "H", "h", "k", "m", "s", "Q", "W", "E",
            "d", "X", "x", "S",
        ]
        .into_iter()
        .find(|p| p.len() == count && fmt.starts_with(p));
        if let Some(tok) = token {
            let hour12 = (t.hour() + 11) % 12 + 1;
            let iso = t.iso_week();
            out.push_str(&match tok {
                "YYYY" | "yyyy" => format!("{:04}", t.year()),
                "GGGG" => format!("{:04}", iso.year()),
                "GG" => format!("{:02}", iso.year().rem_euclid(100)),
                "WW" => format!("{:02}", iso.week()),
                "W" => iso.week().to_string(),
                "Q" => ((t.month() - 1) / 3 + 1).to_string(),
                "E" => t.weekday().number_from_monday().to_string(),
                "d" => t.weekday().num_days_from_sunday().to_string(),
                "hh" => format!("{hour12:02}"),
                "h" => hour12.to_string(),
                "kk" => format!("{:02}", if t.hour() == 0 { 24 } else { t.hour() }),
                "k" => (if t.hour() == 0 { 24 } else { t.hour() }).to_string(),
                "X" | "x" => {
                    use chrono::TimeZone;
                    let ms = chrono::Local
                        .from_local_datetime(&t)
                        .earliest()
                        .context("local time does not exist")?
                        .timestamp_millis();
                    if tok == "X" {
                        ms.div_euclid(1000).to_string()
                    } else {
                        ms.to_string()
                    }
                }
                "SSS" => format!("{:03}", t.nanosecond() / 1_000_000 % 1000),
                "SS" => format!("{:02}", t.nanosecond() / 10_000_000 % 100),
                "S" => (t.nanosecond() / 100_000_000 % 10).to_string(),
                "YY" | "yy" => format!("{:02}", t.year().rem_euclid(100)),
                "DDDD" => format!("{:03}", t.ordinal()),
                "DDD" => t.ordinal().to_string(),
                "MM" => format!("{:02}", t.month()),
                "M" => t.month().to_string(),
                "DD" | "dd" => format!("{:02}", t.day()),
                "D" => t.day().to_string(),
                "HH" => format!("{:02}", t.hour()),
                "H" => t.hour().to_string(),
                "mm" => format!("{:02}", t.minute()),
                "m" => t.minute().to_string(),
                "ss" => format!("{:02}", t.second()),
                _ => t.second().to_string(),
            });
            fmt = &fmt[tok.len()..];
        } else {
            let ch = fmt.chars().next().unwrap();
            ensure!(
                !ch.is_ascii_alphabetic(),
                "unsupported date token at {fmt}"
            );
            out.push(ch);
            fmt = &fmt[ch.len_utf8()..];
        }
    }
    Ok(out)
}

#[derive(Clone)]
pub struct DailyNote {
    pub vault: PathBuf,
    pub relative: PathBuf,
    pub kind: ResolvedVaultKind,
    pub attachment_folder: String,
    pub link_style: LinkStyle,
    pub link_format: String,
    pub task_style: ResolvedTaskStyle,
    template: Option<PathBuf>,
    time: NaiveDateTime,
    template_formats: Value,
    tasks_plugin: bool,
}
pub struct DailyNotes {
    vault: PathBuf,
    kind: ResolvedVaultKind,
    folder: PathBuf,
    format: String,
    attachment_folder: String,
    link_style: LinkStyle,
    link_format: String,
    task_style: ResolvedTaskStyle,
    template: Option<PathBuf>,
    template_formats: Value,
    tasks_plugin: bool,
}
impl DailyNotes {
    pub fn load(vault: &Path, options: &Vault) -> Result<Self> {
        let vault = vault.canonicalize()?;
        ensure!(vault.is_dir(), "expected an existing notes folder");
        let kind = detect_kind(&vault, options.kind);
        if options.kind == VaultKind::Obsidian {
            ensure!(
                vault.join(".obsidian").is_dir(),
                "expected an Obsidian vault"
            );
        }
        let read = |rel: &str| settings(&within(&vault, Path::new(rel))?);
        let default_folder;
        let default_format;
        let mut default_template: Option<String> = None;
        let default_attachment_folder;
        let default_link_style;
        let default_link_format;
        let mut template_formats = Value::Null;
        let mut tasks_plugin = false;

        match kind {
            ResolvedVaultKind::Obsidian => {
                let mut config = read(".obsidian/daily-notes.json")?;
                let plugins = read(".obsidian/community-plugins.json")?;
                let enabled = |id: &str| {
                    plugins
                        .as_array()
                        .is_some_and(|a| a.iter().any(|p| p == id))
                };
                if enabled("periodic-notes") {
                    let periodic = read(".obsidian/plugins/periodic-notes/data.json")?;
                    if periodic["daily"]["enabled"] == true {
                        config = periodic["daily"].clone();
                    }
                }
                default_format = setting(&config, "format", "YYYY-MM-DD").to_owned();
                default_folder = vault_relative(setting(&config, "folder", "")).to_owned();
                default_template = config["template"].as_str().map(str::to_owned);
                template_formats = read(".obsidian/templates.json")?;
                tasks_plugin = enabled("obsidian-tasks-plugin");
                let app = read(".obsidian/app.json")?;
                default_attachment_folder = app["attachmentFolderPath"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned();
                default_link_style = if app["useMarkdownLinks"] == true {
                    LinkStyle::Markdown
                } else {
                    LinkStyle::Wikilink
                };
                default_link_format = app["newLinkFormat"]
                    .as_str()
                    .unwrap_or("shortest")
                    .to_owned();
            }
            ResolvedVaultKind::Logseq => {
                let mut folder_val = String::from("journals");
                let mut format_val = String::from("yyyy_MM_dd");
                let mut assets_val = String::from("assets");
                default_link_style = LinkStyle::Markdown;
                default_link_format = String::from("relative");
                let edn_path = within(&vault, Path::new("logseq/config.edn"))?;
                if let Ok(src) = fs::read_to_string(&edn_path) {
                    if let Some(dir) = read_edn_string(&src, ":journals-directory") {
                        let cleaned = vault_relative(&dir);
                        if !cleaned.is_empty() {
                            folder_val = cleaned.to_owned();
                        }
                    }
                    if let Some(fmt) = read_edn_string(&src, ":journal/file-name-format") {
                        if !fmt.trim().is_empty() {
                            format_val = fmt;
                        }
                    }
                    if let Some(assets) = read_edn_string(&src, ":assets-directory") {
                        assets_val = vault_relative(&assets).to_owned();
                    }
                }
                default_folder = folder_val;
                default_format = format_val;
                default_attachment_folder = assets_val;
            }
            ResolvedVaultKind::Foam => {
                let mut folder_val = String::from("journal");
                let mut format_val = String::from("yyyy-MM-dd");
                let mut assets_val = String::from("assets");
                default_link_style = LinkStyle::Markdown;
                default_link_format = String::from("relative");
                let vscode = read_jsonc(&within(&vault, Path::new(".vscode/settings.json"))?)?;
                if let Some(dir) = vscode["foam.openDailyNote.directory"].as_str() {
                    folder_val = vault_relative(dir).to_owned();
                }
                if let Some(fmt) = vscode["foam.openDailyNote.filenameFormat"].as_str() {
                    if !fmt.trim().is_empty() {
                        format_val = fmt.to_owned();
                    }
                }
                if let Some(paste) = vscode["pasteImage.path"].as_str() {
                    if let Some(cleaned) = clean_foam_attachment_path(paste) {
                        assets_val = cleaned.to_owned();
                    }
                }
                if vault
                    .join(".foam")
                    .join("templates")
                    .join("daily-note.md")
                    .is_file()
                {
                    default_template = Some(".foam/templates/daily-note.md".into());
                }
                default_folder = folder_val;
                default_format = format_val;
                default_attachment_folder = assets_val;
            }
            ResolvedVaultKind::Zettlr | ResolvedVaultKind::Markdown => {
                default_folder = String::new();
                default_format = String::from("YYYY-MM-DD");
                default_attachment_folder = String::from("assets");
                default_link_style = LinkStyle::Markdown;
                default_link_format = String::from("relative");
            }
        }

        let format = options
            .daily_format
            .as_deref()
            .unwrap_or(&default_format)
            .to_owned();
        let folder = PathBuf::from(
            options
                .daily_folder
                .as_deref()
                .map(vault_relative)
                .unwrap_or(default_folder.as_str())
                .trim_end_matches(['/', '\\']),
        );
        let template = options
            .daily_template
            .as_deref()
            .or(default_template.as_deref())
            .map(vault_relative)
            .filter(|s| !s.is_empty())
            .map(|p| {
                let name = if p.ends_with(".md") {
                    p.to_owned()
                } else {
                    format!("{p}.md")
                };
                within(&vault, Path::new(&name))
            })
            .transpose()?;
        let attachment_folder = options
            .attachment_folder
            .clone()
            .unwrap_or(default_attachment_folder);
        let link_style = options.link_style.unwrap_or(default_link_style);
        let task_style = resolve_task_style(kind, options.task_style);
        Ok(Self {
            vault,
            kind,
            folder,
            format,
            attachment_folder,
            link_style,
            link_format: default_link_format,
            task_style,
            template,
            template_formats,
            tasks_plugin,
        })
    }

    pub fn kind(&self) -> ResolvedVaultKind {
        self.kind
    }

    pub fn watch_config_files(&self) -> Vec<PathBuf> {
        match self.kind {
            ResolvedVaultKind::Obsidian => [
                "daily-notes.json",
                "community-plugins.json",
                "plugins/periodic-notes/data.json",
            ]
            .into_iter()
            .map(|p| self.vault.join(".obsidian").join(p))
            .collect(),
            ResolvedVaultKind::Logseq => vec![self.vault.join("logseq").join("config.edn")],
            ResolvedVaultKind::Foam => vec![self.vault.join(".vscode").join("settings.json")],
            ResolvedVaultKind::Zettlr | ResolvedVaultKind::Markdown => Vec::new(),
        }
    }

    pub fn note(&self, time: NaiveDateTime) -> Result<DailyNote> {
        let name = moment(&self.format, time)?;
        ensure!(!name.is_empty(), "empty daily note name");
        let relative = self.folder.join(format!("{name}.md"));
        within(&self.vault, &relative)?;
        Ok(DailyNote {
            vault: self.vault.clone(),
            relative,
            kind: self.kind,
            attachment_folder: self.attachment_folder.clone(),
            link_style: self.link_style,
            link_format: self.link_format.clone(),
            task_style: self.task_style,
            time,
            template: self.template.clone(),
            template_formats: self.template_formats.clone(),
            tasks_plugin: self.tasks_plugin,
        })
    }
}
impl DailyNote {
    pub fn resolve(vault: &Path, time: NaiveDateTime) -> Result<Self> {
        DailyNotes::load(vault, &Default::default())?.note(time)
    }
    pub fn path(&self) -> PathBuf {
        self.vault.join(&self.relative)
    }
    pub fn recurring(&self, task: &TaskRef) -> bool {
        self.tasks_plugin && task.text.contains('🔁')
    }
    pub fn initial(&self) -> Result<String> {
        Ok(self.initial_with_notice()?.0)
    }
    pub(crate) fn initial_with_notice(&self) -> Result<(String, Option<String>)> {
        let Some(path) = &self.template else {
            return Ok((String::new(), None));
        };
        let input = fs::read_to_string(path)
            .with_context(|| format!("daily template {}", path.display()))?;
        if input.contains("<%") {
            return Ok((
                String::new(),
                Some("Created a minimal note because the template requires Templater.".into()),
            ));
        }
        let mut rest = input.as_str();
        let mut out = String::new();
        let mut notice = None;
        while let Some((lead, tail)) = rest.split_once("{{") {
            out.push_str(lead);
            let Some((key, after)) = tail.split_once("}}") else {
                out.push_str("{{");
                out.push_str(tail);
                return Ok((out, notice));
            };
            let (k, fmt) = key.split_once(':').unwrap_or((key, ""));
            // Obsidian's core Templates plugin accepts {{ date }} and {{Date}} too.
            let k = k.trim().to_ascii_lowercase();
            match k.as_str() {
                "title" => out.push_str(self.relative.file_stem().unwrap().to_str().unwrap()),
                "date" | "time" => {
                    let default = if k == "date" {
                        setting(&self.template_formats, "dateFormat", "YYYY-MM-DD")
                    } else {
                        setting(&self.template_formats, "timeFormat", "HH:mm")
                    };
                    let fmt = fmt.trim();
                    match moment(if fmt.is_empty() { default } else { fmt }, self.time) {
                        Ok(value) => out.push_str(&value),
                        Err(_) => {
                            // A locale-dependent format (day or month names) stays as
                            // written; the note is still created.
                            out.push_str("{{");
                            out.push_str(key);
                            out.push_str("}}");
                            notice = Some(format!(
                                "Left {{{{{key}}}}} in the new note: Order does not write locale-dependent dates."
                            ));
                        }
                    }
                }
                _ => {
                    out.push_str("{{");
                    out.push_str(key);
                    out.push_str("}}");
                }
            }
            rest = after;
        }
        out.push_str(rest);
        // Support Foam / VS Code daily-note template placeholders cleanly alongside {{...}}.
        if out.contains('$') {
            let title = self
                .relative
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            let year = format!("{:04}", self.time.year());
            let month = format!("{:02}", self.time.month());
            let day = format!("{:02}", self.time.day());
            let hour = format!("{:02}", self.time.hour());
            let minute = format!("{:02}", self.time.minute());
            for (token, value) in [
                ("${FOAM_TITLE}", title),
                ("$FOAM_TITLE", title),
                ("${FOAM_DATE_YEAR}", year.as_str()),
                ("$FOAM_DATE_YEAR", year.as_str()),
                ("${FOAM_DATE_MONTH}", month.as_str()),
                ("$FOAM_DATE_MONTH", month.as_str()),
                ("${FOAM_DATE_DATE}", day.as_str()),
                ("$FOAM_DATE_DATE", day.as_str()),
                ("${CURRENT_YEAR}", year.as_str()),
                ("$CURRENT_YEAR", year.as_str()),
                ("${CURRENT_MONTH}", month.as_str()),
                ("$CURRENT_MONTH", month.as_str()),
                ("${CURRENT_DATE}", day.as_str()),
                ("$CURRENT_DATE", day.as_str()),
                ("${CURRENT_HOUR}", hour.as_str()),
                ("$CURRENT_HOUR", hour.as_str()),
                ("${CURRENT_MINUTE}", minute.as_str()),
                ("$CURRENT_MINUTE", minute.as_str()),
            ] {
                if out.contains(token) {
                    out = out.replace(token, value);
                }
            }
        }
        Ok((out, notice))
    }
    pub fn tasks(&self) -> Result<Vec<TaskRef>> {
        let src = fs::read_to_string(within(&self.vault, &self.relative)?)?;
        Ok(tasks_with_style(&src, &self.relative, self.task_style))
    }

    /// Confirm that a picker selection still identifies one open task.
    pub fn validate_task(&self, target: &TaskRef) -> Result<()> {
        let src = fs::read_to_string(within(&self.vault, &self.relative)?)?;
        task_line(&src, target, &self.relative, self.task_style)?;
        Ok(())
    }
}
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TaskRef {
    pub note: PathBuf,
    revision: String,
    pub line: usize,
    pub text: String,
    before: String,
    after: String,
    #[serde(default)]
    unique_context: bool,
}
impl TaskRef {
    pub(crate) fn token(&self, vault: &Path, recurring: bool) -> Result<String> {
        let bytes = if self.unique_context {
            serde_json::to_vec(&(
                vault,
                recurring,
                &self.note,
                &self.text,
                &self.before,
                &self.after,
            ))?
        } else {
            serde_json::to_vec(&(vault, recurring, self))?
        };
        Ok(super::writer::hash(&bytes))
    }
}
struct Line<'a> {
    start: usize,
    raw: &'a str,
    eligible: bool,
}
/// Leading indentation width, with tabs advancing to the next multiple of 4.
fn indent(raw: &str) -> usize {
    let mut width = 0;
    for b in raw.bytes() {
        match b {
            b' ' => width += 1,
            b'\t' => width += 4 - width % 4,
            _ => break,
        }
    }
    width
}
/// A fenced code block opener: its character and run length. A backtick in the
/// info string makes the line inline code instead (CommonMark 4.5).
fn fence_open(t: &str) -> Option<(char, usize)> {
    let c = t.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let n = t.chars().take_while(|x| *x == c).count();
    (n >= 3 && !(c == '`' && t[n..].contains('`'))).then_some((c, n))
}
fn list_item(t: &str) -> bool {
    let rest = if let Some(r) = t.strip_prefix(['-', '*', '+']) {
        r
    } else {
        let digits = t.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 9 {
            return false;
        }
        match t[digits..].strip_prefix(['.', ')']) {
            Some(r) => r,
            None => return false,
        }
    };
    rest.is_empty() || rest.starts_with([' ', '\t'])
}
/// An ATX heading's level and title, without a closing `#` sequence.
fn atx(t: &str) -> Option<(usize, &str)> {
    let n = t.bytes().take_while(|b| *b == b'#').count();
    if n == 0 || n > 6 || !(t.len() == n || t[n..].starts_with([' ', '\t'])) {
        return None;
    }
    let title = t[n..].trim();
    let open = title.trim_end_matches('#');
    let title = if open.len() < title.len() && (open.is_empty() || open.ends_with([' ', '\t'])) {
        open.trim_end()
    } else {
        title
    };
    Some((n, title))
}
fn lines(src: &str) -> Vec<Line<'_>> {
    let mut offset = src.strip_prefix('\u{feff}').map(|_| 3).unwrap_or(0);
    let body = &src[offset..];
    // A lone `---` on the first line is a thematic break unless something closes it.
    let yaml_closes = body.split_inclusive('\n').skip(1).any(|l| {
        matches!(
            l.trim_end_matches(['\r', '\n']).trim_matches([' ', '\t']),
            "---" | "..."
        )
    });
    let mut yaml = false;
    let mut fence: Option<(char, usize, usize)> = None;
    let mut in_list = false;
    body.split_inclusive('\n')
        .enumerate()
        .map(|(index, segment)| {
            let raw = segment.trim_end_matches(['\r', '\n']);
            let t = raw.trim_start_matches([' ', '\t']);
            let width = indent(raw);
            let start = offset;
            offset += segment.len();
            let mut eligible = true;
            if index == 0 && raw.trim_end_matches([' ', '\t']) == "---" && yaml_closes {
                yaml = true;
                eligible = false;
            } else if yaml {
                eligible = false;
                if matches!(raw.trim_matches([' ', '\t']), "---" | "...") {
                    yaml = false;
                }
            } else if let Some((c, n, open)) = fence {
                eligible = false;
                if width < open + 4
                    && t.chars().take_while(|x| *x == c).count() >= n
                    && t.trim_end_matches([' ', '\t']).chars().all(|x| x == c)
                {
                    fence = None;
                }
            } else if t.is_empty() {
                // A blank line neither starts nor ends a list item's content.
            } else if width >= 4 && !in_list {
                // Indented code. Inside a list it is nested content, such as subtasks.
                eligible = false;
            } else if let Some((c, n)) = fence_open(t) {
                fence = Some((c, n, width));
                eligible = false;
            } else if width < 4 {
                in_list = list_item(t);
            }
            Line {
                start,
                raw,
                eligible,
            }
        })
        .collect()
}
/// Saved answers go under a heading. Their own headings must sit deeper, or the
/// next save would treat them as the end of that section.
type HeadingVisitor<'a> = dyn FnMut(&str, Option<(usize, &str)>) + 'a;
fn demote(body: &str, under: usize) -> String {
    let headings = |visit: &mut HeadingVisitor| {
        let mut fence: Option<(char, usize)> = None;
        for segment in body.split_inclusive('\n') {
            let raw = segment.trim_end_matches(['\r', '\n']);
            let t = raw.trim_start_matches(' ');
            let small = raw.len() - t.len() < 4;
            let mut heading = None;
            if let Some((c, n)) = fence {
                if small
                    && t.chars().take_while(|x| *x == c).count() >= n
                    && t.trim_end_matches([' ', '\t']).chars().all(|x| x == c)
                {
                    fence = None;
                }
            } else if let Some(f) = small.then(|| fence_open(t)).flatten() {
                fence = Some(f);
            } else if small {
                heading = atx(t);
            }
            visit(segment, heading);
        }
        fence
    };
    // Shift so the answer's top heading sits one level below the target heading.
    let mut top = usize::MAX;
    headings(&mut |_, h| {
        if let Some((n, _)) = h {
            top = top.min(n)
        }
    });
    let shift = (under + 1).saturating_sub(top);
    let mut out = String::with_capacity(body.len() + 16);
    let open = headings(&mut |segment, h| {
        let raw = segment.trim_end_matches(['\r', '\n']);
        match h {
            Some((n, title)) if shift > 0 => {
                if n + shift <= 6 {
                    out.push_str(&"#".repeat(n + shift));
                    out.push(' ');
                    out.push_str(title);
                } else if !title.is_empty() {
                    out.push_str(&format!("**{title}**"));
                }
                out.push_str(&segment[raw.len()..]);
            }
            _ => out.push_str(segment),
        }
    });
    if let Some((c, n)) = open {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.extend(std::iter::repeat_n(c, n));
    }
    out
}
fn strip_open_task(trimmed: &str, style: ResolvedTaskStyle) -> Option<&str> {
    if let Some(text) = trimmed.strip_prefix("- [ ] ") {
        return Some(text);
    }
    if style == ResolvedTaskStyle::Logseq {
        if let Some(text) = trimmed.strip_prefix("- TODO ") {
            return Some(text);
        }
    }
    None
}

#[cfg(test)]
fn tasks(src: &str, note: &Path) -> Vec<TaskRef> {
    tasks_with_style(src, note, ResolvedTaskStyle::Checkbox)
}

fn tasks_with_style(src: &str, note: &Path, style: ResolvedTaskStyle) -> Vec<TaskRef> {
    let rows = lines(src);
    let revision = super::writer::hash(src.as_bytes());
    let mut found: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let text = strip_open_task(l.raw.trim_start(), style)?;
            l.eligible.then(|| TaskRef {
                note: note.into(),
                revision: revision.clone(),
                line: i + 1,
                text: text.to_owned(),
                before: i.checked_sub(1).map(|p| rows[p].raw).unwrap_or("").into(),
                after: rows.get(i + 1).map(|l| l.raw).unwrap_or("").into(),
                unique_context: false,
            })
        })
        .collect();
    let mut counts = std::collections::HashMap::new();
    for t in &found {
        *counts
            .entry((&t.text, &t.before, &t.after))
            .or_insert(0usize) += 1;
    }
    let unique = found
        .iter()
        .map(|t| counts[&(&t.text, &t.before, &t.after)] == 1)
        .collect::<Vec<_>>();
    for (t, flag) in found.iter_mut().zip(unique) {
        t.unique_context = flag;
    }
    found
}
fn task_line(src: &str, target: &TaskRef, note: &Path, style: ResolvedTaskStyle) -> Result<usize> {
    ensure!(target.note == note, "task belongs to a different note");
    let candidates = tasks_with_style(src, note, style)
        .into_iter()
        .filter(|t| {
            t.text == target.text
                && if t.revision == target.revision {
                    t.line == target.line
                } else {
                    target.unique_context && t.before == target.before && t.after == target.after
                }
        })
        .collect::<Vec<_>>();
    ensure!(
        candidates.len() == 1,
        "task missing or ambiguous; refresh the list"
    );
    Ok(candidates[0].line - 1)
}

#[cfg(test)]
pub(crate) fn complete(
    src: &str,
    target: &TaskRef,
    note: &Path,
    stamp: &str,
    comment: Option<&str>,
) -> Result<String> {
    complete_with_style(src, target, note, stamp, comment, ResolvedTaskStyle::Checkbox)
}

pub(crate) fn complete_with_style(
    src: &str,
    target: &TaskRef,
    note: &Path,
    stamp: &str,
    comment: Option<&str>,
    style: ResolvedTaskStyle,
) -> Result<String> {
    let row = &lines(src)[task_line(src, target, note, style)?];
    let trimmed = row.raw.trim_start();
    let leading = row.raw.len() - trimmed.len();
    let (marker_range, replacement) = if trimmed.starts_with("- TODO ") {
        let start = row.start + leading + 2;
        (start..start + 4, "DONE")
    } else {
        let at = row.start + row.raw.find("[ ]").context("missing task marker")? + 1;
        (at..at + 1, "x")
    };
    let mut next = src.to_owned();
    if let Some(comment) = comment.filter(|text| !text.trim().is_empty()) {
        let row_end = row.start + row.raw.len();
        let nl = if src[row_end..].starts_with("\r\n")
            || (row_end == src.len() && src.contains("\r\n"))
        {
            "\r\n"
        } else {
            "\n"
        };
        let prefix = format!("{nl}{}> ", " ".repeat(indent(row.raw) + 4));
        let mut body = String::new();
        for line in comment.replace("\r\n", "\n").replace('\r', "\n").lines() {
            body.push_str(&prefix);
            body.push_str(line);
        }
        // A blank line keeps an existing continuation out of the block quote.
        if row_end < src.len() && !src[row_end + nl.len()..].starts_with(['\r', '\n']) {
            body.push_str(nl);
        }
        next.insert_str(row_end, &body);
    }
    // Keep an Obsidian block ID (` ^id`) last so links to it still resolve.
    let tail = row
        .raw
        .rfind(" ^")
        .filter(|&i| {
            let id = &row.raw[i + 2..];
            !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        .unwrap_or(row.raw.len());
    next.insert_str(row.start + tail, stamp);
    next.replace_range(marker_range, replacement);
    Ok(next)
}
#[cfg(test)]
pub(crate) fn append(src: &str, heading: &str, text: &str, checked: bool) -> Result<String> {
    append_with_style(src, heading, text, checked, ResolvedTaskStyle::Checkbox)
}
pub(crate) fn append_with_style(
    src: &str,
    heading: &str,
    text: &str,
    checked: bool,
    style: ResolvedTaskStyle,
) -> Result<String> {
    ensure!(!text.trim().is_empty(), "task text required");
    let nl = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let mut task = match style {
        ResolvedTaskStyle::Checkbox => format!("- [{}] ", if checked { "x" } else { " " }),
        ResolvedTaskStyle::Logseq => format!("- {} ", if checked { "DONE" } else { "TODO" }),
    };
    for (i, line) in text.lines().enumerate() {
        if i > 0 {
            task.push_str(nl);
            task.push_str("    ");
        }
        task.push_str(line);
    }
    insert_section(src, heading, &task, false)
}
pub(crate) fn append_markdown(src: &str, heading: &str, text: &str) -> Result<String> {
    append_markdown_with_links(src, heading, text, &[])
}

pub(crate) fn append_markdown_with_links(
    src: &str,
    heading: &str,
    text: &str,
    links: &[String],
) -> Result<String> {
    ensure!(
        !text.trim().is_empty() || !links.is_empty(),
        "The answer is empty"
    );
    let under = lines(src)
        .iter()
        .filter(|l| l.eligible)
        .filter_map(|l| atx(l.raw.trim_start()))
        .find(|(_, title)| *title == heading.trim())
        .map_or(2, |(n, _)| n);
    let mut body = demote(&text.replace("\r\n", "\n").replace('\r', "\n"), under);
    if !links.is_empty() {
        body.truncate(body.trim_end_matches('\n').len());
        if !body.is_empty() {
            body.push_str("\n\n");
        }
        body.push_str(&links.join("\n"));
    }
    if src.contains("\r\n") {
        body = body.replace('\n', "\r\n");
    }
    insert_section(src, heading, body.trim_end_matches(['\r', '\n']), true)
}
fn insert_section(src: &str, heading: &str, body: &str, separate: bool) -> Result<String> {
    ensure!(
        !heading.trim().is_empty() && !heading.contains(['\r', '\n']),
        "invalid heading"
    );
    let nl = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let rows = lines(src);
    let mut level = None;
    let mut content_start = 0;
    let mut end = src.len();
    let heading = heading.trim();
    for l in rows.iter().filter(|l| l.eligible) {
        if indent(l.raw) >= 4 {
            continue;
        }
        let Some((n, title)) = atx(l.raw.trim_start()) else {
            continue;
        };
        if level.is_some_and(|depth| n <= depth) {
            end = l.start;
            break;
        }
        if level.is_none() && title == heading {
            level = Some(n);
            content_start = l.start + l.raw.len();
        }
    }
    if level.is_none() {
        let mut out = src.to_owned();
        if !out.trim_start_matches('\u{feff}').is_empty() {
            if !out.ends_with('\n') {
                out.push_str(nl)
            }
            if !out.ends_with(&format!("{nl}{nl}")) {
                out.push_str(nl)
            }
        }
        out.push_str(&format!("## {heading}{nl}{body}{nl}"));
        return Ok(out);
    }
    let before = &src[..end];
    let pos = before.trim_end_matches(['\r', '\n']).len();
    let mut out = String::from(&src[..pos]);
    out.push_str(nl);
    if separate && !src[content_start..end].trim().is_empty() {
        out.push_str(nl);
    }
    out.push_str(body);
    let after = out.len();
    out.push_str(&src[pos..]);
    if end < src.len() && !src[pos..end].contains('\n') {
        out.insert_str(after, nl);
    }
    Ok(out)
}
#[cfg(all(test, windows))]
mod path_tests {
    use super::*;
    use std::os::windows::process::CommandExt;
    #[test]
    fn validate_junctions_before_following_a_missing_leaf_or_a_return_link() {
        let tmp = tempfile::tempdir().unwrap();
        let vault = tmp.path().join("vault");
        let inside = vault.join("allowed");
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&inside).unwrap();
        fs::create_dir(&outside).unwrap();
        let script="New-Item -ItemType Junction -Path (Join-Path $env:ORDER_TEST_VAULT 'out') -Target $env:ORDER_TEST_OUT -ErrorAction Stop | Out-Null\nNew-Item -ItemType Junction -Path (Join-Path $env:ORDER_TEST_OUT 'back') -Target $env:ORDER_TEST_IN -ErrorAction Stop | Out-Null\nNew-Item -ItemType Junction -Path (Join-Path $env:ORDER_TEST_VAULT 'in') -Target $env:ORDER_TEST_IN -ErrorAction Stop | Out-Null";
        let result = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("ORDER_TEST_VAULT", &vault)
            .env("ORDER_TEST_OUT", &outside)
            .env("ORDER_TEST_IN", &inside)
            .creation_flags(0x08000000)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let root = vault.canonicalize().unwrap();
        assert!(within(&root, Path::new("in/new/note.md")).is_ok());
        assert!(within(&root, Path::new("out/new/note.md")).is_err());
        assert!(within(&root, Path::new("out/back/note.md")).is_err());
    }
}

#[cfg(test)]
mod format_tests {
    use super::*;
    fn texts(src: &str) -> Vec<String> {
        tasks(src, Path::new("n.md"))
            .into_iter()
            .map(|t| t.text)
            .collect()
    }
    #[test]
    fn nested_tasks_are_listed_but_code_is_not() {
        let src = "- [ ] parent\n\t- [ ] child\n    - [ ] spaced child\n\n    - [ ] after blank\n\ntext\n    - [ ] code\n";
        assert_eq!(
            texts(src),
            ["parent", "child", "spaced child", "after blank"]
        );
        let fenced = "- [ ] a\n    ```\n    - [ ] in fence\n    ```\n- [ ] b\n";
        assert_eq!(texts(fenced), ["a", "b"]);
    }
    #[test]
    fn unclosed_rule_and_inline_backticks_do_not_hide_the_rest() {
        assert_eq!(texts("---\n- [ ] a\n"), ["a"]);
        assert_eq!(texts("---\ntitle: x\n---\n- [ ] a\n"), ["a"]);
        assert_eq!(texts("```a``` inline\n- [ ] a\n"), ["a"]);
        let out = append("---\n## Tasks\n- [ ] a\n", "Tasks", "b", false).unwrap();
        assert_eq!(out.matches("## Tasks").count(), 1);
    }
    #[test]
    fn saved_answer_headings_stay_inside_the_section() {
        let first = append_markdown(
            "## Captured\n",
            "Captured",
            "Intro\n## Summary\n- x\n```\n# not a heading\n```",
        )
        .unwrap();
        assert!(first.contains("\n### Summary\n"), "{first}");
        assert!(first.contains("\n# not a heading\n"), "{first}");
        let second = append_markdown(&first, "Captured", "Second").unwrap();
        assert!(second.trim_end().ends_with("Second"), "{second}");
        let open = append_markdown("", "Captured", "```rust\nlet x = 1;").unwrap();
        assert!(open.trim_end().ends_with("```"), "{open}");
        let deep = demote("# Title\n", 6);
        assert_eq!(deep, "**Title**\n");
    }
    #[test]
    fn heading_match_ignores_closing_hashes_and_spaces() {
        let out = append("## Tasks ##\n- [ ] a\n", " Tasks", "b", false).unwrap();
        assert_eq!(out, "## Tasks ##\n- [ ] a\n- [ ] b\n");
        let csharp = append("## C#\n", "C#", "b", false).unwrap();
        assert_eq!(csharp, "## C#\n- [ ] b\n");
    }
    #[test]
    fn completion_stamp_stays_before_a_block_id() {
        let src = "- [ ] foo ^abc-1\n";
        let t = &tasks(src, Path::new("n.md"))[0];
        let out = complete(src, t, Path::new("n.md"), " (10:30)", None).unwrap();
        assert_eq!(out, "- [x] foo (10:30) ^abc-1\n");
    }
    #[test]
    fn numeric_moment_tokens_and_obsidian_folder_forms() {
        let t = chrono::NaiveDate::from_ymd_opt(2026, 1, 1)
            .unwrap()
            .and_hms_opt(13, 5, 0)
            .unwrap();
        assert_eq!(moment("GGGG-[W]WW", t).unwrap(), "2026-W01");
        assert_eq!(moment("YYYY-[Q]Q h:mm E d", t).unwrap(), "2026-Q1 1:05 4 4");
        assert!(moment("dddd", t).is_err() && moment("h:mm A", t).is_err());
        assert_eq!(vault_relative("./Daily"), "Daily");
        assert_eq!(vault_relative("/./Daily/"), "Daily/");
        assert!(reserved("CON .md") && reserved("com\u{b9}.txt") && !reserved("Console.md"));
        let root = tempfile::tempdir().unwrap();
        assert!(within(root.path(), Path::new("a\u{7}b.md")).is_err());
    }
    #[test]
    fn front_matter_closer_may_carry_trailing_spaces() {
        assert_eq!(texts("--- \ntitle: x\n--- \n- [ ] a\n\n---\n"), ["a"]);
    }
}
