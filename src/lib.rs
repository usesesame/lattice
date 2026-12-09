pub mod css;
pub mod damage;
pub mod dom;
pub mod glyph;
pub mod layout;
pub mod paint;
pub mod platform;
pub mod png;
pub mod raster;
pub mod scroll;
pub mod style;
pub mod text;
pub mod ui;
pub mod view;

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
        None,
        viewport,
        (measure, generation),
        offsets,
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
    let generation = measure.generation();
    let styles = stylist.compute(doc);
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
    let kept = reusable.then_some(previous.layout);
    finish(doc, styles, kept, viewport, (measure, generation), offsets)
}

fn finish(
    doc: &Document,
    styles: StyleResult,
    kept: Option<LayoutResult>,
    viewport: (f32, f32),
    (measure, measure_generation): (&mut dyn TextMeasure, u64),
    offsets: &mut scroll::Offsets,
) -> Result<Frame, LayoutError> {
    let layout_reused = kept.is_some();
    let mut layout = match kept {
        Some(l) => l,
        None => layout::layout(doc, &styles, viewport, measure)?,
    };
    scroll::apply(&mut layout, &styles, offsets);
    let display_list = paint::paint(&styles, &layout, measure);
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
        viewport,
        content_version: doc.content_version(),
        measure_generation,
    })
}
