use crate::css::sheet::{FontFace, FontSource};
use crate::layout::TextMeasure;
use crate::style::computed::{ComputedStyle, LineHeight, TextAlign, TextTransform, WhiteSpace};
use parley::fontique::FontInfoOverride;
use parley::{
    Alignment, AlignmentOptions, FontContext, FontData, FontFamily, FontFamilyName, FontStyle,
    FontWeight, Layout, LayoutContext, PositionedLayoutItem, StyleProperty,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

pub const MAX_TEXT_BYTES: usize = 1 << 20;
pub const MAX_FONT_BYTES: usize = 32 << 20;
const MAX_CACHED_LAYOUTS: usize = 4096;
const ROUNDING_SLACK: f32 = 1.0;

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
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    text: String,
    families: Vec<String>,
    size: u32,
    weight: u32,
    italic: bool,
    line_height: (u8, u32),
    letter_spacing: u32,
}

impl Key {
    fn new(text: &str, style: &ComputedStyle) -> Key {
        let line_height = match style.line_height {
            LineHeight::Normal => (0, 0),
            LineHeight::Px(v) => (1, v.to_bits()),
            LineHeight::Number(n) => (2, n.to_bits()),
        };
        Key {
            text: transform_text(text, style.text_transform),
            families: style.font_family.clone(),
            size: style.font_size.to_bits(),
            weight: style.font_weight.to_bits(),
            italic: style.italic,
            line_height,
            letter_spacing: style.letter_spacing.to_bits(),
        }
    }
}

pub struct SystemText {
    fonts: FontContext,
    layouts: LayoutContext<()>,
    cache: HashMap<Key, Layout<()>>,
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
            self.cache.clear();
            self.generation = GENERATIONS.fetch_add(1, Ordering::Relaxed);
        }
        added.len()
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

fn build(
    fonts: &mut FontContext,
    layouts: &mut LayoutContext<()>,
    key: &Key,
    style: &ComputedStyle,
) -> Layout<()> {
    let text = clamp_text(&key.text);
    let mut builder = layouts.ranged_builder(fonts, text, 1.0, true);
    builder.push_default(StyleProperty::FontFamily(FontFamily::List(Cow::Owned(
        family_names(&key.families),
    ))));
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
    builder.build(text)
}

fn clamp_text(text: &str) -> &str {
    if text.len() <= MAX_TEXT_BYTES {
        return text;
    }
    let mut end = MAX_TEXT_BYTES;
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

impl TextMeasure for SystemText {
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
        let width = finite_width(Some(width)).map(|w| w + ROUNDING_SLACK);
        layout.set_alignment(align, AlignmentOptions::default());
        layout.break_all_lines(width.filter(|_| wrap));
        let mut runs = Vec::new();
        for line in layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };
                let run = glyph_run.run();
                let synthesis = run.synthesis();
                let glyphs = glyph_run
                    .positioned_glyphs()
                    .map(|g| PlacedGlyph {
                        id: g.id,
                        x: g.x,
                        y: g.y,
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
                    skew: synthesis.skew(),
                    embolden: synthesis.embolden(),
                    glyphs,
                });
            }
        }
        Some(ShapedText {
            runs,
            width: layout.width(),
            height: layout.height(),
        })
    }

    fn generation(&self) -> u64 {
        self.generation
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
