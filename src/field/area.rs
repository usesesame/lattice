use crate::{
    dom::NodeId,
    layout::{Rect, TextMeasure},
    paint::FieldPaint,
    style::computed::ComputedStyle,
};
use std::ops::Range;

pub(crate) type Areas = std::collections::HashMap<NodeId, Box<Area>>;

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Area {
    pub rows: Vec<Range<usize>>,
    pub active: usize,
    pub first: usize,
    pub count: usize,
    pub line: f32,
    pub nowrap: bool,
    pub upstream: bool,
    pub manual: bool,
    remainder: f32,
    cached: Option<(crate::text::Key, u64, f32, bool)>,
}

impl Area {
    pub fn layout(
        &mut self,
        paint: &FieldPaint,
        content: Rect,
        style: &ComputedStyle,
        measure: &mut dyn TextMeasure,
    ) {
        self.line = style.line_height_px().max(1.);
        self.count = (content.height / self.line).floor().max(1.) as usize;
        let key = (!paint.placeholder && paint.underline.is_none()).then(|| {
            (
                crate::text::Key::new("", style),
                measure.generation(),
                content.width,
                self.nowrap,
            )
        });
        if key.is_none() || self.cached != key {
            self.wrap(&paint.text, content.width, style, measure);
            self.cached = key;
        }
        let caret = paint
            .caret
            .or_else(|| paint.underline.map(|u| u.0))
            .unwrap_or(0);
        self.active = self.index(caret, self.upstream && paint.underline.is_none());
        self.first = self.first.min(self.max_first());
        if (!self.manual && paint.caret.is_some()) || paint.underline.is_some() {
            self.first = self
                .first
                .clamp((self.active + 1).saturating_sub(self.count), self.active);
        }
    }

    pub fn invalidate(&mut self) {
        self.cached = None;
        self.reveal();
    }

    fn wrap(
        &mut self,
        text: &str,
        limit: f32,
        style: &ComputedStyle,
        measure: &mut dyn TextMeasure,
    ) {
        self.rows.clear();
        let mut start = 0;
        for paragraph in text.split('\n') {
            let end = start + paragraph.len();
            if !self.nowrap && !paragraph.is_empty() {
                let bounds = super::boundaries(paragraph);
                let widths = measure.grapheme_widths(paragraph, style, &bounds);
                let mut from = 0;
                let mut space = 0;
                let mut width = 0.;
                let mut after_space = 0.;
                for (i, pair) in bounds.windows(2).enumerate() {
                    let advance = widths.get(i).copied().unwrap_or_default().max(0.);
                    if i > from && width + advance > limit {
                        if space > from {
                            self.rows.push(start + bounds[from]..start + bounds[space]);
                            from = space;
                            width = after_space;
                        }
                        if i > from && width + advance > limit {
                            self.rows.push(start + bounds[from]..start + pair[0]);
                            from = i;
                            width = 0.;
                        }
                    }
                    width += advance;
                    after_space += advance;
                    if paragraph[pair[0]..pair[1]].starts_with([' ', '\t']) {
                        space = i + 1;
                        after_space = 0.;
                    }
                }
                self.rows.push(start + bounds[from]..end);
            } else {
                self.rows.push(start..end);
            }
            start = end + 1;
        }
    }

    pub fn index(&self, at: usize, upstream: bool) -> usize {
        let row = self
            .rows
            .partition_point(|r| r.start <= at)
            .saturating_sub(1);
        if upstream && row > 0 && self.rows[row - 1].end == at {
            row - 1
        } else {
            row
        }
    }

    fn max_first(&self) -> usize {
        self.rows.len().saturating_sub(self.count)
    }

    pub fn scroll(&mut self, dy: f32) -> bool {
        if !dy.is_finite()
            || dy == 0.
            || self.line <= 0.
            || (dy < 0. && self.first == 0)
            || (dy > 0. && self.first >= self.max_first())
        {
            self.remainder = 0.;
            return false;
        }
        self.remainder += dy;
        let steps = (self.remainder / self.line).trunc();
        self.remainder %= self.line;
        self.first = self
            .first
            .saturating_add_signed(steps as isize)
            .min(self.max_first());
        self.manual = true;
        true
    }

    pub fn reveal(&mut self) {
        self.manual = false;
        self.remainder = 0.;
    }
}

pub(crate) fn nearest(
    text: &str,
    x: f32,
    style: &ComputedStyle,
    measure: &mut dyn TextMeasure,
) -> usize {
    let stops = super::boundaries(text);
    let xs = measure.caret_xs(text, style, &stops);
    xs.iter()
        .zip(stops)
        .min_by(|a, b| (a.0 - x).abs().total_cmp(&(b.0 - x).abs()))
        .map_or(0, |(_, at)| at)
}
