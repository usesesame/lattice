pub mod css;
pub mod damage;
mod decoration;
pub mod dom;
pub mod field;
pub mod glyph;
pub mod layout;
pub mod motion;
pub mod paint;
pub mod platform;
pub mod png;
pub mod raster;
pub mod scroll;
pub mod secret;
pub mod style;
pub mod svg;
pub mod text;
pub mod transform;
pub mod ui;
pub mod view;
pub mod visibility;

pub use accesskit;

use dom::Document;
use layout::{LayoutError, LayoutResult, TextMeasure};
use paint::DisplayList;
use style::cascade::{StyleResult, Stylist};

pub struct Frame {
    pub styles: StyleResult,
    pub layout: LayoutResult,
    pub display_list: DisplayList,
    pub warnings: Vec<String>,
    pub layout_reused: bool,
    relevance_pending: bool,
    visibility: visibility::Visibility,
    viewport: (f32, f32),
    content_version: u64,
    measure_generation: u64,
}

pub fn render(
    doc: &Document,
    stylist: &Stylist,
    viewport: (f32, f32),
    measure: &mut dyn TextMeasure,
) -> Result<Frame, LayoutError> {
    render_scrolled(
        doc,
        stylist,
        viewport,
        measure,
        &mut scroll::Offsets::default(),
    )
}

pub fn render_scrolled(
    doc: &Document,
    stylist: &Stylist,
    viewport: (f32, f32),
    measure: &mut dyn TextMeasure,
    offsets: &mut scroll::Offsets,
) -> Result<Frame, LayoutError> {
    let generation = measure.generation();
    finish(
        doc,
        stylist.compute(doc),
        (None, visibility::Visibility::default(), Vec::new()),
        viewport,
        (measure, generation),
        offsets,
        &mut std::collections::HashMap::new(),
    )
}

pub fn rerender(
    previous: Frame,
    doc: &Document,
    stylist: &Stylist,
    viewport: (f32, f32),
    measure: &mut dyn TextMeasure,
) -> Result<Frame, LayoutError> {
    rerender_scrolled(
        previous,
        doc,
        stylist,
        viewport,
        measure,
        &mut scroll::Offsets::default(),
    )
}

pub fn rerender_scrolled(
    previous: Frame,
    doc: &Document,
    stylist: &Stylist,
    viewport: (f32, f32),
    measure: &mut dyn TextMeasure,
    offsets: &mut scroll::Offsets,
) -> Result<Frame, LayoutError> {
    render_live(
        Some(previous),
        doc,
        stylist,
        viewport,
        measure,
        offsets,
        &mut std::collections::HashMap::new(),
    )
}

pub fn render_live(
    previous: Option<Frame>,
    doc: &Document,
    stylist: &Stylist,
    viewport: (f32, f32),
    measure: &mut dyn TextMeasure,
    offsets: &mut scroll::Offsets,
    live: &mut std::collections::HashMap<dom::NodeId, field::Live>,
) -> Result<Frame, LayoutError> {
    render_styled(
        previous,
        doc,
        stylist.compute(doc),
        viewport,
        measure,
        offsets,
        live,
    )
}

pub fn render_styled(
    previous: Option<Frame>,
    doc: &Document,
    styles: StyleResult,
    viewport: (f32, f32),
    measure: &mut dyn TextMeasure,
    offsets: &mut scroll::Offsets,
    live: &mut std::collections::HashMap<dom::NodeId, field::Live>,
) -> Result<Frame, LayoutError> {
    let generation = measure.generation();
    let Some(previous) = previous else {
        return finish(
            doc,
            styles,
            (None, visibility::Visibility::default(), Vec::new()),
            viewport,
            (measure, generation),
            offsets,
            live,
        );
    };
    let reusable = previous.viewport == viewport
        && previous.content_version == doc.content_version()
        && previous.measure_generation == generation
        && previous.styles.styles.len() == styles.styles.len()
        && previous
            .styles
            .styles
            .iter()
            .zip(&styles.styles)
            .all(|(a, b)| match (a, b) {
                (Some(a), Some(b)) => {
                    std::rc::Rc::ptr_eq(&a.style, &b.style) || a.style.same_layout(&b.style)
                }
                (None, None) => true,
                _ => false,
            });
    let anchors = scroll::anchors(doc, &previous.styles, &previous.layout, offsets);
    let kept = reusable.then_some(previous.layout);
    finish(
        doc,
        styles,
        (kept, previous.visibility, anchors),
        viewport,
        (measure, generation),
        offsets,
        live,
    )
}

fn finish(
    doc: &Document,
    styles: StyleResult,
    (kept, mut visibility, mut anchors): (
        Option<LayoutResult>,
        visibility::Visibility,
        Vec<scroll::Anchor>,
    ),
    viewport: (f32, f32),
    (measure, measure_generation): (&mut dyn TextMeasure, u64),
    offsets: &mut scroll::Offsets,
    live: &mut std::collections::HashMap<dom::NodeId, field::Live>,
) -> Result<Frame, LayoutError> {
    let gated = styles
        .styles
        .iter()
        .flatten()
        .any(|s| s.style.content_visibility != style::computed::ContentVisibility::Visible);
    if !gated {
        visibility = visibility::Visibility::default();
    }
    let mut skips = if gated {
        visibility.skips(doc, &styles)
    } else {
        std::collections::HashMap::new()
    };
    let mut layout_reused = false;
    let mut layout = match kept {
        Some(l) if l.skipped == skips => {
            layout_reused = true;
            l
        }
        _ => layout::layout_skipping(doc, &styles, viewport, measure, &skips)?,
    };
    scroll::apply(&mut layout, &styles, offsets);
    scroll::hold(doc, &styles, &mut layout, offsets, &mut anchors);
    let mut relevance_pending = false;
    for pass in 1..=visibility::MAX_PASSES {
        if !gated {
            break;
        }
        visibility.observe(doc, &styles, &layout, viewport, &skips);
        let next = visibility.skips(doc, &styles);
        if next == skips {
            break;
        }
        skips = next;
        layout = layout::layout_skipping(doc, &styles, viewport, measure, &skips)?;
        layout_reused = false;
        scroll::apply(&mut layout, &styles, offsets);
        scroll::hold(doc, &styles, &mut layout, offsets, &mut anchors);
        relevance_pending = pass == visibility::MAX_PASSES;
    }
    let relevance_pending = visibility.settle(relevance_pending);
    let fields = field_paints(doc, &layout, live);
    let (display_list, scrolls) = paint::paint_with_fields(&styles, &layout, measure, &fields);
    for (node, scroll) in scrolls {
        if let Some(l) = live.get_mut(&node) {
            l.scroll = scroll;
        }
    }
    let mut warnings: Vec<String> = styles.warnings.iter().cloned().collect();
    warnings.extend(layout.warnings.iter().cloned());
    warnings.extend(display_list.warnings.iter().cloned());
    warnings.sort();
    warnings.dedup();
    Ok(Frame {
        styles,
        layout,
        display_list,
        warnings,
        layout_reused,
        relevance_pending,
        visibility,
        viewport,
        content_version: doc.content_version(),
        measure_generation,
    })
}

fn field_paints(
    doc: &Document,
    layout: &LayoutResult,
    live: &std::collections::HashMap<dom::NodeId, field::Live>,
) -> std::collections::HashMap<dom::NodeId, paint::FieldPaint> {
    let mut out = std::collections::HashMap::new();
    for node in 0..doc.len() {
        let Some(el) = doc.element(node) else {
            continue;
        };
        if !field::is_text_field(el) || layout.get(node).is_none() {
            continue;
        }
        let state = live.get(&node).cloned().unwrap_or_default();
        out.insert(node, field_paint(el, &state));
    }
    out
}

pub(crate) fn field_paint(el: &dom::Element, state: &field::Live) -> paint::FieldPaint {
    let value = field::value_of(el);
    let masked = field::is_masked(el);
    if let Some(p) = state.preedit.as_ref().filter(|_| state.focused && !masked) {
        let from = field::floor_char(value, state.anchor.min(state.caret));
        let to = field::floor_char(value, state.anchor.max(state.caret));
        let shown = |at: usize| from + at;
        return paint::FieldPaint {
            text: field::composed(value, from, to, p.text.expose()),
            placeholder: false,
            caret: p.cursor.map(|(_, z)| shown(z)),
            selection: p
                .cursor
                .filter(|(a, z)| a != z)
                .map(|(a, z)| (shown(a), shown(z))),
            scroll: state.scroll,
            underline: Some((from, from + p.text.len())),
            caret_dim: 0.0,
        };
    }
    let placeholder = value.is_empty();
    let text = if placeholder {
        field::clean(el.get_attr("placeholder").unwrap_or(""))
    } else {
        field::display(value, masked)
    };
    let at = |b: usize| field::to_display(value, masked, b.min(value.len()));
    let caret = state.focused.then(|| at(state.caret));
    let selection =
        (state.focused && state.anchor != state.caret).then(|| (at(state.anchor), at(state.caret)));
    paint::FieldPaint {
        text,
        placeholder,
        caret,
        selection,
        scroll: state.scroll,
        underline: None,
        caret_dim: state.caret_dim,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::ime::Preedit;
    use crate::secret::Secret;

    #[test]
    fn only_a_focused_plain_field_paints_preedit() {
        let state = field::Live {
            anchor: 2,
            caret: 2,
            focused: true,
            scroll: 0.0,
            preedit: Some(Preedit {
                text: Secret::from("Mq"),
                cursor: Some((2, 2)),
            }),
            caret_dim: 0.0,
        };
        let plain = dom::Element::new("input").attr("value", "ab");
        assert_eq!(field_paint(&plain, &state).text, "abMq");
        let blurred = field::Live {
            focused: false,
            ..state.clone()
        };
        assert_eq!(field_paint(&plain, &blurred).text, "ab");
        let masked = plain.attr("type", "password");
        let paint = field_paint(&masked, &state);
        assert!(!paint.text.contains("Mq"));
        assert_eq!(paint.underline, None);
    }

    #[test]
    fn a_preedit_caret_never_fades() {
        let state = field::Live {
            anchor: 2,
            caret: 2,
            focused: true,
            scroll: 0.0,
            preedit: Some(Preedit {
                text: Secret::from("Mq"),
                cursor: Some((1, 1)),
            }),
            caret_dim: 1.0,
        };
        let plain = dom::Element::new("input").attr("value", "ab");
        assert_eq!(field_paint(&plain, &state).caret_dim, 0.0);
        let without = field::Live {
            preedit: None,
            ..state
        };
        assert_eq!(field_paint(&plain, &without).caret_dim, 1.0);
    }
}
