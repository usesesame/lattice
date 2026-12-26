mod control;
pub mod css;
pub mod damage;
mod decoration;
pub mod dom;
pub mod field;
pub mod glyph;
#[cfg(feature = "gpu")]
pub mod gpu;
pub mod layout;
#[cfg(feature = "bench-metrics")]
pub mod metrics;
pub mod motion;
mod overlay;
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

pub const MAX_CONTAINER_PASSES: usize = 8;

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
        (
            Previous::Nothing,
            visibility::Visibility::default(),
            Vec::new(),
        ),
        viewport,
        (measure, generation),
        offsets,
        &mut std::collections::HashMap::new(),
        &mut field::area::Areas::new(),
        Some(ContainerPass {
            stylist,
            base: None,
            sample: None,
        }),
        #[cfg(feature = "bench-metrics")]
        None,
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
    render_styled_inner(
        previous,
        doc,
        stylist.compute(doc),
        viewport,
        measure,
        offsets,
        live,
        &mut field::area::Areas::new(),
        Some(ContainerPass {
            stylist,
            base: None,
            sample: None,
        }),
        #[cfg(feature = "bench-metrics")]
        None,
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
    render_styled_inner(
        previous,
        doc,
        styles,
        viewport,
        measure,
        offsets,
        live,
        &mut field::area::Areas::new(),
        None,
        #[cfg(feature = "bench-metrics")]
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_view_frame(
    previous: Option<Frame>,
    doc: &Document,
    stylist: &Stylist,
    base: &mut StyleResult,
    sample: &mut dyn FnMut(&StyleResult) -> StyleResult,
    styles: StyleResult,
    viewport: (f32, f32),
    measure: &mut dyn TextMeasure,
    offsets: &mut scroll::Offsets,
    live: &mut std::collections::HashMap<dom::NodeId, field::Live>,
    areas: &mut field::area::Areas,
    #[cfg(feature = "bench-metrics")] metrics: &mut metrics::RenderMetrics,
) -> Result<Frame, LayoutError> {
    render_styled_inner(
        previous,
        doc,
        styles,
        viewport,
        measure,
        offsets,
        live,
        areas,
        Some(ContainerPass {
            stylist,
            base: Some(base),
            sample: Some(sample),
        }),
        #[cfg(feature = "bench-metrics")]
        Some(metrics),
    )
}

struct ContainerPass<'a> {
    stylist: &'a Stylist,
    base: Option<&'a mut StyleResult>,
    sample: Option<&'a mut dyn FnMut(&StyleResult) -> StyleResult>,
}

fn collect_container_sizes(
    styles: &StyleResult,
    layout: &LayoutResult,
) -> std::collections::HashMap<dom::NodeId, css::sheet::ContainerSize> {
    let mut sizes = std::collections::HashMap::with_capacity(styles.container_nodes().len());
    for &node in styles.container_nodes() {
        if let Some(&(width, height)) = layout.contained.get(&node) {
            sizes.insert(node, css::sheet::ContainerSize { width, height });
        }
    }
    sizes
}

fn same_container_sizes(
    a: &std::collections::HashMap<dom::NodeId, css::sheet::ContainerSize>,
    b: &std::collections::HashMap<dom::NodeId, css::sheet::ContainerSize>,
) -> bool {
    a.len() == b.len()
        && a.iter().all(|(k, va)| {
            b.get(k).is_some_and(|vb| {
                (va.width - vb.width).abs() <= 1e-3 && (va.height - vb.height).abs() <= 1e-3
            })
        })
}

fn same_layout_between(prev: &StyleResult, next: &StyleResult) -> bool {
    if prev.serial() == next.serial() {
        true
    } else if prev.styles.len() != next.styles.len() || prev.pseudos != next.pseudos {
        false
    } else if prev.doc_id() == next.doc_id()
        && next.parent_serial() == Some(prev.serial())
        && next.removed_nodes().is_empty()
    {
        next.changed_nodes().iter().all(|&n| {
            match (
                prev.styles.get(n).and_then(|s| s.as_ref()),
                next.styles.get(n).and_then(|s| s.as_ref()),
            ) {
                (Some(a), Some(b)) => {
                    std::rc::Rc::ptr_eq(&a.style, &b.style) || a.style.same_layout(&b.style)
                }
                (None, None) => true,
                _ => false,
            }
        }) && (next.first_pseudo..next.styles.len()).all(|n| {
            match (
                prev.styles.get(n).and_then(|s| s.as_ref()),
                next.styles.get(n).and_then(|s| s.as_ref()),
            ) {
                (Some(a), Some(b)) => {
                    std::rc::Rc::ptr_eq(&a.style, &b.style) || a.style.same_layout(&b.style)
                }
                (None, None) => true,
                _ => false,
            }
        })
    } else {
        prev.styles
            .iter()
            .zip(&next.styles)
            .all(|(a, b)| match (a, b) {
                (Some(a), Some(b)) => {
                    std::rc::Rc::ptr_eq(&a.style, &b.style) || a.style.same_layout(&b.style)
                }
                (None, None) => true,
                _ => false,
            })
    }
}

#[allow(clippy::too_many_arguments)]
fn render_styled_inner(
    previous: Option<Frame>,
    doc: &Document,
    styles: StyleResult,
    viewport: (f32, f32),
    measure: &mut dyn TextMeasure,
    offsets: &mut scroll::Offsets,
    live: &mut std::collections::HashMap<dom::NodeId, field::Live>,
    areas: &mut field::area::Areas,
    container: Option<ContainerPass<'_>>,
    #[cfg(feature = "bench-metrics")] metrics: Option<&mut metrics::RenderMetrics>,
) -> Result<Frame, LayoutError> {
    let generation = measure.generation();
    let Some(previous) = previous else {
        return finish(
            doc,
            styles,
            (
                Previous::Nothing,
                visibility::Visibility::default(),
                Vec::new(),
            ),
            viewport,
            (measure, generation),
            offsets,
            live,
            areas,
            container,
            #[cfg(feature = "bench-metrics")]
            metrics,
        );
    };
    let same_styles = same_layout_between(&previous.styles, &styles);
    let reusable = previous.viewport == viewport
        && previous.content_version == doc.content_version()
        && previous.measure_generation == generation
        && same_styles;
    let anchors = scroll::anchors(doc, &previous.styles, &previous.layout, offsets);
    let kept = if reusable {
        Previous::Current(previous.layout)
    } else {
        Previous::Outdated(previous.layout)
    };
    finish(
        doc,
        styles,
        (kept, previous.visibility, anchors),
        viewport,
        (measure, generation),
        offsets,
        live,
        areas,
        container,
        #[cfg(feature = "bench-metrics")]
        metrics,
    )
}

enum Previous {
    Nothing,
    Current(LayoutResult),
    Outdated(LayoutResult),
}

#[allow(clippy::too_many_arguments)]
fn finish(
    doc: &Document,
    mut styles: StyleResult,
    (kept, mut visibility, mut anchors): (Previous, visibility::Visibility, Vec<scroll::Anchor>),
    viewport: (f32, f32),
    (measure, measure_generation): (&mut dyn TextMeasure, u64),
    offsets: &mut scroll::Offsets,
    live: &mut std::collections::HashMap<dom::NodeId, field::Live>,
    areas: &mut field::area::Areas,
    container: Option<ContainerPass<'_>>,
    #[cfg(feature = "bench-metrics")] mut metrics: Option<&mut metrics::RenderMetrics>,
) -> Result<Frame, LayoutError> {
    #[cfg(feature = "bench-metrics")]
    let layout_started = std::time::Instant::now();
    #[cfg(feature = "bench-metrics")]
    let mut layout_passes = 0usize;
    #[cfg(feature = "bench-metrics")]
    let mut visibility_passes = 0usize;
    let has_cq = container.as_ref().is_some_and(|c| {
        c.stylist.has_container_queries()
            || !styles.container_nodes().is_empty()
            || !styles.container_sizes().is_empty()
    });
    let saved_offsets = has_cq.then(|| offsets.clone());
    let saved_anchors = has_cq.then(|| anchors.clone());
    let mut gated = !styles.cv_nodes().is_empty();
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
        Previous::Current(l) if l.skipped == skips => {
            layout_reused = true;
            l
        }
        Previous::Current(mut l) => {
            let old = l.skipped.clone();
            if layout::patch_skips(&mut l, doc, &styles, measure, &old, &skips)? {
                layout_reused = true;
                l
            } else {
                #[cfg(feature = "bench-metrics")]
                {
                    layout_passes += 1;
                }
                layout::layout_again(doc, &styles, viewport, measure, &skips, Some(l))?
            }
        }
        outdated => {
            #[cfg(feature = "bench-metrics")]
            {
                layout_passes += 1;
            }
            let previous = match outdated {
                Previous::Outdated(l) => Some(l),
                _ => None,
            };
            layout::layout_again(doc, &styles, viewport, measure, &skips, previous)?
        }
    };
    scroll::apply_windows(Some(doc), &mut layout, &styles, offsets);
    scroll::hold(doc, &styles, &mut layout, offsets, &mut anchors);
    let mut relevance_pending = false;
    for pass in 1..=visibility::MAX_PASSES {
        if !gated {
            break;
        }
        #[cfg(feature = "bench-metrics")]
        {
            visibility_passes += 1;
        }
        visibility.observe(doc, &styles, &layout, viewport, &skips);
        let next = visibility.skips(doc, &styles);
        if next == skips {
            break;
        }
        if layout::patch_skips(&mut layout, doc, &styles, measure, &skips, &next)? {
            skips = next;
        } else {
            skips = next;
            #[cfg(feature = "bench-metrics")]
            {
                layout_passes += 1;
            }
            layout = layout::layout_again(doc, &styles, viewport, measure, &skips, Some(layout))?;
            layout_reused = false;
        }
        scroll::apply_windows(Some(doc), &mut layout, &styles, offsets);
        scroll::hold(doc, &styles, &mut layout, offsets, &mut anchors);
        relevance_pending = pass == visibility::MAX_PASSES;
    }
    if let Some(mut cp) = container
        && has_cq
    {
        let mut container_pass = 0usize;
        loop {
            let next_sizes = collect_container_sizes(&styles, &layout);
            if same_container_sizes(styles.container_sizes(), &next_sizes) {
                break;
            }
            if container_pass >= MAX_CONTAINER_PASSES {
                styles.warnings.insert(format!(
                    "container query layout exceeded {MAX_CONTAINER_PASSES} passes"
                ));
                break;
            }
            container_pass += 1;
            let next_base = match cp.base.as_deref() {
                Some(base) => cp.stylist.restyle_containers(doc, base, next_sizes),
                None => cp.stylist.restyle_containers(doc, &styles, next_sizes),
            };
            let Some(next_base) = next_base else {
                break;
            };
            let next_styles = match cp.sample.as_mut() {
                Some(sample) => sample(&next_base),
                None => next_base.clone(),
            };
            if let Some(base_slot) = cp.base.as_deref_mut() {
                *base_slot = next_base;
            }
            let layout_unchanged = same_layout_between(&styles, &next_styles);
            styles = next_styles;
            if layout_unchanged {
                if let Some(orig) = &saved_offsets {
                    *offsets = orig.clone();
                }
                if let Some(orig) = &saved_anchors {
                    anchors = orig.clone();
                }
                scroll::apply_windows(Some(doc), &mut layout, &styles, offsets);
                scroll::hold(doc, &styles, &mut layout, offsets, &mut anchors);
                break;
            }
            if let Some(orig) = &saved_offsets {
                *offsets = orig.clone();
            }
            if let Some(orig) = &saved_anchors {
                anchors = orig.clone();
            }
            gated = !styles.cv_nodes().is_empty();
            if !gated {
                visibility = visibility::Visibility::default();
            }
            skips = if gated {
                visibility.skips(doc, &styles)
            } else {
                std::collections::HashMap::new()
            };
            #[cfg(feature = "bench-metrics")]
            {
                layout_passes += 1;
            }
            layout = layout::layout_again(doc, &styles, viewport, measure, &skips, Some(layout))?;
            layout_reused = false;
            scroll::apply_windows(Some(doc), &mut layout, &styles, offsets);
            scroll::hold(doc, &styles, &mut layout, offsets, &mut anchors);
            relevance_pending = false;
            for pass in 1..=visibility::MAX_PASSES {
                if !gated {
                    break;
                }
                #[cfg(feature = "bench-metrics")]
                {
                    visibility_passes += 1;
                }
                visibility.observe(doc, &styles, &layout, viewport, &skips);
                let next = visibility.skips(doc, &styles);
                if next == skips {
                    break;
                }
                if layout::patch_skips(&mut layout, doc, &styles, measure, &skips, &next)? {
                    skips = next;
                } else {
                    skips = next;
                    #[cfg(feature = "bench-metrics")]
                    {
                        layout_passes += 1;
                    }
                    layout = layout::layout_again(
                        doc,
                        &styles,
                        viewport,
                        measure,
                        &skips,
                        Some(layout),
                    )?;
                }
                scroll::apply_windows(Some(doc), &mut layout, &styles, offsets);
                scroll::hold(doc, &styles, &mut layout, offsets, &mut anchors);
                relevance_pending = pass == visibility::MAX_PASSES;
            }
        }
    }
    overlay::position(doc, &styles, &mut layout, viewport);
    let relevance_pending = visibility.settle(relevance_pending);
    #[cfg(feature = "bench-metrics")]
    if let Some(m) = metrics.as_deref_mut() {
        m.layout += layout_started.elapsed();
        m.layout_passes += layout_passes;
        m.layout_reused += usize::from(layout_reused);
        m.visibility_passes += visibility_passes;
    }
    #[cfg(feature = "bench-metrics")]
    let paint_started = std::time::Instant::now();
    let fields = field_paints(doc, &layout, live);
    for (&node, f) in &fields {
        if f.multiline {
            areas.entry(node).or_default().nowrap = doc
                .element(node)
                .and_then(|el| el.get_attr("wrap"))
                .is_some_and(|s| s.eq_ignore_ascii_case("off"));
        }
    }
    let (display_list, scrolls) =
        paint::paint_with_areas(&styles, &layout, measure, &fields, areas);
    for (node, scroll) in scrolls {
        if let Some(l) = live.get_mut(&node) {
            l.scroll = scroll;
        }
    }
    #[cfg(feature = "bench-metrics")]
    if let Some(m) = metrics {
        m.paint += paint_started.elapsed();
        m.display_items = display_list.items.len();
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
    for node in doc.text_fields() {
        let Some(el) = doc.element(node) else {
            continue;
        };
        if layout.get(node).is_none() {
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
    let multiline = el.tag == "textarea" && !masked;
    if let Some(p) = state.preedit.as_ref().filter(|_| state.focused && !masked) {
        let from = field::floor_char(value, state.anchor.min(state.caret));
        let to = field::floor_char(value, state.anchor.max(state.caret));
        let shown = |at: usize| from + field::floor_char(p.text.expose(), at);
        return paint::FieldPaint {
            multiline,
            text: if multiline {
                [&value[..from], p.text.expose(), &value[to..]].concat()
            } else {
                field::composed(value, from, to, p.text.expose())
            },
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
    } else if multiline {
        value.to_owned()
    } else {
        field::display(value, masked)
    };
    let at = |b: usize| field::to_display(value, masked, b.min(value.len()));
    let caret = state.focused.then(|| at(state.caret));
    let selection =
        (state.focused && state.anchor != state.caret).then(|| (at(state.anchor), at(state.caret)));
    paint::FieldPaint {
        multiline,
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
