//! Keep the active hotkeys registered until a settings commit succeeds.
use crate::shell;
use anyhow::{ensure, Context, Result};
use order_core::settings::Hotkeys;
use std::{collections::HashSet, sync::Mutex};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Bindings {
    launcher: Option<Shortcut>,
    popup: Option<Shortcut>,
}

impl Bindings {
    fn parse(config: &Hotkeys) -> Result<Self> {
        let launcher = config
            .launcher
            .trim()
            .parse()
            .context("Invalid hotkeys.launcher in config.toml")?;
        let popup = (!config.popup.trim().is_empty())
            .then(|| {
                config
                    .popup
                    .trim()
                    .parse()
                    .context("Invalid hotkeys.popup in config.toml")
            })
            .transpose()?;
        ensure!(
            popup != Some(launcher),
            "hotkeys.launcher and hotkeys.popup must differ"
        );
        Ok(Self {
            launcher: Some(launcher),
            popup,
        })
    }

    fn keys(self) -> impl Iterator<Item = Shortcut> {
        [self.launcher, self.popup].into_iter().flatten()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registration {
    active: Bindings,
    owned: HashSet<Shortcut>,
}

impl Registration {
    pub fn launcher_active(&self) -> bool {
        self.active.launcher.is_some()
    }

    fn reserve(
        &mut self,
        next: Bindings,
        mut change: impl FnMut(Shortcut, bool) -> Result<()>,
    ) -> Result<Staged> {
        let mut added = Vec::new();
        for key in next.keys() {
            if self.owned.contains(&key) {
                continue;
            }
            if let Err(error) = change(key, true) {
                let role = if next.launcher == Some(key) {
                    "launcher"
                } else {
                    "popup"
                };
                let error = error.context(format!("{key} is unavailable. Change hotkeys.{role}."));
                if let Err(rollback) = self.release(added, change) {
                    return Err(error.context(format!("Release reserved shortcuts: {rollback:#}")));
                }
                return Err(error);
            }
            self.owned.insert(key);
            added.push(key);
        }
        Ok(Staged { next, added })
    }

    fn release(
        &mut self,
        keys: Vec<Shortcut>,
        mut change: impl FnMut(Shortcut, bool) -> Result<()>,
    ) -> Result<()> {
        let mut failures = Vec::new();
        for key in keys.into_iter().rev() {
            match change(key, false) {
                Ok(()) => {
                    self.owned.remove(&key);
                }
                Err(error) => failures.push(format!("{key}: {error:#}")),
            }
        }
        ensure!(
            failures.is_empty(),
            "Could not release shortcuts ({})",
            failures.join(", ")
        );
        Ok(())
    }

    fn release_unused(&mut self, change: impl FnMut(Shortcut, bool) -> Result<()>) -> Result<()> {
        let unused = self
            .owned
            .iter()
            .copied()
            .filter(|key| !self.active.keys().any(|active| active == *key))
            .collect();
        self.release(unused, change)
    }
}

/// Reservations never displace a current chord. Commit the roles together
/// after replacement, then clean up chords that no longer have a role.
pub struct Staged {
    next: Bindings,
    added: Vec<Shortcut>,
}

impl Staged {
    pub fn stage(app: &AppHandle, config: &Hotkeys) -> Result<Self> {
        let next = Bindings::parse(config)?;
        change_registrations(app, |registration| {
            registration.reserve(next, native_change(app))
        })
    }

    pub fn select(self, app: &AppHandle) {
        app.state::<Mutex<Registration>>().lock().unwrap().active = self.next;
    }

    pub fn rollback(self, app: &AppHandle) -> Result<()> {
        change_registrations(app, |registration| {
            registration.release(self.added, native_change(app))
        })
    }
}

pub fn apply(app: &AppHandle, config: &Hotkeys) -> Result<()> {
    Staged::stage(app, config)?.select(app);
    Ok(())
}

pub fn release_unused(app: &AppHandle) -> Result<()> {
    change_registrations(app, |registration| {
        registration.release_unused(native_change(app))
    })
}

pub(crate) fn launcher_active(app: &AppHandle) -> bool {
    app.state::<Mutex<Registration>>()
        .lock()
        .unwrap()
        .launcher_active()
}

/// Only the UI thread changes registrations. The plugin can dispatch native
/// messages during its calls, so release the registration lock before them.
fn change_registrations<T>(app: &AppHandle, change: impl FnOnce(&mut Registration) -> T) -> T {
    let state = app.state::<Mutex<Registration>>();
    let mut registration = state.lock().unwrap().clone();
    let result = change(&mut registration);
    *state.lock().unwrap() = registration;
    result
}

fn native_change(app: &AppHandle) -> impl FnMut(Shortcut, bool) -> Result<()> + '_ {
    |key, add| {
        if add {
            app.global_shortcut().on_shortcut(key, |app, key, event| {
                if event.state != ShortcutState::Pressed {
                    return;
                }
                let active = app.state::<Mutex<Registration>>().lock().unwrap().active;
                if active.launcher == Some(*key) {
                    shell::summon(app, true);
                } else if active.popup == Some(*key) {
                    crate::chat::bar::summon_bar(app);
                }
            })?;
        } else {
            app.global_shortcut().unregister(key)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(launcher: &str, popup: &str) -> Bindings {
        Bindings::parse(&Hotkeys {
            launcher: launcher.into(),
            popup: popup.into(),
        })
        .unwrap()
    }

    fn held(active: Bindings) -> Registration {
        Registration {
            active,
            owned: active.keys().collect(),
        }
    }

    fn track(keys: &mut HashSet<Shortcut>, key: Shortcut, add: bool) {
        assert!(if add {
            keys.insert(key)
        } else {
            keys.remove(&key)
        });
    }

    #[test]
    fn conflict_or_failed_commit_cannot_release_an_old_key() {
        let old = keys("Alt+Space", "Alt+Shift+Space");
        let new = keys("Ctrl+Shift+F9", "Ctrl+Shift+F10");
        let baseline = held(old);
        for conflict in new.keys().map(Some).chain([None]) {
            let mut registry = baseline.clone();
            let mut native = baseline.owned.clone();
            let mut change = |key, add: bool| {
                ensure!(!add || Some(key) != conflict, "fixture failure");
                assert!(!old.keys().any(|existing| existing == key));
                track(&mut native, key, add);
                Ok(())
            };
            let stage = registry.reserve(new, &mut change);
            if conflict.is_none() {
                assert!(old.keys().all(|key| registry.owned.contains(&key)));
                assert_eq!(registry.active, old);
                registry.release(stage.unwrap().added, change).unwrap();
            } else {
                assert!(stage.is_err());
            }
            assert_eq!(registry, baseline);
            assert_eq!(native, baseline.owned);
        }
    }

    #[test]
    fn swaps_reuse_registrations_and_old_keys_can_be_released_after_commit() {
        let old = keys("Alt+Space", "Alt+Shift+Space");
        let swapped = keys("Shift+Alt+Space", "Alt+Space");
        let mut registry = held(old);
        let stage = registry
            .reserve(swapped, |_, _| panic!("both keys already registered"))
            .unwrap();
        registry.active = stage.next;
        let stage = registry
            .reserve(keys("Shift+Alt+Space", ""), |_, _| panic!("no additions"))
            .unwrap();
        registry.active = stage.next;
        let new_roles = registry.active;
        assert!(registry
            .release_unused(|_, _| anyhow::bail!("fixture failure"))
            .is_err());
        assert_eq!(registry.owned.len(), 2);
        assert_eq!(registry.active, new_roles);
        let mut calls = vec![];
        registry
            .release_unused(|key, add| {
                calls.push((key, add));
                Ok(())
            })
            .unwrap();
        assert_eq!(calls, [(old.launcher.unwrap(), false)]);
        assert_eq!(registry.owned.len(), 1);
        assert!(Bindings::parse(&Hotkeys {
            launcher: "Alt+Shift+Space".into(),
            popup: "Shift+Alt+Space".into(),
        })
        .is_err());
    }
}
