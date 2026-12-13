use super::same_path;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Path, PathBuf},
    str::FromStr,
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(type = "string"))]
pub struct WorkspaceId(Uuid);

impl fmt::Display for WorkspaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl FromStr for WorkspaceId {
    type Err = uuid::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value.parse().map(Self)
    }
}

impl Serialize for WorkspaceId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for WorkspaceId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

pub type Models = BTreeMap<WorkspaceId, BTreeMap<String, String>>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Location {
    pub name: String,
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub home: bool,
}

impl Location {
    fn matches(&self, name: &str, path: &Path) -> bool {
        self.name.eq_ignore_ascii_case(name) && same_path(&self.path, path)
    }

    fn transient_id(&self) -> WorkspaceId {
        let mut digest = Sha256::new();
        let name = self.name.as_bytes();
        digest.update((name.len() as u64).to_le_bytes());
        digest.update(name);
        digest.update(self.path.as_os_str().as_encoded_bytes());
        let bytes: [u8; 32] = digest.finalize().into();
        WorkspaceId(Uuid::from_bytes(bytes[..16].try_into().unwrap()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Identity {
    current: Option<Location>,
    aliases: Vec<Location>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Identities(BTreeMap<WorkspaceId, Identity>);

impl Identities {
    pub(super) fn id(&self, row: &Location) -> WorkspaceId {
        self.0
            .iter()
            .find(|(_, identity)| {
                identity
                    .current
                    .as_ref()
                    .is_some_and(|current| current.matches(&row.name, &row.path))
            })
            .map_or_else(|| row.transient_id(), |(id, _)| *id)
    }

    pub(super) fn reconcile(&mut self, rows: Vec<Location>) -> bool {
        let mut retained = BTreeSet::new();
        let mut assignments = Vec::with_capacity(rows.len());
        for row in &rows {
            let existing = self.0.iter().find(|(id, identity)| {
                !retained.contains(*id)
                    && identity
                        .current
                        .as_ref()
                        .is_some_and(|current| current.matches(&row.name, &row.path))
            });
            let id = existing.map(|(id, _)| *id);
            retained.extend(id);
            assignments.push(id);
        }
        let unmatched: Vec<_> = rows
            .iter()
            .zip(&assignments)
            .filter_map(|(row, id)| id.is_none().then_some(&row.path))
            .collect();
        for (row, assigned) in rows.iter().zip(&mut assignments) {
            if assigned.is_some() {
                continue;
            }
            let by_alias = self
                .alias_id(&row.name, &row.path)
                .filter(|id| !retained.contains(id) && self.0[id].current.is_none());
            let by_path = || {
                let mut existing = self.0.iter().filter(|(id, identity)| {
                    !retained.contains(*id)
                        && identity
                            .current
                            .as_ref()
                            .is_some_and(|current| same_path(&current.path, &row.path))
                });
                let (&id, _) = existing.next()?;
                (existing.next().is_none()
                    && unmatched
                        .iter()
                        .filter(|path| same_path(path, &row.path))
                        .count()
                        == 1)
                    .then_some(id)
            };
            let id = by_alias.or_else(by_path).unwrap_or_else(|| {
                // Reuse the initial locator's deterministic ID unless it is already
                // owned by another workspace (including a retired identity).
                let mut id = row.transient_id();
                while self.0.contains_key(&id) || retained.contains(&id) {
                    id = WorkspaceId(Uuid::new_v4());
                }
                id
            });
            retained.insert(id);
            *assigned = Some(id);
        }

        let mut changed = false;
        for (id, identity) in &mut self.0 {
            if !retained.contains(id) {
                changed |= identity.current.take().is_some();
            }
        }
        for (row, id) in rows.into_iter().zip(assignments.into_iter().flatten()) {
            let remember_alias = self.alias_id(&row.name, &row.path).is_none();
            let identity = self.0.entry(id).or_insert_with(|| Identity {
                aliases: Vec::new(),
                current: None,
            });
            if remember_alias {
                identity.aliases.push(row.clone());
                changed = true;
            }
            if identity.current.as_ref() != Some(&row) {
                identity.current = Some(row);
                changed = true;
            }
        }
        changed
    }

    /// The one identity that has used this name and folder, including a
    /// workspace that was removed and is now being added back.
    pub(super) fn alias_id(&self, name: &str, path: &Path) -> Option<WorkspaceId> {
        let mut owners = self.0.iter().filter(|(_, identity)| {
            identity
                .aliases
                .iter()
                .any(|alias| alias.matches(name, path))
        });
        let (&id, _) = owners.next()?;
        owners.next().is_none().then_some(id)
    }
}
