use crate::css::token::{Tok, words};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Jump {
    Start,
    End,
    None,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Easing {
    Linear,
    Bezier(f64, f64, f64, f64),
    Steps(u32, Jump),
}

pub const EASE: Easing = Easing::Bezier(0.25, 0.1, 0.25, 1.0);

const MAX_STEPS: f64 = 1_000_000.0;

impl Easing {
    pub fn parse(toks: &[Tok]) -> Option<Easing> {
        match words(toks).as_slice() {
            [Tok::Ident(k)] => Easing::keyword(&k.to_ascii_lowercase()),
            [Tok::Func(name, inner)] => match name.as_str() {
                "cubic-bezier" => bezier(inner),
                "steps" => steps(inner),
                _ => None,
            },
            _ => None,
        }
    }

    fn keyword(k: &str) -> Option<Easing> {
        Some(match k {
            "linear" => Easing::Linear,
            "ease" => EASE,
            "ease-in" => Easing::Bezier(0.42, 0.0, 1.0, 1.0),
            "ease-out" => Easing::Bezier(0.0, 0.0, 0.58, 1.0),
            "ease-in-out" => Easing::Bezier(0.42, 0.0, 0.58, 1.0),
            "step-start" => Easing::Steps(1, Jump::Start),
            "step-end" => Easing::Steps(1, Jump::End),
            _ => return None,
        })
    }

    pub fn is_keyword(k: &str) -> bool {
        Easing::keyword(&k.to_ascii_lowercase()).is_some()
    }

    pub fn eval(self, p: f64, before: bool) -> f64 {
        let p = if p.is_finite() {
            p.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let out = match self {
            Easing::Linear => p,
            Easing::Bezier(x1, y1, x2, y2) => solve_bezier(x1, y1, x2, y2, p),
            Easing::Steps(n, jump) => eval_steps(n, jump, p, before),
        };
        if out.is_finite() { out } else { p }
    }
}

fn numbers(inner: &[Tok]) -> Option<Vec<f64>> {
    let mut out = Vec::new();
    let mut expect_value = true;
    for t in words(inner) {
        match (t, expect_value) {
            (Tok::Number(v), true) => {
                out.push(*v);
                expect_value = false;
            }
            (Tok::Comma, false) => expect_value = true,
            _ => return None,
        }
    }
    (!expect_value).then_some(out)
}

fn bezier(inner: &[Tok]) -> Option<Easing> {
    let v = numbers(inner)?;
    let [x1, y1, x2, y2] = v.as_slice() else {
        return None;
    };
    let finite = [x1, y1, x2, y2].iter().all(|v| v.is_finite());
    (finite && (0.0..=1.0).contains(x1) && (0.0..=1.0).contains(x2))
        .then_some(Easing::Bezier(*x1, *y1, *x2, *y2))
}

fn steps(inner: &[Tok]) -> Option<Easing> {
    let parts: Vec<Vec<&Tok>> = inner
        .split(|t| matches!(t, Tok::Comma))
        .map(words)
        .collect();
    let (count, jump) = match parts.as_slice() {
        [c] => (c.as_slice(), Jump::End),
        [c, j] => {
            let jump = match j.as_slice() {
                [Tok::Ident(k)] => match k.to_ascii_lowercase().as_str() {
                    "jump-start" | "start" => Jump::Start,
                    "jump-end" | "end" => Jump::End,
                    "jump-none" => Jump::None,
                    "jump-both" => Jump::Both,
                    _ => return None,
                },
                _ => return None,
            };
            (c.as_slice(), jump)
        }
        _ => return None,
    };
    let [Tok::Number(n)] = count else {
        return None;
    };
    let least = if jump == Jump::None { 2.0 } else { 1.0 };
    (n.fract() == 0.0 && *n >= least && *n <= MAX_STEPS).then_some(Easing::Steps(*n as u32, jump))
}

fn eval_steps(n: u32, jump: Jump, p: f64, before: bool) -> f64 {
    let n = f64::from(n.max(1));
    let mut step = (p * n).floor();
    if matches!(jump, Jump::Start | Jump::Both) {
        step += 1.0;
    }
    if before && (p * n).fract() == 0.0 {
        step -= 1.0;
    }
    if step < 0.0 {
        step = 0.0;
    }
    let jumps = match jump {
        Jump::Start | Jump::End => n,
        Jump::Both => n + 1.0,
        Jump::None => (n - 1.0).max(1.0),
    };
    step.min(jumps) / jumps
}

fn solve_bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let cx = 3.0 * x1;
    let bx = 3.0 * (x2 - x1) - cx;
    let ax = 1.0 - cx - bx;
    let cy = 3.0 * y1;
    let by = 3.0 * (y2 - y1) - cy;
    let ay = 1.0 - cy - by;
    let curve_x = |t: f64| ((ax * t + bx) * t + cx) * t;
    let slope_x = |t: f64| (3.0 * ax * t + 2.0 * bx) * t + cx;
    let curve_y = |t: f64| ((ay * t + by) * t + cy) * t;
    let mut t = x;
    for _ in 0..8 {
        let err = curve_x(t) - x;
        if err.abs() < 1e-9 {
            return curve_y(t);
        }
        let d = slope_x(t);
        if d.abs() < 1e-7 {
            break;
        }
        t -= err / d;
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    t = x;
    for _ in 0..64 {
        let v = curve_x(t);
        if (v - x).abs() < 1e-9 {
            break;
        }
        if v < x {
            lo = t;
        } else {
            hi = t;
        }
        t = (lo + hi) / 2.0;
    }
    curve_y(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::token::parse_str;

    fn e(css: &str) -> Option<Easing> {
        Easing::parse(&parse_str(css))
    }

    #[test]
    fn keywords_and_functions_parse() {
        assert_eq!(e("ease"), Some(EASE));
        assert_eq!(e("LINEAR"), Some(Easing::Linear));
        assert_eq!(e("step-start"), Some(Easing::Steps(1, Jump::Start)));
        assert_eq!(
            e("cubic-bezier(.22, 1, .36, 1)"),
            Some(Easing::Bezier(
                f64::from(0.22f32),
                1.0,
                f64::from(0.36f32),
                1.0
            ))
        );
        assert_eq!(e("steps(4)"), Some(Easing::Steps(4, Jump::End)));
        assert_eq!(e("steps(2, jump-none)"), Some(Easing::Steps(2, Jump::None)));
        assert_eq!(e("steps(3, start)"), Some(Easing::Steps(3, Jump::Start)));
    }

    #[test]
    fn forbidden_timing_functions_are_refused() {
        for bad in [
            "cubic-bezier(1.2, 0, 1, 1)",
            "cubic-bezier(0, 0, -0.1, 1)",
            "cubic-bezier(0, 0, 1)",
            "cubic-bezier(0, 0, 1, 1, 1)",
            "cubic-bezier(0 0 1 1)",
            "steps(0)",
            "steps(-2)",
            "steps(1.5)",
            "steps(1, jump-none)",
            "steps(2, sideways)",
            "steps(1e9)",
            "linear(0, 1)",
            "bounce",
            "",
        ] {
            assert_eq!(e(bad), None, "{bad}");
        }
        assert!(e("cubic-bezier(0.5, -2, 0.5, 3)").is_some());
    }

    #[test]
    fn bezier_matches_known_points() {
        let ease = EASE;
        assert_eq!(ease.eval(0.0, false), 0.0);
        assert_eq!(ease.eval(1.0, false), 1.0);
        assert!((ease.eval(0.5, false) - 0.8024033877399112).abs() < 1e-6);
        let ease_in = e("ease-in").unwrap();
        assert!((ease_in.eval(0.5, false) - 0.3153568).abs() < 1e-5);
        let out = e("cubic-bezier(.22, 1, .36, 1)").unwrap();
        assert!(out.eval(0.25, false) > 0.75);
        assert_eq!(Easing::Linear.eval(0.3, false), 0.3);
    }

    #[test]
    fn steps_follow_the_before_flag_and_jump_positions() {
        let end = Easing::Steps(4, Jump::End);
        assert_eq!(end.eval(0.0, false), 0.0);
        assert_eq!(end.eval(0.3, false), 0.25);
        assert_eq!(end.eval(1.0, false), 1.0);
        let start = Easing::Steps(4, Jump::Start);
        assert_eq!(start.eval(0.0, false), 0.25);
        assert_eq!(start.eval(0.0, true), 0.0);
        assert_eq!(start.eval(0.5, true), 0.5);
        let both = Easing::Steps(3, Jump::Both);
        assert_eq!(both.eval(0.0, false), 0.25);
        assert_eq!(both.eval(1.0, false), 1.0);
        let none = Easing::Steps(3, Jump::None);
        assert_eq!(none.eval(0.0, false), 0.0);
        assert_eq!(none.eval(0.5, false), 0.5);
        assert_eq!(none.eval(1.0, false), 1.0);
    }

    #[test]
    fn hostile_progress_stays_finite() {
        for p in [f64::NAN, f64::INFINITY, -f64::INFINITY, 1e300, -1e300] {
            for easing in [EASE, Easing::Linear, Easing::Steps(3, Jump::Both)] {
                let v = easing.eval(p, false);
                assert!(v.is_finite() && (0.0..=1.0).contains(&v));
            }
        }
        let wild = Easing::Bezier(0.0, 1e300, 1.0, -1e300);
        assert!(wild.eval(0.5, false).is_finite());
    }
}
