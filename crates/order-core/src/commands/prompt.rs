use super::{data_placeholder, identifier};
use anyhow::{ensure, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpandedPrompt {
    pub text: String,
    pub agent: Option<String>,
}

/// Prompts without named fields retain the original free-text and attachment
/// behavior, including literal JSON and code written with braces.
#[derive(Debug)]
pub(super) struct PromptTemplate {
    source: String,
    fields: Vec<(Range<usize>, String)>,
    simple: bool,
}

impl PromptTemplate {
    pub(super) fn parse(source: &str, declarations: &BTreeSet<String>) -> Result<Self> {
        ensure!(!source.trim().is_empty(), "Enter a prompt template");
        let simple = declarations.is_empty();
        let mut fields = Vec::new();
        for (start, _) in source.match_indices('{') {
            let Some((name, _)) = source[start + 1..].split_once('}') else {
                continue;
            };
            if !identifier(name) || (simple && name != "text" && !data_placeholder(name)) {
                continue;
            }
            ensure!(
                simple || declarations.contains(name) || data_placeholder(name),
                "Unknown prompt field {{{name}}}"
            );
            fields.push((start..start + name.len() + 2, name.to_owned()));
        }
        Ok(Self {
            source: source.to_owned(),
            fields,
            simple,
        })
    }

    pub(super) fn fields(&self) -> BTreeSet<String> {
        self.fields.iter().map(|(_, name)| name.clone()).collect()
    }

    pub(super) fn requires_content(&self) -> bool {
        self.simple && self.source.replace("{text}", "").trim().is_empty()
    }

    pub(super) fn expand(&self, input: &str, values: &BTreeMap<String, String>) -> String {
        let mut result = String::new();
        let mut cursor = 0;
        let mut inline_text = false;
        for (range, name) in &self.fields {
            result.push_str(&self.source[cursor..range.start]);
            if self.simple && name == "text" {
                result.push_str(input);
                inline_text = true;
            } else {
                result.push_str(&values[name]);
            }
            cursor = range.end;
        }
        result.push_str(&self.source[cursor..]);
        if self.simple && !inline_text && !input.trim().is_empty() {
            result.push_str("\n\n");
            result.push_str(input);
        }
        result
    }
}

pub fn expand_template(template: &str, input: &str) -> Result<String> {
    let literals = BTreeMap::from([
        ("clipboard".into(), "{clipboard}".into()),
        ("selection".into(), "{selection}".into()),
    ]);
    Ok(PromptTemplate::parse(template, &BTreeSet::new())?.expand(input, &literals))
}
