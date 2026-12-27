use crate::css::token::{Tok, comma_slices, math_words, split_commas, trim, words};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const TRANSPARENT: Rgba = Rgba::new(0.0, 0.0, 0.0, 0.0);
    pub const BLACK: Rgba = Rgba::new(0.0, 0.0, 0.0, 1.0);
    pub const WHITE: Rgba = Rgba::new(1.0, 1.0, 1.0, 1.0);

    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Rgba {
        Rgba { r, g, b, a }
    }

    pub fn from_u8(r: u8, g: u8, b: u8, a: u8) -> Rgba {
        Rgba::new(
            r as f32 / 255.0,
            g as f32 / 255.0,
            b as f32 / 255.0,
            a as f32 / 255.0,
        )
    }

    pub fn to_u8(self) -> [u8; 4] {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [c(self.r), c(self.g), c(self.b), c(self.a)]
    }

    pub fn with_alpha(self, a: f32) -> Rgba {
        Rgba { a, ..self }
    }

    pub fn is_transparent(self) -> bool {
        self.a <= 0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LenCtx<'a> {
    pub font_size: f32,
    pub root_font_size: f32,
    pub viewport_width: f32,
    pub inline_size: Option<f32>,
    pub container_read: Option<&'a std::cell::Cell<bool>>,
    pub viewport_height: f32,
    pub parent_font_weight: f32,
}

impl Default for LenCtx<'_> {
    fn default() -> Self {
        LenCtx {
            font_size: 16.0,
            root_font_size: 16.0,
            viewport_width: 1280.0,
            inline_size: None,
            container_read: None,
            viewport_height: 800.0,
            parent_font_weight: 400.0,
        }
    }
}

const MAX_VAR_DEPTH: usize = 32;
pub const MAX_VALUE_NESTING: usize = 128;

pub type CustomProps = HashMap<String, Vec<Tok>>;

pub fn has_var(toks: &[Tok]) -> bool {
    toks.iter().any(|t| match t {
        Tok::Func(name, inner) => name == "var" || has_var(inner),
        Tok::Paren(inner) | Tok::Square(inner) => has_var(inner),
        _ => false,
    })
}

pub fn substitute_vars(toks: &[Tok], props: &CustomProps) -> Option<Vec<Tok>> {
    substitute(toks, props, 0, 0)
}

fn substitute(toks: &[Tok], props: &CustomProps, depth: usize, nest: usize) -> Option<Vec<Tok>> {
    if depth > MAX_VAR_DEPTH || nest > MAX_VALUE_NESTING {
        return None;
    }
    let mut out = Vec::with_capacity(toks.len());
    for t in toks {
        match t {
            Tok::Func(name, inner) if name == "var" => {
                let mut parts = split_at_first_comma(inner);
                let name = match words(&parts.0).as_slice() {
                    [Tok::Ident(n)] if n.starts_with("--") => n.clone(),
                    _ => return None,
                };
                match props.get(&name) {
                    Some(value) if !value.is_empty() || parts.1.is_none() => {
                        out.extend(substitute(value, props, depth + 1, nest)?);
                    }
                    _ => {
                        let fallback = parts.1.take()?;
                        out.extend(substitute(&fallback, props, depth + 1, nest)?)
                    }
                }
            }
            Tok::Func(name, inner) => out.push(Tok::Func(
                name.clone(),
                substitute(inner, props, depth, nest + 1)?,
            )),
            Tok::Paren(inner) => out.push(Tok::Paren(substitute(inner, props, depth, nest + 1)?)),
            Tok::Square(inner) => out.push(Tok::Square(substitute(inner, props, depth, nest + 1)?)),
            other => out.push(other.clone()),
        }
    }
    Some(trim(out))
}

fn split_at_first_comma(toks: &[Tok]) -> (Vec<Tok>, Option<Vec<Tok>>) {
    match toks.iter().position(|t| matches!(t, Tok::Comma)) {
        Some(i) => (toks[..i].to_vec(), Some(trim(toks[i + 1..].to_vec()))),
        None => (toks.to_vec(), None),
    }
}

pub fn resolve_custom_props(props: &mut CustomProps) {
    let snapshot = props.clone();
    let mut invalid = Vec::new();
    for (name, value) in props.iter_mut() {
        if has_var(value) {
            match substitute(value, &snapshot, 0, 0) {
                Some(v) if !references(&v, name) => *value = v,
                _ => invalid.push(name.clone()),
            }
        }
    }
    for name in invalid {
        props.remove(&name);
    }
}

fn references(toks: &[Tok], name: &str) -> bool {
    toks.iter().any(|t| match t {
        Tok::Func(f, inner) if f == "var" => {
            words(inner)
                .first()
                .is_some_and(|w| matches!(w, Tok::Ident(n) if n == name))
                || references(inner, name)
        }
        Tok::Func(_, inner) | Tok::Paren(inner) | Tok::Square(inner) => references(inner, name),
        _ => false,
    })
}

pub fn unit_to_px(value: f32, unit: &str, ctx: &LenCtx) -> Option<f32> {
    Some(match unit {
        "px" => value,
        "rem" => value * ctx.root_font_size,
        "em" => value * ctx.font_size,
        "ex" => value * ctx.font_size * 0.5,
        "ch" => value * ctx.font_size * 0.5,
        "cqi" => {
            if let Some(read) = ctx.container_read {
                read.set(true);
            }
            value * ctx.inline_size.unwrap_or(ctx.viewport_width) / 100.0
        }
        "vw" | "svw" | "lvw" | "dvw" => value * ctx.viewport_width / 100.0,
        "vh" | "svh" | "lvh" | "dvh" => value * ctx.viewport_height / 100.0,
        "vmin" => value * ctx.viewport_width.min(ctx.viewport_height) / 100.0,
        "vmax" => value * ctx.viewport_width.max(ctx.viewport_height) / 100.0,
        "pt" => value * 96.0 / 72.0,
        "pc" => value * 16.0,
        "in" => value * 96.0,
        "cm" => value * 96.0 / 2.54,
        "mm" => value * 96.0 / 25.4,
        "q" => value * 96.0 / 101.6,
        _ => return None,
    })
}

pub const MAX_PX: f32 = 16_777_216.0;

pub fn finite_px(v: f32) -> f32 {
    finite_in(v, MAX_PX)
}

pub const MAX_PERCENT: f32 = 1.0e6;
pub const MAX_NUMBER: f32 = i32::MAX as f32;

pub fn finite_number(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-f64::from(f32::MAX), f64::from(f32::MAX))
    }
}

pub fn finite_in(v: f32, limit: f32) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-limit, limit)
    }
}

pub fn absolutize(toks: &[Tok], ctx: &LenCtx) -> Vec<Tok> {
    toks.iter().map(|t| absolutize_tok(t, ctx, false)).collect()
}

fn is_math_fn(name: &str) -> bool {
    matches!(name, "calc" | "min" | "max" | "clamp")
}

fn absolutize_tok(t: &Tok, ctx: &LenCtx, in_math: bool) -> Tok {
    match t {
        Tok::Dim(v, u) if in_math => match unit_to_px(*v, u, ctx) {
            Some(px) => Tok::Dim(px, "px".into()),
            None => t.clone(),
        },
        Tok::Dim(v, u) => match unit_to_px(*v, u, ctx) {
            Some(px) => Tok::Dim(finite_px(px), "px".into()),
            None => Tok::Dim(finite_in(*v, MAX_NUMBER), u.clone()),
        },
        Tok::Percent(v) if !in_math => Tok::Percent(finite_in(*v, MAX_PERCENT)),
        Tok::Number(v) if !in_math => Tok::Number(finite_number(*v)),
        Tok::Func(name, inner) if is_math_fn(name) => {
            let inner: Vec<Tok> = inner.iter().map(|t| absolutize_tok(t, ctx, true)).collect();
            match (!in_math).then(|| eval_math(name, &inner)).flatten() {
                Some(v) => v.to_finite_tok(),
                None => Tok::Func(name.clone(), inner),
            }
        }
        Tok::Func(name, inner) => Tok::Func(
            name.clone(),
            inner
                .iter()
                .map(|t| absolutize_tok(t, ctx, in_math))
                .collect(),
        ),
        Tok::Paren(inner) => Tok::Paren(
            inner
                .iter()
                .map(|t| absolutize_tok(t, ctx, in_math))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Num {
    Number(f64),
    Length(f64),
    Percent(f64),
}

impl Num {
    fn to_finite_tok(self) -> Tok {
        match self {
            Num::Number(v) => Tok::Number(finite_number(v)),
            Num::Length(v) => Tok::Dim(finite_px(v as f32), "px".into()),
            Num::Percent(v) => Tok::Percent(finite_in(v as f32, MAX_PERCENT)),
        }
    }

    fn same_kind(self, o: Num) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&o)
    }

    fn value(self) -> f64 {
        match self {
            Num::Number(v) | Num::Length(v) | Num::Percent(v) => v,
        }
    }

    fn with_value(self, v: f64) -> Num {
        match self {
            Num::Number(_) => Num::Number(v),
            Num::Length(_) => Num::Length(v),
            Num::Percent(_) => Num::Percent(v),
        }
    }
}

pub fn min_of(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

pub fn max_of(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

fn eval_math(name: &str, args: &[Tok]) -> Option<Num> {
    match name {
        "calc" => eval_sum(&math_words(args)?),
        "min" | "max" => {
            let values = comma_slices(args)
                .into_iter()
                .map(|p| math_words(p).and_then(|w| eval_sum(&w)))
                .collect::<Option<Vec<_>>>()?;
            let first = *values.first()?;
            if values.iter().any(|v| !v.same_kind(first)) {
                return None;
            }
            let pick = if name == "min" { min_of } else { max_of };
            let best = values.iter().map(|v| v.value()).reduce(pick)?;
            Some(first.with_value(best))
        }
        "clamp" => {
            let v = comma_slices(args)
                .into_iter()
                .map(|p| math_words(p).and_then(|w| eval_sum(&w)))
                .collect::<Option<Vec<_>>>()?;
            let [lo, mid, hi] = v.as_slice() else {
                return None;
            };
            if !lo.same_kind(*mid) || !mid.same_kind(*hi) {
                return None;
            }
            Some(mid.with_value(max_of(min_of(mid.value(), hi.value()), lo.value())))
        }
        _ => None,
    }
}

pub fn math_constant(name: &str) -> Option<f64> {
    match name.to_ascii_lowercase().as_str() {
        "pi" => Some(std::f64::consts::PI),
        "e" => Some(std::f64::consts::E),
        "infinity" => Some(f64::INFINITY),
        "-infinity" => Some(f64::NEG_INFINITY),
        "nan" => Some(f64::NAN),
        _ => None,
    }
}

fn eval_atom(t: &Tok) -> Option<Num> {
    match t {
        Tok::Number(v) => Some(Num::Number(*v)),
        Tok::Ident(name) => math_constant(name).map(Num::Number),
        Tok::Dim(v, u) if u == "px" => Some(Num::Length(f64::from(*v))),
        Tok::Percent(v) => Some(Num::Percent(f64::from(*v))),
        Tok::Paren(inner) => eval_sum(&math_words(inner)?),
        Tok::Func(name, inner) if is_math_fn(name) => eval_math(name, inner),
        _ => None,
    }
}

fn eval_product(toks: &[&Tok]) -> Option<Num> {
    let mut acc = eval_atom(toks.first()?)?;
    let mut i = 1;
    while i < toks.len() {
        let rhs = eval_atom(toks.get(i + 1)?)?;
        acc = match (toks[i], acc, rhs) {
            (Tok::Delim('*'), a, Num::Number(n)) => a.with_value(a.value() * n),
            (Tok::Delim('*'), Num::Number(n), b) => b.with_value(b.value() * n),
            (Tok::Delim('/'), a, Num::Number(n)) if n != 0.0 => a.with_value(a.value() / n),
            _ => return None,
        };
        i += 2;
    }
    Some(acc)
}

fn eval_sum(toks: &[&Tok]) -> Option<Num> {
    let mut terms: Vec<(f64, &[&Tok])> = Vec::new();
    let mut sign = 1.0;
    let mut start = 0;
    for (i, t) in toks.iter().enumerate() {
        if let Tok::Delim(c @ ('+' | '-')) = t {
            terms.push((sign, &toks[start..i]));
            sign = if *c == '+' { 1.0 } else { -1.0 };
            start = i + 1;
        }
    }
    terms.push((sign, &toks[start..]));
    let mut acc: Option<Num> = None;
    for (sign, term) in terms {
        let v = eval_product(term)?;
        let v = v.with_value(v.value() * sign);
        acc = Some(match acc {
            None => v,
            Some(a) if a.same_kind(v) => a.with_value(a.value() + v.value()),
            _ => return None,
        });
    }
    acc
}

pub fn length_px(tok: &Tok) -> Option<f32> {
    match tok {
        Tok::Dim(v, u) if u == "px" => Some(*v),
        Tok::Number(v) if *v == 0.0 => Some(0.0),
        _ => None,
    }
}

pub fn number(tok: &Tok) -> Option<f32> {
    match tok {
        Tok::Number(v) => Some(*v as f32),
        _ => None,
    }
}

pub fn parse_color(toks: &[Tok], current: Rgba) -> Option<Rgba> {
    match words(toks).as_slice() {
        [t] => color_token(t, current),
        _ => None,
    }
}

pub fn color_token(t: &Tok, current: Rgba) -> Option<Rgba> {
    match t {
        Tok::Hash(h) => parse_hex(h),
        Tok::Ident(name) => {
            let name = name.to_ascii_lowercase();
            match name.as_str() {
                "transparent" => Some(Rgba::TRANSPARENT),
                "currentcolor" => Some(current),
                _ => named_color(&name),
            }
        }
        Tok::Func(name, args) => match name.as_str() {
            "rgb" | "rgba" => parse_rgb(args),
            "hsl" | "hsla" => parse_hsl(args),
            "color-mix" => parse_color_mix(args, current),
            _ => None,
        },
        _ => None,
    }
}

fn parse_hex(h: &str) -> Option<Rgba> {
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |i: usize| u8::from_str_radix(&h[i..i + 1], 16).ok().map(|v| v * 17);
    let pair = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    match h.len() {
        3 => Some(Rgba::from_u8(digit(0)?, digit(1)?, digit(2)?, 255)),
        4 => Some(Rgba::from_u8(digit(0)?, digit(1)?, digit(2)?, digit(3)?)),
        6 => Some(Rgba::from_u8(pair(0)?, pair(2)?, pair(4)?, 255)),
        8 => Some(Rgba::from_u8(pair(0)?, pair(2)?, pair(4)?, pair(6)?)),
        _ => None,
    }
}

fn color_args(args: &[Tok]) -> Option<(Vec<Tok>, Option<Tok>)> {
    let parts = split_commas(args);
    if parts.len() > 1 {
        let mut vals: Vec<Tok> = Vec::new();
        for p in &parts {
            match words(p).as_slice() {
                [t] => vals.push((*t).clone()),
                _ => return None,
            }
        }
        let alpha = if vals.len() == 4 { vals.pop() } else { None };
        return (vals.len() == 3).then_some((vals, alpha));
    }
    let w: Vec<Tok> = words(args).into_iter().cloned().collect();
    match w.iter().position(|t| matches!(t, Tok::Delim('/'))) {
        Some(i) if w.len() == i + 2 && i == 3 => Some((w[..3].to_vec(), Some(w[i + 1].clone()))),
        None if w.len() == 3 => Some((w, None)),
        _ => None,
    }
}

fn alpha_value(t: &Option<Tok>) -> Option<f32> {
    match t {
        None => Some(1.0),
        Some(Tok::Number(v)) => Some((*v as f32).clamp(0.0, 1.0)),
        Some(Tok::Percent(v)) => Some((v / 100.0).clamp(0.0, 1.0)),
        _ => None,
    }
}

fn parse_rgb(args: &[Tok]) -> Option<Rgba> {
    let (vals, alpha) = color_args(args)?;
    let channel = |t: &Tok| -> Option<f32> {
        match t {
            Tok::Number(v) => Some((*v as f32 / 255.0).clamp(0.0, 1.0)),
            Tok::Percent(v) => Some((v / 100.0).clamp(0.0, 1.0)),
            _ => None,
        }
    };
    Some(Rgba::new(
        channel(&vals[0])?,
        channel(&vals[1])?,
        channel(&vals[2])?,
        alpha_value(&alpha)?,
    ))
}

fn parse_hsl(args: &[Tok]) -> Option<Rgba> {
    let (vals, alpha) = color_args(args)?;
    let hue = match &vals[0] {
        Tok::Number(v) => *v as f32,
        Tok::Dim(v, u) if u == "deg" => *v,
        Tok::Dim(v, u) if u == "turn" => v * 360.0,
        Tok::Dim(v, u) if u == "rad" => v.to_degrees(),
        _ => return None,
    };
    let pct = |t: &Tok| match t {
        Tok::Percent(v) => Some((v / 100.0).clamp(0.0, 1.0)),
        Tok::Number(v) => Some((*v as f32 / 100.0).clamp(0.0, 1.0)),
        _ => None,
    };
    let (s, l) = (pct(&vals[1])?, pct(&vals[2])?);
    let h = hue.rem_euclid(360.0) / 30.0;
    let a = s * l.min(1.0 - l);
    let f = |n: f32| {
        let k = (n + h) % 12.0;
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    Some(Rgba::new(f(0.0), f(8.0), f(4.0), alpha_value(&alpha)?))
}

fn parse_color_mix(args: &[Tok], current: Rgba) -> Option<Rgba> {
    let parts = split_commas(args);
    let [space, a, b] = parts.as_slice() else {
        return None;
    };
    match words(space).as_slice() {
        [Tok::Ident(i), Tok::Ident(s)] if i == "in" && s == "srgb" => {}
        _ => return None,
    }
    let item = |p: &Vec<Tok>| -> Option<(Rgba, Option<f32>)> {
        let w = words(p);
        let (color, pct) = match w.as_slice() {
            [c] => (*c, None),
            [c, Tok::Percent(v)] | [Tok::Percent(v), c] => (*c, Some(*v)),
            _ => return None,
        };
        Some((color_token(color, current)?, pct))
    };
    let (c1, p1) = item(a)?;
    let (c2, p2) = item(b)?;
    let (p1, p2) = match (p1, p2) {
        (None, None) => (50.0, 50.0),
        (Some(p), None) => (p, 100.0 - p),
        (None, Some(p)) => (100.0 - p, p),
        (Some(x), Some(y)) => (x, y),
    };
    if !(0.0..=100.0).contains(&p1) || !(0.0..=100.0).contains(&p2) {
        return None;
    }
    let sum = p1 + p2;
    if sum <= 0.0 {
        return None;
    }
    let (w1, w2) = (p1 / sum, p2 / sum);
    let alpha = c1.a * w1 + c2.a * w2;
    let mix = |x: f32, y: f32| {
        if alpha <= 0.0 {
            0.0
        } else {
            (x * c1.a * w1 + y * c2.a * w2) / alpha
        }
    };
    let scale = if sum < 100.0 { sum / 100.0 } else { 1.0 };
    Some(Rgba::new(
        mix(c1.r, c2.r),
        mix(c1.g, c2.g),
        mix(c1.b, c2.b),
        alpha * scale,
    ))
}

fn named_color(name: &str) -> Option<Rgba> {
    let hex = NAMED_COLORS
        .binary_search_by(|(n, _)| n.cmp(&name))
        .ok()
        .map(|i| NAMED_COLORS[i].1)?;
    Some(Rgba::from_u8(
        (hex >> 16) as u8,
        (hex >> 8) as u8,
        hex as u8,
        255,
    ))
}

const NAMED_COLORS: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff),
    ("antiquewhite", 0xfaebd7),
    ("aqua", 0x00ffff),
    ("aquamarine", 0x7fffd4),
    ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc),
    ("bisque", 0xffe4c4),
    ("black", 0x000000),
    ("blanchedalmond", 0xffebcd),
    ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2),
    ("brown", 0xa52a2a),
    ("burlywood", 0xdeb887),
    ("cadetblue", 0x5f9ea0),
    ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e),
    ("coral", 0xff7f50),
    ("cornflowerblue", 0x6495ed),
    ("cornsilk", 0xfff8dc),
    ("crimson", 0xdc143c),
    ("cyan", 0x00ffff),
    ("darkblue", 0x00008b),
    ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b),
    ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xa9a9a9),
    ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b),
    ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00),
    ("darkorchid", 0x9932cc),
    ("darkred", 0x8b0000),
    ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f),
    ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1),
    ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493),
    ("deepskyblue", 0x00bfff),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222),
    ("floralwhite", 0xfffaf0),
    ("forestgreen", 0x228b22),
    ("fuchsia", 0xff00ff),
    ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff),
    ("gold", 0xffd700),
    ("goldenrod", 0xdaa520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xadff2f),
    ("grey", 0x808080),
    ("honeydew", 0xf0fff0),
    ("hotpink", 0xff69b4),
    ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082),
    ("ivory", 0xfffff0),
    ("khaki", 0xf0e68c),
    ("lavender", 0xe6e6fa),
    ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00),
    ("lemonchiffon", 0xfffacd),
    ("lightblue", 0xadd8e6),
    ("lightcoral", 0xf08080),
    ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2),
    ("lightgray", 0xd3d3d3),
    ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3),
    ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a),
    ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de),
    ("lightyellow", 0xffffe0),
    ("lime", 0x00ff00),
    ("limegreen", 0x32cd32),
    ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd),
    ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db),
    ("mediumseagreen", 0x3cb371),
    ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a),
    ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xf5fffa),
    ("mistyrose", 0xffe4e1),
    ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead),
    ("navy", 0x000080),
    ("oldlace", 0xfdf5e6),
    ("olive", 0x808000),
    ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500),
    ("orangered", 0xff4500),
    ("orchid", 0xda70d6),
    ("palegoldenrod", 0xeee8aa),
    ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee),
    ("palevioletred", 0xdb7093),
    ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9),
    ("peru", 0xcd853f),
    ("pink", 0xffc0cb),
    ("plum", 0xdda0dd),
    ("powderblue", 0xb0e0e6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xff0000),
    ("rosybrown", 0xbc8f8f),
    ("royalblue", 0x4169e1),
    ("saddlebrown", 0x8b4513),
    ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460),
    ("seagreen", 0x2e8b57),
    ("seashell", 0xfff5ee),
    ("sienna", 0xa0522d),
    ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb),
    ("slateblue", 0x6a5acd),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f),
    ("steelblue", 0x4682b4),
    ("tan", 0xd2b48c),
    ("teal", 0x008080),
    ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347),
    ("turquoise", 0x40e0d0),
    ("violet", 0xee82ee),
    ("wheat", 0xf5deb3),
    ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00),
    ("yellowgreen", 0x9acd32),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::token::parse_str;

    fn close(a: Rgba, b: Rgba) -> bool {
        (a.r - b.r).abs() < 0.002
            && (a.g - b.g).abs() < 0.002
            && (a.b - b.b).abs() < 0.002
            && (a.a - b.a).abs() < 0.002
    }

    fn color(css: &str) -> Option<Rgba> {
        parse_color(&parse_str(css), Rgba::BLACK)
    }

    #[test]
    fn named_colors_are_sorted_for_binary_search() {
        assert!(NAMED_COLORS.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(NAMED_COLORS.len(), 148);
    }

    #[test]
    fn colour_syntaxes() {
        assert_eq!(color("#fff"), Some(Rgba::WHITE));
        assert_eq!(color("#00000080").map(|c| c.to_u8()), Some([0, 0, 0, 128]));
        assert_eq!(
            color("rgba(0, 0, 0, .24)").map(|c| c.to_u8()),
            Some([0, 0, 0, 61])
        );
        assert_eq!(
            color("rgb(255 0 0 / 50%)").map(|c| c.to_u8()),
            Some([255, 0, 0, 128])
        );
        assert_eq!(
            color("hsl(120 100% 25%)").map(|c| c.to_u8()),
            Some([0, 128, 0, 255])
        );
        assert_eq!(
            color("RebeccaPurple").map(|c| c.to_u8()),
            Some([102, 51, 153, 255])
        );
        assert_eq!(
            parse_color(&parse_str("currentColor"), Rgba::WHITE),
            Some(Rgba::WHITE)
        );
        for bad in [
            "#ggg",
            "#12345",
            "rgb(1, 2)",
            "rgb(1 2 3 4)",
            "nosuchcolor",
            "red blue",
        ] {
            assert_eq!(color(bad), None, "{bad}");
        }
    }

    #[test]
    fn color_mix_in_srgb_follows_the_spec() {
        let mixed = color("color-mix(in srgb, red, blue)");
        assert!(close(
            mixed.unwrap_or_default(),
            Rgba::new(0.5, 0.0, 0.5, 1.0)
        ));
        let faded = color("color-mix(in srgb, #ff0000 24%, transparent)");
        assert!(
            close(faded.unwrap_or_default(), Rgba::new(1.0, 0.0, 0.0, 0.24)),
            "{faded:?}"
        );
        let scaled = color("color-mix(in srgb, red 20%, blue 30%)");
        assert!(
            close(scaled.unwrap_or_default(), Rgba::new(0.4, 0.0, 0.6, 0.5)),
            "{scaled:?}"
        );
        assert_eq!(color("color-mix(in oklch, red, blue)"), None);
    }

    #[test]
    fn var_substitution_uses_fallbacks_and_rejects_missing() {
        let mut props = CustomProps::new();
        props.insert("--a".into(), parse_str("4px"));
        props.insert("--b".into(), parse_str("var(--a) 2px"));
        props.insert("--empty".into(), Vec::new());
        resolve_custom_props(&mut props);
        assert_eq!(
            substitute_vars(&parse_str("var(--b)"), &props),
            Some(parse_str("4px 2px"))
        );
        assert_eq!(
            substitute_vars(&parse_str("var(--nope, 1px)"), &props),
            Some(parse_str("1px"))
        );
        assert_eq!(
            substitute_vars(&parse_str("var(--nope, var(--a))"), &props),
            Some(parse_str("4px"))
        );
        assert_eq!(substitute_vars(&parse_str("var(--nope)"), &props), None);
        assert_eq!(
            substitute_vars(&parse_str("var(--empty, 3px)"), &props),
            Some(parse_str("3px"))
        );
        assert_eq!(
            substitute_vars(&parse_str("calc(var(--a) * 2)"), &props),
            Some(parse_str("calc(4px * 2)"))
        );
    }

    #[test]
    fn cyclic_custom_properties_become_invalid() {
        let mut props = CustomProps::new();
        props.insert("--a".into(), parse_str("var(--b)"));
        props.insert("--b".into(), parse_str("var(--a)"));
        props.insert("--self".into(), parse_str("var(--self, 1px)"));
        resolve_custom_props(&mut props);
        assert_eq!(substitute_vars(&parse_str("var(--a)"), &props), None);
        assert_eq!(substitute_vars(&parse_str("var(--self)"), &props), None);
    }

    #[test]
    fn units_and_math_resolve_to_pixels() {
        let ctx = LenCtx {
            font_size: 20.0,
            ..LenCtx::default()
        };
        let a = |css: &str| absolutize(&parse_str(css), &ctx);
        assert_eq!(a("1rem 2em"), parse_str("16px 40px"));
        assert_eq!(a("calc(8px * 3)"), parse_str("24px"));
        assert_eq!(a("calc(1rem + 4px - 2px)"), parse_str("18px"));
        assert_eq!(a("calc(4px * -1)"), parse_str("-4px"));
        assert_eq!(a("calc((2px + 3px) * 2)"), parse_str("10px"));
        assert_eq!(a("calc(24px / 2)"), parse_str("12px"));
        assert_eq!(a("min(10px, 4px)"), parse_str("4px"));
        assert_eq!(a("max(0, 1fr)"), parse_str("max(0, 1fr)"));
        assert_eq!(a("clamp(4px, 20px, 12px)"), parse_str("12px"));
        assert_eq!(a("calc(100% - 52px)"), parse_str("calc(100% - 52px)"));
        assert_eq!(a("calc(10px / 0)"), parse_str("calc(10px / 0)"));
        assert_eq!(a("calc(2px * 3px)"), parse_str("calc(2px * 3px)"));
        assert_eq!(a("calc(100dvh - 36px)"), parse_str("764px"));
    }
}
