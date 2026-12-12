use super::{Rect, TextMeasure};
use crate::dom::NodeId;
use crate::style::computed::ComputedStyle;
use crate::text::GlyphRun;

#[derive(Clone, Debug)]
pub enum InlineItem<'a> {
    Open {
        node: NodeId,
        style: &'a ComputedStyle,
    },
    Close,
    Text {
        node: NodeId,
        text: &'a str,
        style: &'a ComputedStyle,
    },
    Atom {
        node: NodeId,
        width: f32,
        height: f32,
        baseline: Option<f32>,
    },
    Space {
        node: NodeId,
        width: f32,
    },
}

pub struct InlineInput<'a> {
    pub root: &'a ComputedStyle,
    pub items: Vec<InlineItem<'a>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InlinePiece {
    pub rect: Option<Rect>,
    pub runs: Vec<GlyphRun>,
    pub lines: Vec<(usize, Rect)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InlineOutput {
    pub width: f32,
    pub height: f32,
    pub first_baseline: Option<f32>,
    pub pieces: Vec<InlinePiece>,
    pub atoms: Vec<Option<Rect>>,
}

impl InlineInput<'_> {
    pub fn fallback<M: TextMeasure + ?Sized>(
        &self,
        measure: &mut M,
        max_width: Option<f32>,
    ) -> InlineOutput {
        let strut = self.root.line_height_px();
        let mut out = InlineOutput {
            pieces: vec![InlinePiece::default(); self.items.len()],
            ..InlineOutput::default()
        };
        let mut x = 0.0f32;
        let mut y = 0.0f32;
        let mut line = strut;
        let mut placed: Vec<(usize, f32, f32, f32)> = Vec::new();
        let limit = max_width.unwrap_or(f32::INFINITY);
        let finish = |placed: &mut Vec<(usize, f32, f32, f32)>,
                      y: f32,
                      line: f32,
                      out: &mut InlineOutput| {
            for (i, px, w, h) in placed.drain(..) {
                out.pieces[i].rect = Some(Rect {
                    x: px,
                    y: y + (line - h).max(0.0),
                    width: w,
                    height: h,
                });
            }
        };
        for (i, item) in self.items.iter().enumerate() {
            let (w, h) = match item {
                InlineItem::Text { text, style, .. } => {
                    let (w, _) = measure.measure(text, style, None);
                    (w, style.line_height_px())
                }
                InlineItem::Atom { width, height, .. } => (*width, *height),
                InlineItem::Space { width, .. } => (*width, 0.0),
                InlineItem::Open { .. } | InlineItem::Close => continue,
            };
            if x > 0.0 && x + w > limit {
                finish(&mut placed, y, line, &mut out);
                out.width = out.width.max(x);
                y += line;
                x = 0.0;
                line = strut;
            }
            placed.push((i, x, w, h));
            x += w;
            line = line.max(h);
        }
        finish(&mut placed, y, line, &mut out);
        out.width = out.width.max(x);
        out.height = y + line;
        out.first_baseline = Some(strut);
        out
    }
}
