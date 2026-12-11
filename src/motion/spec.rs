use super::timing::{EASE, Easing};
use crate::css::token::{Tok, words};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub enum TransitionProperty {
    All,
    None,
    Name(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Iterations {
    Count(f64),
    Infinite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Normal,
    Reverse,
    Alternate,
    AlternateReverse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    None,
    Forwards,
    Backwards,
    Both,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MotionStyle {
    pub transition_property: Rc<[TransitionProperty]>,
    pub transition_duration: Rc<[f64]>,
    pub transition_timing: Rc<[Easing]>,
    pub transition_delay: Rc<[f64]>,
    pub animation_name: Rc<[Option<String>]>,
    pub animation_duration: Rc<[f64]>,
    pub animation_timing: Rc<[Easing]>,
    pub animation_delay: Rc<[f64]>,
    pub animation_iterations: Rc<[Iterations]>,
    pub animation_direction: Rc<[Direction]>,
    pub animation_fill: Rc<[Fill]>,
    pub animation_paused: Rc<[bool]>,
}

impl Default for MotionStyle {
    fn default() -> Self {
        MotionStyle {
            transition_property: Rc::new([TransitionProperty::All]),
            transition_duration: Rc::new([0.0]),
            transition_timing: Rc::new([EASE]),
            transition_delay: Rc::new([0.0]),
            animation_name: Rc::new([None]),
            animation_duration: Rc::new([0.0]),
            animation_timing: Rc::new([EASE]),
            animation_delay: Rc::new([0.0]),
            animation_iterations: Rc::new([Iterations::Count(1.0)]),
            animation_direction: Rc::new([Direction::Normal]),
            animation_fill: Rc::new([Fill::None]),
            animation_paused: Rc::new([false]),
        }
    }
}

pub const TRANSITION_LONGHANDS: [&str; 4] = [
    "transition-property",
    "transition-duration",
    "transition-timing-function",
    "transition-delay",
];

pub const ANIMATION_LONGHANDS: [&str; 8] = [
    "animation-name",
    "animation-duration",
    "animation-timing-function",
    "animation-delay",
    "animation-iteration-count",
    "animation-direction",
    "animation-fill-mode",
    "animation-play-state",
];

pub fn is_longhand(name: &str) -> bool {
    TRANSITION_LONGHANDS.contains(&name) || ANIMATION_LONGHANDS.contains(&name)
}

fn items(toks: &[Tok]) -> Vec<Vec<&Tok>> {
    toks.split(|t| matches!(t, Tok::Comma)).map(words).collect()
}

fn list<T>(toks: &[Tok], one: impl Fn(&[&Tok]) -> Option<T>) -> Option<Rc<[T]>> {
    let mut out = Vec::new();
    for item in items(toks) {
        out.push(one(&item)?);
    }
    Some(out.into())
}

pub fn time(t: &Tok) -> Option<f64> {
    let Tok::Dim(v, unit) = t else {
        return None;
    };
    let v = f64::from(*v);
    let secs = match unit.as_str() {
        "s" => v,
        "ms" => v / 1000.0,
        _ => return None,
    };
    secs.is_finite().then_some(secs)
}

fn duration(t: &Tok) -> Option<f64> {
    time(t).filter(|v| *v >= 0.0)
}

fn reserved(name: &str) -> bool {
    matches!(
        name,
        "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "default"
    )
}

fn property(item: &[&Tok]) -> Option<TransitionProperty> {
    match item {
        [Tok::Ident(n)] => {
            let n = n.to_ascii_lowercase();
            match n.as_str() {
                "all" => Some(TransitionProperty::All),
                "none" => Some(TransitionProperty::None),
                n if reserved(n) => None,
                n => Some(TransitionProperty::Name(n.to_string())),
            }
        }
        _ => None,
    }
}

fn easing(item: &[&Tok]) -> Option<Easing> {
    match item {
        [t] => Easing::parse(std::slice::from_ref(*t)),
        _ => None,
    }
}

fn iterations(t: &Tok) -> Option<Iterations> {
    match t {
        Tok::Ident(k) if k.eq_ignore_ascii_case("infinite") => Some(Iterations::Infinite),
        Tok::Number(v) if v.is_finite() && *v >= 0.0 => Some(Iterations::Count(*v)),
        _ => None,
    }
}

fn direction(k: &str) -> Option<Direction> {
    Some(match k {
        "normal" => Direction::Normal,
        "reverse" => Direction::Reverse,
        "alternate" => Direction::Alternate,
        "alternate-reverse" => Direction::AlternateReverse,
        _ => return None,
    })
}

fn fill(k: &str) -> Option<Fill> {
    Some(match k {
        "none" => Fill::None,
        "forwards" => Fill::Forwards,
        "backwards" => Fill::Backwards,
        "both" => Fill::Both,
        _ => return None,
    })
}

fn play(k: &str) -> Option<bool> {
    match k {
        "running" => Some(false),
        "paused" => Some(true),
        _ => None,
    }
}

fn name(t: &Tok) -> Option<Option<String>> {
    match t {
        Tok::Ident(n) if n.eq_ignore_ascii_case("none") => Some(None),
        Tok::Ident(n) if reserved(&n.to_ascii_lowercase()) => None,
        Tok::Ident(n) => Some(Some(n.clone())),
        Tok::Str(s) => Some(Some(s.clone())),
        _ => None,
    }
}

fn ident(item: &[&Tok]) -> Option<String> {
    match item {
        [Tok::Ident(k)] => Some(k.to_ascii_lowercase()),
        _ => None,
    }
}

fn one<'a>(item: &[&'a Tok]) -> Option<&'a Tok> {
    match item {
        [t] => Some(*t),
        _ => None,
    }
}

pub fn set(style: &mut MotionStyle, long: &str, toks: &[Tok]) -> bool {
    let done = match long {
        "transition-property" => list(toks, property)
            .filter(|l| l.len() == 1 || !l.contains(&TransitionProperty::None))
            .map(|v| style.transition_property = v),
        "transition-duration" => {
            list(toks, |i| one(i).and_then(duration)).map(|v| style.transition_duration = v)
        }
        "transition-timing-function" => list(toks, easing).map(|v| style.transition_timing = v),
        "transition-delay" => {
            list(toks, |i| one(i).and_then(time)).map(|v| style.transition_delay = v)
        }
        "animation-name" => list(toks, |i| one(i).and_then(name)).map(|v| style.animation_name = v),
        "animation-duration" => {
            list(toks, |i| one(i).and_then(duration)).map(|v| style.animation_duration = v)
        }
        "animation-timing-function" => list(toks, easing).map(|v| style.animation_timing = v),
        "animation-delay" => {
            list(toks, |i| one(i).and_then(time)).map(|v| style.animation_delay = v)
        }
        "animation-iteration-count" => {
            list(toks, |i| one(i).and_then(iterations)).map(|v| style.animation_iterations = v)
        }
        "animation-direction" => list(toks, |i| ident(i).as_deref().and_then(direction))
            .map(|v| style.animation_direction = v),
        "animation-fill-mode" => {
            list(toks, |i| ident(i).as_deref().and_then(fill)).map(|v| style.animation_fill = v)
        }
        "animation-play-state" => {
            list(toks, |i| ident(i).as_deref().and_then(play)).map(|v| style.animation_paused = v)
        }
        _ => None,
    };
    done.is_some()
}

pub fn transfer(dst: &mut MotionStyle, src: &MotionStyle, long: &str) -> bool {
    match long {
        "transition-property" => dst.transition_property = src.transition_property.clone(),
        "transition-duration" => dst.transition_duration = src.transition_duration.clone(),
        "transition-timing-function" => dst.transition_timing = src.transition_timing.clone(),
        "transition-delay" => dst.transition_delay = src.transition_delay.clone(),
        "animation-name" => dst.animation_name = src.animation_name.clone(),
        "animation-duration" => dst.animation_duration = src.animation_duration.clone(),
        "animation-timing-function" => dst.animation_timing = src.animation_timing.clone(),
        "animation-delay" => dst.animation_delay = src.animation_delay.clone(),
        "animation-iteration-count" => dst.animation_iterations = src.animation_iterations.clone(),
        "animation-direction" => dst.animation_direction = src.animation_direction.clone(),
        "animation-fill-mode" => dst.animation_fill = src.animation_fill.clone(),
        "animation-play-state" => dst.animation_paused = src.animation_paused.clone(),
        _ => return false,
    }
    true
}

fn join(parts: Vec<Vec<Tok>>) -> Vec<Tok> {
    let mut out = Vec::new();
    for (i, p) in parts.into_iter().enumerate() {
        if i > 0 {
            out.push(Tok::Comma);
        }
        out.extend(p);
    }
    out
}

fn is_time(t: &Tok) -> bool {
    time(t).is_some()
}

fn is_easing(t: &Tok) -> bool {
    Easing::parse(std::slice::from_ref(t)).is_some()
}

pub fn expand_transition(toks: &[Tok]) -> Option<Vec<Vec<Tok>>> {
    let all = items(toks);
    let mut out: [Vec<Vec<Tok>>; 4] = Default::default();
    let count = all.len();
    for item in all {
        let (mut prop, mut times, mut ease) = (None, Vec::new(), None);
        for t in item {
            if is_time(t) && times.len() < 2 {
                times.push(t.clone());
            } else if ease.is_none() && is_easing(t) {
                ease = Some(t.clone());
            } else if prop.is_none() && matches!(t, Tok::Ident(_)) {
                let p = property(&[t])?;
                if p == TransitionProperty::None && count > 1 {
                    return None;
                }
                prop = Some(t.clone());
            } else {
                return None;
            }
        }
        if times.first().is_some_and(|d| duration(d).is_none()) {
            return None;
        }
        let mut times = times.into_iter();
        out[0].push(vec![prop.unwrap_or(Tok::Ident("all".into()))]);
        out[1].push(vec![times.next().unwrap_or(Tok::Dim(0.0, "s".into()))]);
        out[2].push(vec![ease.unwrap_or(Tok::Ident("ease".into()))]);
        out[3].push(vec![times.next().unwrap_or(Tok::Dim(0.0, "s".into()))]);
    }
    Some(out.into_iter().map(join).collect())
}

pub fn expand_animation(toks: &[Tok]) -> Option<Vec<Vec<Tok>>> {
    let mut out: [Vec<Vec<Tok>>; 8] = Default::default();
    for item in items(toks) {
        let mut slots: [Option<Tok>; 8] = Default::default();
        let mut times = Vec::new();
        for t in item {
            let key = match t {
                Tok::Ident(k) => Some(k.to_ascii_lowercase()),
                _ => None,
            };
            let k = key.as_deref().unwrap_or("");
            let slot = if is_time(t) && times.len() < 2 {
                times.push(t.clone());
                continue;
            } else if slots[2].is_none() && is_easing(t) {
                2
            } else if slots[4].is_none() && iterations(t).is_some() {
                4
            } else if slots[5].is_none() && direction(k).is_some() {
                5
            } else if slots[6].is_none() && fill(k).is_some() {
                6
            } else if slots[7].is_none() && play(k).is_some() {
                7
            } else if slots[0].is_none() && name(t).is_some() {
                0
            } else {
                return None;
            };
            slots[slot] = Some(t.clone());
        }
        if times.first().is_some_and(|d| duration(d).is_none()) {
            return None;
        }
        let mut times = times.into_iter();
        slots[1] = times.next();
        slots[3] = times.next();
        let defaults = [
            Tok::Ident("none".into()),
            Tok::Dim(0.0, "s".into()),
            Tok::Ident("ease".into()),
            Tok::Dim(0.0, "s".into()),
            Tok::Number(1.0),
            Tok::Ident("normal".into()),
            Tok::Ident("none".into()),
            Tok::Ident("running".into()),
        ];
        for (i, (slot, default)) in slots.into_iter().zip(defaults).enumerate() {
            out[i].push(vec![slot.unwrap_or(default)]);
        }
    }
    Some(out.into_iter().map(join).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::token::parse_str;
    use crate::motion::timing::Jump;

    fn apply(pairs: &[(&str, Vec<Tok>)]) -> Option<MotionStyle> {
        let mut m = MotionStyle::default();
        for (long, toks) in pairs {
            if !set(&mut m, long, toks) {
                return None;
            }
        }
        Some(m)
    }

    fn shorthand(name: &str, css: &str) -> Option<MotionStyle> {
        let toks = parse_str(css);
        let parts = match name {
            "transition" => expand_transition(&toks)?,
            _ => expand_animation(&toks)?,
        };
        let names: &[&str] = if name == "transition" {
            &TRANSITION_LONGHANDS
        } else {
            &ANIMATION_LONGHANDS
        };
        let pairs: Vec<(&str, Vec<Tok>)> = names.iter().copied().zip(parts).collect();
        apply(&pairs)
    }

    #[test]
    fn the_transition_shorthand_fills_each_longhand() {
        let m = shorthand(
            "transition",
            "opacity .1s ease, transform .12s ease-in, visibility 0s linear .12s",
        )
        .unwrap();
        assert_eq!(
            &*m.transition_property,
            &[
                TransitionProperty::Name("opacity".into()),
                TransitionProperty::Name("transform".into()),
                TransitionProperty::Name("visibility".into())
            ]
        );
        assert_eq!(
            &*m.transition_duration,
            &[0.1f32 as f64, 0.12f32 as f64, 0.0]
        );
        assert_eq!(&*m.transition_delay, &[0.0, 0.0, 0.12f32 as f64]);
        assert_eq!(m.transition_timing[2], Easing::Linear);
        let bare = shorthand("transition", "250ms").unwrap();
        assert_eq!(&*bare.transition_property, &[TransitionProperty::All]);
        assert_eq!(bare.transition_timing[0], EASE);
    }

    #[test]
    fn invalid_transitions_are_refused() {
        for bad in [
            "opacity -1s",
            "opacity 1s 2s 3s",
            "opacity width 1s",
            "none, opacity 1s",
            "opacity 1",
            "opacity 1s steps(0)",
            "inherit 1s",
        ] {
            assert!(shorthand("transition", bad).is_none(), "{bad}");
        }
        assert!(shorthand("transition", "none").is_some());
        assert!(shorthand("transition", "opacity 1s -2s").is_some());
    }

    #[test]
    fn the_animation_shorthand_sorts_keywords_before_the_name() {
        let m = shorthand(
            "animation",
            "spinner-turn .7s linear infinite, toast-in .22s cubic-bezier(.22, 1, .36, 1) both",
        )
        .unwrap();
        assert_eq!(
            &*m.animation_name,
            &[Some("spinner-turn".into()), Some("toast-in".into())]
        );
        assert_eq!(m.animation_iterations[0], Iterations::Infinite);
        assert_eq!(m.animation_fill[1], Fill::Both);
        assert_eq!(m.animation_timing[0], Easing::Linear);
        let tricky =
            shorthand("animation", "reverse 1s steps(2, start) paused 3 forwards").unwrap();
        assert_eq!(&*tricky.animation_name, &[None]);
        assert_eq!(tricky.animation_direction[0], Direction::Reverse);
        assert!(tricky.animation_paused[0]);
        assert_eq!(tricky.animation_iterations[0], Iterations::Count(3.0));
        assert_eq!(tricky.animation_timing[0], Easing::Steps(2, Jump::Start));
        let named = shorthand("animation", "both forwards 1s").unwrap();
        assert_eq!(&*named.animation_name, &[Some("forwards".into())]);
        assert!(shorthand("animation", "a 1s, b -1s").is_none());
        assert!(shorthand("animation", "a b").is_none());
    }

    #[test]
    fn longhands_validate_their_lists() {
        let p = |s: &str| parse_str(s);
        assert!(apply(&[("animation-iteration-count", p("-1"))]).is_none());
        assert!(apply(&[("animation-iteration-count", p("infinite, 1e300, 0.5"))]).is_some());
        assert!(apply(&[("animation-duration", p("1s, -1ms"))]).is_none());
        assert!(apply(&[("transition-delay", p("-2s, 3ms"))]).is_some());
        assert!(apply(&[("animation-name", p("\"quoted\", none, x"))]).is_some());
        assert!(apply(&[("animation-name", p("inherit, x"))]).is_none());
        assert!(apply(&[("transition-property", p("all, none"))]).is_none());
        assert!(apply(&[("transition-duration", p("0"))]).is_none());
        assert!(apply(&[("animation-play-state", p("paused, running"))]).is_some());
    }
}
