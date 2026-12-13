//! Form definitions and validation shared by the conversation service and provider adapters.
mod schema;

use anyhow::{ensure, Context, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;

const MAX_INPUT_BYTES: usize = 16 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum ElicitationAnswer {
    Accept {
        #[cfg_attr(
            feature = "bindings",
            ts(type = "Record<string, NonNullable<ElicitationField['default']>>")
        )]
        content: Map<String, Value>,
    },
    Decline,
    Cancel,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(optional_fields))]
pub struct ElicitationForm {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub fields: Vec<ElicitationField>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(optional_fields))]
pub struct ElicitationField {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(
        feature = "bindings",
        ts(optional, type = "string | number | boolean | Array<string>")
    )]
    pub default: Option<Value>,
    #[serde(flatten)]
    pub kind: ElicitationFieldKind,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(optional_fields))]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ElicitationFieldKind {
    String {
        #[serde(flatten)]
        rules: ElicitationStringRules,
    },
    Integer {
        #[serde(skip_serializing_if = "Option::is_none")]
        minimum: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        maximum: Option<i64>,
    },
    Number {
        #[serde(skip_serializing_if = "Option::is_none")]
        minimum: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        maximum: Option<f64>,
    },
    Boolean,
    SingleSelect {
        choices: Vec<ElicitationChoice>,
        #[serde(flatten)]
        rules: ElicitationStringRules,
    },
    MultiSelect {
        choices: Vec<ElicitationChoice>,
        #[serde(skip_serializing_if = "Option::is_none")]
        min_items: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        max_items: Option<u64>,
    },
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct ElicitationStringRules {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_length: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_length: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none", with = "pattern_source")]
    #[cfg_attr(feature = "bindings", ts(optional, type = "string"))]
    pattern: Option<Regex>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(optional_fields))]
pub struct ElicitationChoice {
    pub value: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl ElicitationForm {
    /// Validate the values shown in the review before consuming a pending request.
    pub fn validate(&self, content: &Map<String, Value>) -> Result<()> {
        ensure!(
            content.len() <= self.fields.len()
                && content
                    .keys()
                    .all(|name| self.fields.iter().any(|field| &field.name == name)),
            "The answer includes an unknown field"
        );
        for field in &self.fields {
            let title = field.title.as_deref().unwrap_or(&field.name);
            if let Some(value) = content.get(&field.name) {
                field
                    .kind
                    .validate(value)
                    .with_context(|| format!("Invalid value for {title}"))?;
            } else {
                ensure!(!field.required, "Enter a value for {title}");
            }
        }
        Ok(())
    }
}

impl ElicitationFieldKind {
    fn validate(&self, value: &Value) -> Result<()> {
        match self {
            Self::String { rules } => rules.validate(value.as_str().context("Expected text")?)?,
            Self::Integer { minimum, maximum } => {
                let integer = value.as_i64().or_else(|| {
                    let n = value.as_number()?.as_f64()?;
                    // The upper boundary is exclusive. i64::MAX rounds up when represented as f64.
                    (n.fract() == 0.0 && (i64::MIN as f64..-(i64::MIN as f64)).contains(&n))
                        .then_some(n as i64)
                });
                check_range(
                    integer.context("Expected a whole number")?,
                    *minimum,
                    *maximum,
                )?;
            }
            Self::Number { minimum, maximum } => {
                check_range(
                    value.as_f64().context("Expected a number")?,
                    *minimum,
                    *maximum,
                )?;
            }
            Self::Boolean => ensure!(value.is_boolean(), "Expected yes or no"),
            Self::SingleSelect { choices, rules } => {
                let selected = value.as_str().context("Expected a single choice")?;
                ensure!(
                    choices.iter().any(|c| c.value == selected),
                    "Unknown choice"
                );
                rules.validate(selected)?;
            }
            Self::MultiSelect {
                choices,
                min_items,
                max_items,
            } => {
                let selected = value.as_array().context("Expected a list of choices")?;
                ensure!(selected.len() <= choices.len(), "Too many choices");
                check_range(selected.len() as u64, *min_items, *max_items)?;
                let mut seen = HashSet::new();
                for item in selected {
                    let item = item.as_str().context("Expected a text choice")?;
                    ensure!(choices.iter().any(|c| c.value == item), "Unknown choice");
                    ensure!(seen.insert(item), "A choice was entered twice");
                }
            }
        }
        Ok(())
    }
}

impl ElicitationStringRules {
    fn validate(&self, value: &str) -> Result<()> {
        ensure!(value.len() <= MAX_INPUT_BYTES, "Text is too long");
        check_range(
            value.chars().count() as u32,
            self.min_length,
            self.max_length,
        )
        .context("Text length is outside the allowed range")?;
        ensure!(
            self.pattern.as_ref().is_none_or(|r| r.is_match(value)),
            "Text does not match the required pattern"
        );
        ensure!(
            matches_format(self.format.as_deref(), value),
            "Text does not match the required format"
        );
        Ok(())
    }
}

fn check_range<T: Copy + PartialOrd>(
    value: T,
    minimum: Option<T>,
    maximum: Option<T>,
) -> Result<()> {
    ensure!(
        minimum.is_none_or(|min| min <= value) && maximum.is_none_or(|max| value <= max),
        "Value is outside the allowed range"
    );
    Ok(())
}

mod pattern_source {
    use regex::Regex;
    use serde::{Serialize, Serializer};

    pub(super) fn serialize<S: Serializer>(
        pattern: &Option<Regex>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        pattern.as_ref().map(Regex::as_str).serialize(serializer)
    }
}

fn matches_format(format: Option<&str>, value: &str) -> bool {
    match format {
        Some("email") => value.rsplit_once('@').is_some_and(|(name, host)| {
            !name.is_empty()
                && !host.is_empty()
                && !value.chars().any(char::is_whitespace)
                && !name.contains('@')
                && url::Host::parse(host).is_ok()
        }),
        Some("uri") => {
            !value.chars().any(|c| c.is_whitespace() || c.is_control())
                && url::Url::parse(value).is_ok()
        }
        Some("date") => {
            value.len() == 10 && chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
        }
        Some("date-time") => chrono::DateTime::parse_from_rfc3339(value).is_ok(),
        // Other ACP string formats are annotations.
        _ => true,
    }
}
