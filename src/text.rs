use crate::css::sheet::{FontFace, FontSource};
use crate::layout::inline::{InlineInput, InlineItem, InlineOutput, InlinePiece};
use crate::layout::{Rect, TextMeasure};
use crate::style::computed::{
    ComputedStyle, LineHeight, TextAlign, TextTransform, UnicodeBidi, WhiteSpace, WordBreak,
};
use parley::fontique::FontInfoOverride;
use parley::{
    Alignment, AlignmentOptions, FontContext, FontData, FontFamily, FontFamilyName, FontStyle,
    FontWeight, InlineBox, Layout, LayoutContext, PositionedLayoutItem, StyleProperty, TextStyle,
    TextWrapMode, WhiteSpaceCollapse,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

pub const MAX_TEXT_BYTES: usize = 1 << 20;
pub const MAX_FONT_BYTES: usize = 32 << 20;
const MAX_CACHED_LAYOUTS: usize = 4096;

static GENERATIONS: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedGlyph {
    pub id: u32,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GlyphRun {
    pub font: FontData,
    pub size: f32,
    pub coords: Vec<i16>,
    pub skew: Option<f32>,
    pub embolden: bool,
    pub glyphs: Vec<PlacedGlyph>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ShapedText {
    pub runs: Vec<GlyphRun>,
    pub width: f32,
    pub height: f32,
    pub lines: Vec<Rect>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    text: String,
    families: Vec<String>,
    size: u32,
    weight: u32,
    italic: bool,
    synthesis: bool,
    optical: bool,
    legibility: bool,
    numeric: Option<parley::setting::Tag>,
    variations: Vec<(parley::setting::Tag, u32)>,
    features: Vec<(parley::setting::Tag, u16)>,
    line_height: (u8, u32),
    letter_spacing: u32,
    white_space: u8,
    word_break: u8,
    overflow_wrap: u8,
    bidi: u8,
}

impl Drop for Key {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.text);
    }
}

impl Key {
    pub(crate) fn new(text: &str, style: &ComputedStyle) -> Key {
        Self::with_budget(text, style, MAX_TEXT_BYTES)
    }

    fn with_budget(text: &str, style: &ComputedStyle, budget: usize) -> Key {
        let line_height = match style.line_height {
            LineHeight::Normal => (0, 0),
            LineHeight::Px(v) => (1, v.to_bits()),
            LineHeight::Number(n) => (2, n.to_bits()),
        };
        Key {
            text: bounded_text(text, style.text_transform, budget),
            families: style.font_family.clone(),
            size: style.font_size.to_bits(),
            weight: style.font_weight.to_bits(),
            italic: style.italic,
            synthesis: style.synthesis,
            optical: style.optical,
            legibility: style.legibility,
            numeric: style.numeric,
            variations: style
                .variations
                .iter()
                .map(|v| (v.tag, v.value.to_bits()))
                .collect(),
            features: style.features.iter().map(|v| (v.tag, v.value)).collect(),
            line_height,
            letter_spacing: style.letter_spacing.to_bits(),
            white_space: style.white_space as u8,
            word_break: style.word_break as u8,
            overflow_wrap: style.overflow_wrap as u8,
            bidi: style.unicode_bidi as u8,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Part {
    Open(Key),
    Close,
    Text(Key),
    Atom(u32, u32, Option<u32>),
    Space(u32),
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct FlowKey {
    root: Key,
    parts: Vec<Part>,
}

const INLINE_SLACK: f32 = 1.0 / 64.0;

pub struct SystemText {
    fonts: FontContext,
    layouts: LayoutContext<()>,
    cache: HashMap<Key, Layout<()>>,
    flows: LayoutContext<u32>,
    flow_cache: HashMap<FlowKey, Layout<u32>>,
    generation: u64,
}

impl Default for SystemText {
    fn default() -> Self {
        SystemText::new()
    }
}

impl SystemText {
    pub fn new() -> SystemText {
        SystemText {
            fonts: FontContext::new(),
            layouts: LayoutContext::new(),
            cache: HashMap::new(),
            flows: LayoutContext::new(),
            flow_cache: HashMap::new(),
            generation: GENERATIONS.fetch_add(1, Ordering::Relaxed),
        }
    }

    pub fn register_font(&mut self, data: Vec<u8>) -> usize {
        self.register(data, None)
    }

    pub fn register_font_as(&mut self, data: Vec<u8>, family: &str) -> usize {
        self.register(data, Some(family))
    }

    pub fn has_family(&mut self, family: &str) -> bool {
        self.fonts.collection.family_id(family).is_some()
    }

    pub fn load_font_faces(
        &mut self,
        faces: &[FontFace],
        mut fetch: impl FnMut(&FontSource) -> Option<Vec<u8>>,
    ) -> Vec<String> {
        let mut warnings = Vec::new();
        for face in faces {
            let loaded = face.sources.iter().filter(|s| s.decodable()).any(|source| {
                fetch(source).is_some_and(|data| self.register_font_as(data, &face.family) > 0)
            });
            if !loaded {
                warnings.push(format!(
                    "font-face \"{}\": no source Lattice can read",
                    face.family
                ));
            }
        }
        warnings
    }

    fn register(&mut self, data: Vec<u8>, family: Option<&str>) -> usize {
        if family.is_some_and(|f| f.trim().is_empty()) {
            return 0;
        }
        let Some(data) = decode_font(data) else {
            return 0;
        };
        let info = family.map(|name| FontInfoOverride {
            family_name: Some(name),
            ..FontInfoOverride::default()
        });
        let added = self
            .fonts
            .collection
            .register_fonts(parley::fontique::Blob::new(std::sync::Arc::new(data)), info);
        if !added.is_empty() {
            self.forget();
            self.generation = GENERATIONS.fetch_add(1, Ordering::Relaxed);
        }
        added.len()
    }

    #[cfg(test)]
    pub(crate) fn remembers(&self, text: &str) -> bool {
        self.cache.keys().any(|key| key.text.contains(text))
            || self.flow_cache.keys().any(|key| {
                key.parts
                    .iter()
                    .any(|part| matches!(part, Part::Text(key) if key.text.contains(text)))
            })
    }

    fn layout(&mut self, text: &str, style: &ComputedStyle) -> &mut Layout<()> {
        let key = Key::new(text, style);
        if !self.cache.contains_key(&key) {
            if self.cache.len() >= MAX_CACHED_LAYOUTS {
                self.cache.clear();
            }
            let layout = build(&mut self.fonts, &mut self.layouts, &key, style);
            self.cache.insert(key.clone(), layout);
        }
        self.cache.get_mut(&key).expect("layout was just inserted")
    }
}

pub fn decode_font(data: Vec<u8>) -> Option<Vec<u8>> {
    if data.len() > MAX_FONT_BYTES {
        return None;
    }
    if !data.starts_with(b"wOF2") {
        return Some(data);
    }
    wuff::decompress_woff2_with_custom_brotli(&data, &mut brotli)
        .ok()
        .filter(|font| font.len() <= MAX_FONT_BYTES)
}

struct Cells<T>(Box<[T]>);

impl<T> Default for Cells<T> {
    fn default() -> Self {
        Cells(Vec::new().into_boxed_slice())
    }
}

impl<T> brotli_decompressor::SliceWrapper<T> for Cells<T> {
    fn slice(&self) -> &[T] {
        &self.0
    }
}

impl<T> brotli_decompressor::SliceWrapperMut<T> for Cells<T> {
    fn slice_mut(&mut self) -> &mut [T] {
        &mut self.0
    }
}

struct Heap;

impl<T: Clone + Default> brotli_decompressor::Allocator<T> for Heap {
    type AllocatedMemory = Cells<T>;
    fn alloc_cell(&mut self, len: usize) -> Cells<T> {
        Cells(vec![T::default(); len].into_boxed_slice())
    }
    fn free_cell(&mut self, _data: Cells<T>) {}
}

#[derive(Debug)]
struct BrotliFailed;

impl std::fmt::Display for BrotliFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("brotli stream rejected")
    }
}

impl std::error::Error for BrotliFailed {}

fn brotli(input: &[u8], expected: usize) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    use brotli_decompressor::{BrotliDecompressStream, BrotliResult, BrotliState};
    if expected > MAX_FONT_BYTES || input.len() > MAX_FONT_BYTES {
        return Err(Box::new(BrotliFailed));
    }
    let mut output = vec![0u8; expected];
    let mut available_in = input.len();
    let mut input_offset = 0usize;
    let mut available_out = output.len();
    let mut output_offset = 0usize;
    let mut total_out = 0usize;
    let mut state = BrotliState::new(Heap, Heap, Heap);
    let result = BrotliDecompressStream(
        &mut available_in,
        &mut input_offset,
        input,
        &mut available_out,
        &mut output_offset,
        &mut output,
        &mut total_out,
        &mut state,
    );
    if !matches!(result, BrotliResult::ResultSuccess) || output_offset != expected {
        return Err(Box::new(BrotliFailed));
    }
    Ok(output)
}

fn family_names(families: &[String]) -> Vec<FontFamilyName<'static>> {
    let mut out: Vec<FontFamilyName<'static>> = families
        .iter()
        .filter_map(|f| FontFamilyName::parse(f).map(FontFamilyName::into_owned))
        .collect();
    if out.is_empty() {
        out.push(FontFamilyName::Generic(parley::GenericFamily::SansSerif));
    }
    out
}

fn breaking(style: &ComputedStyle) -> (parley::WordBreak, parley::OverflowWrap) {
    match style.word_break {
        WordBreak::Normal => (parley::WordBreak::Normal, style.overflow_wrap),
        WordBreak::BreakAll => (parley::WordBreak::BreakAll, style.overflow_wrap),
        WordBreak::BreakWord => (parley::WordBreak::Normal, parley::OverflowWrap::Anywhere),
    }
}

fn features(s: &ComputedStyle) -> parley::FontFeatures<'static> {
    let mut list = s.features.clone();
    if s.legibility {
        for tag in [b"kern", b"liga"] {
            let tag = parley::setting::Tag::new(tag);
            if !list.iter().any(|f| f.tag == tag) {
                list.push(parley::FontFeature::new(tag, 1));
            }
        }
    }
    if let Some(tag) = s.numeric
        && !list.iter().any(|f| f.tag == tag)
    {
        list.push(parley::FontFeature::new(tag, 1));
    }
    parley::FontFeatures::List(Cow::Owned(list))
}

fn variations(s: &ComputedStyle) -> parley::FontVariations<'static> {
    let mut list = s.variations.clone();
    let opsz = parley::setting::Tag::new(b"opsz");
    if s.optical && !list.iter().any(|v| v.tag == opsz) {
        list.push(parley::FontVariation::new(opsz, s.font_size));
    }
    parley::FontVariations::List(Cow::Owned(list))
}

fn build(
    fonts: &mut FontContext,
    layouts: &mut LayoutContext<()>,
    key: &Key,
    style: &ComputedStyle,
) -> Layout<()> {
    let text = key.text.as_str();
    let mut builder = layouts.ranged_builder(fonts, text, 1.0, true);
    builder.set_base_direction(base_direction(style));
    builder.push_default(StyleProperty::FontFamily(FontFamily::List(Cow::Owned(
        family_names(&key.families),
    ))));
    builder.push_default(StyleProperty::FontFeatures(features(style)));
    builder.push_default(StyleProperty::FontVariations(variations(style)));
    builder.push_default(StyleProperty::FontSize(style.font_size.max(0.0)));
    builder.push_default(StyleProperty::FontWeight(FontWeight::new(
        style.font_weight.clamp(1.0, 1000.0),
    )));
    builder.push_default(StyleProperty::FontStyle(if style.italic {
        FontStyle::Italic
    } else {
        FontStyle::Normal
    }));
    builder.push_default(StyleProperty::LineHeight(match style.line_height {
        LineHeight::Normal => parley::LineHeight::MetricsRelative(1.0),
        LineHeight::Px(v) => parley::LineHeight::Absolute(v),
        LineHeight::Number(n) => parley::LineHeight::FontSizeRelative(n),
    }));
    builder.push_default(StyleProperty::LetterSpacing(style.letter_spacing));
    let (word, overflow) = breaking(style);
    builder.push_default(StyleProperty::WordBreak(word));
    builder.push_default(StyleProperty::OverflowWrap(overflow));
    builder.push_default(StyleProperty::TextWrapMode(if wraps(style) {
        TextWrapMode::Wrap
    } else {
        TextWrapMode::NoWrap
    }));
    builder.build(text)
}

fn span_style(style: &ComputedStyle, brush: u32) -> TextStyle<'static, 'static, u32> {
    let (word_break, overflow_wrap) = breaking(style);
    TextStyle {
        word_break,
        overflow_wrap,
        font_features: features(style),
        font_variations: variations(style),
        font_family: FontFamily::List(Cow::Owned(family_names(&style.font_family))),
        font_size: style.font_size.max(0.0),
        font_style: if style.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
        font_weight: FontWeight::new(style.font_weight.clamp(1.0, 1000.0)),
        brush,
        line_height: match style.line_height {
            LineHeight::Normal => parley::LineHeight::MetricsRelative(1.0),
            LineHeight::Px(v) => parley::LineHeight::Absolute(v),
            LineHeight::Number(n) => parley::LineHeight::FontSizeRelative(n),
        },
        letter_spacing: style.letter_spacing,
        white_space_collapse: match style.white_space {
            WhiteSpace::Normal | WhiteSpace::Nowrap => WhiteSpaceCollapse::Collapse,
            WhiteSpace::Pre | WhiteSpace::PreWrap => WhiteSpaceCollapse::Preserve,
            WhiteSpace::PreLine => WhiteSpaceCollapse::PreserveBreaks,
            WhiteSpace::BreakSpaces => WhiteSpaceCollapse::BreakSpaces,
        },
        text_wrap_mode: if wraps(style) {
            TextWrapMode::Wrap
        } else {
            TextWrapMode::NoWrap
        },
        ..TextStyle::default()
    }
}

fn base_direction(style: &ComputedStyle) -> parley::BaseDirection {
    match style.unicode_bidi {
        UnicodeBidi::Plaintext => parley::BaseDirection::Auto,
        UnicodeBidi::Normal | UnicodeBidi::Isolate => parley::BaseDirection::Ltr,
    }
}

fn isolate(style: &ComputedStyle) -> Option<&'static str> {
    match style.unicode_bidi {
        UnicodeBidi::Normal => None,
        UnicodeBidi::Isolate => Some("\u{2066}"),
        UnicodeBidi::Plaintext => Some("\u{2068}"),
    }
}

const POP_ISOLATE: &str = "\u{2069}";
const CONTROL_BRUSH: u32 = u32::MAX - 1;

fn content_end(m: &parley::LineMetrics, white_space: WhiteSpace) -> f32 {
    match white_space {
        WhiteSpace::PreWrap => m.offset + m.advance,
        _ => m.offset + m.advance - m.hanging_advance,
    }
}

fn line_shift<B: parley::Brush>(line: &parley::Line<'_, B>, exact_top: f32) -> f32 {
    let m = line.metrics();
    let over = m.baseline - m.block_min_coord;
    let mut lead = 0.0;
    for item in line.items() {
        let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
            continue;
        };
        let f = glyph_run.run().font_metrics();
        let (ascent, descent) = (f.ascent.round(), f.descent.round());
        let half = (m.line_height - ascent - descent) / 2.0;
        if (ascent + half.floor() - over).abs() < 0.01 {
            lead = half - half.floor();
            break;
        }
    }
    exact_top - m.block_min_coord + lead
}

fn bits(v: f32) -> u32 {
    if v.is_finite() { v.to_bits() } else { 0 }
}

fn flow_key(input: &InlineInput<'_>) -> FlowKey {
    let mut budget = MAX_TEXT_BYTES;
    let parts = input
        .items
        .iter()
        .map(|item| match item {
            InlineItem::Open { style, .. } => Part::Open(Key::new("", style)),
            InlineItem::Close => Part::Close,
            InlineItem::Text { text, style, .. } => {
                let key = Key::with_budget(text, style, budget);
                budget -= key.text.len();
                Part::Text(key)
            }
            InlineItem::Atom {
                width,
                height,
                baseline,
                ..
            } => Part::Atom(bits(*width), bits(*height), baseline.map(bits)),
            InlineItem::Space { width, .. } => Part::Space(bits(*width)),
        })
        .collect();
    FlowKey {
        root: Key::new("", input.root),
        parts,
    }
}

fn flow_box(id: usize, width: f32, height: f32, baseline: Option<f32>) -> InlineBox {
    InlineBox {
        id: id as u64,
        index: 0,
        width: if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        },
        height: if height.is_finite() {
            height.max(0.0)
        } else {
            0.0
        },
        baseline: baseline.filter(|b| b.is_finite()),
        vertical_align: parley::VerticalAlign::default(),
    }
}

fn union(a: Option<Rect>, b: Rect) -> Rect {
    match a {
        None => b,
        Some(a) => {
            let x = a.x.min(b.x);
            let y = a.y.min(b.y);
            Rect {
                x,
                y,
                width: (a.x + a.width).max(b.x + b.width) - x,
                height: (a.y + a.height).max(b.y + b.height) - y,
            }
        }
    }
}

impl SystemText {
    fn flow(&mut self, input: &InlineInput<'_>) -> &mut Layout<u32> {
        let key = flow_key(input);
        if !self.flow_cache.contains_key(&key) {
            if self.flow_cache.len() >= MAX_CACHED_LAYOUTS {
                self.flow_cache.clear();
            }
            let root = span_style(input.root, u32::MAX);
            let mut b = self.flows.tree_builder(&mut self.fonts, 1.0, true, &root);
            b.set_base_direction(base_direction(input.root));
            let mut open = Vec::new();
            for (i, item) in input.items.iter().enumerate() {
                match item {
                    InlineItem::Open { style, .. } => {
                        b.push_style_span(span_style(style, i as u32));
                        let control = isolate(style);
                        if let Some(c) = control {
                            b.push_style_span(span_style(style, CONTROL_BRUSH));
                            b.push_text(c);
                            b.pop_style_span();
                        }
                        open.push(control.map(|_| *style));
                    }
                    InlineItem::Close => {
                        if let Some(Some(style)) = open.pop() {
                            b.push_style_span(span_style(style, CONTROL_BRUSH));
                            b.push_text(POP_ISOLATE);
                            b.pop_style_span();
                        }
                        b.pop_style_span()
                    }
                    InlineItem::Text { style, .. } => {
                        let Part::Text(part) = &key.parts[i] else {
                            unreachable!()
                        };
                        b.push_style_span(span_style(style, i as u32));
                        b.push_text(&part.text);
                        b.pop_style_span();
                    }
                    InlineItem::Atom {
                        width,
                        height,
                        baseline,
                        ..
                    } => b.push_inline_box(flow_box(i, *width, *height, *baseline)),
                    InlineItem::Space { width, .. } => {
                        b.push_inline_box(flow_box(i, *width, 0.0, None))
                    }
                }
            }
            let (layout, mut text) = b.build();
            zeroize::Zeroize::zeroize(&mut text);
            self.flow_cache.insert(key.clone(), layout);
        }
        self.flow_cache
            .get_mut(&key)
            .expect("layout was just inserted")
    }
}

fn bounded_text(text: &str, transform: TextTransform, budget: usize) -> String {
    let mut value = transform_text(prefix(text, budget), transform);
    value.truncate(prefix(&value, budget).len());
    value
}

fn prefix(text: &str, budget: usize) -> &str {
    if text.len() <= budget {
        return text;
    }
    let mut end = budget;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn wraps(style: &ComputedStyle) -> bool {
    !matches!(style.white_space, WhiteSpace::Nowrap | WhiteSpace::Pre)
}

fn alignment(align: TextAlign) -> Alignment {
    match align {
        TextAlign::Start => Alignment::Start,
        TextAlign::End => Alignment::End,
        TextAlign::Left => Alignment::Left,
        TextAlign::Right => Alignment::Right,
        TextAlign::Center => Alignment::Center,
        TextAlign::Justify => Alignment::Justify,
    }
}

fn finite_width(w: Option<f32>) -> Option<f32> {
    w.filter(|w| w.is_finite()).map(|w| w.max(0.0))
}

fn blank<B: parley::Brush>(
    fonts: &mut FontContext,
    layouts: &mut LayoutContext<B>,
    layout: &mut Layout<B>,
) {
    let blanks = " ".repeat(layout.text_len());
    let mut builder = layouts.style_run_builder(fonts, 1.0, true);
    for _ in 0..layout.styles().len().max(1) {
        builder.push_style(TextStyle::default(), None);
    }
    builder.push_style_run(0, 0..blanks.len());
    builder.build_into(layout, &blanks);
}

impl Drop for SystemText {
    fn drop(&mut self) {
        self.forget();
    }
}

impl TextMeasure for SystemText {
    fn forget(&mut self) {
        for layout in self.cache.values_mut() {
            blank(&mut self.fonts, &mut self.layouts, layout);
        }
        for layout in self.flow_cache.values_mut() {
            blank(&mut self.fonts, &mut self.flows, layout);
        }
        self.cache.clear();
        self.flow_cache.clear();
        self.layouts = LayoutContext::new();
        self.flows = LayoutContext::new();
    }

    fn min_content(&mut self, text: &str, style: &ComputedStyle) -> (f32, f32) {
        let layout = self.layout(text, style);
        let min = layout.calculate_content_widths().min;
        layout.break_all_lines(Some(min));
        (min, layout.height())
    }

    fn inline_min_content(&mut self, input: &InlineInput<'_>) -> InlineOutput {
        let layout = self.flow(input);
        let min = layout.calculate_content_widths().min;
        let mut out = Self::place_inline(layout, input, Some(min));
        out.width = min;
        out
    }

    fn measure(&mut self, text: &str, style: &ComputedStyle, max_width: Option<f32>) -> (f32, f32) {
        let wrap = wraps(style);
        let layout = self.layout(text, style);
        layout.break_all_lines(finite_width(max_width).filter(|_| wrap));
        (layout.width(), layout.height())
    }

    fn shape(&mut self, text: &str, style: &ComputedStyle, width: f32) -> Option<ShapedText> {
        let wrap = wraps(style);
        let align = alignment(style.text_align);
        let layout = self.layout(text, style);
        layout.set_alignment(align, AlignmentOptions::default());
        match finite_width(Some(width)) {
            Some(width) => {
                let room = if wrap { width } else { f32::MAX };
                let mut breaker = layout.break_lines();
                breaker.state_mut().set_layout_max_advance(room);
                breaker.state_mut().set_line_max_advance(room);
                while breaker.break_next().is_some() {
                    breaker.set_prior_line_width(width);
                }
                breaker.finish();
            }
            None => layout.break_all_lines(None),
        }
        let mut runs = Vec::new();
        let mut lines = Vec::new();
        let mut exact_top = 0.0;
        for line in layout.lines() {
            let end = content_end(line.metrics(), style.white_space);
            let shift = line_shift(&line, exact_top);
            exact_top += line.metrics().line_height;
            let mut extent: Option<Rect> = None;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };
                let run = glyph_run.run();
                let m = run.font_metrics();
                extent = Some(union(
                    extent,
                    Rect {
                        x: glyph_run.offset(),
                        y: glyph_run.baseline() + shift - m.ascent.round(),
                        width: glyph_run.advance().min(end - glyph_run.offset()).max(0.0),
                        height: m.ascent.round() + m.descent.round(),
                    },
                ));
                let synthesis = run.synthesis();
                let glyphs = glyph_run
                    .positioned_glyphs()
                    .map(|g| PlacedGlyph {
                        id: g.id,
                        x: g.x,
                        y: g.y + shift,
                    })
                    .collect();
                runs.push(GlyphRun {
                    font: run.font().clone(),
                    size: run.font_size(),
                    coords: run
                        .normalized_coords()
                        .iter()
                        .map(|c| c.to_bits())
                        .collect(),
                    skew: synthesis.skew().filter(|_| style.synthesis),
                    embolden: style.synthesis && synthesis.embolden(),
                    glyphs,
                });
            }
            lines.extend(extent);
        }
        Some(ShapedText {
            runs,
            width: layout.width(),
            height: layout.height(),
            lines,
        })
    }

    fn generation(&self) -> u64 {
        self.generation
    }

    fn inline(&mut self, input: &InlineInput<'_>, max_width: Option<f32>) -> InlineOutput {
        Self::place_inline(self.flow(input), input, max_width)
    }

    fn grapheme_widths(&mut self, text: &str, style: &ComputedStyle, bounds: &[usize]) -> Vec<f32> {
        let key = Key::new(text, style);
        let mut layout = build(&mut self.fonts, &mut self.layouts, &key, style);
        layout.break_all_lines(None);
        let mut widths = vec![0.; bounds.len().saturating_sub(1)];
        for line in layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                for cluster in run.run().visual_clusters() {
                    let start = cluster.text_range().start;
                    let i = bounds.partition_point(|&b| b <= start).saturating_sub(1);
                    if let Some(w) = widths.get_mut(i) {
                        *w += cluster.advance();
                    }
                }
            }
        }
        widths
    }

    fn caret_xs(&mut self, text: &str, style: &ComputedStyle, at: &[usize]) -> Vec<f32> {
        let layout = self.layout(text, style);
        layout.set_alignment(Alignment::Start, AlignmentOptions::default());
        layout.break_all_lines(None);
        let mut leads: Vec<(usize, f32)> = Vec::new();
        let mut end = 0.0f32;
        for line in layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                let mut x = run.offset();
                for cluster in run.run().visual_clusters() {
                    let range = cluster.text_range();
                    let advance = cluster.advance();
                    let (lead, trail) = if cluster.is_rtl() {
                        (x + advance, x)
                    } else {
                        (x, x + advance)
                    };
                    leads.push((range.start, lead));
                    if range.end >= text.len() {
                        end = trail;
                    }
                    x += advance;
                }
            }
        }
        leads.sort_by_key(|l| l.0);
        at.iter()
            .map(|&b| {
                let x = if b >= text.len() {
                    end
                } else {
                    match leads.binary_search_by_key(&b, |l| l.0) {
                        Ok(i) => leads[i].1,
                        Err(0) => 0.0,
                        Err(i) => leads[i - 1].1,
                    }
                };
                if x.is_finite() { x } else { 0.0 }
            })
            .collect()
    }
}

impl SystemText {
    fn place_inline(
        layout: &mut Layout<u32>,
        input: &InlineInput<'_>,
        max_width: Option<f32>,
    ) -> InlineOutput {
        let align = alignment(input.root.text_align);
        let count = input.items.len();
        layout.set_alignment(align, AlignmentOptions::default());
        layout.break_all_lines(finite_width(max_width).map(|w| w + INLINE_SLACK));
        let mut out = InlineOutput {
            width: layout.width(),
            height: layout.height(),
            first_baseline: None,
            pieces: vec![InlinePiece::default(); count],
            atoms: Vec::new(),
        };
        let mut exact_top = 0.0;
        for (index, line) in layout.lines().enumerate() {
            if out.first_baseline.is_none() {
                out.first_baseline = Some(line.metrics().baseline);
            }
            let end = content_end(line.metrics(), input.root.white_space);
            let shift = line_shift(&line, exact_top);
            exact_top += line.metrics().line_height;
            for item in line.items() {
                match item {
                    PositionedLayoutItem::GlyphRun(glyph_run) => {
                        let i = glyph_run.style().brush as usize;
                        let Some(piece) = out.pieces.get_mut(i) else {
                            continue;
                        };
                        let run = glyph_run.run();
                        let m = run.font_metrics();
                        let rect = Rect {
                            x: glyph_run.offset(),
                            y: glyph_run.baseline() + shift - m.ascent.round(),
                            width: glyph_run.advance().min(end - glyph_run.offset()).max(0.0),
                            height: m.ascent.round() + m.descent.round(),
                        };
                        piece.rect = Some(union(piece.rect, rect));
                        match piece.lines.last_mut() {
                            Some((at, line)) if *at == index => *line = union(Some(*line), rect),
                            _ => piece.lines.push((index, rect)),
                        }
                        let enabled = match &input.items[i] {
                            InlineItem::Text { style, .. } | InlineItem::Open { style, .. } => {
                                style.synthesis
                            }
                            _ => input.root.synthesis,
                        };
                        let synthesis = run.synthesis();
                        piece.runs.push(GlyphRun {
                            font: run.font().clone(),
                            size: run.font_size(),
                            coords: run
                                .normalized_coords()
                                .iter()
                                .map(|c| c.to_bits())
                                .collect(),
                            skew: synthesis.skew().filter(|_| enabled),
                            embolden: enabled && synthesis.embolden(),
                            glyphs: glyph_run
                                .positioned_glyphs()
                                .map(|g| PlacedGlyph {
                                    id: g.id,
                                    x: g.x,
                                    y: g.y + shift,
                                })
                                .collect(),
                        });
                    }
                    PositionedLayoutItem::InlineBox(b) => {
                        let Some(piece) = out.pieces.get_mut(b.id as usize) else {
                            continue;
                        };
                        piece.rect = Some(union(
                            piece.rect,
                            Rect {
                                x: b.x,
                                y: b.y,
                                width: b.width,
                                height: b.height,
                            },
                        ));
                    }
                }
            }
        }
        out
    }
}

pub fn transform_text(text: &str, t: TextTransform) -> String {
    match t {
        TextTransform::None => text.to_string(),
        TextTransform::Uppercase => text.to_uppercase(),
        TextTransform::Lowercase => text.to_lowercase(),
        TextTransform::Capitalize => {
            let mut out = String::with_capacity(text.len());
            let mut start = true;
            for ch in text.chars() {
                if start && ch.is_alphabetic() {
                    out.extend(ch.to_uppercase());
                    start = false;
                } else {
                    out.push(ch);
                    if ch.is_whitespace() {
                        start = true;
                    }
                }
            }
            out
        }
    }
}

#[cfg(test)]
mod wrapping_tests {
    use super::*;
    use crate::{
        css::sheet::{MediaEnv, Stylesheet},
        dom::{Document, Element},
        secret::Secret,
        style::cascade::Stylist,
        view::View,
    };

    #[test]
    fn wrapping_never_caches_a_masked_value() {
        let mut d = Document::new();
        let value = "fictional-field-sample";
        d.append(
            d.root(),
            Element::new("input")
                .attr("type", "password")
                .secret_value(&Secret::from(value)),
        );
        let mut sty = Stylist::new(MediaEnv::default());
        sty.add_stylesheet(Stylesheet::parse(
            ":root{overflow-wrap:anywhere;word-break:break-all} input{width:24px}",
        ));
        let mut v = View::new(d, sty, SystemText::new());
        v.update().unwrap();
        let f = v.frame().unwrap();
        assert!(f.warnings.is_empty());
        let mut baselines = Vec::new();
        for item in &f.display_list.items {
            if let crate::paint::Item::Glyphs { runs, .. } = item {
                baselines.extend(runs.iter().flat_map(|run| run.glyphs.iter().map(|g| g.y)));
            }
        }
        assert_eq!(baselines.len(), value.len());
        assert!(baselines.windows(2).all(|p| p[0] == p[1]));
        assert!(
            v.measure
                .cache
                .keys()
                .any(|k| k.text == "•".repeat(value.len()))
        );
        assert!(v.measure.cache.keys().all(|k| !k.text.contains(value)));
        assert!(
            v.measure
                .flow_cache
                .keys()
                .flat_map(|k| &k.parts)
                .all(|p| !matches!(p, Part::Text(k) if k.text.contains(value)))
        );
        assert!(!format!("{:?}", v.accessibility("Fixture", true)).contains(value));
    }

    #[test]
    fn cache_keys_bound_transformed_text() {
        let s = ComputedStyle::default();
        let long = "中".repeat(MAX_TEXT_BYTES / 3 + 1);
        let key = Key::new(&long, &s);
        assert_eq!(key.text.len(), MAX_TEXT_BYTES - 1);
        let style = ComputedStyle {
            text_transform: TextTransform::Uppercase,
            ..s
        };
        let input = InlineInput {
            root: &style,
            items: vec![
                InlineItem::Text {
                    node: 0,
                    style: &style,
                    text: &long,
                },
                InlineItem::Text {
                    node: 1,
                    style: &style,
                    text: "more",
                },
            ],
        };
        let k = flow_key(&input);
        assert!(matches!(&k.parts[1], Part::Text(item) if item.text == "M"));
    }
}

#[cfg(test)]
mod forgetting_tests {
    use super::*;
    use crate::{css::sheet::MediaEnv, style::cascade::Stylist, ui::*, view::Action};

    const SHOWN: &str = "fictional-shown-value";
    const LABEL: &str = "Fictional label";

    #[derive(Clone, Copy)]
    enum Msg {
        Hide,
        Lock,
    }

    struct Page {
        shown: bool,
    }

    impl Program for Page {
        type Msg = Msg;
        fn view(&self) -> El<Msg> {
            let mut root = el("main")
                .child(el("button").id("hide").on_click(Msg::Hide).text("Hide"))
                .child(el("button").id("lock").on_click(Msg::Lock).text("Lock"))
                .child(el("p").text(LABEL));
            if self.shown {
                root = root
                    .child(el("p").text(SHOWN))
                    .child(el("p").text("A ").child(el("b").text(SHOWN)));
            }
            root
        }
        fn update(&mut self, msg: Msg, cx: &mut Context<Msg>) {
            self.shown = false;
            match msg {
                Msg::Hide => cx.forget_text(),
                Msg::Lock => cx.reset_session(),
            }
        }
    }

    fn click(id: &str) -> Runtime<Page, SystemText> {
        let stylist = Stylist::new(MediaEnv {
            width: 400.,
            height: 300.,
            ..Default::default()
        });
        let mut runtime = Runtime::new(Page { shown: true }, stylist, SystemText::new());
        runtime.view_mut().update().unwrap();
        assert!(runtime.view().measure.remembers(SHOWN));
        let doc = &runtime.view().doc;
        let button = doc
            .descendants(doc.root())
            .into_iter()
            .find(|&n| doc.element(n).is_some_and(|e| e.id.as_deref() == Some(id)))
            .unwrap();
        runtime.apply(vec![Action::Click(button)]);
        runtime
    }

    #[test]
    fn a_locked_or_hidden_value_leaves_no_text_behind() {
        for id in ["hide", "lock"] {
            let mut runtime = click(id);
            assert!(!runtime.view().measure.remembers(SHOWN), "{id}");
            runtime.view_mut().update().unwrap();
            assert!(!runtime.view().measure.remembers(SHOWN), "{id}");
            assert!(runtime.view().measure.remembers(LABEL), "{id}");
        }
    }

    #[test]
    fn forgetting_text_keeps_registered_fonts_and_measurements() {
        let mut text = SystemText::new();
        let style = ComputedStyle::default();
        let before = text.measure(LABEL, &style, None);
        let generation = text.generation();
        text.forget();
        assert!(!text.remembers(LABEL));
        assert_eq!(text.measure(LABEL, &style, None), before);
        assert_eq!(text.generation(), generation);
    }
}
