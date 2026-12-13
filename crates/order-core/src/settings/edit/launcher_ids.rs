use super::serialize_value;
use crate::{
    catalog::ActionId,
    settings::{file::ConfigId, Settings},
};
use anyhow::Result;
use toml_edit::{DocumentMut, Item};

/// A new command can claim a formerly unambiguous launcher name. Rewrite only
/// the affected reference to keep the same action selected.
pub(super) fn pin_ambiguous_ids(document: &mut DocumentMut, settings: &Settings) -> Result<()> {
    let Some(launcher) = document
        .get_mut("launcher")
        .and_then(Item::as_table_like_mut)
    else {
        return Ok(());
    };
    let stabilize = |value: &mut toml_edit::Value, id: &ActionId| -> Result<()> {
        if let Some(name) = value.as_str() {
            if &ConfigId::Name(name.to_owned()).resolve(&settings.commands) != id {
                let mut replacement = serialize_value(&toml::Value::try_from(id)?)?;
                *replacement.decor_mut() = value.decor().clone();
                *value = replacement;
            }
        }
        Ok(())
    };
    if let Some(value) = launcher
        .get_mut("default_action")
        .and_then(Item::as_value_mut)
    {
        stabilize(value, &settings.launcher.default_action)?;
    }
    if let Some(pinned) = launcher.get_mut("pinned").and_then(Item::as_array_mut) {
        for (value, id) in pinned.iter_mut().zip(&settings.launcher.pinned) {
            stabilize(value, id)?;
        }
    }
    Ok(())
}
