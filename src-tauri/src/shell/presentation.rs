use super::{Notice, Timing};
use order_win::shell::Display;
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};

pub(crate) struct LauncherWindow(Mutex<Placement>);

struct Placement {
    display: Option<Display>,
    height: f64,
    popup_height: f64,
    cloaked: bool,
}

impl Default for LauncherWindow {
    fn default() -> Self {
        Self(Mutex::new(Placement {
            display: None,
            height: 246.,
            popup_height: 220.,
            cloaked: false,
        }))
    }
}

impl LauncherWindow {
    pub(crate) fn display(&self) -> Option<Display> {
        self.0.lock().unwrap().display.clone()
    }

    pub(crate) fn set_display(&self, display: Display) {
        self.0.lock().unwrap().display = Some(display);
    }

    pub(crate) fn geometry(&self) -> (Option<Display>, f64) {
        let placement = self.0.lock().unwrap();
        (placement.display.clone(), placement.height)
    }

    pub(crate) fn change_height(&self, height: f64) -> bool {
        let mut placement = self.0.lock().unwrap();
        if placement.height == height {
            return false;
        }
        placement.height = height;
        true
    }

    pub(crate) fn popup_height(&self) -> f64 {
        self.0.lock().unwrap().popup_height
    }

    pub(crate) fn change_popup_height(&self, height: f64) -> bool {
        let mut placement = self.0.lock().unwrap();
        if (placement.popup_height - height).abs() < 1.0 {
            return false;
        }
        placement.popup_height = height;
        true
    }

    pub(crate) fn cloaked(&self) -> bool {
        self.0.lock().unwrap().cloaked
    }

    pub(crate) fn set_cloaked(&self, cloaked: bool) {
        self.0.lock().unwrap().cloaked = cloaked;
    }
}

#[derive(Default)]
pub(crate) struct Notifications(Mutex<Notices>);

#[derive(Default)]
struct Notices {
    notice: Option<Notice>,
    next_id: u64,
    warning: Option<String>,
}

impl Notifications {
    pub(crate) fn current(&self) -> Option<Notice> {
        self.0.lock().unwrap().notice.clone()
    }

    pub(crate) fn issue(&self, text: String, warning: bool) -> Notice {
        let mut state = self.0.lock().unwrap();
        state.next_id += 1;
        let notice = Notice {
            id: state.next_id,
            warning,
            text,
        };
        state.notice = Some(notice.clone());
        notice
    }

    pub(crate) fn expire(&self, id: u64) -> bool {
        let mut state = self.0.lock().unwrap();
        if state.notice.as_ref().map(|n| n.id) != Some(id) {
            return false;
        }
        state.notice = None;
        true
    }

    pub(crate) fn warning(&self) -> Option<String> {
        self.0.lock().unwrap().warning.clone()
    }

    pub(crate) fn set_warning(&self, warning: Option<String>) {
        self.0.lock().unwrap().warning = warning;
    }
}

#[derive(Default)]
pub(crate) struct SummonMetrics(Mutex<TimingSamples>);

#[derive(Default)]
struct TimingSamples {
    pending: Option<PendingPaint>,
    warm: VecDeque<f64>,
    last_summon: Option<Instant>,
}

struct PendingPaint {
    epoch: u64,
    start: Instant,
    warm: bool,
}

impl SummonMetrics {
    pub(crate) fn summoned(&self, epoch: u64, start: Instant) {
        let mut timing = self.0.lock().unwrap();
        let warm = timing
            .last_summon
            .is_some_and(|t| t.elapsed() < Duration::from_secs(600));
        timing.last_summon = Some(start);
        timing.pending = Some(PendingPaint { epoch, start, warm });
    }

    pub(crate) fn painted(&self, epoch: u64, frame_ms: f64) -> Option<(Timing, bool)> {
        let (ms, warm, mut samples) = {
            let mut timing = self.0.lock().unwrap();
            if timing.pending.as_ref()?.epoch != epoch {
                return None;
            }
            let PendingPaint { start, warm, .. } = timing.pending.take()?;
            let ms = start.elapsed().as_secs_f64() * 1000.;
            if warm {
                if timing.warm.len() == 200 {
                    timing.warm.pop_front();
                }
                timing.warm.push_back(ms);
            }
            (ms, warm, timing.warm.iter().copied().collect::<Vec<_>>())
        };
        samples.sort_by(f64::total_cmp);
        let count = samples.len();
        let p95 = if count == 0 {
            ms
        } else {
            samples[(count * 95).div_ceil(100) - 1]
        };
        Some((
            Timing {
                ms,
                p95,
                count,
                frame_ms,
            },
            warm,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_notices_and_paints_cannot_consume_the_current_value() {
        let notifications = Notifications::default();
        let old = notifications.issue("old".into(), true);
        let current = notifications.issue("current".into(), false);
        assert!(!notifications.expire(old.id));
        assert_eq!(notifications.current().unwrap().id, current.id);

        let metrics = SummonMetrics::default();
        metrics.summoned(1, Instant::now());
        metrics.summoned(2, Instant::now());
        assert!(metrics.painted(1, 1.).is_none());
        let (timing, warm) = metrics.painted(2, 2.).unwrap();
        assert!(warm);
        assert_eq!(timing.frame_ms, 2.);
        assert_eq!(timing.count, 1);
        assert!(metrics.painted(2, 3.).is_none());
    }
}
