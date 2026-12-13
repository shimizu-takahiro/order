use super::*;
use anyhow::bail;
use regex::RegexBuilder;
use serde::de::DeserializeOwned;

const MAX_FIELDS: usize = 32;
const MAX_CHOICES: usize = 128;
const MAX_LABEL_BYTES: usize = 4096;

impl ElicitationForm {
    pub fn from_schema(message: &str, schema: &Value) -> Result<Self> {
        let message = label(message)?;
        ensure!(!message.trim().is_empty(), "Empty message");
        let schema = object(schema)?;
        supported_keys(
            schema,
            &[
                "type",
                "properties",
                "required",
                "title",
                "description",
                "additionalProperties",
            ],
        )?;
        ensure!(
            schema.get("type").and_then(Value::as_str) == Some("object"),
            "The form schema must be an object"
        );
        ensure!(
            !schema
                .get("additionalProperties")
                .is_some_and(|v| v != false),
            "The form must use explicitly defined fields"
        );
        let properties = object(schema.get("properties").context("Missing properties")?)?;
        ensure!(properties.len() <= MAX_FIELDS, "Too many form fields");
        let required = optional::<Vec<String>>(schema, "required")?.unwrap_or_default();
        let mut names = HashSet::new();
        for name in &required {
            ensure!(
                properties.contains_key(name) && names.insert(name.as_str()),
                "Invalid required field list"
            );
        }
        Ok(Self {
            message,
            title: optional_label(schema, "title")?,
            description: optional_label(schema, "description")?,
            fields: properties
                .iter()
                .map(|(name, def)| {
                    ElicitationField::from_acp(name, def, names.contains(name.as_str()))
                })
                .collect::<Result<_>>()?,
        })
    }
}

impl ElicitationField {
    fn from_acp(name: &str, def: &Value, required: bool) -> Result<Self> {
        ensure!(
            !name.trim().is_empty() && !matches!(name, "__proto__" | "prototype" | "constructor"),
            "Invalid form field name"
        );
        let name = label(name)?;
        let def = object(def)?;
        let kind = ElicitationFieldKind::from_acp(def)?;
        let default = def.get("default").filter(|v| !v.is_null()).cloned();
        if let Some(value) = &default {
            kind.validate(value).context("Invalid default value")?;
        }
        Ok(Self {
            name,
            title: optional_label(def, "title")?,
            description: optional_label(def, "description")?,
            required,
            default,
            kind,
        })
    }
}

impl ElicitationFieldKind {
    fn from_acp(def: &Map<String, Value>) -> Result<Self> {
        let kind = def
            .get("type")
            .and_then(Value::as_str)
            .context("Missing field type")?;
        let special: &[&str] = match kind {
            "string" => &[
                "minLength",
                "maxLength",
                "pattern",
                "format",
                "enum",
                "oneOf",
            ],
            "integer" | "number" => &["minimum", "maximum"],
            "array" => &["items", "minItems", "maxItems"],
            "boolean" => &[],
            _ => bail!("Unsupported form field type"),
        };
        let mut keys = vec!["type", "title", "description", "default"];
        keys.extend_from_slice(special);
        supported_keys(def, &keys)?;
        Ok(match kind {
            "string" => {
                let rules = ElicitationStringRules::from_acp(def)?;
                match choices(def, "oneOf")? {
                    None => Self::String { rules },
                    Some(choices) => {
                        for choice in &choices {
                            rules
                                .validate(&choice.value)
                                .context("Invalid choice value")?;
                        }
                        Self::SingleSelect { choices, rules }
                    }
                }
            }
            "integer" => {
                let (minimum, maximum) = bounds(def, "minimum", "maximum")?;
                Self::Integer { minimum, maximum }
            }
            "number" => {
                let (minimum, maximum) = bounds(def, "minimum", "maximum")?;
                Self::Number { minimum, maximum }
            }
            "array" => {
                let items = object(def.get("items").context("Missing multi-select items")?)?;
                supported_keys(items, &["type", "enum", "anyOf"])?;
                let item_type = items.get("type").filter(|v| !v.is_null());
                ensure!(
                    if has_value(items, "anyOf") {
                        item_type.is_none()
                    } else {
                        item_type.and_then(Value::as_str) == Some("string")
                    },
                    "Unsupported multi-select item type"
                );
                let choices = choices(items, "anyOf")?.context("Missing multi-select choices")?;
                let (min_items, max_items) = bounds(def, "minItems", "maxItems")?;
                ensure!(
                    min_items.is_none_or(|n| n <= choices.len() as u64),
                    "Too few choices"
                );
                Self::MultiSelect {
                    choices,
                    min_items,
                    max_items,
                }
            }
            _ => Self::Boolean,
        })
    }
}

impl ElicitationStringRules {
    fn from_acp(def: &Map<String, Value>) -> Result<Self> {
        let (min_length, max_length) = bounds(def, "minLength", "maxLength")?;
        ensure!(
            min_length.is_none_or(|n| n as usize <= MAX_INPUT_BYTES),
            "Text length is too large"
        );
        Ok(Self {
            min_length,
            max_length,
            pattern: optional::<String>(def, "pattern")?
                .map(compile_pattern)
                .transpose()?,
            format: optional_label(def, "format")?,
        })
    }
}

fn object(value: &Value) -> Result<&Map<String, Value>> {
    value.as_object().context("Expected a schema object")
}

fn supported_keys(object: &Map<String, Value>, keys: &[&str]) -> Result<()> {
    ensure!(
        object
            .keys()
            .all(|key| key == "_meta" || keys.contains(&key.as_str())),
        "Unsupported schema keyword"
    );
    Ok(())
}

fn optional<T: DeserializeOwned>(object: &Map<String, Value>, key: &str) -> Result<Option<T>> {
    object
        .get(key)
        .filter(|v| !v.is_null())
        .map(|v| serde_json::from_value(v.clone()).map_err(|_| anyhow::anyhow!("Invalid {key}")))
        .transpose()
}

fn has_value(object: &Map<String, Value>, key: &str) -> bool {
    object.get(key).is_some_and(|v| !v.is_null())
}

fn optional_label(object: &Map<String, Value>, key: &str) -> Result<Option<String>> {
    object
        .get(key)
        .filter(|v| !v.is_null())
        .map(|v| label(v.as_str().with_context(|| format!("Invalid {key}"))?))
        .transpose()
}

fn label(text: &str) -> Result<String> {
    ensure!(text.len() <= MAX_LABEL_BYTES, "Form label is too long");
    ensure!(
        !sensitive_label(text),
        "Form appears to request sensitive input"
    );
    Ok(text.to_owned())
}

// Form-mode peers are responsible for asking only for non-sensitive input. Reject
// common credential labels in addition to restricting which controls can be shown.
fn sensitive_label(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let compact: String = lower.chars().filter(char::is_ascii_alphanumeric).collect();
    let words = lower.split(|c: char| !c.is_ascii_alphanumeric());
    words.clone().any(|word| {
        matches!(
            word,
            "pin" | "otp" | "cvv" | "cvc" | "secret" | "credential" | "credentials"
        )
    }) || matches!(compact.as_str(), "token" | "clientsecret")
        || [
            "password",
            "passphrase",
            "apikey",
            "apitoken",
            "accesstoken",
            "authtoken",
            "refreshtoken",
            "bearertoken",
            "sessiontoken",
            "privatekey",
            "recoverycode",
            "verificationcode",
            "securitycode",
            "pincode",
            "creditcard",
            "cardnumber",
            "bankaccount",
            "socialsecurity",
            "clientsecret",
        ]
        .iter()
        .any(|needle| compact.contains(needle))
        || [
            "パスワード",
            "秘密鍵",
            "アクセストークン",
            "認証コード",
            "クレジットカード",
            "暗証番号",
        ]
        .iter()
        .any(|needle| text.contains(needle))
}

fn choices(def: &Map<String, Value>, named_key: &str) -> Result<Option<Vec<ElicitationChoice>>> {
    ensure!(
        !(has_value(def, "enum") && has_value(def, named_key)),
        "Multiple choice definitions were supplied"
    );
    let (key, named) = if has_value(def, named_key) {
        (named_key, true)
    } else {
        ("enum", false)
    };
    let Some(items) = def.get(key).filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let items = items.as_array().context("Expected a list of choices")?;
    ensure!(
        !items.is_empty() && items.len() <= MAX_CHOICES,
        "Invalid choice count"
    );
    let mut options = Vec::with_capacity(items.len());
    let mut seen = HashSet::new();
    for item in items {
        let (value, title, description) = if named {
            let option = object(item)?;
            supported_keys(option, &["const", "title", "description"])?;
            let value = option
                .get("const")
                .and_then(Value::as_str)
                .context("Missing choice value")?;
            let title = optional_label(option, "title")?.context("Missing choice title")?;
            (value, title, optional_label(option, "description")?)
        } else {
            let value = item.as_str().context("Expected a text choice")?;
            (value, label(value)?, None)
        };
        ensure!(
            value.len() <= MAX_LABEL_BYTES && seen.insert(value),
            "Invalid choice value"
        );
        options.push(ElicitationChoice {
            value: value.to_owned(),
            title,
            description,
        });
    }
    Ok(Some(options))
}

fn bounds<T: DeserializeOwned + PartialOrd>(
    def: &Map<String, Value>,
    min: &str,
    max: &str,
) -> Result<(Option<T>, Option<T>)> {
    let (minimum, maximum) = (optional(def, min)?, optional(def, max)?);
    if let (Some(minimum), Some(maximum)) = (&minimum, &maximum) {
        ensure!(minimum <= maximum, "Contradictory schema bounds");
    }
    Ok((minimum, maximum))
}

fn compile_pattern(pattern: String) -> Result<Regex> {
    ensure!(pattern.len() <= 1024, "Pattern is too long");
    ensure!(
        pattern
            .match_indices("(?")
            .all(|(start, _)| pattern[start..].starts_with("(?:")),
        "Unsupported regular expression group"
    );
    RegexBuilder::new(&pattern)
        .size_limit(256 * 1024)
        .dfa_size_limit(128 * 1024)
        .build()
        .map_err(|_| anyhow::anyhow!("Unsupported regular expression"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalizes_and_validates_a_restricted_form() {
        let schema = json!({"type":"object", "title":"Review preferences", "required":["name", "path"],
            "properties": {
                "name":{"type":"string", "minLength":2, "maxLength":5, "pattern":"^[A-Z][a-z]+$"},
                "path":{"type":"string", "oneOf":[{"const":"r", "title":"Read", "description":"Read sources"}]},
                "count":{"type":"integer", "minimum":1, "maximum":5},
                "ratio":{"type":"number", "minimum":0.5, "maximum":1.25, "default":0.75},
                "ready":{"type":"boolean"},
                "checks":{"type":"array", "minItems":1, "maxItems":2,
                    "items":{"anyOf":[{"const":"t", "title":"Tests"}, {"const":"l", "title":"Lint"}]}},
                "tags":{"type":"array", "items":{"type":"string", "enum":["red", "green"]}},
                "note":{"type":"string", "format":"_my_format"}
            }
        });
        let form = ElicitationForm::from_schema("Select preferences", &schema).unwrap();
        let view = serde_json::to_value(&form).unwrap();
        let field = |name| {
            view["fields"]
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["name"] == name)
                .unwrap()
        };
        assert_eq!(field("name")["pattern"], "^[A-Z][a-z]+$");
        assert_eq!(field("name")["minLength"], 2);
        assert_eq!(field("path")["type"], "singleSelect");
        assert_eq!(field("path")["choices"][0]["description"], "Read sources");
        assert_eq!(field("checks")["type"], "multiSelect");
        assert_eq!(field("checks")["minItems"], 1);
        assert_eq!(field("ratio")["default"], 0.75);
        assert_eq!(field("note")["format"], "_my_format");

        for answer in [
            json!({"name":"Ada", "path":"r"}),
            json!({"name":"Ada", "path":"r", "count":2, "ratio":0.75, "ready":false, "checks":["t", "l"], "tags":["red"]}),
        ] {
            form.validate(answer.as_object().unwrap()).unwrap();
        }
        for answer in [
            json!({"path":"r"}),
            json!({"name":"ada", "path":"r"}),
            json!({"name":"Ada", "path":"Read"}),
            json!({"name":"Ada", "path":"r", "count":1.5}),
            json!({"name":"Ada", "path":"r", "count":6}),
            json!({"name":"Ada", "path":"r", "ratio":0.25}),
            json!({"name":"Ada", "path":"r", "ready":"yes"}),
            json!({"name":"Ada", "path":"r", "ready":null}),
            json!({"name":"Ada", "path":"r", "checks":["l", "l"]}),
            json!({"name":"Ada", "path":"r", "checks":[]}),
            json!({"name":"Ada", "path":"r", "tags":["blue"]}),
            json!({"name":"Ada", "path":"r", "other":false}),
        ] {
            assert!(
                form.validate(answer.as_object().unwrap()).is_err(),
                "{answer}"
            );
        }
    }

    #[test]
    fn refuses_malformed_and_sensitive_schemas() {
        for schema in [
            json!({"properties":{}}),
            json!({"type":"object"}),
            json!({"type":"object","properties":{},"required":["missing"]}),
            json!({"type":"object","properties":{"nested":{"type":"object","properties":{}}}}),
            json!({"type":"object","properties":{"value":{"type":"string","pattern":"(?<=a)b"}}}),
            json!({"type":"object","properties":{"value":{"type":"string","pattern":"a{100000000}"}}}),
            json!({"type":"object","properties":{"value":{"type":"integer","minimum":10,"maximum":1}}}),
            json!({"type":"object","properties":{"value":{"type":"boolean","default":"false"}}}),
            json!({"type":"object","properties":{"value":{"type":"string","enum":["x","x"]}}}),
            json!({"type":"object","properties":{"value":{"type":"array","items":{"type":"_custom","enum":["x"]}}}}),
            json!({"type":"object","properties":{"apiKey":{"type":"string"}}}),
            json!({"type":"object","properties":{"name":{"type":"string","description":"Provide your refresh token"}}}),
            json!({"type":"object","properties":{"name":{"type":"string","format":"password"}}}),
        ] {
            assert!(
                ElicitationForm::from_schema("Enter details", &schema).is_err(),
                "{schema}"
            );
        }
        let ordinary =
            json!({"type":"object","properties":{"email":{"type":"string","format":"email"}}});
        assert!(ElicitationForm::from_schema("Enter your email address", &ordinary).is_ok());
        assert!(ElicitationForm::from_schema("Paste your private key", &ordinary).is_err());
    }
}
