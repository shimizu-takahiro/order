use crate::{
    storage::{Files, Persisted},
    tasks::TaskPicker,
};
use anyhow::{ensure, Result};
use order_app::launch::OpenPreviews;
use order_core::{catalog::ActionId, settings::Configuration};
use order_win::text_target::TextTarget;
use std::{
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};

#[derive(Clone, Copy)]
pub(crate) enum Summon {
    Launcher,
    Conversation,
}

#[derive(Clone, Copy)]
enum Presentation {
    Loading(Option<Summon>),
    Hidden,
    Visible,
    Capturing,
}

pub(crate) struct LauncherSession {
    presentation: Presentation,
    epoch: u64,
    submitting: Option<u64>,
    pub(crate) open_previews: OpenPreviews,
    pub(crate) command_reviews: crate::registered::Reviews,
    pub(crate) command_test: Option<(u64, ActionId)>,
    pub(crate) paste_target: Option<TextTarget>,
    pub(crate) task_picker: TaskPicker,
    pub(crate) search: crate::search::SearchSession,
}

impl Default for LauncherSession {
    fn default() -> Self {
        Self {
            presentation: Presentation::Loading(None),
            epoch: 0,
            submitting: None,
            open_previews: Default::default(),
            command_reviews: Default::default(),
            command_test: None,
            paste_target: None,
            task_picker: Default::default(),
            search: Default::default(),
        }
    }
}

impl LauncherSession {
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    // A capture temporarily hides the launcher without ending its epoch.
    pub(crate) fn visible(&self) -> bool {
        matches!(
            self.presentation,
            Presentation::Visible | Presentation::Capturing
        )
    }

    pub(crate) fn capturing(&self) -> bool {
        matches!(self.presentation, Presentation::Capturing)
    }

    pub(crate) fn active(&self, epoch: u64) -> bool {
        matches!(self.presentation, Presentation::Visible) && self.epoch == epoch
    }

    pub(crate) fn refocusable(&self, epoch: u64) -> bool {
        self.active(epoch) && self.submitting != Some(epoch)
    }

    pub(crate) fn request_summon(&mut self, summon: Summon) -> bool {
        match &mut self.presentation {
            Presentation::Loading(pending) => {
                if !matches!(*pending, Some(Summon::Conversation)) {
                    *pending = Some(summon);
                }
                false
            }
            Presentation::Capturing => false,
            _ => true,
        }
    }

    pub(crate) fn ready(&mut self) -> Option<Summon> {
        if let Presentation::Loading(pending) = self.presentation {
            self.presentation = Presentation::Hidden;
            pending
        } else {
            None
        }
    }

    pub(crate) fn is_ready(&self) -> bool {
        !matches!(self.presentation, Presentation::Loading(_))
    }

    pub(crate) fn show(&mut self, paste_target: Option<TextTarget>) -> (u64, TaskPicker) {
        if !self.visible() {
            self.paste_target = paste_target;
        }
        self.presentation = Presentation::Visible;
        self.epoch += 1;
        self.open_previews.clear();
        self.command_reviews.clear();
        self.command_test = None;
        self.search.clear();
        self.search = Default::default();
        (self.epoch, std::mem::take(&mut self.task_picker))
    }

    pub(crate) fn dismiss(&mut self) -> TaskPicker {
        self.presentation = Presentation::Hidden;
        self.paste_target = None;
        self.open_previews.clear();
        self.command_reviews.clear();
        self.search.clear();
        std::mem::take(&mut self.task_picker)
    }

    pub(crate) fn start_capture(&mut self, epoch: u64) -> Result<TaskPicker> {
        ensure!(self.active(epoch), "Launcher is unavailable for capture");
        self.presentation = Presentation::Capturing;
        self.search.clear();
        self.command_reviews.clear();
        Ok(std::mem::take(&mut self.task_picker))
    }

    pub(crate) fn finish_capture(&mut self) {
        self.presentation = Presentation::Visible;
    }

    pub(crate) fn is_submitting(&self, epoch: u64) -> bool {
        self.submitting == Some(epoch)
    }

    pub(crate) fn submission_in_flight(&self) -> bool {
        self.submitting.is_some()
    }

    pub(crate) fn reserve_submission(&mut self, epoch: u64) {
        self.submitting = Some(epoch);
    }

    pub(crate) fn release_submission(&mut self, epoch: u64) {
        if self.is_submitting(epoch) {
            self.submitting = None;
        }
    }

    fn chat_scope(&self) -> (u64, bool, bool) {
        (self.epoch, self.visible(), self.capturing())
    }

    #[cfg(test)]
    pub(crate) fn visible_for_test(epoch: u64) -> Self {
        Self {
            presentation: Presentation::Visible,
            epoch,
            ..Self::default()
        }
    }
}

struct State {
    config: Arc<Configuration>,
    prefs: Arc<Persisted>,
    launcher: LauncherSession,
    save_sequence: u64,
}

/// Settings, workspace revision and launcher scope participate in the same
/// acceptance decision. None of these values has an independently lockable
/// guard. Transitions return the work to do once the state is released.
pub(crate) struct Runtime {
    inner: Mutex<State>,
    chat_version: AtomicU64,
}

pub(crate) struct ChatContext {
    pub config: Arc<Configuration>,
    pub prefs: Arc<Persisted>,
    pub visible_epoch: Option<u64>,
    pub capturing: bool,
    version: u64,
}

impl Runtime {
    pub(crate) fn new(config: Arc<Configuration>, prefs: Persisted, requested: bool) -> Self {
        let mut launcher = LauncherSession::default();
        if requested {
            launcher.request_summon(Summon::Launcher);
        }
        Self {
            inner: Mutex::new(State {
                config,
                prefs: Arc::new(prefs),
                launcher,
                save_sequence: 0,
            }),
            chat_version: AtomicU64::new(0),
        }
    }

    pub(crate) fn config(&self) -> Arc<Configuration> {
        self.inner.lock().unwrap().config.clone()
    }

    pub(crate) fn read<T>(
        &self,
        read: impl FnOnce(&Arc<Configuration>, &Persisted, &LauncherSession) -> T,
    ) -> T {
        let state = self.inner.lock().unwrap();
        read(&state.config, &state.prefs, &state.launcher)
    }

    pub(crate) fn update<T>(
        &self,
        update: impl FnOnce(&Arc<Configuration>, &Persisted, &mut LauncherSession) -> T,
    ) -> T {
        let mut state = self.inner.lock().unwrap();
        let State {
            config,
            prefs,
            launcher,
            ..
        } = &mut *state;
        let before = launcher.chat_scope();
        let result = update(config, prefs, launcher);
        if launcher.chat_scope() != before {
            self.chat_version.fetch_add(1, Ordering::Release);
        }
        result
    }

    pub(crate) fn persist<T>(
        &self,
        files: &Files,
        update: impl FnOnce(&Arc<Configuration>, &mut Persisted, &mut LauncherSession) -> Result<T>,
    ) -> Result<T> {
        let (result, sequence, snapshot) = {
            let mut state = self.inner.lock().unwrap();
            let State {
                config,
                prefs,
                launcher,
                save_sequence,
            } = &mut *state;
            let before = (prefs.workspace_revision, launcher.chat_scope());
            let result = update(config, Arc::make_mut(prefs), launcher);
            if (prefs.workspace_revision, launcher.chat_scope()) != before {
                self.chat_version.fetch_add(1, Ordering::Release);
            }
            let result = result?;
            *save_sequence += 1;
            (result, *save_sequence, prefs.clone())
        };
        files.save(sequence, snapshot)?;
        Ok(result)
    }

    pub(crate) fn publish_config(
        &self,
        files: &Files,
        config: Arc<Configuration>,
        home: Option<&Path>,
    ) -> (bool, Result<()>) {
        let (folders_changed, save) = {
            let mut state = self.inner.lock().unwrap();
            let State {
                config: current,
                prefs,
                launcher,
                save_sequence,
            } = &mut *state;
            // Startup publishes the configuration already used to initialize this runtime.
            if Arc::ptr_eq(current, &config) {
                return (false, Ok(()));
            }
            let folders_changed = current.script_folders != config.script_folders;
            let prefs_mut = Arc::make_mut(prefs);
            let identities_changed = prefs_mut.update_workspaces(&config, home);
            if identities_changed || !current.same_runtime_settings(&config) {
                *current = config;
                prefs_mut.workspace_revision += 1;
                launcher.search.clear();
                launcher.command_reviews.clear();
                self.chat_version.fetch_add(1, Ordering::Release);
            }
            let save = identities_changed.then(|| {
                *save_sequence += 1;
                (*save_sequence, prefs.clone())
            });
            (folders_changed, save)
        };
        (
            folders_changed,
            save.map_or(Ok(()), |(sequence, snapshot)| {
                files.save(sequence, snapshot)
            }),
        )
    }

    pub(crate) fn chat_context(&self) -> ChatContext {
        let state = self.inner.lock().unwrap();
        let launcher = &state.launcher;
        ChatContext {
            config: state.config.clone(),
            prefs: state.prefs.clone(),
            visible_epoch: launcher.visible().then(|| launcher.epoch()),
            capturing: launcher.capturing(),
            version: self.chat_version.load(Ordering::Relaxed),
        }
    }

    pub(crate) fn chat_context_current(&self, ctx: &ChatContext) -> bool {
        self.chat_version.load(Ordering::Acquire) == ctx.version
    }

    pub(crate) fn flush(&self, files: &Files) {
        let pending = {
            let state = self.inner.lock().unwrap();
            (state.save_sequence > 0).then(|| (state.save_sequence, state.prefs.clone()))
        };
        // A mutation may have committed its snapshot but not yet reached the
        // save queue. Send it here as well before putting a barrier in the queue.
        if let Some((sequence, prefs)) = pending {
            let _ = files.save(sequence, prefs);
        }
        files.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_chat_takes_priority_until_launcher_is_ready() {
        let runtime = Runtime::new(Arc::default(), Persisted::default(), true);
        runtime.update(|_, _, launcher| {
            assert!(!launcher.request_summon(Summon::Conversation));
            assert!(!launcher.request_summon(Summon::Launcher));
            assert!(matches!(launcher.ready(), Some(Summon::Conversation)));
            assert!(launcher.ready().is_none());
            assert!(launcher.request_summon(Summon::Launcher));
        });
    }

    #[test]
    fn completing_an_old_submission_preserves_the_new_launchers_slot() {
        let mut launcher = LauncherSession::visible_for_test(1);
        launcher.reserve_submission(1);
        assert!(!launcher.refocusable(1));
        launcher.dismiss();
        let (epoch, _retired) = launcher.show(None);
        assert!(launcher.refocusable(epoch));
        launcher.reserve_submission(epoch);
        launcher.release_submission(1);
        assert!(launcher.is_submitting(epoch));
        launcher.release_submission(epoch);
        assert!(launcher.refocusable(epoch));
    }

    #[test]
    fn capture_invalidates_an_older_conversation_snapshot_after_restore() {
        let runtime = Runtime::new(Arc::default(), Persisted::default(), false);
        let (epoch, _) = runtime.update(|_, _, launcher| {
            launcher.ready();
            launcher.show(None)
        });
        let before = runtime.chat_context();
        assert_eq!(before.visible_epoch, Some(epoch));
        assert!(runtime.chat_context_current(&before));
        runtime
            .update(|_, _, launcher| launcher.start_capture(epoch))
            .unwrap();
        let during = runtime.chat_context();
        assert!(during.capturing);
        assert!(!runtime.chat_context_current(&before));
        runtime.update(|_, _, launcher| launcher.finish_capture());
        assert!(!runtime.chat_context_current(&during));
        assert_eq!(runtime.chat_context().visible_epoch, Some(epoch));
    }
}
