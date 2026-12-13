use super::file;
use crate::catalog::BuiltinId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "file::ActionTables", into = "file::ActionTables")]
pub struct ActionOverrides {
    pub(crate) presentation: BTreeMap<BuiltinId, ActionPresentation>,
    pub todo: TodoOverrides,
    pub done: DoneOverrides,
    pub note: NoteOverrides,
    pub ask: AskOverrides,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActionPresentation {
    pub enabled: bool,
    pub title: Option<String>,
    pub description: Option<String>,
    pub placeholder: Option<String>,
    pub aliases: Option<Vec<String>>,
    pub keywords: Vec<String>,
}

impl Default for ActionPresentation {
    fn default() -> Self {
        Self {
            enabled: true,
            title: None,
            description: None,
            placeholder: None,
            aliases: None,
            keywords: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteOverrides {
    pub heading: Option<String>,
    pub stamp: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TodoOverrides {
    pub note: NoteOverrides,
    pub line: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DoneOverrides {
    pub note: NoteOverrides,
    pub lookback_days: Option<u16>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AskOverrides {
    pub agent: Option<String>,
    pub save_heading: Option<String>,
    pub image_max_edge: Option<u32>,
}
