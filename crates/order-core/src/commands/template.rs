use super::{data_placeholder, hidden_control, Argument};
use anyhow::{bail, ensure, Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};
use url::Url;

pub(super) fn parse_arguments(
    source: &[String],
    fields: &BTreeSet<String>,
) -> Result<Vec<Argument>> {
    ensure!(source.len() <= 64, "Use at most 64 arguments");
    let mut files = false;
    source
        .iter()
        .enumerate()
        .map(|(index, arg)| {
            ensure!(
                arg.len() <= 2048 && !arg.chars().any(hidden_control),
                "Argument {} is too long or contains control characters",
                index + 1
            );
            if !arg.contains(['{', '}']) {
                return Ok(Argument::Literal(arg.clone()));
            }
            let name = arg
                .strip_prefix('{')
                .and_then(|value| value.strip_suffix('}'))
                .with_context(|| {
                    format!("Argument {} needs one complete placeholder", index + 1)
                })?;
            match name {
                "workspace" => Ok(Argument::Workspace),
                "clipboard" => Ok(Argument::Clipboard),
                "selection" => Ok(Argument::Selection),
                "files" => {
                    ensure!(!files, "Use {{files}} only once");
                    files = true;
                    Ok(Argument::Files)
                }
                name if fields.contains(name) => Ok(Argument::Field(name.to_owned())),
                _ => bail!(
                    "Argument {} contains an unknown placeholder: {arg}",
                    index + 1
                ),
            }
        })
        .collect()
}

pub(super) fn collect_fields(args: &[Argument]) -> BTreeSet<String> {
    args.iter()
        .filter_map(|arg| match arg {
            Argument::Field(name) => Some(name.clone()),
            Argument::Clipboard => Some("clipboard".into()),
            Argument::Selection => Some("selection".into()),
            _ => None,
        })
        .collect()
}

#[derive(Debug)]
enum Segment {
    Literal(String),
    Field(String),
}

#[derive(Debug)]
pub(super) struct UrlTemplate {
    authority: String,
    base: Url,
    path: Vec<Vec<Segment>>,
    query: Option<Vec<Segment>>,
}

impl UrlTemplate {
    pub(super) fn parse(source: &str, fields: &BTreeSet<String>) -> Result<Self> {
        ensure!(
            source.len() <= 4096
                && !source.contains(['\\', '#'])
                && !source
                    .chars()
                    .any(|c| c.is_whitespace() || hidden_control(c)),
            "Use a URL of at most 4096 bytes, with spaces encoded and without a fragment"
        );
        for (index, byte) in source.bytes().enumerate() {
            if byte == b'%' {
                ensure!(
                    source
                        .as_bytes()
                        .get(index + 1..index + 3)
                        .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit)),
                    "URL percent escapes require two hexadecimal digits"
                );
            }
        }
        let (scheme, rest) = source
            .split_once("://")
            .context("Use a full HTTP or HTTPS URL")?;
        ensure!(
            scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"),
            "Use an HTTP or HTTPS URL"
        );
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        let host = &rest[..end];
        ensure!(
            !host.is_empty() && !host.contains(['{', '}', '@']),
            "Use a fixed host without credentials"
        );
        let authority = format!("{scheme}://{host}");
        let base = Url::parse(&authority).context("Invalid URL authority")?;
        ensure!(
            base.host().is_some() && base.username().is_empty() && base.password().is_none(),
            "Use a fixed host without credentials"
        );
        let (path, query) = rest[end..]
            .split_once('?')
            .map_or((&rest[end..], None), |(path, query)| (path, Some(query)));
        let path = path
            .split('/')
            .map(|part| segments(part, fields))
            .collect::<Result<Vec<_>>>()?;
        let query = query
            .map(|query| {
                let mut pieces = Vec::new();
                for (index, part) in query.split('&').enumerate() {
                    if index > 0 {
                        pieces.push(Segment::Literal("&".into()));
                    }
                    if let Some((name, value)) = part.split_once('=') {
                        ensure!(
                            !name.contains(['{', '}']),
                            "Use a fixed query parameter name"
                        );
                        pieces.push(Segment::Literal(format!("{name}=")));
                        pieces.extend(segments(value, fields)?);
                    } else {
                        ensure!(
                            !part.contains(['{', '}']),
                            "Place query placeholders in parameter values"
                        );
                        pieces.push(Segment::Literal(part.into()));
                    }
                }
                Ok::<_, anyhow::Error>(pieces)
            })
            .transpose()?;
        let template = Self {
            authority,
            base,
            path,
            query,
        };
        let sample = template
            .fields()
            .into_iter()
            .map(|name| (name, "value".into()))
            .collect();
        template.expand(&sample)?;
        Ok(template)
    }

    pub(super) fn fields(&self) -> BTreeSet<String> {
        self.path
            .iter()
            .flatten()
            .chain(self.query.iter().flatten())
            .filter_map(|segment| match segment {
                Segment::Field(name) => Some(name.clone()),
                Segment::Literal(_) => None,
            })
            .collect()
    }

    pub(super) fn expand(&self, values: &BTreeMap<String, String>) -> Result<Url> {
        let path = self
            .path
            .iter()
            .map(|part| {
                let rendered = render(part, values);
                let dots = rendered.to_ascii_lowercase().replace("%2e", ".");
                ensure!(
                    dots != "." && dots != "..",
                    "URL path cannot contain a dot segment"
                );
                Ok(rendered)
            })
            .collect::<Result<Vec<_>>>()?
            .join("/");
        let mut result = format!("{}{path}", self.authority);
        if let Some(query) = &self.query {
            result.push('?');
            result.push_str(&render(query, values));
        }
        ensure!(result.len() <= 8192, "Expanded URL is too long");
        let expanded = Url::parse(&result).context("Invalid expanded URL")?;
        ensure!(
            expanded.scheme() == self.base.scheme()
                && expanded.host() == self.base.host()
                && expanded.port() == self.base.port()
                && expanded.username().is_empty()
                && expanded.password().is_none()
                && expanded.fragment().is_none(),
            "The expanded URL changed its configured authority"
        );
        Ok(expanded)
    }
}

fn segments(mut input: &str, fields: &BTreeSet<String>) -> Result<Vec<Segment>> {
    let mut parsed = Vec::new();
    while let Some(index) = input.find(['{', '}']) {
        let (literal, placeholder) = input.split_at(index);
        let (name, rest) = placeholder
            .strip_prefix('{')
            .and_then(|value| value.split_once('}'))
            .context("Malformed URL placeholder")?;
        ensure!(
            fields.contains(name) || data_placeholder(name),
            "Unknown URL field: {name}"
        );
        parsed.push(Segment::Literal(literal.into()));
        parsed.push(Segment::Field(name.into()));
        input = rest;
    }
    parsed.push(Segment::Literal(input.into()));
    Ok(parsed)
}

fn render(segments: &[Segment], values: &BTreeMap<String, String>) -> String {
    let mut result = String::new();
    for part in segments {
        match part {
            Segment::Literal(text) => result.push_str(text),
            Segment::Field(name) => {
                for byte in values[name].bytes() {
                    if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                        result.push(char::from(byte));
                    } else {
                        write!(result, "%{byte:02X}").expect("write to String");
                    }
                }
            }
        }
    }
    result
}
