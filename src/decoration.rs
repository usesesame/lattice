use crate::layout::Rect;
use crate::paint::Item;
use crate::style::computed::{
    ComputedStyle, Decoration, LINE_THROUGH, OVERLINE, Thickness, UNDERLINE,
};
use crate::text::GlyphRun;

pub(crate) const STRIKE_HEIGHT_EM: f32 = 0.2695;

pub(crate) struct Lines<'a> {
    pub origin: (f32, f32),
    pub runs: &'a [GlyphRun],
    pub lines: &'a [Rect],
    pub right: Option<f32>,
}

pub(crate) fn auto_thickness(size: f32) -> f32 {
    whole(size / 16.0)
}

fn whole(v: f32) -> f32 {
    if v.is_finite() {
        (v - 1e-3).ceil().max(1.0)
    } else {
        1.0
    }
}

pub(crate) fn thickness(t: Thickness, size: f32, from_font: Option<f32>) -> f32 {
    match t {
        Thickness::Auto => auto_thickness(size),
        Thickness::Px(v) => whole(v),
        Thickness::FromFont => from_font.map_or_else(|| auto_thickness(size), whole),
    }
}

fn baseline(runs: &[GlyphRun], line: Rect) -> Option<(&GlyphRun, f32)> {
    runs.iter().find_map(|run| {
        run.glyphs
            .iter()
            .find(|g| g.y >= line.y - 0.5 && g.y <= line.y + line.height + 0.5)
            .map(|g| (run, g.y))
    })
}

fn on_line(runs: &[GlyphRun], y: f32) -> Vec<GlyphRun> {
    runs.iter()
        .filter_map(|run| {
            let glyphs: Vec<_> = run
                .glyphs
                .iter()
                .filter(|g| (g.y - y).abs() < 0.01)
                .cloned()
                .collect();
            (!glyphs.is_empty()).then(|| GlyphRun {
                glyphs,
                ..run.clone()
            })
        })
        .collect()
}

pub(crate) fn rows(
    d: &Decoration,
    line: u8,
    s: &ComputedStyle,
    base: f32,
    ascent: f32,
    from_font: Option<f32>,
) -> (f32, f32) {
    let size = s.font_size;
    let t = thickness(d.thickness, size, from_font);
    let snapped = base.round();
    let top = match line {
        UNDERLINE => snapped + s.underline_offset.map_or(1.0, f32::round),
        OVERLINE => snapped - ascent.round() + auto_thickness(size) - t,
        _ => (base - STRIKE_HEIGHT_EM * size - t / 2.0).round(),
    };
    (top, t)
}

pub(crate) fn items(s: &ComputedStyle, text: &Lines<'_>) -> (Vec<Item>, Vec<Item>) {
    let mut under = Vec::new();
    let mut through = Vec::new();
    if s.decorations.is_empty() {
        return (under, through);
    }
    let (ox, oy) = text.origin;
    for line in text.lines {
        let Some((run, y)) = baseline(text.runs, *line) else {
            continue;
        };
        let x0 = ox + line.x;
        let x1 = text
            .right
            .map_or(x0 + line.width, |r| r.min(x0 + line.width));
        if !x0.is_finite() || !x1.is_finite() || x1 <= x0 {
            continue;
        }
        let metrics = crate::glyph::line_metrics(run);
        let ascent = metrics.as_ref().map_or(s.font_size, |m| m.ascent);
        let from_font = metrics.as_ref().and_then(|m| m.underline);
        let mut ink = None;
        for d in &s.decorations {
            for line in [UNDERLINE, OVERLINE, LINE_THROUGH] {
                if d.lines & line == 0 {
                    continue;
                }
                let (top, height) = rows(d, line, s, oy + y, ascent, from_font);
                let rect = Rect {
                    x: x0,
                    y: top,
                    width: x1 - x0,
                    height,
                };
                if line == LINE_THROUGH {
                    through.push(Item::Decoration {
                        rect,
                        color: d.color,
                        ink: None,
                    });
                } else {
                    let ink = ink
                        .get_or_insert_with(|| Box::new((ox, oy, on_line(text.runs, y))))
                        .clone();
                    under.push(Item::Decoration {
                        rect,
                        color: d.color,
                        ink: Some(ink),
                    });
                }
            }
        }
    }
    (under, through)
}

pub(crate) fn segments(rect: Rect, mut gaps: Vec<(f32, f32)>) -> Vec<Rect> {
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut at = rect.x;
    let end = rect.x + rect.width;
    for (a, b) in gaps {
        if a > at {
            out.push(Rect {
                x: at,
                width: a.min(end) - at,
                ..rect
            });
        }
        at = at.max(b);
        if at >= end {
            break;
        }
    }
    if end > at {
        out.push(Rect {
            x: at,
            width: end - at,
            ..rect
        });
    }
    out.retain(|r| r.width > 0.0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thickness_rounds_up_to_whole_pixels_like_webkitgtk() {
        for (size, want) in [
            (12.0, 1.0),
            (13.0, 1.0),
            (15.0, 1.0),
            (16.0, 1.0),
            (18.0, 2.0),
            (24.0, 2.0),
        ] {
            assert_eq!(auto_thickness(size), want, "{size}");
        }
        for (px, want) in [
            (0.5, 1.0),
            (1.0, 1.0),
            (1.3, 2.0),
            (1.5, 2.0),
            (2.0, 2.0),
            (3.0, 3.0),
        ] {
            assert_eq!(thickness(Thickness::Px(px), 13.0, None), want, "{px}");
        }
        let post = 156.0 / 2048.0;
        assert_eq!(thickness(Thickness::FromFont, 13.0, Some(post * 13.0)), 1.0);
        assert_eq!(thickness(Thickness::FromFont, 15.0, Some(post * 15.0)), 2.0);
        assert_eq!(thickness(Thickness::Px(f32::NAN), 13.0, None), 1.0);
    }

    #[test]
    fn gaps_cut_the_line_into_the_pieces_between_them() {
        let r = Rect {
            x: 0.0,
            y: 10.0,
            width: 20.0,
            height: 1.0,
        };
        let pieces = segments(r, vec![(12.0, 14.0), (3.0, 5.0), (4.0, 6.0), (19.0, 30.0)]);
        let xs: Vec<(f32, f32)> = pieces.iter().map(|p| (p.x, p.x + p.width)).collect();
        assert_eq!(xs, vec![(0.0, 3.0), (6.0, 12.0), (14.0, 19.0)]);
        assert_eq!(segments(r, vec![(-5.0, 25.0)]), vec![]);
        assert_eq!(segments(r, vec![]), vec![r]);
    }
}
