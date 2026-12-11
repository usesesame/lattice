use crate::style::computed::{ComputedStyle, Shadow};
use crate::style::value::Rgba;
use taffy::style::{Dimension, ExpandedDimension};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Prop {
    Color,
    BackgroundColor,
    BorderTopColor,
    BorderRightColor,
    BorderBottomColor,
    BorderLeftColor,
    OutlineColor,
    CaretColor,
    BoxShadow,
    Opacity,
    Width,
    Height,
    Visibility,
    Transform,
}

pub const ALL: [Prop; 14] = [
    Prop::Color,
    Prop::BackgroundColor,
    Prop::BorderTopColor,
    Prop::BorderRightColor,
    Prop::BorderBottomColor,
    Prop::BorderLeftColor,
    Prop::OutlineColor,
    Prop::CaretColor,
    Prop::BoxShadow,
    Prop::Opacity,
    Prop::Width,
    Prop::Height,
    Prop::Visibility,
    Prop::Transform,
];

impl Prop {
    pub fn from_name(name: &str) -> Option<Prop> {
        Some(match name {
            "transform" => Prop::Transform,
            "color" => Prop::Color,
            "background-color" => Prop::BackgroundColor,
            "border-top-color" => Prop::BorderTopColor,
            "border-right-color" => Prop::BorderRightColor,
            "border-bottom-color" => Prop::BorderBottomColor,
            "border-left-color" => Prop::BorderLeftColor,
            "outline-color" => Prop::OutlineColor,
            "caret-color" => Prop::CaretColor,
            "box-shadow" => Prop::BoxShadow,
            "opacity" => Prop::Opacity,
            "width" => Prop::Width,
            "height" => Prop::Height,
            "visibility" => Prop::Visibility,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Prop::Transform => "transform",
            Prop::Color => "color",
            Prop::BackgroundColor => "background-color",
            Prop::BorderTopColor => "border-top-color",
            Prop::BorderRightColor => "border-right-color",
            Prop::BorderBottomColor => "border-bottom-color",
            Prop::BorderLeftColor => "border-left-color",
            Prop::OutlineColor => "outline-color",
            Prop::CaretColor => "caret-color",
            Prop::BoxShadow => "box-shadow",
            Prop::Opacity => "opacity",
            Prop::Width => "width",
            Prop::Height => "height",
            Prop::Visibility => "visibility",
        }
    }

    pub fn expand(name: &str) -> Vec<Prop> {
        match name {
            "all" => ALL.to_vec(),
            "border-color" | "border" => vec![
                Prop::BorderTopColor,
                Prop::BorderRightColor,
                Prop::BorderBottomColor,
                Prop::BorderLeftColor,
            ],
            "border-top" => vec![Prop::BorderTopColor],
            "border-right" => vec![Prop::BorderRightColor],
            "border-bottom" => vec![Prop::BorderBottomColor],
            "border-left" => vec![Prop::BorderLeftColor],
            "background" => vec![Prop::BackgroundColor],
            "outline" => vec![Prop::OutlineColor],
            other => Prop::from_name(other).into_iter().collect(),
        }
    }

    pub fn affects_layout(self) -> bool {
        matches!(self, Prop::Width | Prop::Height)
    }

    pub fn inherited(self) -> bool {
        matches!(self, Prop::Color | Prop::CaretColor | Prop::Visibility)
    }

    pub fn bit(self) -> u16 {
        1 << (self as u16)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Color(Rgba),
    Current,
    Auto,
    Shadows(Vec<Shadow>),
    Number(f32),
    Size(Dimension),
    Visible(bool),
    Transform(crate::transform::Transform),
}

pub fn read(style: &ComputedStyle, prop: Prop) -> Value {
    let color = |c: Option<Rgba>| c.map_or(Value::Current, Value::Color);
    match prop {
        Prop::Color => Value::Color(style.color),
        Prop::BackgroundColor => Value::Color(style.background_color),
        Prop::BorderTopColor => color(style.border_colors[0]),
        Prop::BorderRightColor => color(style.border_colors[1]),
        Prop::BorderBottomColor => color(style.border_colors[2]),
        Prop::BorderLeftColor => color(style.border_colors[3]),
        Prop::OutlineColor => color(style.outline_color),
        Prop::CaretColor => style.caret_color.map_or(Value::Auto, Value::Color),
        Prop::BoxShadow => Value::Shadows(style.box_shadow.clone()),
        Prop::Opacity => Value::Number(style.opacity),
        Prop::Width => Value::Size(style.layout.size.width),
        Prop::Height => Value::Size(style.layout.size.height),
        Prop::Transform => Value::Transform(style.transform.clone()),
        Prop::Visibility => Value::Visible(style.visible),
    }
}

pub fn write(style: &mut ComputedStyle, prop: Prop, value: &Value) {
    let color = |v: &Value| match v {
        Value::Color(c) => Some(*c),
        _ => None,
    };
    match (prop, value) {
        (Prop::Color, Value::Color(c)) => style.color = *c,
        (Prop::BackgroundColor, Value::Color(c)) => style.background_color = *c,
        (Prop::BorderTopColor, v) => style.border_colors[0] = color(v),
        (Prop::BorderRightColor, v) => style.border_colors[1] = color(v),
        (Prop::BorderBottomColor, v) => style.border_colors[2] = color(v),
        (Prop::BorderLeftColor, v) => style.border_colors[3] = color(v),
        (Prop::OutlineColor, v) => style.outline_color = color(v),
        (Prop::CaretColor, v) => style.caret_color = color(v),
        (Prop::BoxShadow, Value::Shadows(s)) => style.box_shadow = s.clone(),
        (Prop::Opacity, Value::Number(n)) => style.opacity = *n,
        (Prop::Width, Value::Size(d)) => style.layout.size.width = *d,
        (Prop::Height, Value::Size(d)) => style.layout.size.height = *d,
        (Prop::Transform, Value::Transform(t)) => style.transform = t.clone(),
        (Prop::Visibility, Value::Visible(v)) => style.visible = *v,
        _ => {}
    }
}

pub fn resolve(value: Value, style: &ComputedStyle) -> Value {
    match value {
        Value::Current | Value::Auto => Value::Color(style.color),
        Value::Shadows(list) => Value::Shadows(
            list.into_iter()
                .map(|s| Shadow {
                    color: Some(s.color.unwrap_or(style.color)),
                    ..s
                })
                .collect(),
        ),
        other => other,
    }
}

fn mix(a: f32, b: f32, p: f64) -> f32 {
    let v = f64::from(a) + (f64::from(b) - f64::from(a)) * p;
    if v.is_finite() {
        v.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32
    } else {
        b
    }
}

fn mix_color(a: Rgba, b: Rgba, p: f64) -> Rgba {
    let alpha = mix(a.a, b.a, p).clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return Rgba::TRANSPARENT;
    }
    let channel = |x: f32, y: f32| (mix(x * a.a, y * b.a, p) / alpha).clamp(0.0, 1.0);
    Rgba::new(
        channel(a.r, b.r),
        channel(a.g, b.g),
        channel(a.b, b.b),
        alpha,
    )
}

fn blank(inset: bool) -> Shadow {
    Shadow {
        inset,
        x: 0.0,
        y: 0.0,
        blur: 0.0,
        spread: 0.0,
        color: Some(Rgba::TRANSPARENT),
    }
}

fn mix_shadows(a: &[Shadow], b: &[Shadow], p: f64) -> Option<Vec<Shadow>> {
    let n = a.len().max(b.len());
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let x = a.get(i).copied();
        let y = b.get(i).copied();
        let (x, y) = match (x, y) {
            (Some(x), Some(y)) => (x, y),
            (Some(x), None) => (x, blank(x.inset)),
            (None, Some(y)) => (blank(y.inset), y),
            (None, None) => break,
        };
        if x.inset != y.inset {
            return None;
        }
        let transparent = Rgba::TRANSPARENT;
        out.push(Shadow {
            inset: x.inset,
            x: mix(x.x, y.x, p),
            y: mix(x.y, y.y, p),
            blur: mix(x.blur, y.blur, p).max(0.0),
            spread: mix(x.spread, y.spread, p),
            color: Some(mix_color(
                x.color.unwrap_or(transparent),
                y.color.unwrap_or(transparent),
                p,
            )),
        });
    }
    Some(out)
}

fn mix_size(a: Dimension, b: Dimension, p: f64) -> Option<Dimension> {
    match (a.expand(), b.expand()) {
        (ExpandedDimension::Length(x), ExpandedDimension::Length(y)) => {
            Some(Dimension::length(mix(x, y, p).max(0.0)))
        }
        (ExpandedDimension::Percent(x), ExpandedDimension::Percent(y)) => {
            Some(Dimension::percent(mix(x, y, p).max(0.0)))
        }
        _ => None,
    }
}

pub fn interpolable(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Transform(_), Value::Transform(_)) => true,
        (Value::Color(_), Value::Color(_)) | (Value::Number(_), Value::Number(_)) => true,
        (Value::Visible(x), Value::Visible(y)) => x | y,
        (Value::Shadows(x), Value::Shadows(y)) => mix_shadows(x, y, 0.5).is_some(),
        (Value::Size(x), Value::Size(y)) => mix_size(*x, *y, 0.5).is_some(),
        _ => false,
    }
}

pub fn interpolate(a: &Value, b: &Value, p: f64) -> Value {
    let p = if p.is_finite() { p } else { 1.0 };
    let discrete = || if p < 0.5 { a.clone() } else { b.clone() };
    match (a, b) {
        (Value::Transform(x), Value::Transform(y)) => Value::Transform(x.interpolate(y, p)),
        (Value::Color(x), Value::Color(y)) => Value::Color(mix_color(*x, *y, p)),
        (Value::Number(x), Value::Number(y)) => Value::Number(mix(*x, *y, p).clamp(0.0, 1.0)),
        (Value::Visible(x), Value::Visible(y)) if x | y => Value::Visible(if p <= 0.0 {
            *x
        } else if p >= 1.0 {
            *y
        } else {
            true
        }),
        (Value::Shadows(x), Value::Shadows(y)) => {
            mix_shadows(x, y, p).map_or_else(discrete, Value::Shadows)
        }
        (Value::Size(x), Value::Size(y)) => mix_size(*x, *y, p).map_or_else(discrete, Value::Size),
        _ => discrete(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_mix_premultiplied() {
        let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
        let clear_blue = Rgba::new(0.0, 0.0, 1.0, 0.0);
        let Value::Color(c) = interpolate(&Value::Color(red), &Value::Color(clear_blue), 0.5)
        else {
            panic!()
        };
        assert_eq!((c.r, c.g, c.b, c.a), (1.0, 0.0, 0.0, 0.5));
        let Value::Color(c) = interpolate(&Value::Color(red), &Value::Color(Rgba::WHITE), 3.0)
        else {
            panic!()
        };
        assert!([c.r, c.g, c.b, c.a].iter().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn visibility_is_visible_strictly_inside_the_interval() {
        let (v, h) = (Value::Visible(true), Value::Visible(false));
        assert_eq!(interpolate(&v, &h, 0.0), v);
        assert_eq!(interpolate(&v, &h, 0.99), v);
        assert_eq!(interpolate(&v, &h, 1.0), h);
        assert_eq!(interpolate(&h, &v, 0.01), v);
        assert_eq!(interpolate(&h, &v, 0.0), h);
        assert!(!interpolable(&h, &h));
    }

    #[test]
    fn sizes_need_the_same_kind_and_stay_positive() {
        let a = Value::Size(Dimension::length(10.0));
        let b = Value::Size(Dimension::length(30.0));
        assert_eq!(
            interpolate(&a, &b, 0.5),
            Value::Size(Dimension::length(20.0))
        );
        assert_eq!(
            interpolate(&a, &b, -2.0),
            Value::Size(Dimension::length(0.0))
        );
        let pct = Value::Size(Dimension::percent(0.5));
        let auto = Value::Size(Dimension::auto());
        assert!(!interpolable(&a, &pct));
        assert!(!interpolable(&a, &auto));
        assert_eq!(interpolate(&a, &auto, 0.4), a);
        assert_eq!(interpolate(&a, &auto, 0.6), auto);
    }

    #[test]
    fn shadow_lists_pad_and_refuse_mixed_inset() {
        let s = |inset, x| Shadow {
            inset,
            x,
            y: 0.0,
            blur: 4.0,
            spread: 0.0,
            color: Some(Rgba::BLACK),
        };
        let one = Value::Shadows(vec![s(false, 4.0)]);
        let none = Value::Shadows(vec![]);
        let Value::Shadows(mid) = interpolate(&one, &none, 0.5) else {
            panic!()
        };
        assert_eq!(mid.len(), 1);
        assert_eq!(mid[0].x, 2.0);
        assert_eq!(mid[0].color.map(|c| c.a), Some(0.5));
        let inset = Value::Shadows(vec![s(true, 4.0)]);
        assert!(!interpolable(&one, &inset));
        assert!(interpolable(&one, &none));
    }

    #[test]
    fn opacity_is_clamped_and_never_nan() {
        let a = Value::Number(0.0);
        let b = Value::Number(1.0);
        assert_eq!(interpolate(&a, &b, 1.7), Value::Number(1.0));
        assert_eq!(interpolate(&a, &b, f64::NAN), Value::Number(1.0));
    }

    #[test]
    fn current_colour_resolves_against_the_element() {
        let mut style = ComputedStyle {
            color: Rgba::new(0.0, 1.0, 0.0, 1.0),
            ..ComputedStyle::default()
        };
        assert_eq!(read(&style, Prop::BorderTopColor), Value::Current);
        assert_eq!(
            resolve(read(&style, Prop::BorderTopColor), &style),
            Value::Color(style.color)
        );
        write(&mut style, Prop::BorderTopColor, &Value::Color(Rgba::WHITE));
        assert_eq!(style.border_colors[0], Some(Rgba::WHITE));
        write(&mut style, Prop::BorderTopColor, &Value::Current);
        assert_eq!(style.border_colors[0], None);
    }
}
