use crate::css::token::{Tok, comma_slices, math_words};
use crate::style::value::{finite_px, math_constant, max_of, min_of};

#[repr(align(8))]
#[derive(Clone, Debug, PartialEq)]
pub enum CalcExpr {
    Linear { px: f64, percent: f64 },
    Sum(Vec<CalcExpr>),
    Scale(Box<CalcExpr>, f64),
    Min(Vec<CalcExpr>),
    Max(Vec<CalcExpr>),
    Clamp(Box<[CalcExpr; 3]>),
}

const MAX_TERMS: usize = 64;

enum Term {
    Number(f64),
    Length(CalcExpr),
}

impl CalcExpr {
    pub fn parse(name: &str, args: &[Tok]) -> Option<CalcExpr> {
        let expr = length(function(name, args)?)?;
        Some(if expr.has_nan() {
            CalcExpr::Linear {
                px: 0.0,
                percent: 0.0,
            }
        } else {
            expr
        })
    }

    pub fn eval(&self, basis: f32) -> f32 {
        let basis = if basis.is_finite() {
            f64::from(basis)
        } else {
            0.0
        };
        finite_px(self.raw(basis) as f32)
    }

    fn raw(&self, basis: f64) -> f64 {
        match self {
            CalcExpr::Linear { px, percent } => px + percent / 100.0 * basis,
            CalcExpr::Sum(items) => items.iter().map(|e| e.raw(basis)).sum(),
            CalcExpr::Scale(e, k) => e.raw(basis) * k,
            CalcExpr::Min(items) => items
                .iter()
                .map(|e| e.raw(basis))
                .reduce(min_of)
                .unwrap_or(0.0),
            CalcExpr::Max(items) => items
                .iter()
                .map(|e| e.raw(basis))
                .reduce(max_of)
                .unwrap_or(0.0),
            CalcExpr::Clamp(b) => {
                let [lo, mid, hi] = b.as_ref();
                max_of(min_of(mid.raw(basis), hi.raw(basis)), lo.raw(basis))
            }
        }
    }

    fn has_nan(&self) -> bool {
        match self {
            CalcExpr::Linear { px, percent } => px.is_nan() || percent.is_nan(),
            CalcExpr::Sum(items) | CalcExpr::Min(items) | CalcExpr::Max(items) => {
                items.iter().any(CalcExpr::has_nan)
            }
            CalcExpr::Scale(e, k) => k.is_nan() || e.has_nan(),
            CalcExpr::Clamp(b) => b.iter().any(CalcExpr::has_nan),
        }
    }

    fn add(self, other: CalcExpr) -> CalcExpr {
        match (self, other) {
            (CalcExpr::Linear { px: a, percent: p }, CalcExpr::Linear { px: b, percent: q }) => {
                CalcExpr::Linear {
                    px: a + b,
                    percent: p + q,
                }
            }
            (CalcExpr::Sum(mut items), other) => {
                items.push(other);
                CalcExpr::Sum(items)
            }
            (a, b) => CalcExpr::Sum(vec![a, b]),
        }
    }

    fn scale(self, k: f64) -> CalcExpr {
        match self {
            CalcExpr::Linear { px, percent } => CalcExpr::Linear {
                px: scaled(px, k),
                percent: scaled(percent, k),
            },
            _ if k == 1.0 => self,
            CalcExpr::Scale(e, j) => CalcExpr::Scale(e, j * k),
            other => CalcExpr::Scale(Box::new(other), k),
        }
    }
}

fn scaled(part: f64, k: f64) -> f64 {
    if part == 0.0 { 0.0 } else { part * k }
}

fn length(t: Term) -> Option<CalcExpr> {
    match t {
        Term::Length(e) => Some(e),
        Term::Number(_) => None,
    }
}

fn function(name: &str, args: &[Tok]) -> Option<Term> {
    let name = name.to_ascii_lowercase();
    if name == "calc" {
        return sum(&math_words(args)?);
    }
    let parts = comma_slices(args);
    if parts.is_empty() || parts.len() > MAX_TERMS {
        return None;
    }
    let items = parts
        .iter()
        .map(|p| math_words(p).and_then(|w| sum(&w)))
        .collect::<Option<Vec<_>>>()?;
    if items.iter().all(|t| matches!(t, Term::Number(_))) {
        let nums: Vec<f64> = items
            .iter()
            .map(|t| match t {
                Term::Number(n) => *n,
                Term::Length(_) => 0.0,
            })
            .collect();
        return match (name.as_str(), nums.as_slice()) {
            ("min", _) => nums.iter().copied().reduce(min_of).map(Term::Number),
            ("max", _) => nums.iter().copied().reduce(max_of).map(Term::Number),
            ("clamp", [lo, mid, hi]) => Some(Term::Number(max_of(min_of(*mid, *hi), *lo))),
            _ => None,
        };
    }
    let lengths = items.into_iter().map(length).collect::<Option<Vec<_>>>()?;
    match name.as_str() {
        "min" => Some(Term::Length(CalcExpr::Min(lengths))),
        "max" => Some(Term::Length(CalcExpr::Max(lengths))),
        "clamp" => {
            let [lo, mid, hi]: [CalcExpr; 3] = lengths.try_into().ok()?;
            Some(Term::Length(CalcExpr::Clamp(Box::new([lo, mid, hi]))))
        }
        _ => None,
    }
}

fn atom(t: &Tok) -> Option<Term> {
    match t {
        Tok::Number(v) => Some(Term::Number(*v)),
        Tok::Ident(name) => math_constant(name).map(Term::Number),
        Tok::Dim(v, u) if u == "px" => Some(Term::Length(CalcExpr::Linear {
            px: f64::from(*v),
            percent: 0.0,
        })),
        Tok::Percent(v) => Some(Term::Length(CalcExpr::Linear {
            px: 0.0,
            percent: f64::from(*v),
        })),
        Tok::Paren(inner) => sum(&math_words(inner)?),
        Tok::Func(name, inner) => function(name, inner),
        _ => None,
    }
}

fn product(toks: &[&Tok]) -> Option<Term> {
    let mut acc = atom(toks.first()?)?;
    let mut i = 1;
    while i < toks.len() {
        let rhs = atom(toks.get(i + 1)?)?;
        acc = match (toks[i], acc, rhs) {
            (Tok::Delim('*'), Term::Number(a), Term::Number(b)) => Term::Number(a * b),
            (Tok::Delim('*'), Term::Length(e), Term::Number(n))
            | (Tok::Delim('*'), Term::Number(n), Term::Length(e)) => Term::Length(e.scale(n)),
            (Tok::Delim('/'), Term::Number(a), Term::Number(b)) if b != 0.0 => Term::Number(a / b),
            (Tok::Delim('/'), Term::Length(e), Term::Number(n)) if n != 0.0 => {
                Term::Length(e.scale(1.0 / n))
            }
            _ => return None,
        };
        i += 2;
    }
    Some(acc)
}

fn sum(toks: &[&Tok]) -> Option<Term> {
    let mut acc: Option<Term> = None;
    let mut sign = 1.0;
    let mut start = 0;
    let mut terms = 0;
    for i in 0..=toks.len() {
        let op = toks.get(i).and_then(|t| match t {
            Tok::Delim(c @ ('+' | '-')) => Some(*c),
            _ => None,
        });
        if i < toks.len() && op.is_none() {
            continue;
        }
        terms += 1;
        if terms > MAX_TERMS {
            return None;
        }
        let term = match product(&toks[start..i])? {
            Term::Number(n) => Term::Number(n * sign),
            Term::Length(e) => Term::Length(e.scale(sign)),
        };
        acc = Some(match (acc, term) {
            (None, t) => t,
            (Some(Term::Number(a)), Term::Number(b)) => Term::Number(a + b),
            (Some(Term::Length(a)), Term::Length(b)) => Term::Length(a.add(b)),
            (Some(a), b) => Term::Length(length(a)?.add(length(b)?)),
        });
        sign = if op == Some('-') { -1.0 } else { 1.0 };
        start = i + 1;
    }
    acc
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::token::parse_str;

    fn parse(s: &str) -> Option<CalcExpr> {
        match parse_str(s).as_slice() {
            [Tok::Func(name, inner)] => CalcExpr::parse(name, inner),
            _ => None,
        }
    }

    #[test]
    fn mixed_percent_and_pixels_resolve_against_the_basis() {
        let e = parse("calc(100% - 52px)").expect("calc");
        assert_eq!(e.eval(400.0), 348.0);
        assert_eq!(e.eval(0.0), -52.0);
        assert_eq!(parse("calc(50% - 8.5px)").expect("calc").eval(100.0), 41.5);
        assert_eq!(
            parse("calc((100% + 10px) / 2)").expect("calc").eval(90.0),
            50.0
        );
        assert_eq!(parse("calc(2 * 25% + 0px)").expect("calc").eval(80.0), 40.0);
    }

    #[test]
    fn min_max_and_clamp_pick_by_basis() {
        let e = parse("min(100%, 430px)").expect("min");
        assert_eq!(e.eval(300.0), 300.0);
        assert_eq!(e.eval(1000.0), 430.0);
        assert_eq!(parse("max(50%, 100px)").expect("max").eval(100.0), 100.0);
        let c = parse("clamp(100px, 50%, 300px)").expect("clamp");
        assert_eq!(c.eval(100.0), 100.0);
        assert_eq!(c.eval(400.0), 200.0);
        assert_eq!(c.eval(1000.0), 300.0);
        assert_eq!(
            parse("min(100% - 20px, calc(50% + 5px))")
                .expect("nested")
                .eval(100.0),
            55.0
        );
    }

    #[test]
    fn invalid_or_non_finite_expressions_are_rejected() {
        for bad in [
            "calc(1px * 2px)",
            "calc(1px / 0)",
            "calc(5)",
            "calc(1px +)",
            "calc()",
            "min()",
            "clamp(1px, 2px)",
            "calc(1px + 1deg)",
            "calc(10% / 0)",
            "calc(10px + 0)",
            "max(0, 10%)",
            "calc(0)",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn evaluation_never_returns_non_finite_values() {
        let e = parse("calc(100% * 1e30 + 100% * 1e30)").expect("calc");
        assert_eq!(e.eval(1e30), crate::style::value::MAX_PX);
        assert_eq!(e.eval(f32::NAN), 0.0);
    }

    #[test]
    fn constants_and_overflow_clamp_to_finite_lengths() {
        let max = crate::style::value::MAX_PX;
        for (src, want) in [
            ("calc(infinity * 1px)", max),
            ("calc(-infinity * 1px)", -max),
            ("calc(1e38px * 1e38)", max),
            ("calc(NaN * 1px)", 0.0),
            ("calc(100% + infinity * 1px)", max),
            ("calc(pi * 10px)", (std::f64::consts::PI * 10.0) as f32),
            ("calc(e * 1px)", std::f64::consts::E as f32),
            ("calc(1e8px - 9.5e7px + 0%)", 5.0e6),
            ("calc(min(1e8px, 2e8px) - 9.5e7px + 0%)", 5.0e6),
            (
                "calc(min(1px, 1%) * 100000 * 100000 / 100000 / 100000)",
                1.0,
            ),
            ("min(NaN * 1px, 5%)", 0.0),
            ("max(5%, NaN * 1px)", 0.0),
            ("clamp(1px, NaN * 1px + 1%, 10px)", 0.0),
            ("calc(min(NaN * 1px, 5%) + 10px)", 0.0),
            ("calc(max(1e38px * 10, 1%) - max(1e38px * 5, 1%))", max),
            ("calc(max(infinity * 1px, 100%) * 0 + 10px)", 0.0),
        ] {
            let e = parse(src).unwrap_or_else(|| panic!("{src}"));
            assert_eq!(e.eval(100.0), want, "{src}");
        }
        assert_eq!(parse("calc(NaN * 1px)"), parse("calc(NaN * 1px)"));
    }

    #[test]
    fn number_valued_functions_nest_inside_lengths() {
        for (src, want) in [
            ("calc(100% - 2 * max(1, 2) * 10px)", 960.0),
            ("calc(min(2, 3) * 10px + 10%)", 120.0),
            ("max(10px * clamp(1, 2, 3), 5%)", 50.0),
            ("calc(10% * calc(1 + 1))", 200.0),
        ] {
            let e = parse(src).unwrap_or_else(|| panic!("{src}"));
            assert_eq!(e.eval(1000.0), want, "{src}");
        }
        for bad in ["min(1, 2)", "clamp(1px, 2, 3px)", "max(1, 5%)"] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn long_product_chains_fold_without_deep_nesting() {
        let src = format!("calc(min(1px, 1%){})", " * 2 / 2".repeat(150_000));
        let e = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || parse(&src).map(|e| e.eval(400.0)))
            .expect("thread")
            .join()
            .expect("no overflow");
        assert_eq!(e, Some(1.0));
    }

    #[test]
    fn operators_need_whitespace_and_huge_literals_stay_finite() {
        for bad in [
            "calc(1px -(2px))",
            "calc(1px +(2px))",
            "calc((1px)-(2px))",
            "calc(- 1px)",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
        assert_eq!(parse("calc(1px - (2px))").expect("calc").eval(0.0), -1.0);
        assert_eq!(
            parse("calc(50% + 1e39px - 1e39px)")
                .expect("calc")
                .eval(400.0),
            200.0
        );
    }

    #[test]
    fn long_sums_are_refused() {
        let s = format!("calc({}1px)", "1px + ".repeat(100));
        assert!(parse(&s).is_none());
    }
}
