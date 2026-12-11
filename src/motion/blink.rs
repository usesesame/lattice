#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlinkSettings {
    pub enabled: bool,
    pub period: f64,
    pub timeout: f64,
}

pub const MIN_PERIOD_MS: i64 = 100;
pub const MAX_PERIOD_MS: i64 = 2_500;
pub const MAX_TIMEOUT_S: i64 = 2_147_483;

impl Default for BlinkSettings {
    fn default() -> Self {
        BlinkSettings {
            enabled: true,
            period: 1.2,
            timeout: 10.0,
        }
    }
}

impl BlinkSettings {
    pub fn from_desktop(
        enabled: Option<bool>,
        period_ms: Option<i64>,
        timeout_s: Option<i64>,
    ) -> Self {
        let d = BlinkSettings::default();
        let period = period_ms.map_or(d.period, |ms| {
            ms.clamp(MIN_PERIOD_MS, MAX_PERIOD_MS) as f64 / 1000.0
        });
        let (enabled, timeout) = match timeout_s {
            Some(s) if s <= 0 => (false, d.timeout),
            Some(s) => (enabled.unwrap_or(d.enabled), s.min(MAX_TIMEOUT_S) as f64),
            None => (enabled.unwrap_or(d.enabled), d.timeout),
        };
        BlinkSettings {
            enabled,
            period,
            timeout,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Next {
    Frame,
    At(f64),
    Never,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Blink {
    start: f64,
    cycle: f64,
    running: bool,
}

impl Blink {
    pub fn update(&mut self, eligible: bool, now: f64) {
        if eligible && !self.running {
            self.start = now;
            self.cycle = now;
        }
        self.running = eligible;
    }

    pub fn restart(&mut self, now: f64) {
        self.start = now;
        self.cycle = now;
    }

    pub fn pend(&mut self, now: f64, settings: &BlinkSettings) {
        self.start = now;
        self.cycle = now + settings.period / 2.0;
    }

    pub fn reset(&mut self, now: f64) {
        self.start = now;
    }

    pub fn alpha(&self, now: f64, settings: &BlinkSettings) -> (f32, Next) {
        if !self.running || !settings.enabled {
            return (1.0, Next::Never);
        }
        let deadline = self.start + settings.timeout;
        if now >= deadline {
            return (1.0, Next::Never);
        }
        let (alpha, next) = compute(now, self.cycle, settings.period);
        let next = match next {
            None => Next::Frame,
            Some(t) => Next::At(t.min(deadline)),
        };
        (alpha, next)
    }
}

fn compute(now: f64, start: f64, period: f64) -> (f32, Option<f64>) {
    let period = if period.is_finite() && period > 0.0 {
        period
    } else {
        1.2
    };
    if now < start {
        return (1.0, Some(start + period / 4.0));
    }
    let elapsed = (now - start) % period;
    let phase = elapsed / period;
    let base = now - elapsed;
    if elapsed < period / 4.0 {
        (1.0, Some(base + period / 4.0))
    } else if elapsed < period / 2.0 {
        ((1.0 - 4.0 * (phase - 0.25)) as f32, None)
    } else if elapsed < 3.0 * period / 4.0 {
        (0.0, Some(base + 3.0 * period / 4.0))
    } else {
        ((4.0 * (phase - 0.75)) as f32, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(next: Next) -> f64 {
        match next {
            Next::At(t) => t,
            other => panic!("expected a time, got {other:?}"),
        }
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn the_cycle_matches_gtk_quarters() {
        let s = BlinkSettings::default();
        let mut b = Blink::default();
        b.update(true, 10.0);
        let (a, n) = b.alpha(10.0, &s);
        assert!(a == 1.0 && near(at(n), 10.3));
        assert_eq!(b.alpha(10.299, &s).0, 1.0);
        let (a, n) = b.alpha(10.45, &s);
        assert!((a - 0.5).abs() < 1e-3 && n == Next::Frame);
        let (a, n) = b.alpha(10.7, &s);
        assert!(a == 0.0 && near(at(n), 10.9));
        let (a, n) = b.alpha(11.05, &s);
        assert!((a - 0.5).abs() < 1e-3 && n == Next::Frame);
        assert_eq!(b.alpha(11.2, &s).0, 1.0);
    }

    #[test]
    fn pending_keeps_the_caret_solid_for_three_quarters_and_restarts_the_timeout() {
        let s = BlinkSettings::default();
        let mut b = Blink::default();
        b.update(true, 0.0);
        b.pend(5.0, &s);
        let (a, n) = b.alpha(5.0, &s);
        assert!(a == 1.0 && near(at(n), 5.9));
        assert_eq!(b.alpha(5.89, &s).0, 1.0);
        assert!(b.alpha(6.0, &s).0 < 1.0);
        assert_eq!(b.alpha(14.99, &s).1, Next::Frame);
        let short = BlinkSettings { timeout: 9.75, ..s };
        assert!(near(at(b.alpha(14.65, &short).1), 14.75));
        assert_eq!(b.alpha(15.0, &s), (1.0, Next::Never));
    }

    #[test]
    fn blinking_stops_after_the_timeout_and_when_not_eligible() {
        let s = BlinkSettings::default();
        let mut b = Blink::default();
        b.update(true, 0.0);
        assert_eq!(b.alpha(10.0, &s), (1.0, Next::Never));
        assert_eq!(b.alpha(1e300, &s), (1.0, Next::Never));
        b.update(false, 1.0);
        assert_eq!(b.alpha(0.7, &s), (1.0, Next::Never));
        b.update(true, 3.0);
        let (a, n) = b.alpha(3.0, &s);
        assert!(a == 1.0 && near(at(n), 3.3));
        let off = BlinkSettings {
            enabled: false,
            ..s
        };
        assert_eq!(b.alpha(3.7, &off), (1.0, Next::Never));
    }

    #[test]
    fn desktop_values_are_bounded_like_gtk() {
        let s = BlinkSettings::from_desktop(Some(true), Some(1), Some(i64::MAX));
        assert_eq!(s.period, 0.1);
        assert_eq!(s.timeout, MAX_TIMEOUT_S as f64);
        let s = BlinkSettings::from_desktop(None, Some(i64::MAX), Some(0));
        assert_eq!(s.period, 2.5);
        assert!(!s.enabled);
        let s = BlinkSettings::from_desktop(Some(false), None, None);
        assert!(!s.enabled);
        assert_eq!(s.period, 1.2);
    }
}
