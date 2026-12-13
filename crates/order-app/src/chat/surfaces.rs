use uuid::Uuid;

#[derive(Clone, Copy)]
pub enum InputSurface {
    Launcher,
    Popup,
}

struct Grant {
    token: String,
    thread: String,
}

impl Grant {
    fn new(thread: &str) -> Self {
        Self {
            token: token(),
            thread: thread.into(),
        }
    }

    fn owns(&self, token: &str, thread: &str) -> bool {
        self.token == token && self.thread == thread
    }
}

fn token() -> String {
    Uuid::new_v4().to_string()
}

struct Notice {
    visibility: String,
    thread: String,
    input: Option<Grant>,
}

/// The authority to interact on a surface is renewed whenever its owner
/// changes. Displaying a conversation creates only a visibility identity.
#[derive(Default)]
pub struct Surfaces {
    launcher: Option<Grant>,
    popup: Option<Notice>,
}

impl Surfaces {
    pub fn launcher(&self) -> Option<(&str, &str)> {
        self.launcher
            .as_ref()
            .map(|owner| (owner.token.as_str(), owner.thread.as_str()))
    }

    pub fn select_launcher(&mut self, thread: &str) -> String {
        let grant = Grant::new(thread);
        let token = grant.token.clone();
        self.launcher = Some(grant);
        token
    }

    pub fn reset_launcher(&mut self) {
        self.launcher = None;
    }

    pub fn show_popup(&mut self, thread: &str) {
        if self.popup_thread() != Some(thread) {
            self.popup = Some(Notice {
                visibility: token(),
                thread: thread.into(),
                input: None,
            });
        }
    }

    pub fn hide_popup(&mut self) {
        self.popup = None;
    }

    pub fn popup_thread(&self) -> Option<&str> {
        self.popup.as_ref().map(|notice| notice.thread.as_str())
    }

    pub fn popup_visibility(&self, thread: &str) -> Option<&str> {
        self.popup
            .as_ref()
            .filter(|notice| notice.thread == thread)
            .map(|notice| notice.visibility.as_str())
    }

    pub fn begin_popup(&mut self, thread: &str, visibility: &str) -> Option<String> {
        let notice = self
            .popup
            .as_mut()
            .filter(|n| n.thread == thread && n.visibility == visibility)?;
        let grant = Grant::new(thread);
        let token = grant.token.clone();
        notice.input = Some(grant);
        Some(token)
    }

    pub fn end_popup(&mut self, thread: &str, visibility: &str) -> bool {
        let Some(notice) = self
            .popup
            .as_mut()
            .filter(|notice| notice.thread == thread && notice.visibility == visibility)
        else {
            return false;
        };
        notice.input = None;
        true
    }

    pub fn accepts(&self, surface: InputSurface, token: &str, thread: &str) -> bool {
        let grant = match surface {
            InputSurface::Launcher => self.launcher.as_ref(),
            InputSurface::Popup => self.popup.as_ref().and_then(|notice| notice.input.as_ref()),
        };
        grant.is_some_and(|grant| grant.owns(token, thread))
    }

    pub fn leave(&mut self, surface: InputSurface, token: &str, thread: &str) {
        if self.accepts(surface, token, thread) {
            match surface {
                InputSurface::Launcher => self.reset_launcher(),
                InputSurface::Popup => {
                    if let Some(notice) = &mut self.popup {
                        notice.input = None;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{InputSurface::*, *};

    #[test]
    fn surface_grants_expire_and_cannot_cross_origins_or_threads() {
        let mut surfaces = Surfaces::default();
        let bar = surfaces.select_launcher("first");
        surfaces.show_popup("first");
        let visible = surfaces.popup_visibility("first").unwrap().to_owned();
        assert!(!surfaces.accepts(Popup, &bar, "first"));
        assert!(!surfaces.accepts(Popup, &visible, "first"));
        let popup = surfaces.begin_popup("first", &visible).unwrap();
        assert!(surfaces.accepts(Popup, &popup, "first"));
        assert!(!surfaces.accepts(Launcher, &popup, "first"));
        assert!(!surfaces.accepts(Popup, &popup, "other"));
        surfaces.hide_popup();
        surfaces.show_popup("first");
        assert!(!surfaces.accepts(Popup, &popup, "first"));
        assert!(surfaces.begin_popup("first", &visible).is_none());
        assert!(surfaces.accepts(Launcher, &bar, "first"));
        let fresh = surfaces.select_launcher("first");
        surfaces.leave(Launcher, &bar, "first");
        assert!(!surfaces.accepts(Launcher, &bar, "first"));
        assert!(surfaces.accepts(Launcher, &fresh, "first"));
    }
}
