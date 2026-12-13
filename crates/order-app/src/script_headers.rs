//! Parse the leading comments of a user-installed script as command metadata.
use anyhow::{ensure, Context, Result};
use order_core::commands::{
    CommandField, CommandFieldKind, CommandOutput, CommandSettings, CommandTarget, CompiledCommand,
    DiscoveredScript,
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

const MAX_HEADER_BYTES: u64 = 8_192;
const MAX_HEADER_LINES: usize = 64;

#[derive(Default)]
struct Header {
    order: BTreeMap<String, String>,
    raycast: BTreeMap<String, String>,
    aliases: Vec<String>,
}

impl Header {
    fn read(file: impl Read) -> Result<Self> {
        let mut file = BufReader::new(file.take(MAX_HEADER_BYTES));
        let mut header = Self::default();
        let mut line = Vec::new();
        for index in 0..MAX_HEADER_LINES {
            line.clear();
            if file.read_until(b'\n', &mut line)? == 0 {
                break;
            }
            let line = if index == 0 {
                line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&line)
            } else {
                &line
            }
            .trim_ascii();
            if line.is_empty() {
                continue;
            }
            let Some(comment) = line.strip_prefix(b"//").or_else(|| line.strip_prefix(b"#")) else {
                break;
            };
            let comment = comment.trim_ascii_start();
            let (source, directive) = if let Some(directive) = comment.strip_prefix(b"@order.") {
                ("Order", directive)
            } else if let Some(directive) = comment.strip_prefix(b"@raycast.") {
                ("Raycast", directive)
            } else {
                continue;
            };
            ensure!(
                !file.buffer().is_empty() || file.get_ref().limit() > 0,
                "The script header is too long"
            );
            let directive = std::str::from_utf8(directive).context("Use UTF-8 script metadata")?;
            let (name, value) = directive
                .split_once(char::is_whitespace)
                .unwrap_or((directive, ""));
            let value = value.trim().to_owned();
            if source == "Order" && name == "alias" {
                header.aliases.push(value);
                continue;
            }
            let entries = if source == "Order" {
                &mut header.order
            } else {
                &mut header.raycast
            };
            if source == "Raycast"
                && !matches!(name, "schemaVersion" | "title" | "description" | "mode")
                && !name.starts_with("argument")
            {
                continue;
            }
            ensure!(
                entries.insert(name.into(), value).is_none(),
                "Duplicate {source} header: {name}"
            );
        }
        Ok(header)
    }

    fn definition(
        mut self,
        path: &Path,
        interpreter: PathBuf,
    ) -> Result<Option<(String, CommandSettings)>> {
        let Some(title) = take(&mut self.order, &mut self.raycast, "title") else {
            ensure!(
                self.order.is_empty() && self.aliases.is_empty(),
                "Add an @order.title header"
            );
            return Ok(None);
        };
        ensure!(
            self.raycast
                .remove("schemaVersion")
                .is_none_or(|version| version == "1"),
            "Use Raycast schemaVersion 1"
        );
        let id = self.order.remove("id").unwrap_or_else(|| default_id(path));
        let description = take(&mut self.order, &mut self.raycast, "description");
        let mode = self.raycast.remove("mode");
        let output = match self.order.remove("output") {
            Some(value) => serde_json::from_value(serde_json::Value::String(value))
                .context("Unknown Order script output")?,
            None if mode
                .as_deref()
                .is_some_and(|mode| matches!(mode, "silent" | "compact")) =>
            {
                CommandOutput::Notice
            }
            None => CommandOutput::Panel,
        };
        let mut fields = Vec::new();
        let mut args = Vec::new();
        for index in 1..=16 {
            let name = format!("argument{index}");
            let Some(value) = take(&mut self.order, &mut self.raycast, &name) else {
                break;
            };
            let arg: HeaderArgument =
                serde_json::from_str(&value).with_context(|| format!("Invalid {name} header"))?;
            ensure!(!arg.optional, "Script header arguments must be required");
            let name = arg.name.unwrap_or(name);
            args.push(format!("{{{name}}}"));
            fields.push(CommandField {
                name,
                label: arg.placeholder,
                kind: arg.kind,
                choices: arg.choices,
            });
        }
        if let Some(explicit) = self.order.remove("args") {
            args = serde_json::from_str(&explicit)
                .context("Use a JSON string array in @order.args")?;
        }
        ensure!(
            self.order.is_empty() && self.raycast.is_empty(),
            "Unknown header or skipped argument number"
        );
        let command = CommandSettings {
            enabled: true,
            confirm: true,
            title,
            description,
            placeholder: None,
            aliases: self.aliases,
            keywords: Vec::new(),
            fields,
            cwd: None,
            target: CommandTarget::Script {
                interpreter,
                script: path.to_owned(),
                args,
                output,
            },
        };
        CompiledCommand::compile(&command)?;
        Ok(Some((id, command)))
    }
}

fn take(
    preferred: &mut BTreeMap<String, String>,
    fallback: &mut BTreeMap<String, String>,
    key: &str,
) -> Option<String> {
    let alternative = fallback.remove(key);
    preferred.remove(key).or(alternative)
}

#[derive(Deserialize)]
struct HeaderArgument {
    #[serde(rename = "type")]
    kind: CommandFieldKind,
    placeholder: String,
    name: Option<String>,
    #[serde(default)]
    optional: bool,
    #[serde(default)]
    choices: Vec<String>,
}

fn default_id(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let normalized = stem
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    if normalized.starts_with(|ch: char| ch.is_ascii_lowercase()) {
        normalized
    } else {
        format!("script-{normalized}")
    }
}

pub fn read(
    file: impl Read,
    path: PathBuf,
    interpreter: PathBuf,
    source_version: String,
) -> Result<Option<DiscoveredScript>> {
    Ok(Header::read(file)?
        .definition(&path, interpreter)?
        .map(|(id, command)| DiscoveredScript {
            id,
            script: path,
            source_version,
            command,
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\Scripts")
        } else {
            PathBuf::from("/Scripts")
        }
    }

    #[test]
    fn leading_metadata_binds_fields_and_captured_text_to_discrete_arguments() {
        let folder = directory();
        let source = r#"// @raycast.schemaVersion 1
// @raycast.title 参考
// @raycast.mode compact
// @raycast.argument1 {"type":"text","placeholder":"Query"}
// @order.alias refer
// @order.args ["{argument1}", "{selection}", "{clipboard}"]
console.log("body");
// @order.title Wrong
"#;
        let script = read(
            source.as_bytes(),
            folder.join("My script.mjs"),
            folder.join("node.exe"),
            "stamp".into(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(script.id, "my-script");
        assert_eq!(script.command.title, "参考");
        assert_eq!(script.command.aliases, ["refer"]);
        assert!(script.command.confirm);
        assert!(
            matches!(script.command.target, CommandTarget::Script { output: CommandOutput::Notice, args, .. }
            if args == ["{argument1}", "{selection}", "{clipboard}"])
        );
    }

    #[test]
    fn metadata_in_the_body_cannot_register_a_script() {
        let folder = directory();
        let source: &[u8] = b"print('body')\n# @order.title Hidden\n";
        assert!(read(
            source,
            folder.join("hidden.py"),
            folder.join("python.exe"),
            "stamp".into()
        )
        .unwrap()
        .is_none());
    }
}
