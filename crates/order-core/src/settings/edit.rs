//! Change typed values in the original document while keeping its TOML layout.
mod launcher_ids;

use super::{Configuration, Settings};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use toml::{map::Map, Value};
use toml_edit::{ser::ValueSerializer, Array, ArrayOfTables, DocumentMut, Item, Table, TableLike};

pub fn revision(source: &str) -> String {
    format!("{:x}", Sha256::digest(source.as_bytes()))
}

/// A file with bad shortcut chords can still be fixed in the editor. Other
/// schema errors require repairing the file before a typed save is possible.
pub fn candidate(source: &str) -> Result<Configuration> {
    Settings::decode(source)?.validate()
}

pub fn apply(source: &str, wanted: Settings) -> Result<(String, Configuration)> {
    let before = candidate(source)?;
    wanted.validate_hotkey_fields()?;
    let wanted = wanted.validate()?;
    let mut document = source
        .parse::<DocumentMut>()
        .context("Read config.toml for editing")?;
    if *before == *wanted {
        return Ok((source.to_owned(), wanted));
    }
    let before = editable_values(&before)?;
    let after = editable_values(&wanted)?;
    merge_table(
        document.as_table_mut(),
        before.as_table(),
        after
            .as_table()
            .context("Settings must serialize as a table")?,
    )?;
    launcher_ids::pin_ambiguous_ids(&mut document, &wanted)?;
    let mut rendered = document.to_string();
    if source.contains("\r\n") && source.replace("\r\n", "").find('\n').is_none() {
        rendered = rendered.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    let compiled = Settings::compile(&rendered)?;
    ensure!(
        *compiled == *wanted,
        "The edited config.toml did not preserve the selected settings"
    );
    Ok((rendered, compiled))
}

fn editable_values(settings: &Settings) -> Result<Value> {
    let mut values = Value::try_from(settings)?;
    // An omitted field already means these defaults. Comparing both normalized
    // views keeps an explicit default in the source on unrelated edits.
    for (_, action) in values
        .get_mut("actions")
        .and_then(Value::as_table_mut)
        .into_iter()
        .flatten()
    {
        let Some(action) = action.as_table_mut() else {
            continue;
        };
        if action.get("enabled").and_then(Value::as_bool) == Some(true) {
            action.remove("enabled");
        }
        if action
            .get("keywords")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
        {
            action.remove("keywords");
        }
    }
    for (_, command) in values
        .get_mut("commands")
        .and_then(Value::as_table_mut)
        .into_iter()
        .flatten()
    {
        let Some(command) = command.as_table_mut() else {
            continue;
        };
        for key in ["keywords", "aliases", "fields"] {
            remove_empty_list(command, key);
        }
        if let Some(target) = command.get_mut("target").and_then(Value::as_table_mut) {
            remove_empty_list(target, "args");
        }
    }
    Ok(values)
}

fn remove_empty_list(table: &mut Map<String, Value>, key: &str) {
    if table
        .get(key)
        .and_then(Value::as_array)
        .is_some_and(Vec::is_empty)
    {
        table.remove(key);
    }
}

fn merge_table(
    table: &mut dyn TableLike,
    old: Option<&Map<String, Value>>,
    new: &Map<String, Value>,
) -> Result<()> {
    if let Some(old) = old {
        for key in old.keys().filter(|key| !new.contains_key(*key)) {
            table.remove(key);
        }
    }
    for (key, next) in new {
        let previous = old.and_then(|old| old.get(key));
        if previous == Some(next) {
            continue;
        }
        match next {
            Value::Table(values) if key != "default_action" => {
                if !table.contains_key(key) {
                    let mut child = Table::new();
                    child.set_implicit(true);
                    table.insert(key, Item::Table(child));
                }
                let child = table
                    .get_mut(key)
                    .and_then(Item::as_table_like_mut)
                    .with_context(|| format!("Expected a table at {key}"))?;
                merge_table(child, previous.and_then(Value::as_table), values)?;
            }
            Value::Array(values) => {
                let empty = Vec::new();
                let old_rows = previous.and_then(Value::as_array).unwrap_or(&empty);
                if key == "workspaces" {
                    merge_rows(
                        table,
                        key,
                        old_rows,
                        values,
                        workspace_origins(old_rows, values),
                    )?;
                } else if key == "fields" && table.contains_key(key) {
                    merge_rows(
                        table,
                        key,
                        old_rows,
                        values,
                        field_origins(old_rows, values),
                    )?;
                } else if let Some(list) = table.get_mut(key).and_then(Item::as_array_mut) {
                    merge_list(list, old_rows, values)?;
                } else {
                    table.insert(key, Item::Value(serialize_value(next)?));
                }
            }
            _ => {
                let mut value = serialize_value(next)?;
                if let Some(original) = table.get_mut(key) {
                    if let Some(original) = original.as_value() {
                        *value.decor_mut() = original.decor().clone();
                    }
                    *original = Item::Value(value);
                } else {
                    table.insert(key, Item::Value(value));
                }
            }
        }
    }
    Ok(())
}

fn serialize_value(value: &Value) -> Result<toml_edit::Value> {
    Ok(value.serialize(ValueSerializer::new())?)
}

fn merge_list(array: &mut Array, before: &[Value], after: &[Value]) -> Result<()> {
    let mut existing: Vec<_> = array.iter().cloned().map(Some).collect();
    array.clear();
    for next in after {
        let retained = before.iter().enumerate().find_map(|(index, old)| {
            (old == next)
                .then(|| existing.get_mut(index)?.take())
                .flatten()
        });
        if let Some(value) = retained {
            array.push_formatted(value);
        } else {
            array.push(serialize_value(next)?);
        }
    }
    Ok(())
}

/// Remember comments and explicit overrides with the same workspace across
/// insertions, removals and reordering. A rename retains its table if the path
/// identifies one workspace in both versions of the settings.
fn workspace_origins(before: &[Value], after: &[Value]) -> Vec<Option<usize>> {
    let mut origins: Vec<_> = after
        .iter()
        .map(|row| {
            before.iter().position(|old| {
                old.get("name")
                    .and_then(Value::as_str)
                    .map(str::to_lowercase)
                    == row
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::to_lowercase)
            })
        })
        .collect();
    for (index, row) in after.iter().enumerate() {
        if origins[index].is_some() {
            continue;
        }
        let path = row.get("path");
        let mut matches = before
            .iter()
            .enumerate()
            .filter(|(_, old)| old.get("path") == path);
        if let Some((origin, _)) = matches.next() {
            if matches.next().is_none()
                && !origins.contains(&Some(origin))
                && after
                    .iter()
                    .filter(|other| other.get("path") == path)
                    .count()
                    == 1
            {
                origins[index] = Some(origin);
            }
        }
    }
    origins
}

fn field_origins(before: &[Value], after: &[Value]) -> Vec<Option<usize>> {
    let mut origins: Vec<_> = after
        .iter()
        .map(|row| {
            before
                .iter()
                .position(|old| old.get("name") == row.get("name"))
        })
        .collect();
    // A rename in place retains the source entry and its comments.
    if before.len() == after.len() {
        for index in 0..origins.len() {
            if origins[index].is_none() && !origins.contains(&Some(index)) {
                origins[index] = Some(index);
            }
        }
    }
    origins
}

fn merge_rows(
    root: &mut dyn TableLike,
    key: &str,
    before: &[Value],
    after: &[Value],
    origins: Vec<Option<usize>>,
) -> Result<()> {
    if let Some(array) = root.get_mut(key).and_then(Item::as_array_mut) {
        let original: Vec<_> = array.iter().cloned().collect();
        array.clear();
        for (next, origin) in after.iter().zip(origins) {
            if let Some(index) = origin {
                let mut item = original[index].clone();
                let child = item
                    .as_inline_table_mut()
                    .context("Expected an inline settings entry")?;
                merge_table(child, before[index].as_table(), row_table(next)?)?;
                array.push_formatted(item);
            } else {
                array.push(serialize_value(next)?);
            }
        }
        return Ok(());
    }

    let mut rows = ArrayOfTables::new();
    let prior = root.get(key).and_then(Item::as_array_of_tables);
    let positions: Vec<_> = prior
        .into_iter()
        .flat_map(ArrayOfTables::iter)
        .map(Table::position)
        .collect();
    for (index, (next, origin)) in after.iter().zip(origins).enumerate() {
        let mut table = origin
            .and_then(|index| prior?.get(index))
            .cloned()
            .unwrap_or_default();
        let previous = origin.and_then(|index| before[index].as_table());
        merge_table(&mut table, previous, row_table(next)?)?;
        table.set_position(
            positions
                .get(index)
                .or_else(|| positions.last())
                .copied()
                .flatten(),
        );
        rows.push(table);
    }
    root.insert(
        key,
        if rows.is_empty() {
            toml_edit::value(Array::new())
        } else {
            Item::ArrayOfTables(rows)
        },
    );
    Ok(())
}

fn row_table(value: &Value) -> Result<&Map<String, Value>> {
    value.as_table().context("Expected a settings entry")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::ActionId, commands::CommandTarget, settings::PermissionPolicy};

    #[test]
    fn edits_only_changed_values_in_dotted_inline_and_quoted_tables() {
        let source = r#"# My settings
    hotkeys.launcher = 'Alt+Space' # mine
    hotkeys.popup = ''
    agents.copilot = { model = 'old', permission = 'deny-requests' }
    [actions.note]
    heading = 'Inbox' # keep
    [commands."brief"]
    title = 'brief'
    enabled = true
    [commands."brief".target]
    kind = 'prompt'
    template = "Summarize {text}" # my template
    # appended instructions
    "#;
        let mut settings = Settings::parse(source).unwrap();
        settings.agents.get_mut("copilot").unwrap().model = "next".into();
        let CommandTarget::Prompt { template, .. } =
            &mut settings.commands.get_mut("brief").unwrap().target
        else {
            panic!("expected a prompt command");
        };
        *template = r#"JSON: {"body": "{text}"}"#.into();
        let (updated, compiled) = apply(source, settings.clone()).unwrap();
        for unchanged in [
            "# My settings",
            "hotkeys.launcher = 'Alt+Space' # mine",
            "permission = 'deny-requests'",
            "[actions.note]",
            "heading = 'Inbox' # keep",
            "[commands.\"brief\"]",
            "# my template",
            "# appended instructions",
        ] {
            assert!(
                updated.contains(unchanged),
                "{unchanged:?} missing from {updated}"
            );
        }
        assert_eq!(*compiled, settings);
        assert_eq!(apply(&updated, settings).unwrap().0, updated);
        assert_eq!(
            compiled.expand_prompt("brief", "文字").unwrap(),
            "JSON: {\"body\": \"文字\"}"
        );
    }

    #[test]
    fn prompt_crud_and_disabling_preserve_other_settings() {
        let source = "[commands.saved]\ntitle = 'saved'\nenabled = true\n\
                      [commands.saved.target]\nkind = 'prompt'\ntemplate = 'Summarize {text}'\n";
        let mut settings = Settings::parse(source).unwrap();
        let mut duplicate = settings.commands["saved"].clone();
        duplicate.aliases = vec!["copy".into()];
        settings.commands.insert("duplicate".into(), duplicate);
        settings.commands.get_mut("saved").unwrap().enabled = false;
        let mut created = settings.commands["duplicate"].clone();
        created.title = "New".into();
        created.aliases.clear();
        created.target = CommandTarget::Prompt {
            template: "Hello".into(),
            agent: None,
        };
        settings.commands.insert("new".into(), created);
        let (edited, compiled) = apply(source, settings).unwrap();
        assert!(compiled.registry.iter().any(|a| a.id.name() == "duplicate"));
        assert!(!compiled.registry.iter().any(|a| a.id.name() == "saved"));
        assert!(compiled.expand_prompt("saved", "Hi").is_err());
        let mut deleted = (*compiled).clone();
        deleted.commands.remove("saved");
        let (edited, _) = apply(&edited, deleted).unwrap();
        assert!(!edited.contains("[commands.saved]"));
    }

    #[test]
    fn new_actions_stay_sparse_and_existing_explicit_defaults_stay_in_place() {
        let source =
            "[commands.existing]\ntitle='existing'\nenabled=true # explicit\nkeywords=[] # local\n\
             target={kind='prompt', template='Existing'}";
        let mut wanted = Settings::parse(source).unwrap();
        let mut created = wanted.commands["existing"].clone();
        created.title = "New".into();
        created.target = CommandTarget::Prompt {
            template: "New".into(),
            agent: None,
        };
        wanted.commands.insert("new".into(), created);
        let (edited, compiled) = apply(source, wanted.clone()).unwrap();
        assert_eq!(*compiled, wanted);
        assert_eq!(edited.matches("enabled").count(), 2);
        assert_eq!(edited.matches("keywords").count(), 1);
        assert!(edited.contains("enabled=true # explicit"));
        assert!(edited.contains("keywords=[] # local"));
    }

    #[test]
    fn workspace_reorder_and_rename_keep_comments_and_permission() {
        for source in [
            "[[workspaces]]\nname = 'work'\npath = '~'\npermission = 'deny-requests' # keep\n\n[[workspaces]]\nname = 'home'\npath = '~'\n",
            "workspaces = [\n  { name = 'work', path = '~', permission = 'deny-requests' }, # keep\n  { name = 'home', path = '~' },\n]\n",
        ] {
            let mut wanted = Settings::parse(source).unwrap();
            wanted.workspaces.reverse();
            wanted.workspaces[1].model = Some("large".into());
            let (edited, compiled) = apply(source, wanted).unwrap();
            assert!(edited.contains("# keep"), "{edited}");
            assert_eq!(compiled.workspaces[0].name, "home");
            assert_eq!(compiled.workspaces[1].permission, Some(PermissionPolicy::DenyRequests));
        }
    }

    #[test]
    fn a_conflicting_shortcut_can_be_repaired_without_escaping_the_editor() {
        let source = "[hotkeys]\nlauncher='Alt+Space'\npopup='Alt+Space' # edit this value\n";
        assert!(Settings::compile(source).is_err());
        let mut wanted = (*candidate(source).unwrap()).clone();
        wanted.hotkeys.popup.clear();
        let (edited, compiled) = apply(source, wanted.clone()).unwrap();
        assert!(edited.contains("# edit this value"));
        assert_eq!(*compiled, wanted);
    }

    #[test]
    fn keeps_crlf_and_verbatim_windows_path_when_editing_other_fields() {
        let settings_path = if cfg!(windows) {
            r"C:\Workspace\日本語"
        } else {
            "/Workspace/日本語"
        };
        let source =
            format!("[[workspaces]]\r\nname = 'test'\r\npath = '{settings_path}' # my folder\r\n");
        let mut wanted = Settings::parse(&source).unwrap();
        wanted.popup.auto_hide_seconds = 30;
        let (edited, _) = apply(&source, wanted).unwrap();
        assert!(edited.contains(&format!("path = '{settings_path}' # my folder")));
        assert!(!edited.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn invalid_or_incompatible_edits_cannot_be_written() {
        let mut incompatible = Settings::parse("").unwrap();
        incompatible.workspaces.clear();
        assert!(apply("[agents.codex]\npermmision = 'deny-requests'", incompatible).is_err());
        let source = "[commands.sample]\ntitle = 'sample'\nenabled = true\n\
                      target = { kind = 'prompt', template = 'x' }\n[launcher]\npinned = ['sample']";
        let mut settings = Settings::parse(source).unwrap();
        settings.commands.get_mut("sample").unwrap().enabled = false;
        assert!(apply(source, settings).is_err());
        assert_ne!(revision(source), revision(&format!("# comment\n{source}")));
    }

    #[test]
    fn command_field_edits_keep_inline_and_table_comments() {
        for fields in [
            "fields = [\n  { name = 'query', label = 'Search', kind = 'text' }, # field comment\n]\n",
            "[[commands.lookup.fields]]\nname = 'query'\nlabel = 'Search' # field comment\nkind = 'text'\n",
        ] {
            let source = format!(
                "# user settings\n[commands.lookup]\ntitle = 'Lookup' # display title\n{fields}\n[commands.lookup.target]\nkind = 'url'\nurl = 'https://example.org/?q={{query}}' # my site\n\n[commands.brief]\ntitle = 'brief'\nenabled = true\ntarget = {{ kind = 'prompt', template = 'Keep {{text}}' }} # old command\n"
            );
            let mut wanted = Settings::parse(&source).unwrap();
            let launch = wanted.commands.get_mut("lookup").unwrap();
            launch.enabled = true;
            launch.fields[0].label = "Find".into();
            let (updated, compiled) = apply(&source, wanted.clone()).unwrap();
            assert_eq!(*compiled, wanted);
            assert!(compiled.commands.get("lookup").is_some());
            for comment in ["# user settings", "# display title", "# field comment", "# my site", "# old command"] {
                assert!(updated.contains(comment), "{comment} missing from {updated}");
            }
            assert!(!updated.contains("aliases ="));
            assert!(!updated.contains("keywords ="));
            assert_eq!(updated, apply(&updated, wanted).unwrap().0);
        }
    }
    #[test]
    fn launcher_names_select_commands_unless_tagged_and_round_trip() {
        let source = r#"[launcher]
default_action = 'note' # the note prompt
pinned = ['note', { builtin = 'note' }, 'find']

[commands.note]
title = 'Note prompt'
enabled = true
target = { kind = 'prompt', template = 'Summarize {text}' }
"#;
        let original = Settings::parse(source).unwrap();
        assert_eq!(
            original.launcher.default_action,
            ActionId::Custom("note".into())
        );
        assert_eq!(
            original.launcher.pinned,
            [
                ActionId::Custom("note".into()),
                ActionId::Note,
                ActionId::Find
            ]
        );
        let mut wanted = original.clone();
        wanted.popup.auto_hide_seconds = 5;
        let (saved, compiled) = apply(source, wanted.clone()).unwrap();
        assert!(
            saved.contains("default_action = 'note' # the note prompt"),
            "{saved}"
        );
        assert_eq!(*compiled, wanted);
        assert_eq!(apply(&saved, wanted).unwrap().0, saved);
    }

    #[test]
    fn adding_a_colliding_command_keeps_existing_built_in_pin_across_kinds() {
        let source = "[launcher]\npinned = ['find'] # pinned utility\n";
        let mut wanted = Settings::parse(source).unwrap();
        let incoming = Settings::parse(
            "[commands.find]\ntitle = 'find'\nenabled = true\n\
             target = { kind = 'prompt', template = 'Look for {text}' }",
        )
        .unwrap();
        wanted.commands = incoming.commands;
        let (saved, compiled) = apply(source, wanted).unwrap();
        assert_eq!(compiled.launcher.pinned, [ActionId::Find]);
        assert!(saved.contains("# pinned utility"));
        let mut edited = (*compiled).clone();
        edited.commands.get_mut("find").unwrap().target = CommandTarget::Url {
            url: "https://example.org/".into(),
        };
        let (after, config) = apply(&saved, edited.clone()).unwrap();
        assert!(!after.contains("template"));
        assert_eq!(*config, edited);
        assert_eq!(config.launcher.pinned, [ActionId::Find]);
    }
}
