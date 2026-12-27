use super::{DEFAULT_FRAME_INTERVAL, Event, pace_animation_deadline, requires_presented_target};
use crate::raster::SurfaceInfo;
use std::time::{Duration, Instant};

pub(super) struct Frames {
    pub(super) info: Option<SurfaceInfo>,
    pub(super) hidden: bool,
    pub(super) presented: bool,
    pub(super) awaiting_session: bool,
    pub(super) wanted: bool,
    pub(super) requested: bool,
    pub(super) retry: Option<Instant>,
    pub(super) last_frame_start: Option<Instant>,
    pub(super) frame_interval: Duration,
}

impl Default for Frames {
    fn default() -> Self {
        Self {
            info: None,
            hidden: false,
            presented: false,
            awaiting_session: false,
            wanted: false,
            requested: false,
            retry: None,
            last_frame_start: None,
            frame_interval: DEFAULT_FRAME_INTERVAL,
        }
    }
}

impl Frames {
    pub(super) fn visible(&self) -> bool {
        self.info.is_some() && !self.hidden
    }

    pub(super) fn invalidate(&mut self) {
        self.presented = false;
        self.wanted = false;
        self.requested = false;
        self.retry = None;
        self.last_frame_start = None;
    }

    pub(super) fn reset_session(&mut self) {
        self.invalidate();
        self.awaiting_session = true;
    }

    pub(super) fn request(&mut self, now: Instant) -> bool {
        self.wanted = self.visible() && !self.requested && self.retry.is_none();
        let ready = self.wanted && self.deadline(None).is_none_or(|turn| turn <= now);
        self.requested |= ready;
        ready
    }

    pub(super) fn begin_frame(&mut self, now: Instant) {
        self.last_frame_start = Some(now);
    }

    pub(super) fn did_present(&mut self) {
        self.presented = true;
        self.awaiting_session = false;
    }

    pub(super) fn deadline(&self, animation: Option<Instant>) -> Option<Instant> {
        if self.visible() && !self.requested {
            self.retry.or_else(|| {
                let next = self.last_frame_start.filter(|_| self.wanted).or(animation);
                let slightly_early = self.frame_interval - self.frame_interval / 8;
                pace_animation_deadline(next, self.last_frame_start, slightly_early)
            })
        } else {
            None
        }
    }

    pub(super) fn accepts(&self, event: &Event) -> bool {
        (!self.awaiting_session || !event.is_session_input())
            && (self.presented || !requires_presented_target(event))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Button, Modifiers, clamped_desktop_surface};

    #[test]
    fn minimize_and_restore_recompute_logical_size_before_accepting_input() {
        let mut frames = Frames {
            info: clamped_desktop_surface(1200, 900, 1.).unwrap(),
            presented: true,
            ..Default::default()
        };
        let click = Event::PointerButton {
            button: Button::Left,
            pressed: true,
        };
        assert!(frames.accepts(&click));
        frames.info = clamped_desktop_surface(0, 900, 1.).unwrap();
        frames.invalidate();
        assert!(!frames.visible());
        assert!(!frames.accepts(&click));
        frames.info = clamped_desktop_surface(1200, 900, 1.5).unwrap();
        assert_eq!(frames.info.unwrap().logical_size(), (800., 600.));
        assert!(!frames.accepts(&click));
        assert!(clamped_desktop_surface(1200, 900, f64::NAN).is_err());
        for (w, h) in [(u32::MAX, u32::MAX), (8192, 4097)] {
            let clamped = clamped_desktop_surface(w, h, 1.).unwrap().unwrap();
            assert!(clamped.width > 0 && clamped.height > 0);
            assert!(clamped.width.max(clamped.height) <= 32_768);
            assert!((clamped.width as u64) * (clamped.height as u64) <= 8192 * 4096);
        }
    }

    #[test]
    fn only_a_presented_session_accepts_input_after_reset() {
        let mut frames = Frames::default();
        let event = Event::Modifiers(Modifiers::default());
        frames.did_present();
        assert!(frames.accepts(&event));
        frames.reset_session();
        assert!(!frames.accepts(&event));
        frames.invalidate();
        frames.reset_session();
        assert!(!frames.accepts(&event));
        assert!(frames.accepts(&Event::CloseRequested));
        assert!(frames.accepts(&Event::Focus(false)));
        frames.did_present();
        assert!(frames.accepts(&event));
    }

    #[test]
    fn deferred_or_hidden_windows_do_not_poll_overdue_animations() {
        let now = Instant::now();
        let later = now + Duration::from_secs(1);
        let mut frames = Frames {
            info: clamped_desktop_surface(640, 480, 1.).unwrap(),
            retry: Some(later),
            ..Default::default()
        };
        assert_eq!(frames.deadline(Some(now)), Some(later));
        frames.hidden = true;
        assert_eq!(frames.deadline(Some(now)), None);
        frames.hidden = false;
        frames.invalidate();
        assert_eq!(frames.deadline(Some(now)), Some(now));
        frames.requested = true;
        assert_eq!(frames.deadline(Some(now)), None);
    }

    #[test]
    fn presented_and_unchanged_frames_count_render_time_toward_the_interval() {
        let now = Instant::now();
        let interval = Duration::from_millis(16);
        let mut frames = Frames {
            info: clamped_desktop_surface(640, 480, 1.).unwrap(),
            frame_interval: interval,
            ..Default::default()
        };
        assert_eq!(frames.deadline(Some(now)), Some(now));
        let finished = now + Duration::from_millis(7);
        frames.begin_frame(now);
        let turn = now + Duration::from_millis(14);
        assert_eq!(frames.deadline(Some(finished)), Some(turn));
        frames.did_present();
        assert_eq!(frames.deadline(Some(finished)), Some(turn));
        frames.reset_session();
        assert_eq!(frames.deadline(Some(finished)), Some(finished));
    }

    fn frames_drawn(refresh: Duration, late: Duration, input: bool) -> Vec<Duration> {
        let start = Instant::now();
        let mut frames = Frames {
            info: clamped_desktop_surface(640, 480, 1.).unwrap(),
            frame_interval: refresh,
            ..Default::default()
        };
        let mut drawn = Vec::new();
        for tick in 0..10_000 {
            let since = Duration::from_micros(tick * 100);
            let now = start + since;
            let animation = (!input).then_some(start);
            let due = frames
                .deadline(animation)
                .is_some_and(|turn| turn + late <= now);
            if (input || due) && frames.request(now) {
                frames.wanted = false;
                frames.requested = false;
                frames.begin_frame(now);
                frames.did_present();
                drawn.push(since);
            }
        }
        drawn
    }

    #[test]
    fn fast_input_draws_about_one_frame_for_each_refresh() {
        let refresh = Duration::from_micros(6_944);
        let drawn = frames_drawn(refresh, Duration::ZERO, true);
        assert_eq!(
            drawn[0],
            Duration::ZERO,
            "the first change is drawn at once"
        );
        assert!((144..=170).contains(&drawn.len()), "{}", drawn.len());
    }

    #[test]
    fn a_timer_that_wakes_late_still_leaves_a_new_frame_for_every_refresh() {
        for micros in [6_944, 16_667] {
            let refresh = Duration::from_micros(micros);
            let drawn = frames_drawn(refresh, Duration::from_micros(600), false);
            let widest = drawn
                .windows(2)
                .map(|pair| pair[1] - pair[0])
                .max()
                .unwrap();
            assert!(
                widest <= refresh,
                "{widest:?} between frames at {refresh:?}"
            );
        }
    }

    #[test]
    fn a_change_that_waits_for_its_turn_is_drawn_without_more_input() {
        let now = Instant::now();
        let mut frames = Frames {
            info: clamped_desktop_surface(640, 480, 1.).unwrap(),
            frame_interval: Duration::from_millis(16),
            ..Default::default()
        };
        assert!(frames.request(now));
        frames.wanted = false;
        frames.requested = false;
        frames.begin_frame(now);
        frames.did_present();
        assert_eq!(frames.deadline(None), None);
        let soon = now + Duration::from_millis(3);
        assert!(!frames.request(soon));
        let turn = frames.deadline(None).unwrap();
        assert!(turn > soon && turn <= now + frames.frame_interval);
        assert!(frames.request(turn));
        assert_eq!(frames.deadline(None), None);

        frames.requested = false;
        assert!(!frames.request(soon));
        frames.invalidate();
        assert!(frames.request(soon), "a new size is drawn at once");
    }
}
