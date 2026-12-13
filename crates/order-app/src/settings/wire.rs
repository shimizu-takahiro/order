use anyhow::{ensure, Result};
use order_core::settings::{BlurPolicy, PermissionPolicy, Settings};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

/// The editor and the TOML file use the same typed settings. Project the
/// handful of names that differ at the IPC boundary.
#[derive(Clone, Debug, PartialEq)]
pub struct WireSettings(Settings);

impl From<&Settings> for WireSettings {
    fn from(settings: &Settings) -> Self {
        Self(settings.clone())
    }
}

impl From<WireSettings> for Settings {
    fn from(wire: WireSettings) -> Self {
        wire.0
    }
}

impl Serialize for WireSettings {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut value = serde_json::to_value(&self.0).map_err(serde::ser::Error::custom)?;
        project(&mut value, Direction::ToEditor).map_err(serde::ser::Error::custom)?;
        value.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for WireSettings {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut value = Value::deserialize(deserializer)?;
        project(&mut value, Direction::FromEditor).map_err(serde::de::Error::custom)?;
        serde_json::from_value(value)
            .map(Self)
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    ToEditor,
    FromEditor,
}

const BLUR: &[(&str, &str)] = &[("when-empty", "whenEmpty")];
const PERMISSION: &[(&str, &str)] = &[("deny-requests", "denyRequests"), ("allow-all", "allowAll")];

pub(crate) fn serialize_blur<S: Serializer>(
    policy: &BlurPolicy,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serialize_enum(policy, BLUR, serializer)
}

pub(crate) fn serialize_permission<S: Serializer>(
    policy: &PermissionPolicy,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serialize_enum(policy, PERMISSION, serializer)
}

fn serialize_enum<S: Serializer>(
    policy: &impl Serialize,
    names: &[(&str, &str)],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut value = serde_json::to_value(policy).map_err(serde::ser::Error::custom)?;
    enum_name(Some(&mut value), names, Direction::ToEditor).map_err(serde::ser::Error::custom)?;
    value.serialize(serializer)
}

fn project(value: &mut Value, direction: Direction) -> Result<()> {
    if direction == Direction::ToEditor
        && value
            .get("script_folders")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
    {
        if let Some(root) = value.as_object_mut() {
            root.remove("script_folders");
        }
    }
    fields(value, &[("script_folders", "scriptFolders")], direction)?;

    if let Some(launcher) = value.get_mut("launcher") {
        enum_name(
            launcher.get_mut("monitor"),
            &[("active-window", "activeWindow")],
            direction,
        )?;
        let blur = if direction == Direction::ToEditor {
            "hide_on_blur"
        } else {
            "hideOnBlur"
        };
        enum_name(launcher.get_mut(blur), BLUR, direction)?;
        fields(
            launcher,
            &[
                ("hide_on_blur", "hideOnBlur"),
                ("draft_keep_seconds", "draftKeepSeconds"),
                ("ime_off_on_summon", "imeOffOnSummon"),
                ("default_action", "defaultAction"),
            ],
            direction,
        )?;
    }
    if let Some(appearance) = value.get_mut("appearance") {
        enum_name(
            appearance.get_mut("backdrop"),
            &[("acrylic-accent", "acrylicAccent")],
            direction,
        )?;
        fields(appearance, &[("tint_strength", "tintStrength")], direction)?;
    }
    if let Some(popup) = value.get_mut("popup") {
        enum_name(
            popup.get_mut("corner"),
            &[
                ("bottom-right", "bottomRight"),
                ("top-right", "topRight"),
                ("bottom-left", "bottomLeft"),
                ("top-left", "topLeft"),
            ],
            direction,
        )?;
        fields(
            popup,
            &[("auto_hide_seconds", "autoHideSeconds")],
            direction,
        )?;
    }
    if let Some(vault) = value.get_mut("vault") {
        let open_with = if direction == Direction::ToEditor {
            "open_with"
        } else {
            "openWith"
        };
        enum_name(
            vault.get_mut(open_with),
            &[("default-app", "defaultApp")],
            direction,
        )?;
        fields(
            vault,
            &[
                ("attachment_folder", "attachmentFolder"),
                ("link_style", "linkStyle"),
                ("image_embed", "imageEmbed"),
                ("task_style", "taskStyle"),
                ("note_template", "noteTemplate"),
                ("open_with", "openWith"),
                ("daily_folder", "dailyFolder"),
                ("daily_format", "dailyFormat"),
                ("daily_template", "dailyTemplate"),
            ],
            direction,
        )?;
    }
    if let Some(attachments) = value.get_mut("attachments") {
        fields(attachments, &[("image_name", "imageName")], direction)?;
    }
    if let Some(search) = value.get_mut("search") {
        fields(
            search,
            &[
                ("batch_size", "batchSize"),
                ("max_hits", "maxHits"),
                ("time_budget_ms", "timeBudgetMs"),
                ("max_entries", "maxEntries"),
                ("max_total_bytes", "maxTotalBytes"),
                ("max_file_bytes", "maxFileBytes"),
                ("max_line_bytes", "maxLineBytes"),
                ("snippet_chars", "snippetChars"),
            ],
            direction,
        )?;
    }
    for agent in value
        .get_mut("agents")
        .and_then(Value::as_object_mut)
        .into_iter()
        .flat_map(|map| map.values_mut())
    {
        enum_name(agent.get_mut("permission"), PERMISSION, direction)?;
        fields(
            agent,
            &[
                ("permission_mode_key", "permissionModeKey"),
                ("ask_modes", "askModes"),
                ("allow_all_modes", "allowAllModes"),
                ("login_hint", "loginHint"),
            ],
            direction,
        )?;
    }
    for workspace in value
        .get_mut("workspaces")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        enum_name(workspace.get_mut("permission"), PERMISSION, direction)?;
    }
    for action in value
        .get_mut("actions")
        .and_then(Value::as_object_mut)
        .into_iter()
        .flat_map(|map| map.values_mut())
    {
        fields(
            action,
            &[
                ("save_heading", "saveHeading"),
                ("image_max_edge", "imageMaxEdge"),
                ("lookback_days", "lookbackDays"),
            ],
            direction,
        )?;
    }
    Ok(())
}

fn fields(value: &mut Value, names: &[(&str, &str)], direction: Direction) -> Result<()> {
    let Some(object) = value.as_object_mut() else {
        return Ok(());
    };
    for &(stored, editor) in names {
        let (from, to) = match direction {
            Direction::ToEditor => (stored, editor),
            Direction::FromEditor => (editor, stored),
        };
        ensure!(!object.contains_key(to), "Unexpected settings field '{to}'");
        if let Some(entry) = object.remove(from) {
            object.insert(to.into(), entry);
        }
    }
    Ok(())
}

fn enum_name(
    value: Option<&mut Value>,
    names: &[(&str, &str)],
    direction: Direction,
) -> Result<()> {
    let Some(Value::String(value)) = value else {
        return Ok(());
    };
    for &(stored, editor) in names {
        let (from, to) = match direction {
            Direction::ToEditor => (stored, editor),
            Direction::FromEditor => (editor, stored),
        };
        ensure!(value != to, "Unexpected settings value '{to}'");
        if value == from {
            *value = to.into();
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use order_core::settings::edit;
    use serde_json::json;

    #[test]
    fn editor_round_trip_preserves_dynamic_identifiers_strings_and_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().display();
        let provider = dir.path().join("provider.exe");
        let interpreter = dir.path().join("pwsh.exe");
        let provider = provider.display();
        let interpreter = interpreter.display();
        let source = format!(
            "# Local scripts\n[[script_folders]]\npath = '{path}'\ninterpreter = '{interpreter}'\n\
             [agents.provider_tools]\ncommand = '{provider}'\npermission = 'deny-requests'\n\
             permission_mode_key = 'tool_mode' # provider-owned value\n\
             [actions.ask]\nagent = 'provider_tools'\nplaceholder = 'some_text'\n\
             [commands.lookup_tool]\ntitle = 'Look up'\nenabled = true\n\
             fields = [{{ name = 'search_query', label = 'Query', kind = 'text' }}]\n\
             [commands.lookup_tool.target]\nkind = 'url'\nurl = 'https://example.org/?q={{search_query}}'"
        );
        let stored = Settings::parse(&source).unwrap();
        let value = serde_json::to_value(WireSettings::from(&stored)).unwrap();
        assert!(value.get("script_folders").is_none());
        assert_eq!(
            value["scriptFolders"][0],
            json!({ "path": path.to_string(), "interpreter": interpreter.to_string() })
        );
        assert_eq!(
            value["agents"]["provider_tools"]["permissionModeKey"],
            "tool_mode"
        );
        assert_eq!(
            value["agents"]["provider_tools"]["permission"],
            "denyRequests"
        );
        assert_eq!(value["actions"]["ask"]["agent"], "provider_tools");
        assert_eq!(value["actions"]["ask"]["placeholder"], "some_text");
        assert_eq!(
            value["commands"]["lookup_tool"]["fields"][0]["name"],
            "search_query"
        );
        assert_eq!(
            value["commands"]["lookup_tool"]["target"]["url"],
            "https://example.org/?q={search_query}"
        );
        let wanted = Settings::from(serde_json::from_value::<WireSettings>(value).unwrap());
        assert_eq!(wanted, stored);
        assert_eq!(
            edit::apply(&source, wanted).unwrap().0.as_bytes(),
            source.as_bytes()
        );
    }

    #[test]
    fn absent_script_folders_round_trip_and_file_spellings_are_rejected_over_ipc() {
        let stored = Settings::default();
        let value = serde_json::to_value(WireSettings::from(&stored)).unwrap();
        assert!(value.get("scriptFolders").is_none());
        assert_eq!(
            Settings::from(serde_json::from_value::<WireSettings>(value.clone()).unwrap()),
            stored
        );
        let mut file_spelling = value.clone();
        file_spelling["launcher"]["hideOnBlur"] = json!("when-empty");
        assert!(serde_json::from_value::<WireSettings>(file_spelling).is_err());
        let mut file_spelling = value.clone();
        file_spelling["agents"]["codex"]["permission_mode_key"] = json!("mode");
        assert!(serde_json::from_value::<WireSettings>(file_spelling).is_err());
        let mut file_spelling = value;
        file_spelling["script_folders"] = json!([]);
        assert!(serde_json::from_value::<WireSettings>(file_spelling).is_err());
    }

    #[test]
    fn typed_action_overrides_preserve_toml_and_reject_unsupported_editor_fields() {
        let source = concat!(
            "[actions.todo]\nheading = 'Queue'\nline = '- [ ] {text} #todo'\n",
            "[actions.done]\nheading = 'Done'\nlookback_days = 4\nstamp = '{date}'\n",
            "[actions.ask]\nimage_max_edge = 1200\nsave_heading = 'Answers' # retain this line\n",
        );
        let stored = Settings::parse(source).unwrap();
        assert_eq!(stored.actions.todo.note.heading.as_deref(), Some("Queue"));
        assert_eq!(stored.actions.done.lookback_days, Some(4));
        assert_eq!(stored.actions.ask.image_max_edge, Some(1200));
        let mut value = serde_json::to_value(WireSettings::from(&stored)).unwrap();
        assert_eq!(value["actions"]["todo"]["line"], "- [ ] {text} #todo");
        assert_eq!(value["actions"]["open"]["heading"], Value::Null);
        value["actions"]["done"]["lookbackDays"] = json!(7);
        let wanted = Settings::from(serde_json::from_value::<WireSettings>(value.clone()).unwrap());
        let (written, cfg) = edit::apply(source, wanted).unwrap();
        assert_eq!(cfg.actions.done.lookback_days, Some(7));
        assert!(written.contains("save_heading = 'Answers' # retain this line"));
        assert!(Settings::parse("[actions.open]\nheading = 'Not applicable'").is_err());

        for (action, field, invalid) in [
            ("todo", "agent", json!("gemini")),
            ("done", "line", json!("- [ ] {text}")),
            ("ask", "lookbackDays", json!(4)),
            ("open", "heading", json!("Wrong")),
        ] {
            let mut invalid_editor = value.clone();
            invalid_editor["actions"][action][field] = invalid;
            assert!(
                serde_json::from_value::<WireSettings>(invalid_editor).is_err(),
                "{action}.{field}"
            );
        }
    }
}
