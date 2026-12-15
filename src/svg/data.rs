use super::{
    Drawing, Graphic, LineCap, LineJoin, MAX_PATH_BYTES, MAX_STROKE_WIDTH, Shape, ShapePaint,
    StrokePaint, ViewBox, viewport_map,
};
use crate::css::token::Tok;
use crate::layout::Rect;
use crate::style::value::{Rgba, color_token};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    graphic: Arc<Graphic>,
    paint: ShapePaint,
}

impl Image {
    pub(crate) fn drawing(&self, rect: Rect) -> Option<Drawing> {
        Some(Drawing {
            graphic: self.graphic.clone(),
            map: viewport_map(self.graphic.view_box(), self.graphic.fitting(), rect)?,
            paints: vec![self.paint],
        })
    }

    pub(crate) fn parse(url: &str) -> Option<Self> {
        let data = url.strip_prefix("data:image/svg+xml,")?;
        if data.len() > 3 * (MAX_PATH_BYTES + 1024) {
            return None;
        }
        let mut bytes = data.bytes();
        let mut xml = String::new();
        while let Some(mut b) = bytes.next() {
            if b == b'%' {
                let hi = char::from(bytes.next()?).to_digit(16)?;
                let lo = char::from(bytes.next()?).to_digit(16)?;
                b = (hi * 16 + lo) as u8;
            }
            if !(b.is_ascii_graphic() || b.is_ascii_whitespace()) || b == b'&' {
                return None;
            }
            xml.push(char::from(b));
        }
        let mut rest = xml.trim();
        let mut root = element(&mut rest, "<svg", ">")?;
        if root
            .remove("xmlns")
            .is_some_and(|s| s != "http://www.w3.org/2000/svg")
        {
            return None;
        }
        let mut dims = root
            .remove("viewBox")?
            .split_ascii_whitespace()
            .map(|n| n.parse().ok());
        let view = ViewBox::new(dims.next()??, dims.next()??, dims.next()??, dims.next()??).ok()?;
        if dims.next().is_some() || !root.is_empty() {
            return None;
        }
        let mut path = element(&mut rest, "<path", "/>")?;
        if rest != "</svg>" {
            return None;
        }
        let shape = Shape::path(path.remove("d")?).ok()?;
        let fill = ink(path.remove("fill").unwrap_or("black"))?;
        let stroke = ink(path.remove("stroke").unwrap_or("none"))?;
        let width: f32 = path.remove("stroke-width").unwrap_or("1").parse().ok()?;
        if !(0.0..=MAX_STROKE_WIDTH).contains(&width) {
            return None;
        }
        let cap = match path.remove("stroke-linecap").unwrap_or("butt") {
            "butt" => LineCap::Butt,
            "round" => LineCap::Round,
            "square" => LineCap::Square,
            _ => return None,
        };
        let join = match path.remove("stroke-linejoin").unwrap_or("miter") {
            "miter" => LineJoin::Miter,
            "round" => LineJoin::Round,
            "bevel" => LineJoin::Bevel,
            _ => return None,
        };
        if !path.is_empty() {
            return None;
        }
        Some(Self {
            graphic: Arc::new(Graphic::new(view).with(shape).ok()?),
            paint: ShapePaint {
                fill,
                stroke: stroke.filter(|_| width > 0.).map(|color| StrokePaint {
                    color,
                    width,
                    cap,
                    join,
                }),
            },
        })
    }
}

fn ink(value: &str) -> Option<Option<Rgba>> {
    if value == "none" {
        return Some(None);
    }
    let tok = match value.strip_prefix('#') {
        Some(hex) if hex.bytes().all(|b| b.is_ascii_hexdigit()) => Tok::Hash(hex.into()),
        None if value.bytes().all(|b| b.is_ascii_alphabetic()) => Tok::Ident(value.into()),
        _ => return None,
    };
    Some(Some(color_token(&tok, Rgba::BLACK)?))
}

fn element<'a>(input: &mut &'a str, tag: &str, end: &str) -> Option<BTreeMap<&'a str, &'a str>> {
    let mut rest = input.strip_prefix(tag)?;
    let mut attrs = BTreeMap::new();
    loop {
        let trimmed = rest.trim_start();
        if let Some(tail) = trimmed.strip_prefix(end) {
            *input = tail.trim_start();
            return Some(attrs);
        }
        if trimmed.len() == rest.len() || attrs.len() >= 8 {
            return None;
        }
        let (key, value) = trimmed.split_once('=')?;
        let value = value.trim_start();
        let quote = value.chars().next()?;
        if !matches!(quote, '\'' | '"') {
            return None;
        }
        let (value, tail) = value[1..].split_once(quote)?;
        if value.contains('<') || attrs.insert(key.trim_end(), value).is_some() {
            return None;
        }
        rest = tail;
    }
}
