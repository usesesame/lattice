use crate::dom::Element;

pub(crate) const THUMB: f32 = 16.;

pub(crate) fn input(el: &Element, kind: &str) -> bool {
    el.tag == "input"
        && el
            .get_attr("type")
            .is_some_and(|t| t.trim().eq_ignore_ascii_case(kind))
}

#[derive(Clone, Copy)]
pub(crate) struct Range {
    pub min: f64,
    pub max: f64,
    pub step: Option<f64>,
    pub value: f64,
}

impl Range {
    pub fn from_element(el: &Element) -> Option<Self> {
        if !input(el, "range") || el.secret.is_some() {
            return None;
        }
        let number = |key| {
            el.get_attr(key)?
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && v.abs() <= f32::MAX as f64)
        };
        let min = number("min").unwrap_or(0.);
        let max = number("max").unwrap_or(100.).max(min);
        let step = if el
            .get_attr("step")
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("any"))
        {
            None
        } else {
            Some(
                number("step")
                    .filter(|s| *s > 0. && (max - min) / s <= (1u64 << 50) as f64)
                    .unwrap_or(1.),
            )
        };
        let mut range = Self {
            min,
            max,
            step,
            value: min,
        };
        range.max = range.snap(max);
        range.value = range.snap(number("value").unwrap_or((min + max) * 0.5));
        Some(range)
    }

    pub fn snap(self, value: f64) -> f64 {
        let value = value.clamp(self.min, self.max);
        let Some(step) = self.step else { return value };
        let count = (self.max - self.min) / step;
        let ticks = (value - self.min) / step;
        let tolerance = |n: f64| (4. * f64::EPSILON * n.abs()).min(0.125);
        let last = (count + tolerance(count)).floor();
        let k = (ticks + tolerance(ticks)).round().min(last);
        (k.mul_add(step, self.min)).clamp(self.min, self.max)
    }

    pub fn fraction(self) -> f32 {
        if self.max <= self.min {
            0.
        } else {
            ((self.value - self.min) / (self.max - self.min)) as f32
        }
    }
    pub fn increment(self) -> f64 {
        self.step.unwrap_or((self.max - self.min) / 100.)
    }
    pub fn jump(self) -> f64 {
        let unit = self.increment();
        if unit == 0. {
            return 0.;
        }
        unit * ((self.max - self.min) / unit / 10.).round().max(1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn range(min: &str, max: &str, step: &str, value: &str) -> Range {
        Range::from_element(
            &Element::new("input")
                .attr("type", "range")
                .attr("min", min)
                .attr("max", max)
                .attr("step", step)
                .attr("value", value),
        )
        .unwrap()
    }
    #[test]
    fn decimal_ties_round_up_and_only_valid_steps_are_reachable() {
        let r = range("0.1", "0.4", "0.1", "0.25");
        assert!((r.value - 0.3).abs() < 1e-10);
        assert_eq!(r.snap(0.4), 0.4);
        let r = range("-2", "8", "3", "10");
        assert_eq!((r.value, r.max, r.fraction()), (7., 7., 1.));
        assert_eq!(r.snap(-1.), -2.);
        let r = range("1", "5", "any", "1.36");
        assert_eq!(r.value, 1.36);
    }
    #[test]
    fn hostile_numbers_never_reach_layout() {
        for r in [
            range("NaN", "inf", "0", "NaN"),
            range("8", "2", "-3", "1"),
            range("-1e38", "1e38", "1e-310", "1e99"),
        ] {
            assert!(r.fraction().is_finite() && r.jump().is_finite());
            assert!(r.value >= r.min && r.value <= r.max);
        }
    }
}
