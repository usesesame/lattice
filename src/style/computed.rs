use super::calc::CalcExpr;
use super::value::{LenCtx, Rgba, color_token, length_px, number, parse_color};
use crate::css::token::{Tok, serialize, split_commas, words};
use std::rc::Rc;
use std::str::FromStr;
use taffy::{
    Dimension, Display, GridAutoTracks, GridPlacement, GridTemplateArea, GridTemplateAreas,
    GridTemplateComponent, GridTemplateTracks, LengthPercentage, LengthPercentageAuto, Overflow,
    Position,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxDisplay {
    None,
    Contents,
    Block,
    FlowRoot,
    Flex,
    Grid,
    Inline,
    InlineBlock,
    InlineFlex,
    InlineGrid,
}

impl BoxDisplay {
    pub fn layout_display(self) -> Display {
        match self {
            BoxDisplay::None | BoxDisplay::Contents => Display::None,
            BoxDisplay::Block | BoxDisplay::Inline | BoxDisplay::InlineBlock => Display::Block,
            BoxDisplay::FlowRoot => Display::FlowRoot,
            BoxDisplay::Flex | BoxDisplay::InlineFlex => Display::Flex,
            BoxDisplay::Grid | BoxDisplay::InlineGrid => Display::Grid,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderStyle {
    None,
    Hidden,
    Solid,
    Dashed,
    Dotted,
    Double,
}

impl BorderStyle {
    fn parse(t: &Tok) -> Option<BorderStyle> {
        let Tok::Ident(i) = t else { return None };
        Some(match i.to_ascii_lowercase().as_str() {
            "none" => BorderStyle::None,
            "hidden" => BorderStyle::Hidden,
            "solid" => BorderStyle::Solid,
            "dashed" => BorderStyle::Dashed,
            "dotted" => BorderStyle::Dotted,
            "double" => BorderStyle::Double,
            _ => return None,
        })
    }

    pub fn draws(self) -> bool {
        !matches!(self, BorderStyle::None | BorderStyle::Hidden)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Corner {
    pub px: f32,
    pub percent: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub inset: bool,
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Option<Rgba>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineHeight {
    Normal,
    Px(f32),
    Number(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Start,
    End,
    Left,
    Right,
    Center,
    Justify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordBreak {
    Normal,
    BreakAll,
    BreakWord,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhiteSpace {
    Normal,
    Nowrap,
    Pre,
    PreWrap,
    PreLine,
    BreakSpaces,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextTransform {
    None,
    Uppercase,
    Lowercase,
    Capitalize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Check {
        checked: bool,
        radio: bool,
        mixed: bool,
    },
    Range(f32),
    Switch(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ComputedStyle {
    pub display: BoxDisplay,
    pub layout: taffy::Style,
    pub border_widths: [f32; 4],
    pub border_styles: [BorderStyle; 4],
    pub border_colors: [Option<Rgba>; 4],
    pub radii: [Corner; 4],
    pub color: Rgba,
    pub placeholder_color: Option<Rgba>,
    pub background_padding_clip: bool,
    pub background_color: Rgba,
    pub background_svg: Option<Rc<crate::svg::data::Image>>,
    pub background_image: Vec<Tok>,
    pub clip_inset: Option<f32>,
    pub clip: Option<[Option<f32>; 4]>,
    pub background_size: Option<[f32; 2]>,
    pub background_position: [f32; 2],
    pub background_repeat: bool,
    pub chain_x: bool,
    pub chain_y: bool,
    pub numeric: Option<parley::setting::Tag>,
    pub variations: Vec<parley::FontVariation>,
    pub features: Vec<parley::FontFeature>,
    pub optical: bool,
    pub synthesis: bool,
    pub brightness: Option<f32>,
    pub mask: Vec<Tok>,
    pub backdrop_blur: Option<f32>,
    pub appearance: Option<bool>,
    pub dark_scheme: Option<bool>,
    pub accent: Option<Rgba>,
    pub object_fit: Option<crate::svg::Fit>,
    pub resize_vertical: bool,
    pub legibility: bool,
    pub control: Option<Control>,
    pub touch_pan: [bool; 2],
    pub opacity: f32,
    pub visible: bool,
    pub z_index: Option<i32>,
    pub order: i32,
    pub box_shadow: Vec<Shadow>,
    pub outline_width: f32,
    pub outline_style: BorderStyle,
    pub outline_color: Option<Rgba>,
    pub outline_offset: f32,
    pub scroll_padding: [Corner; 4],
    pub scroll_margin: [f32; 4],
    pub overflow_anchor: bool,
    pub font_family: Vec<String>,
    pub font_size: f32,
    pub font_weight: f32,
    pub italic: bool,
    pub line_height: LineHeight,
    pub letter_spacing: f32,
    pub text_align: TextAlign,
    pub white_space: WhiteSpace,
    pub word_break: WordBreak,
    pub overflow_wrap: parley::OverflowWrap,
    pub transform: crate::transform::Transform,
    pub transform_origin: crate::transform::Origin,
    pub text_transform: TextTransform,
    pub text_overflow_ellipsis: bool,
    pub content_visibility: ContentVisibility,
    pub unicode_bidi: UnicodeBidi,
    pub decoration_line: u8,
    pub decoration_color: Option<Rgba>,
    pub decoration_thickness: Thickness,
    pub underline_offset: Option<f32>,
    pub decorations: Vec<Decoration>,
    pub contain_intrinsic: [Option<IntrinsicSize>; 2],
    pub container_type: ContainerType,
    pub container_name: Vec<String>,
    pub content: Option<String>,
    pub cursor: String,
    pub pointer_events: bool,
    pub user_select: bool,
    pub scrollbar_parts: Option<Rc<crate::scroll::ScrollbarParts>>,
    pub scrollbar_width: ScrollbarWidth,
    pub scrollbar_gutter: bool,
    pub scrollbar_color: Option<(Option<Rgba>, Option<Rgba>)>,
    pub caret_color: Option<Rgba>,
    pub fill: crate::svg::Paint,
    pub stroke: crate::svg::Paint,
    pub stroke_width: f32,
    pub stroke_linecap: crate::svg::LineCap,
    pub stroke_linejoin: crate::svg::LineJoin,
    pub shape_rendering: crate::svg::ShapeRendering,
    pub motion: crate::motion::spec::MotionStyle,
    pub own: u16,
    pub important: u16,
    pub unrendered: Vec<(String, Vec<Tok>)>,
    pub calcs: Vec<Rc<CalcExpr>>,
}

impl Default for ComputedStyle {
    fn default() -> Self {
        let layout = taffy::Style {
            display: Display::Block,
            position: Position::Static,
            box_sizing: taffy::BoxSizing::ContentBox,
            ..taffy::Style::DEFAULT
        };
        ComputedStyle {
            display: BoxDisplay::Inline,
            layout,
            border_widths: [3.0; 4],
            border_styles: [BorderStyle::None; 4],
            border_colors: [None; 4],
            radii: [Corner::default(); 4],
            color: Rgba::BLACK,
            placeholder_color: None,
            background_padding_clip: false,
            background_color: Rgba::TRANSPARENT,
            background_svg: None,
            background_image: Vec::new(),
            clip: None,
            clip_inset: None,
            background_size: None,
            background_position: [0.; 2],
            background_repeat: true,
            chain_x: true,
            chain_y: true,
            numeric: None,
            variations: Vec::new(),
            features: Vec::new(),
            optical: true,
            synthesis: true,
            brightness: None,
            mask: Vec::new(),
            backdrop_blur: None,
            appearance: None,
            dark_scheme: None,
            accent: None,
            object_fit: None,
            resize_vertical: false,
            legibility: false,
            control: None,
            touch_pan: [true; 2],
            opacity: 1.0,
            visible: true,
            z_index: None,
            order: 0,
            box_shadow: Vec::new(),
            outline_width: 3.0,
            outline_style: BorderStyle::None,
            outline_color: None,
            outline_offset: 0.0,
            scroll_padding: [Corner::default(); 4],
            scroll_margin: [0.0; 4],
            overflow_anchor: true,
            font_family: vec!["sans-serif".into()],
            font_size: 16.0,
            font_weight: 400.0,
            italic: false,
            line_height: LineHeight::Normal,
            letter_spacing: 0.0,
            text_align: TextAlign::Start,
            white_space: WhiteSpace::Normal,
            word_break: WordBreak::Normal,
            overflow_wrap: parley::OverflowWrap::Normal,
            transform: Default::default(),
            transform_origin: Default::default(),
            text_transform: TextTransform::None,
            text_overflow_ellipsis: false,
            content_visibility: ContentVisibility::Visible,
            unicode_bidi: UnicodeBidi::Normal,
            decoration_line: 0,
            decoration_color: None,
            decoration_thickness: Thickness::Auto,
            underline_offset: None,
            decorations: Vec::new(),
            contain_intrinsic: [None, None],
            container_type: ContainerType::Normal,
            container_name: Vec::new(),
            content: None,
            cursor: "auto".into(),
            pointer_events: true,
            user_select: true,
            scrollbar_parts: None,
            scrollbar_width: ScrollbarWidth::Auto,
            scrollbar_gutter: false,
            scrollbar_color: None,
            caret_color: None,
            fill: crate::svg::Paint::Color(Rgba::BLACK),
            stroke: crate::svg::Paint::None,
            stroke_width: 1.0,
            stroke_linecap: crate::svg::LineCap::Butt,
            stroke_linejoin: crate::svg::LineJoin::Miter,
            shape_rendering: crate::svg::ShapeRendering::Auto,
            motion: crate::motion::spec::MotionStyle::default(),
            own: 0,
            important: 0,
            unrendered: Vec::new(),
            calcs: Vec::new(),
        }
    }
}

impl ComputedStyle {
    pub fn same_layout(&self, other: &ComputedStyle) -> bool {
        self.display == other.display
            && self.transform.active() == other.transform.active()
            && self.layout == other.layout
            && self.order == other.order
            && self.legibility == other.legibility
            && self.numeric == other.numeric
            && self.variations == other.variations
            && self.features == other.features
            && self.optical == other.optical
            && self.synthesis == other.synthesis
            && self.font_family == other.font_family
            && self.font_size == other.font_size
            && self.font_weight == other.font_weight
            && self.italic == other.italic
            && self.line_height == other.line_height
            && self.letter_spacing == other.letter_spacing
            && self.text_align == other.text_align
            && self.white_space == other.white_space
            && self.word_break == other.word_break
            && self.overflow_wrap == other.overflow_wrap
            && self.text_transform == other.text_transform
            && self.content_visibility == other.content_visibility
            && self.unicode_bidi == other.unicode_bidi
            && self.contain_intrinsic == other.contain_intrinsic
            && self.container_type == other.container_type
            && self.container_name == other.container_name
            && self.content == other.content
    }

    pub fn finish(&mut self) {
        self.layout.display = self.display.layout_display();
        self.layout.contain = if self.container_type != ContainerType::Normal {
            taffy::Contain::LAYOUT
        } else {
            taffy::Contain::NONE
        };
        let widths = std::array::from_fn::<f32, 4, _>(|i| {
            if self.border_styles[i].draws() {
                self.border_widths[i]
            } else {
                0.0
            }
        });
        self.layout.border = taffy::Rect {
            top: LengthPercentage::length(widths[0]),
            right: LengthPercentage::length(widths[1]),
            bottom: LengthPercentage::length(widths[2]),
            left: LengthPercentage::length(widths[3]),
        };
    }

    pub fn used_border_widths(&self) -> [f32; 4] {
        std::array::from_fn(|i| {
            if self.border_styles[i].draws() {
                self.border_widths[i]
            } else {
                0.0
            }
        })
    }

    pub fn border_color(&self, side: usize) -> Rgba {
        self.border_colors[side].unwrap_or(self.color)
    }

    pub fn line_height_px(&self) -> f32 {
        match self.line_height {
            LineHeight::Normal => super::value::finite_px(self.font_size * 1.2),
            LineHeight::Px(v) => v,
            LineHeight::Number(n) => super::value::finite_px(n * self.font_size),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ContentVisibility {
    #[default]
    Visible,
    Auto,
    Hidden,
}

pub const UNDERLINE: u8 = 1;
pub const OVERLINE: u8 = 2;
pub const LINE_THROUGH: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Thickness {
    #[default]
    Auto,
    FromFont,
    Px(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decoration {
    pub lines: u8,
    pub color: Rgba,
    pub thickness: Thickness,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum UnicodeBidi {
    #[default]
    Normal,
    Isolate,
    Plaintext,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ContainerType {
    #[default]
    Normal,
    InlineSize,
    Size,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IntrinsicSize {
    pub remembered: bool,
    pub px: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ScrollbarWidth {
    #[default]
    Auto,
    Thin,
    None,
}

pub const INHERITED: &[&str] = &[
    "text-underline-offset",
    "scrollbar-color",
    "caret-color",
    "fill",
    "stroke",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "shape-rendering",
    "color",
    "font-variant-numeric",
    "font-variation-settings",
    "font-feature-settings",
    "font-optical-sizing",
    "font-synthesis",
    "color-scheme",
    "accent-color",
    "text-rendering",
    "font-family",
    "font-size",
    "font-weight",
    "font-style",
    "line-height",
    "letter-spacing",
    "text-align",
    "white-space",
    "word-break",
    "overflow-wrap",
    "text-transform",
    "visibility",
    "cursor",
    "pointer-events",
];

pub fn native_default(name: &str) -> Option<&'static str> {
    match name {
        "list-style" | "list-style-type" => Some("none"),
        "scroll-behavior" => Some("auto"),
        "-webkit-font-smoothing" => Some("antialiased"),
        "-moz-osx-font-smoothing" => Some("grayscale"),
        _ => None,
    }
}

pub const UNRENDERED: &[&str] = &["will-change"];

macro_rules! transfer {
    ($name:expr, $dst:ident, $src:ident, { $($n:literal => ($($f:tt)+)),* $(,)? }) => {
        match $name {
            $($n => { $dst.$($f)+ = $src.$($f)+.clone(); true })*
            _ => false,
        }
    };
}

pub fn transfer_longhand(name: &str, dst: &mut ComputedStyle, src: &ComputedStyle) -> bool {
    if CALC_PROPERTIES.contains(&name) {
        for c in &src.calcs {
            if !dst.calcs.iter().any(|d| Rc::ptr_eq(d, c)) {
                dst.calcs.push(c.clone());
            }
        }
    }
    if name == "background-image" {
        dst.background_svg = src.background_svg.clone();
    }
    if transfer!(name, dst, src, {
        "display" => (display),
        "position" => (layout.position),
        "box-sizing" => (layout.box_sizing),
        "top" => (layout.inset.top),
        "right" => (layout.inset.right),
        "bottom" => (layout.inset.bottom),
        "left" => (layout.inset.left),
        "width" => (layout.size.width),
        "height" => (layout.size.height),
        "min-width" => (layout.min_size.width),
        "min-height" => (layout.min_size.height),
        "max-width" => (layout.max_size.width),
        "max-height" => (layout.max_size.height),
        "aspect-ratio" => (layout.aspect_ratio),
        "margin-top" => (layout.margin.top),
        "margin-right" => (layout.margin.right),
        "margin-bottom" => (layout.margin.bottom),
        "margin-left" => (layout.margin.left),
        "padding-top" => (layout.padding.top),
        "padding-right" => (layout.padding.right),
        "padding-bottom" => (layout.padding.bottom),
        "padding-left" => (layout.padding.left),
        "row-gap" => (layout.gap.height),
        "column-gap" => (layout.gap.width),
        "flex-direction" => (layout.flex_direction),
        "flex-wrap" => (layout.flex_wrap),
        "flex-grow" => (layout.flex_grow),
        "flex-shrink" => (layout.flex_shrink),
        "flex-basis" => (layout.flex_basis),
        "align-items" => (layout.align_items),
        "align-self" => (layout.align_self),
        "align-content" => (layout.align_content),
        "justify-content" => (layout.justify_content),
        "justify-items" => (layout.justify_items),
        "justify-self" => (layout.justify_self),
        "grid-auto-flow" => (layout.grid_auto_flow),
        "grid-auto-rows" => (layout.grid_auto_rows),
        "grid-auto-columns" => (layout.grid_auto_columns),
        "grid-template-areas" => (layout.grid_template_areas),
        "grid-row-start" => (layout.grid_row.start),
        "grid-row-end" => (layout.grid_row.end),
        "grid-column-start" => (layout.grid_column.start),
        "grid-column-end" => (layout.grid_column.end),
        "overflow-x" => (layout.overflow.x),
        "overflow-y" => (layout.overflow.y),
        "border-top-width" => (border_widths[0]),
        "border-right-width" => (border_widths[1]),
        "border-bottom-width" => (border_widths[2]),
        "border-left-width" => (border_widths[3]),
        "border-top-style" => (border_styles[0]),
        "border-right-style" => (border_styles[1]),
        "border-bottom-style" => (border_styles[2]),
        "border-left-style" => (border_styles[3]),
        "border-top-color" => (border_colors[0]),
        "border-right-color" => (border_colors[1]),
        "border-bottom-color" => (border_colors[2]),
        "border-left-color" => (border_colors[3]),
        "border-top-left-radius" => (radii[0]),
        "border-top-right-radius" => (radii[1]),
        "border-bottom-right-radius" => (radii[2]),
        "border-bottom-left-radius" => (radii[3]),
        "color" => (color),
        "background-clip" => (background_padding_clip),
        "background-color" => (background_color),
        "background-image" => (background_image),
        "clip" => (clip),
        "clip-path" => (clip_inset),
        "background-size" => (background_size),
        "background-position" => (background_position),
        "background-repeat" => (background_repeat),
        "overscroll-behavior-x" => (chain_x),
        "overscroll-behavior-y" => (chain_y),
        "font-variant-numeric" => (numeric),
        "font-variation-settings" => (variations),
        "font-feature-settings" => (features),
        "font-optical-sizing" => (optical),
        "font-synthesis" => (synthesis),
        "filter" => (brightness),
        "mask-image" => (mask),
        "backdrop-filter" => (backdrop_blur),
        "appearance" => (appearance),
        "color-scheme" => (dark_scheme),
        "accent-color" => (accent),
        "object-fit" => (object_fit),
        "resize" => (resize_vertical),
        "text-rendering" => (legibility),
        "touch-action" => (touch_pan),
        "opacity" => (opacity),
        "visibility" => (visible),
        "z-index" => (z_index),
        "order" => (order),
        "box-shadow" => (box_shadow),
        "outline-width" => (outline_width),
        "outline-style" => (outline_style),
        "outline-color" => (outline_color),
        "outline-offset" => (outline_offset),
        "scroll-padding-top" => (scroll_padding[0]),
        "scroll-padding-right" => (scroll_padding[1]),
        "scroll-padding-bottom" => (scroll_padding[2]),
        "scroll-padding-left" => (scroll_padding[3]),
        "scroll-margin-top" => (scroll_margin[0]),
        "scroll-margin-right" => (scroll_margin[1]),
        "scroll-margin-bottom" => (scroll_margin[2]),
        "scroll-margin-left" => (scroll_margin[3]),
        "overflow-anchor" => (overflow_anchor),
        "font-family" => (font_family),
        "font-size" => (font_size),
        "font-weight" => (font_weight),
        "font-style" => (italic),
        "line-height" => (line_height),
        "letter-spacing" => (letter_spacing),
        "text-align" => (text_align),
        "white-space" => (white_space),
        "word-break" => (word_break),
        "overflow-wrap" => (overflow_wrap),
        "transform" => (transform),
        "transform-origin" => (transform_origin),
        "text-transform" => (text_transform),
        "text-overflow" => (text_overflow_ellipsis),
        "content-visibility" => (content_visibility),
        "unicode-bidi" => (unicode_bidi),
        "text-decoration-line" => (decoration_line),
        "text-decoration-color" => (decoration_color),
        "text-decoration-thickness" => (decoration_thickness),
        "text-underline-offset" => (underline_offset),
        "contain-intrinsic-width" => (contain_intrinsic[0]),
        "contain-intrinsic-height" => (contain_intrinsic[1]),
        "container-type" => (container_type),
        "container-name" => (container_name),
        "content" => (content),
        "cursor" => (cursor),
        "pointer-events" => (pointer_events),
        "user-select" => (user_select),
        "scrollbar-width" => (scrollbar_width),
        "scrollbar-gutter" => (scrollbar_gutter),
        "scrollbar-color" => (scrollbar_color),
        "caret-color" => (caret_color),
        "fill" => (fill),
        "stroke" => (stroke),
        "stroke-width" => (stroke_width),
        "stroke-linecap" => (stroke_linecap),
        "stroke-linejoin" => (stroke_linejoin),
        "shape-rendering" => (shape_rendering),
    }) {
        return true;
    }
    match name {
        n if native_default(n).is_some() => true,
        "text-decoration-style" => true,
        "grid-template-columns" => {
            dst.layout.grid_template_columns = src.layout.grid_template_columns.clone();
            dst.layout.grid_template_column_names = src.layout.grid_template_column_names.clone();
            true
        }
        "grid-template-rows" => {
            dst.layout.grid_template_rows = src.layout.grid_template_rows.clone();
            dst.layout.grid_template_row_names = src.layout.grid_template_row_names.clone();
            true
        }
        _ if crate::motion::spec::is_longhand(name) => {
            crate::motion::spec::transfer(&mut dst.motion, &src.motion, name)
        }
        _ if UNRENDERED.contains(&name) => {
            dst.unrendered.retain(|(n, _)| n != name);
            if let Some(v) = src.unrendered.iter().find(|(n, _)| n == name) {
                dst.unrendered.push(v.clone());
            }
            true
        }
        _ => false,
    }
}

fn tparse<T: FromStr>(toks: &[Tok]) -> Option<T> {
    serialize(toks).parse().ok()
}

fn zero_px(toks: &[Tok]) -> Vec<Tok> {
    toks.iter()
        .map(|t| match t {
            Tok::Number(v) if *v == 0.0 => Tok::Dim(0.0, "px".into()),
            Tok::Func(name, inner) => Tok::Func(name.clone(), zero_px(inner)),
            other => other.clone(),
        })
        .collect()
}

fn tlen<T: FromStr>(toks: &[Tok]) -> Option<T> {
    tparse(&zero_px(toks))
}

fn ident(toks: &[Tok]) -> Option<String> {
    match words(toks).as_slice() {
        [Tok::Ident(i)] => Some(i.to_ascii_lowercase()),
        _ => None,
    }
}

fn single(toks: &[Tok]) -> Option<&Tok> {
    match words(toks).as_slice() {
        [t] => Some(*t),
        _ => None,
    }
}

fn line_width(t: &Tok) -> Option<f32> {
    match t {
        Tok::Ident(i) => match i.to_ascii_lowercase().as_str() {
            "thin" => Some(1.0),
            "medium" => Some(3.0),
            "thick" => Some(5.0),
            _ => None,
        },
        other => length_px(other).filter(|v| *v >= 0.0),
    }
}

const CALC_PROPERTIES: &[&str] = &[
    "top",
    "right",
    "bottom",
    "left",
    "width",
    "height",
    "min-width",
    "min-height",
    "max-width",
    "max-height",
    "margin-top",
    "margin-right",
    "margin-bottom",
    "margin-left",
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
    "row-gap",
    "column-gap",
    "flex-basis",
];

trait FromCalc: Sized {
    fn from_calc(handle: taffy::CalcHandle) -> Self;
}

impl FromCalc for Dimension {
    fn from_calc(handle: taffy::CalcHandle) -> Self {
        Dimension::calc(handle)
    }
}

impl FromCalc for LengthPercentage {
    fn from_calc(handle: taffy::CalcHandle) -> Self {
        LengthPercentage::calc(handle)
    }
}

impl FromCalc for LengthPercentageAuto {
    fn from_calc(handle: taffy::CalcHandle) -> Self {
        LengthPercentageAuto::calc(handle)
    }
}

fn clen<T: FromStr + FromCalc>(
    toks: &[Tok],
    calcs: &mut Vec<Rc<CalcExpr>>,
    nonneg: bool,
) -> Option<T> {
    if nonneg
        && match single(toks)? {
            Tok::Dim(v, _) | Tok::Percent(v) => *v < 0.0,
            Tok::Number(v) => *v < 0.0,
            _ => false,
        }
    {
        return None;
    }
    if let Some(v) = tlen(toks) {
        return Some(v);
    }
    let Tok::Func(name, inner) = single(toks)? else {
        return None;
    };
    let parsed = CalcExpr::parse(name, inner)?;
    let expr = intern_calc(if nonneg {
        CalcExpr::Max(vec![
            parsed,
            CalcExpr::Linear {
                px: 0.0,
                percent: 0.0,
            },
        ])
    } else {
        parsed
    });
    let handle = crate::layout::tree::calc_handle(&expr);
    calcs.push(expr);
    Some(T::from_calc(handle))
}

const MAX_INTERNED_CALCS: usize = 4096;

thread_local! {
    static CALC_INTERN: std::cell::RefCell<Vec<Rc<CalcExpr>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn intern_calc(expr: CalcExpr) -> Rc<CalcExpr> {
    CALC_INTERN.with(|table| {
        let mut table = table.borrow_mut();
        if let Some(found) = table.iter().find(|e| ***e == expr) {
            return found.clone();
        }
        let rc = Rc::new(expr);
        if table.len() >= MAX_INTERNED_CALCS {
            table.clear();
        }
        table.push(rc.clone());
        rc
    })
}

fn lpa(toks: &[Tok], calcs: &mut Vec<Rc<CalcExpr>>, nonneg: bool) -> Option<LengthPercentageAuto> {
    clen(toks, calcs, nonneg)
}

fn lp(toks: &[Tok], calcs: &mut Vec<Rc<CalcExpr>>) -> Option<LengthPercentage> {
    match single(toks)? {
        Tok::Ident(i) if i.eq_ignore_ascii_case("normal") => Some(LengthPercentage::length(0.0)),
        _ => clen(toks, calcs, true),
    }
}

fn max_size(toks: &[Tok], calcs: &mut Vec<Rc<CalcExpr>>) -> Option<LengthPercentageAuto> {
    match ident(toks).as_deref() {
        Some("none") => Some(LengthPercentageAuto::auto()),
        _ => lpa(toks, calcs, true),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum MathKind {
    Length,
    Number,
    Integer,
}

pub struct MathRange {
    pub kinds: &'static [MathKind],
    pub min: f32,
    pub max: f32,
}

pub const MIN_RATIO: f64 = 1.0e-4;
pub const MAX_RATIO: f64 = 1.0e4;

fn ratio(a: f64, b: f64) -> Option<f32> {
    let r = a / b;
    if a == 0.0 || b == 0.0 || !r.is_finite() {
        None
    } else {
        Some(r.clamp(MIN_RATIO, MAX_RATIO) as f32)
    }
}

pub fn math_range(name: &str) -> Option<MathRange> {
    use MathKind::*;
    let any = super::value::MAX_PX;
    let (kinds, min, max): (&'static [MathKind], f32, f32) = match name {
        "width"
        | "height"
        | "min-width"
        | "min-height"
        | "max-width"
        | "max-height"
        | "padding-top"
        | "padding-right"
        | "padding-bottom"
        | "padding-left"
        | "row-gap"
        | "column-gap"
        | "flex-basis"
        | "border-top-width"
        | "border-right-width"
        | "border-bottom-width"
        | "border-left-width"
        | "outline-width"
        | "border-top-left-radius"
        | "border-top-right-radius"
        | "border-bottom-right-radius"
        | "border-bottom-left-radius"
        | "font-size" => (&[Length], 0.0, any),
        "top" | "right" | "bottom" | "left" | "margin-top" | "margin-right" | "margin-bottom"
        | "margin-left" | "letter-spacing" | "outline-offset" => (&[Length], -any, any),
        "line-height" => (&[Length, Number], 0.0, any),
        "flex-grow" | "flex-shrink" => (&[Number], 0.0, MAX_FACTOR),
        "opacity" => (&[Number], 0.0, 1.0),
        "font-weight" => (&[Number], 1.0, 1000.0),
        "z-index" | "order" => (&[Integer], i32::MIN as f32, i32::MAX as f32),
        _ => return None,
    };
    Some(MathRange { kinds, min, max })
}

const MAX_FACTOR: f32 = 1.0e6;

fn font_settings<T>(
    toks: &[Tok],
    parse: impl Fn(parley::setting::Tag, &[&Tok]) -> Option<T>,
) -> Option<Vec<T>> {
    if ident(toks).as_deref() == Some("normal") {
        return Some(Vec::new());
    }
    let mut settings = Vec::new();
    for (i, part) in toks.split(|t| matches!(t, Tok::Comma)).enumerate() {
        if i >= 64 {
            return None;
        }
        let w = words(part);
        let [Tok::Str(name), rest @ ..] = w.as_slice() else {
            return None;
        };
        let tag = parley::setting::Tag::parse(name)?;
        let value = parse(tag, rest)?;
        settings.retain(|(old, _)| *old != tag);
        settings.push((tag, value));
    }
    Some(settings.into_iter().map(|(_, value)| value).collect())
}

fn clip_rect(toks: &[Tok]) -> Option<Option<[Option<f32>; 4]>> {
    if ident(toks).as_deref() == Some("auto") {
        return Some(None);
    }
    let Tok::Func(name, args) = single(toks)? else {
        return None;
    };
    if name != "rect" {
        return None;
    }
    let parts = split_commas(args);
    let edges = if parts.len() == 1 {
        words(args)
    } else if parts.len() == 4 {
        parts
            .iter()
            .map(|p| single(p))
            .collect::<Option<Vec<_>>>()?
    } else {
        return None;
    };
    if edges.len() != 4 {
        return None;
    }
    let mut rect = [None; 4];
    for (out, edge) in rect.iter_mut().zip(edges) {
        if !matches!(edge,Tok::Ident(i) if i.eq_ignore_ascii_case("auto")) {
            *out = Some(length_px(edge)?);
        }
    }
    Some(Some(rect))
}

fn intrinsic_size(toks: &[Tok]) -> Option<Option<IntrinsicSize>> {
    let w = words(toks);
    let (remembered, rest) = match w.as_slice() {
        [Tok::Ident(a), rest @ ..] if a.eq_ignore_ascii_case("auto") => (true, rest),
        rest => (false, rest),
    };
    match rest {
        [Tok::Ident(n)] if !remembered && n.eq_ignore_ascii_case("none") => Some(None),
        [t] => length_px(t)
            .filter(|v| v.is_finite())
            .and_then(nonneg)
            .map(|px| Some(IntrinsicSize { remembered, px })),
        _ => None,
    }
}

pub const MAX_CONTENT_CHARS: usize = 256;

fn content_value(toks: &[Tok]) -> Option<Option<String>> {
    let w = words(toks);
    match w.as_slice() {
        [Tok::Ident(n)] if matches!(n.to_ascii_lowercase().as_str(), "none" | "normal") => {
            return Some(None);
        }
        [] => return None,
        _ => {}
    }
    let mut out = String::new();
    for t in w {
        match t {
            Tok::Str(v) => out.push_str(v),
            _ => return None,
        }
    }
    Some(Some(out.chars().take(MAX_CONTENT_CHARS).collect()))
}

fn nonneg(v: f32) -> Option<f32> {
    (v >= 0.0).then_some(v)
}

const MAX_TEMPLATE_TRACKS: usize = 1000;
const MAX_TEMPLATE_CELLS: usize = 4096;

fn parse_template_areas(toks: &[Tok]) -> Option<Option<GridTemplateAreas<String>>> {
    if ident(toks).as_deref() == Some("none") {
        return Some(None);
    }
    let rows: Vec<Vec<String>> = words(toks)
        .into_iter()
        .map(|t| match t {
            Tok::Str(s) => Some(
                s.split_ascii_whitespace()
                    .map(str::to_string)
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let columns = rows.first()?.len();
    if columns == 0
        || columns > MAX_TEMPLATE_TRACKS
        || rows.len() > MAX_TEMPLATE_TRACKS
        || rows.len() * columns > MAX_TEMPLATE_CELLS
        || rows.iter().any(|r| r.len() != columns)
    {
        return None;
    }
    let mut areas: Vec<GridTemplateArea<String>> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        for (c, name) in row.iter().enumerate() {
            if name.chars().all(|ch| ch == '.') || seen.contains(name) {
                continue;
            }
            seen.push(name.clone());
            let width = row[c..].iter().take_while(|n| *n == name).count();
            let height = rows[r..].iter().take_while(|row| row[c] == *name).count();
            let cells = rows
                .iter()
                .flat_map(|row| row.iter())
                .filter(|n| *n == name)
                .count();
            if cells != width * height {
                return None;
            }
            for row in &rows[r..r + height] {
                if row[c..c + width].iter().any(|n| n != name) {
                    return None;
                }
            }
            areas.push(GridTemplateArea {
                name: name.clone(),
                row_start: r as u16 + 1,
                row_end: (r + height) as u16 + 1,
                column_start: c as u16 + 1,
                column_end: (c + width) as u16 + 1,
            });
        }
    }
    Some(Some(GridTemplateAreas {
        areas,
        row_count: rows.len() as u16,
        column_count: columns as u16,
    }))
}

fn parse_shadows(toks: &[Tok]) -> Option<Vec<Shadow>> {
    if ident(toks).as_deref() == Some("none") {
        return Some(Vec::new());
    }
    split_commas(toks)
        .iter()
        .map(|part| {
            let mut inset = false;
            let mut lengths = Vec::new();
            let mut color = None;
            for t in words(part) {
                if matches!(t, Tok::Ident(i) if i.eq_ignore_ascii_case("inset")) {
                    if inset {
                        return None;
                    }
                    inset = true;
                } else if let Some(v) = length_px(t) {
                    if color.is_some() && lengths.is_empty() {
                        return None;
                    }
                    lengths.push(v);
                } else {
                    let c = color_token(t, Rgba::BLACK)?;
                    if color.is_some() {
                        return None;
                    }
                    let is_current =
                        matches!(t, Tok::Ident(i) if i.eq_ignore_ascii_case("currentcolor"));
                    color = Some(if is_current { None } else { Some(c) });
                }
            }
            if !(2..=4).contains(&lengths.len()) || lengths.get(2).is_some_and(|b| *b < 0.0) {
                return None;
            }
            Some(Shadow {
                inset,
                x: lengths[0],
                y: lengths[1],
                blur: lengths.get(2).copied().unwrap_or(0.0),
                spread: lengths.get(3).copied().unwrap_or(0.0),
                color: color.unwrap_or(None),
            })
        })
        .collect()
}

fn color_or_current(toks: &[Tok]) -> Option<Option<Rgba>> {
    let t = single(toks)?;
    if matches!(t, Tok::Ident(i) if i.eq_ignore_ascii_case("currentcolor")) {
        return Some(None);
    }
    color_token(t, Rgba::BLACK).map(Some)
}

fn svg_paint(toks: &[Tok]) -> Option<crate::svg::Paint> {
    if ident(toks).as_deref() == Some("none") {
        return Some(crate::svg::Paint::None);
    }
    Some(match color_or_current(toks)? {
        None => crate::svg::Paint::CurrentColor,
        Some(c) => crate::svg::Paint::Color(c),
    })
}

fn scroll_padding(toks: &[Tok]) -> Option<Corner> {
    match words(toks).as_slice() {
        [Tok::Ident(i)] if i.eq_ignore_ascii_case("auto") => Some(Corner::default()),
        _ => corner(toks),
    }
}

fn corner(toks: &[Tok]) -> Option<Corner> {
    match words(toks).as_slice() {
        [Tok::Percent(p)] if *p >= 0.0 => Some(Corner {
            px: 0.0,
            percent: *p,
        }),
        [t] => length_px(t)
            .and_then(nonneg)
            .map(|px| Corner { px, percent: 0.0 }),
        _ => None,
    }
}

pub fn set_longhand(name: &str, toks: &[Tok], s: &mut ComputedStyle, ctx: &LenCtx) -> bool {
    let set = |ok: Option<()>| ok.is_some();
    match name {
        "transform" => set(crate::transform::Transform::parse(toks).map(|v| s.transform = v)),
        "transform-origin" => {
            set(crate::transform::Origin::parse(toks).map(|v| s.transform_origin = v))
        }
        "display" => set(ident(toks).and_then(|v| {
            s.display = match v.as_str() {
                "none" => BoxDisplay::None,
                "contents" => BoxDisplay::Contents,
                "block" => BoxDisplay::Block,
                "flow-root" => BoxDisplay::FlowRoot,
                "flex" => BoxDisplay::Flex,
                "grid" => BoxDisplay::Grid,
                "inline" => BoxDisplay::Inline,
                "inline-block" => BoxDisplay::InlineBlock,
                "inline-flex" => BoxDisplay::InlineFlex,
                "inline-grid" => BoxDisplay::InlineGrid,
                _ => return None,
            };
            Some(())
        })),
        "position" => set(ident(toks).and_then(|v| {
            s.layout.position = match v.as_str() {
                "static" => Position::Static,
                "relative" | "sticky" => Position::Relative,
                "absolute" => Position::Absolute,
                "fixed" => Position::Fixed,
                _ => return None,
            };
            Some(())
        })),
        "box-sizing" => set(tparse(toks).map(|v| s.layout.box_sizing = v)),
        "top" => set(lpa(toks, &mut s.calcs, false).map(|v| s.layout.inset.top = v)),
        "right" => set(lpa(toks, &mut s.calcs, false).map(|v| s.layout.inset.right = v)),
        "bottom" => set(lpa(toks, &mut s.calcs, false).map(|v| s.layout.inset.bottom = v)),
        "left" => set(lpa(toks, &mut s.calcs, false).map(|v| s.layout.inset.left = v)),
        "width" => {
            set(clen::<Dimension>(toks, &mut s.calcs, true).map(|v| s.layout.size.width = v))
        }
        "height" => {
            set(clen::<Dimension>(toks, &mut s.calcs, true).map(|v| s.layout.size.height = v))
        }
        "min-width" => set(lpa(toks, &mut s.calcs, true).map(|v| s.layout.min_size.width = v)),
        "min-height" => set(lpa(toks, &mut s.calcs, true).map(|v| s.layout.min_size.height = v)),
        "max-width" => set(max_size(toks, &mut s.calcs).map(|v| s.layout.max_size.width = v)),
        "max-height" => set(max_size(toks, &mut s.calcs).map(|v| s.layout.max_size.height = v)),
        "aspect-ratio" => set(match words(toks).as_slice() {
            [Tok::Ident(i)] if i.eq_ignore_ascii_case("auto") => Some(None),
            [Tok::Number(a)] if *a >= 0.0 => Some(ratio(*a, 1.0)),
            [Tok::Number(a), Tok::Delim('/'), Tok::Number(b)] if *a >= 0.0 && *b >= 0.0 => {
                Some(ratio(*a, *b))
            }
            _ => None,
        }
        .map(|v| s.layout.aspect_ratio = v)),
        "margin-top" => set(lpa(toks, &mut s.calcs, false).map(|v| s.layout.margin.top = v)),
        "margin-right" => set(lpa(toks, &mut s.calcs, false).map(|v| s.layout.margin.right = v)),
        "margin-bottom" => set(lpa(toks, &mut s.calcs, false).map(|v| s.layout.margin.bottom = v)),
        "margin-left" => set(lpa(toks, &mut s.calcs, false).map(|v| s.layout.margin.left = v)),
        "padding-top" => set(lp(toks, &mut s.calcs).map(|v| s.layout.padding.top = v)),
        "padding-right" => set(lp(toks, &mut s.calcs).map(|v| s.layout.padding.right = v)),
        "padding-bottom" => set(lp(toks, &mut s.calcs).map(|v| s.layout.padding.bottom = v)),
        "padding-left" => set(lp(toks, &mut s.calcs).map(|v| s.layout.padding.left = v)),
        "row-gap" => set(lp(toks, &mut s.calcs).map(|v| s.layout.gap.height = v)),
        "column-gap" => set(lp(toks, &mut s.calcs).map(|v| s.layout.gap.width = v)),
        "flex-direction" => set(tparse(toks).map(|v| s.layout.flex_direction = v)),
        "flex-wrap" => set(tparse(toks).map(|v| s.layout.flex_wrap = v)),
        "flex-grow" => set(single(toks)
            .and_then(number)
            .and_then(nonneg)
            .map(|v| s.layout.flex_grow = v.min(MAX_FACTOR))),
        "flex-shrink" => set(single(toks)
            .and_then(number)
            .and_then(nonneg)
            .map(|v| s.layout.flex_shrink = v.min(MAX_FACTOR))),
        "flex-basis" => set(match ident(toks).as_deref() {
            Some("content") => Some(Dimension::max_content()),
            _ => clen::<Dimension>(toks, &mut s.calcs, true),
        }
        .map(|v| s.layout.flex_basis = v)),
        "align-items" => set(tparse(toks).map(|v| s.layout.align_items = v)),
        "justify-items" => set(tparse(toks).map(|v| s.layout.justify_items = v)),
        "align-self" => set(match ident(toks).as_deref() {
            Some("auto") => Some(None),
            _ => tparse(toks).map(Some),
        }
        .map(|v| s.layout.align_self = v)),
        "justify-self" => set(match ident(toks).as_deref() {
            Some("auto") => Some(None),
            _ => tparse(toks).map(Some),
        }
        .map(|v| s.layout.justify_self = v)),
        "align-content" => set(tparse(toks).map(|v| s.layout.align_content = v)),
        "justify-content" => set(tparse(toks).map(|v| s.layout.justify_content = v)),
        "grid-template-columns" | "grid-template-rows" => {
            let parsed: Option<GridTemplateTracks<String, GridTemplateComponent<String>>> =
                if ident(toks).as_deref() == Some("none") {
                    Some(GridTemplateTracks::default())
                } else {
                    tlen(toks)
                };
            set(parsed.map(|t| {
                if name == "grid-template-columns" {
                    s.layout.grid_template_columns = t.tracks;
                    s.layout.grid_template_column_names = t.line_names;
                } else {
                    s.layout.grid_template_rows = t.tracks;
                    s.layout.grid_template_row_names = t.line_names;
                }
            }))
        }
        "grid-template-areas" => {
            set(parse_template_areas(toks).map(|v| s.layout.grid_template_areas = v))
        }
        "grid-auto-flow" => set(tparse(toks).map(|v| s.layout.grid_auto_flow = v)),
        "grid-auto-rows" => {
            set(tlen::<GridAutoTracks>(toks).map(|v| s.layout.grid_auto_rows = v.0))
        }
        "grid-auto-columns" => {
            set(tlen::<GridAutoTracks>(toks).map(|v| s.layout.grid_auto_columns = v.0))
        }
        "grid-row-start" => set(tparse::<GridPlacement>(toks).map(|v| s.layout.grid_row.start = v)),
        "grid-row-end" => set(tparse::<GridPlacement>(toks).map(|v| s.layout.grid_row.end = v)),
        "grid-column-start" => {
            set(tparse::<GridPlacement>(toks).map(|v| s.layout.grid_column.start = v))
        }
        "grid-column-end" => {
            set(tparse::<GridPlacement>(toks).map(|v| s.layout.grid_column.end = v))
        }
        "overflow-x" | "overflow-y" => set(ident(toks).and_then(|v| {
            let o = match v.as_str() {
                "visible" => Overflow::Visible,
                "hidden" => Overflow::Hidden,
                "clip" => Overflow::Clip,
                "scroll" | "auto" => Overflow::Scroll,
                _ => return None,
            };
            if name == "overflow-x" {
                s.layout.overflow.x = o;
            } else {
                s.layout.overflow.y = o;
            }
            Some(())
        })),
        "border-top-width" | "border-right-width" | "border-bottom-width" | "border-left-width" => {
            set(single(toks)
                .and_then(line_width)
                .map(|v| s.border_widths[side_index(name)] = v))
        }
        "border-top-style" | "border-right-style" | "border-bottom-style" | "border-left-style" => {
            set(single(toks)
                .and_then(BorderStyle::parse)
                .map(|v| s.border_styles[side_index(name)] = v))
        }
        "border-top-color" | "border-right-color" | "border-bottom-color" | "border-left-color" => {
            set(color_or_current(toks).map(|v| s.border_colors[side_index(name)] = v))
        }
        "border-top-left-radius" => set(corner(toks).map(|v| s.radii[0] = v)),
        "border-top-right-radius" => set(corner(toks).map(|v| s.radii[1] = v)),
        "border-bottom-right-radius" => set(corner(toks).map(|v| s.radii[2] = v)),
        "border-bottom-left-radius" => set(corner(toks).map(|v| s.radii[3] = v)),
        "color" => set(parse_color(toks, s.color).map(|v| s.color = v)),
        "background-clip" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "border-box" => Some(false),
                "padding-box" => Some(true),
                _ => None,
            })
            .map(|v| s.background_padding_clip = v)),
        "background-color" => set(parse_color(toks, s.color).map(|v| s.background_color = v)),
        "overscroll-behavior-x" | "overscroll-behavior-y" => set(ident(toks).and_then(|v| {
            let chain = match v.as_str() {
                "auto" => true,
                "none" | "contain" => false,
                _ => return None,
            };
            if name.ends_with('x') {
                s.chain_x = chain;
            } else {
                s.chain_y = chain;
            }
            Some(())
        })),
        "mask-image" => set(match single(toks) {
            Some(Tok::Ident(i)) if i.eq_ignore_ascii_case("none") => Some(Vec::new()),
            Some(Tok::Func(_, args)) if args.len() <= 256 && crate::paint::valid_mask(toks) => {
                Some(toks.to_vec())
            }
            _ => None,
        }
        .map(|v| s.mask = v)),
        "backdrop-filter" => set(match single(toks) {
            Some(Tok::Ident(i)) if i.eq_ignore_ascii_case("none") => Some(None),
            Some(Tok::Func(n, args)) if n == "blur" => match words(args).as_slice() {
                [] => Some(0.),
                [t] => length_px(t),
                _ => None,
            }
            .filter(|v| (0.0..=32.).contains(v))
            .map(Some),
            _ => None,
        }
        .map(|v| s.backdrop_blur = v)),
        n if native_default(n).is_some() => ident(toks).as_deref() == native_default(n),
        "appearance" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "none" => Some(false),
                "auto" => Some(true),
                _ => None,
            })
            .map(|v| s.appearance = Some(v))),
        "color-scheme" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "normal" => Some(None),
                "dark" => Some(Some(true)),
                "light" => Some(Some(false)),
                _ => None,
            })
            .map(|v| s.dark_scheme = v)),
        "accent-color" => set(if ident(toks).as_deref() == Some("auto") {
            Some(None)
        } else {
            parse_color(toks, s.color).map(Some)
        }
        .map(|v| s.accent = v)),
        "object-fit" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "contain" => Some(crate::svg::Fit::Meet),
                "fill" => Some(crate::svg::Fit::Stretch),
                _ => None,
            })
            .map(|v| s.object_fit = Some(v))),
        "resize" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "vertical" => Some(true),
                "none" => Some(false),
                _ => None,
            })
            .map(|v| s.resize_vertical = v)),
        "text-rendering" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "optimizelegibility" => Some(true),
                "auto" => Some(false),
                _ => None,
            })
            .map(|v| s.legibility = v)),
        "touch-action" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "auto" => Some([true, true]),
                "none" => Some([false, false]),
                "pan-x" => Some([true, false]),
                "pan-y" => Some([false, true]),
                _ => None,
            })
            .map(|v| s.touch_pan = v)),
        "filter" => set(match single(toks) {
            Some(Tok::Ident(i)) if i.eq_ignore_ascii_case("none") => Some(None),
            Some(Tok::Func(n, args)) if n == "brightness" => match words(args).as_slice() {
                [] => Some(1.0),
                [Tok::Number(v)] => Some(*v as f32),
                [Tok::Percent(v)] => Some(v / 100.),
                _ => None,
            }
            .filter(|v| v.is_finite() && *v >= 0.)
            .map(Some),
            _ => None,
        }
        .map(|v| s.brightness = v)),
        "clip-path" => set(match single(toks) {
            Some(Tok::Ident(i)) if i.eq_ignore_ascii_case("none") => Some(None),
            Some(Tok::Func(name, args)) if name == "inset" => match single(args) {
                Some(Tok::Percent(v)) if v.is_finite() && *v >= 0. => {
                    Some(Some((*v / 100.).min(0.5)))
                }
                Some(Tok::Number(0.0)) => Some(Some(0.)),
                _ => None,
            },
            _ => None,
        }
        .map(|v| s.clip_inset = v)),
        "clip" => set(clip_rect(toks).map(|v| s.clip = v)),
        "background-position" => set(match words(toks).as_slice() {
            [Tok::Ident(p)] if p.eq_ignore_ascii_case("center") => Some([0.5; 2]),
            [Tok::Percent(x), Tok::Percent(y)] => Some([x / 100., y / 100.]),
            _ => None,
        }
        .map(|v| s.background_position = v)),
        "background-repeat" => set(ident(toks)
            .and_then(|p| match p.as_str() {
                "repeat" => Some(true),
                "no-repeat" => Some(false),
                _ => None,
            })
            .map(|v| s.background_repeat = v)),
        "background-size" => set(match words(toks).as_slice() {
            [Tok::Ident(p)] if p.eq_ignore_ascii_case("auto") => Some(None),
            [x, y] => length_px(x)
                .and_then(nonneg)
                .zip(length_px(y).and_then(nonneg))
                .map(|(x, y)| Some([x, y])),
            _ => None,
        }
        .map(|v| s.background_size = v)),
        "background-image" if matches!(single(toks), Some(Tok::Url(_))) => set(single(toks)
            .and_then(|t| match t {
                Tok::Url(url) => crate::svg::data::Image::parse(url),
                _ => None,
            })
            .map(|image| {
                s.background_image = toks.to_vec();
                s.background_svg = Some(Rc::new(image));
            })),
        "background-image" => set(match single(toks) {
            Some(Tok::Ident(i)) if i.eq_ignore_ascii_case("none") => Some(Vec::new()),
            Some(Tok::Func(_, _)) if crate::paint::is_valid_gradient(toks) => Some(toks.to_vec()),
            _ => None,
        }
        .map(|v| {
            s.background_svg = None;
            s.background_image = v
        })),
        "opacity" => set(match single(toks) {
            Some(Tok::Number(v)) => Some(*v as f32),
            Some(Tok::Percent(v)) => Some(v / 100.0),
            _ => None,
        }
        .map(|v| s.opacity = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) })),
        "visibility" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "visible" => Some(true),
                "hidden" | "collapse" => Some(false),
                _ => None,
            })
            .map(|v| s.visible = v)),
        "z-index" => set(match single(toks) {
            Some(Tok::Ident(i)) if i.eq_ignore_ascii_case("auto") => Some(None),
            Some(Tok::Number(v)) if v.fract() == 0.0 => Some(Some(*v as i32)),
            _ => None,
        }
        .map(|v| s.z_index = v)),
        "order" => set(match single(toks) {
            Some(Tok::Number(v)) if v.fract() == 0.0 => Some(*v as i32),
            _ => None,
        }
        .map(|v| s.order = v)),
        "box-shadow" => set(parse_shadows(toks).map(|v| s.box_shadow = v)),
        "outline-width" => set(single(toks)
            .and_then(line_width)
            .map(|v| s.outline_width = v)),
        "outline-style" => set(match single(toks) {
            Some(Tok::Ident(i)) if i.eq_ignore_ascii_case("auto") => Some(BorderStyle::Solid),
            Some(t) => BorderStyle::parse(t),
            None => None,
        }
        .map(|v| s.outline_style = v)),
        "outline-color" => set(color_or_current(toks).map(|v| s.outline_color = v)),
        "outline-offset" => set(single(toks)
            .and_then(length_px)
            .map(|v| s.outline_offset = v)),
        "scroll-padding-top"
        | "scroll-padding-right"
        | "scroll-padding-bottom"
        | "scroll-padding-left" => {
            let side = side_index(name);
            set(scroll_padding(toks).map(|v| s.scroll_padding[side] = v))
        }
        "scroll-margin-top"
        | "scroll-margin-right"
        | "scroll-margin-bottom"
        | "scroll-margin-left" => {
            let side = side_index(name);
            set(single(toks)
                .and_then(length_px)
                .map(|v| s.scroll_margin[side] = v))
        }
        "font-family" => set(split_commas(toks)
            .iter()
            .map(|p| match words(p).as_slice() {
                [Tok::Str(s)] => Some(s.clone()),
                ws if !ws.is_empty()
                    && ws
                        .iter()
                        .all(|t| matches!(t, Tok::Ident(i) if !reserved_family_word(i))) =>
                {
                    Some(
                        ws.iter()
                            .filter_map(|t| {
                                if let Tok::Ident(i) = t {
                                    Some(i.as_str())
                                } else {
                                    None
                                }
                            })
                            .collect::<Vec<_>>()
                            .join(" "),
                    )
                }
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
            .map(|v| s.font_family = v)),
        "font-size" => true,
        "font-variant-numeric" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "normal" => Some(None),
                "tabular-nums" => Some(Some(parley::setting::Tag::new(b"tnum"))),
                "proportional-nums" => Some(Some(parley::setting::Tag::new(b"pnum"))),
                _ => None,
            })
            .map(|v| s.numeric = v)),
        "font-variation-settings" => set(font_settings(toks, |tag, rest| match rest {
            [Tok::Number(v)] if (*v as f32).is_finite() => {
                Some(parley::FontVariation::new(tag, *v as f32))
            }
            _ => None,
        })
        .map(|v| s.variations = v)),
        "font-feature-settings" => set(font_settings(toks, |tag, rest| {
            let value = match rest {
                [] => 1,
                [Tok::Ident(i)] if i.eq_ignore_ascii_case("on") => 1,
                [Tok::Ident(i)] if i.eq_ignore_ascii_case("off") => 0,
                [Tok::Number(n)] if n.fract() == 0. && (0.0..=65535.).contains(n) => *n as u16,
                _ => return None,
            };
            Some(parley::FontFeature::new(tag, value))
        })
        .map(|v| s.features = v)),
        "font-optical-sizing" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "auto" => Some(true),
                "none" => Some(false),
                _ => None,
            })
            .map(|v| s.optical = v)),
        "font-synthesis" => set(ident(toks)
            .filter(|v| v == "none")
            .map(|_| s.synthesis = false)),
        "font-weight" => set(match single(toks) {
            Some(Tok::Number(v)) if (1.0..=1000.0).contains(v) => Some(*v as f32),
            Some(Tok::Ident(i)) => match i.to_ascii_lowercase().as_str() {
                "normal" => Some(400.0),
                "bold" => Some(700.0),
                "bolder" => Some(bolder(ctx.parent_font_weight)),
                "lighter" => Some(lighter(ctx.parent_font_weight)),
                _ => None,
            },
            _ => None,
        }
        .map(|v| s.font_weight = v)),
        "font-style" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "normal" => Some(false),
                "italic" | "oblique" => Some(true),
                _ => None,
            })
            .map(|v| s.italic = v)),
        "line-height" => set(match single(toks) {
            Some(Tok::Ident(i)) if i.eq_ignore_ascii_case("normal") => Some(LineHeight::Normal),
            Some(Tok::Number(v)) if *v >= 0.0 => {
                Some(LineHeight::Number((*v as f32).min(MAX_FACTOR)))
            }
            Some(Tok::Percent(p)) if *p >= 0.0 => Some(LineHeight::Px(super::value::finite_px(
                p / 100.0 * ctx.font_size,
            ))),
            Some(t) => length_px(t)
                .and_then(nonneg)
                .map(|v| LineHeight::Px(super::value::finite_px(v))),
            None => None,
        }
        .map(|v| s.line_height = v)),
        "letter-spacing" => set(match single(toks) {
            Some(Tok::Ident(i)) if i.eq_ignore_ascii_case("normal") => Some(0.0),
            Some(t) => length_px(t),
            None => None,
        }
        .map(|v| s.letter_spacing = v)),
        "text-align" => set(ident(toks)
            .and_then(|v| {
                Some(match v.as_str() {
                    "start" => TextAlign::Start,
                    "end" => TextAlign::End,
                    "left" => TextAlign::Left,
                    "right" => TextAlign::Right,
                    "center" => TextAlign::Center,
                    "justify" => TextAlign::Justify,
                    _ => return None,
                })
            })
            .map(|v| s.text_align = v)),
        "word-break" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "normal" => Some(WordBreak::Normal),
                "break-all" => Some(WordBreak::BreakAll),
                "break-word" => Some(WordBreak::BreakWord),
                _ => None,
            })
            .map(|v| s.word_break = v)),
        "overflow-wrap" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "normal" => Some(parley::OverflowWrap::Normal),
                "anywhere" => Some(parley::OverflowWrap::Anywhere),
                "break-word" => Some(parley::OverflowWrap::BreakWord),
                _ => None,
            })
            .map(|v| s.overflow_wrap = v)),
        "white-space" => set(ident(toks)
            .and_then(|v| {
                Some(match v.as_str() {
                    "normal" => WhiteSpace::Normal,
                    "nowrap" => WhiteSpace::Nowrap,
                    "pre" => WhiteSpace::Pre,
                    "pre-wrap" => WhiteSpace::PreWrap,
                    "pre-line" => WhiteSpace::PreLine,
                    "break-spaces" => WhiteSpace::BreakSpaces,
                    _ => return None,
                })
            })
            .map(|v| s.white_space = v)),
        "text-transform" => set(ident(toks)
            .and_then(|v| {
                Some(match v.as_str() {
                    "none" => TextTransform::None,
                    "uppercase" => TextTransform::Uppercase,
                    "lowercase" => TextTransform::Lowercase,
                    "capitalize" => TextTransform::Capitalize,
                    _ => return None,
                })
            })
            .map(|v| s.text_transform = v)),
        "text-overflow" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "clip" => Some(false),
                "ellipsis" => Some(true),
                _ => None,
            })
            .map(|v| s.text_overflow_ellipsis = v)),
        "content-visibility" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "visible" => Some(ContentVisibility::Visible),
                "auto" => Some(ContentVisibility::Auto),
                "hidden" => Some(ContentVisibility::Hidden),
                _ => None,
            })
            .map(|v| s.content_visibility = v)),
        "text-decoration-line" => set(decoration_lines(toks).map(|v| s.decoration_line = v)),
        "text-decoration-color" => set(color_or_current(toks).map(|v| s.decoration_color = v)),
        "text-decoration-thickness" => set(match single(toks) {
            Some(Tok::Ident(i)) if i.eq_ignore_ascii_case("auto") => Some(Thickness::Auto),
            Some(Tok::Ident(i)) if i.eq_ignore_ascii_case("from-font") => Some(Thickness::FromFont),
            Some(t) => length_px(t)
                .filter(|v| v.is_finite())
                .and_then(nonneg)
                .map(Thickness::Px),
            None => None,
        }
        .map(|v| s.decoration_thickness = v)),
        "text-decoration-style" => ident(toks).filter(|v| v == "solid").is_some(),
        "text-underline-offset" => set(match single(toks) {
            Some(Tok::Ident(i)) if i.eq_ignore_ascii_case("auto") => Some(None),
            Some(t) => length_px(t).filter(|v| v.is_finite()).map(Some),
            None => None,
        }
        .map(|v| s.underline_offset = v)),
        "unicode-bidi" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "normal" => Some(UnicodeBidi::Normal),
                "isolate" => Some(UnicodeBidi::Isolate),
                "plaintext" => Some(UnicodeBidi::Plaintext),
                _ => None,
            })
            .map(|v| s.unicode_bidi = v)),
        "overflow-anchor" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "auto" => Some(true),
                "none" => Some(false),
                _ => None,
            })
            .map(|v| s.overflow_anchor = v)),
        "contain-intrinsic-width" => set(intrinsic_size(toks).map(|v| s.contain_intrinsic[0] = v)),
        "contain-intrinsic-height" => set(intrinsic_size(toks).map(|v| s.contain_intrinsic[1] = v)),
        "container-type" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "normal" => Some(ContainerType::Normal),
                "inline-size" => Some(ContainerType::InlineSize),
                "size" => Some(ContainerType::Size),
                _ => None,
            })
            .map(|v| s.container_type = v)),
        "container-name" => set(parse_container_names(toks).map(|v| s.container_name = v)),
        "content" => set(content_value(toks).map(|v| s.content = v)),
        "cursor" => set(ident(toks).map(|v| s.cursor = v)),
        "pointer-events" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "auto" => Some(true),
                "none" => Some(false),
                _ => None,
            })
            .map(|v| s.pointer_events = v)),
        "user-select" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "auto" | "text" | "all" => Some(true),
                "none" => Some(false),
                _ => None,
            })
            .map(|v| s.user_select = v)),
        "scrollbar-width" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "auto" => Some(ScrollbarWidth::Auto),
                "thin" => Some(ScrollbarWidth::Thin),
                "none" => Some(ScrollbarWidth::None),
                _ => None,
            })
            .map(|v| s.scrollbar_width = v)),
        "scrollbar-gutter" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "auto" => Some(false),
                "stable" => Some(true),
                _ => None,
            })
            .map(|v| s.scrollbar_gutter = v)),
        "scrollbar-color" => set(match words(toks).as_slice() {
            [Tok::Ident(i)] if i.eq_ignore_ascii_case("auto") => Some(None),
            [thumb, track] => color_or_current(std::slice::from_ref(*thumb))
                .zip(color_or_current(std::slice::from_ref(*track)))
                .map(Some),
            _ => None,
        }
        .map(|v| s.scrollbar_color = v)),
        "caret-color" => set(match words(toks).as_slice() {
            [Tok::Ident(i)] if i.eq_ignore_ascii_case("auto") => Some(None),
            _ => color_or_current(toks),
        }
        .map(|v| s.caret_color = v)),
        "fill" => set(svg_paint(toks).map(|v| s.fill = v)),
        "stroke" => set(svg_paint(toks).map(|v| s.stroke = v)),
        "stroke-width" => set(single(toks)
            .and_then(|t| match t {
                Tok::Number(v) => Some(*v as f32),
                t => length_px(t),
            })
            .filter(|v| v.is_finite())
            .and_then(nonneg)
            .map(|v| s.stroke_width = v)),
        "stroke-linecap" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "butt" => Some(crate::svg::LineCap::Butt),
                "round" => Some(crate::svg::LineCap::Round),
                "square" => Some(crate::svg::LineCap::Square),
                _ => None,
            })
            .map(|v| s.stroke_linecap = v)),
        "stroke-linejoin" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "miter" => Some(crate::svg::LineJoin::Miter),
                "round" => Some(crate::svg::LineJoin::Round),
                "bevel" => Some(crate::svg::LineJoin::Bevel),
                _ => None,
            })
            .map(|v| s.stroke_linejoin = v)),
        "shape-rendering" => set(ident(toks)
            .and_then(|v| match v.as_str() {
                "auto" => Some(crate::svg::ShapeRendering::Auto),
                "geometricprecision" => Some(crate::svg::ShapeRendering::GeometricPrecision),
                _ => None,
            })
            .map(|v| s.shape_rendering = v)),
        _ if crate::motion::spec::is_longhand(name) => {
            crate::motion::spec::set(&mut s.motion, name, toks)
        }
        _ if UNRENDERED.contains(&name) => {
            s.unrendered.retain(|(n, _)| n != name);
            s.unrendered.push((name.to_string(), toks.to_vec()));
            true
        }
        _ => false,
    }
}

fn bolder(w: f32) -> f32 {
    if w < 350.0 {
        400.0
    } else if w < 550.0 {
        700.0
    } else {
        900.0f32.max(w)
    }
}

fn lighter(w: f32) -> f32 {
    if w < 550.0 {
        100.0f32.min(w)
    } else if w < 750.0 {
        400.0
    } else {
        700.0
    }
}

fn side_index(name: &str) -> usize {
    if name.contains("-top") {
        0
    } else if name.contains("-right") {
        1
    } else if name.contains("-bottom") {
        2
    } else {
        3
    }
}

const FONT_SIZE_KEYWORDS: &[&str] = &[
    "xx-small",
    "x-small",
    "small",
    "medium",
    "large",
    "x-large",
    "xx-large",
    "xxx-large",
    "smaller",
    "larger",
];

fn reserved_family_word(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "default"
    )
}

pub fn font_size_px(toks: &[Tok], parent: f32, root: f32) -> Option<f32> {
    let t = single(toks)?;
    let v = match t {
        Tok::Ident(i) => match i.to_ascii_lowercase().as_str() {
            "xx-small" => 9.0,
            "x-small" => 10.0,
            "small" => 13.0,
            "medium" => 16.0,
            "large" => 18.0,
            "x-large" => 24.0,
            "xx-large" => 32.0,
            "xxx-large" => 48.0,
            "smaller" => parent / 1.2,
            "larger" => parent * 1.2,
            _ => return None,
        },
        Tok::Percent(p) => parent * p / 100.0,
        Tok::Dim(v, u) => match u.as_str() {
            "em" => v * parent,
            "rem" => v * root,
            other => super::value::unit_to_px(
                *v,
                other,
                &LenCtx {
                    font_size: parent,
                    root_font_size: root,
                    ..LenCtx::default()
                },
            )?,
        },
        Tok::Number(z) if *z == 0.0 => 0.0,
        Tok::Func(..) => {
            let ctx = LenCtx {
                font_size: parent,
                root_font_size: root,
                ..LenCtx::default()
            };
            return match super::value::absolutize(std::slice::from_ref(t), &ctx).as_slice() {
                [resolved] => length_px(resolved).and_then(nonneg),
                _ => None,
            };
        }
        _ => return None,
    };
    nonneg(v).map(super::value::finite_px)
}

fn boxes(toks: &[Tok]) -> Option<[Vec<Tok>; 4]> {
    let w: Vec<Vec<Tok>> = words(toks).into_iter().map(|t| vec![t.clone()]).collect();
    let [a, b, c, d] = match w.len() {
        1 => [0, 0, 0, 0],
        2 => [0, 1, 0, 1],
        3 => [0, 1, 2, 1],
        4 => [0, 1, 2, 3],
        _ => return None,
    };
    Some([w[a].clone(), w[b].clone(), w[c].clone(), w[d].clone()])
}

fn pair(toks: &[Tok]) -> Option<[Vec<Tok>; 2]> {
    let w: Vec<Vec<Tok>> = words(toks).into_iter().map(|t| vec![t.clone()]).collect();
    match w.len() {
        1 => Some([w[0].clone(), w[0].clone()]),
        2 => Some([w[0].clone(), w[1].clone()]),
        _ => None,
    }
}

fn tok_list(t: &Tok) -> Vec<Tok> {
    vec![t.clone()]
}

fn kw(s: &str) -> Vec<Tok> {
    vec![Tok::Ident(s.into())]
}

pub type Expansion = Vec<(&'static str, Vec<Tok>)>;

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];
const MARGINS: [&str; 4] = ["margin-top", "margin-right", "margin-bottom", "margin-left"];
const SCROLL_PADDINGS: [&str; 4] = [
    "scroll-padding-top",
    "scroll-padding-right",
    "scroll-padding-bottom",
    "scroll-padding-left",
];
const SCROLL_MARGINS: [&str; 4] = [
    "scroll-margin-top",
    "scroll-margin-right",
    "scroll-margin-bottom",
    "scroll-margin-left",
];
const PADDINGS: [&str; 4] = [
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
];
const BORDER_WIDTHS: [&str; 4] = [
    "border-top-width",
    "border-right-width",
    "border-bottom-width",
    "border-left-width",
];
const BORDER_STYLES: [&str; 4] = [
    "border-top-style",
    "border-right-style",
    "border-bottom-style",
    "border-left-style",
];
const BORDER_COLORS: [&str; 4] = [
    "border-top-color",
    "border-right-color",
    "border-bottom-color",
    "border-left-color",
];

fn border_parts(toks: &[Tok]) -> Option<(Vec<Tok>, Vec<Tok>, Vec<Tok>)> {
    let mut width = None;
    let mut style = None;
    let mut color = None;
    for t in words(toks) {
        if width.is_none() && line_width(t).is_some() {
            width = Some(tok_list(t));
        } else if style.is_none()
            && (BorderStyle::parse(t).is_some() || matches!(t, Tok::Ident(i) if i == "auto"))
        {
            style = Some(tok_list(t));
        } else if color.is_none() && color_token(t, Rgba::BLACK).is_some() {
            color = Some(tok_list(t));
        } else {
            return None;
        }
    }
    Some((
        width.unwrap_or_else(|| kw("medium")),
        style.unwrap_or_else(|| kw("none")),
        color.unwrap_or_else(|| kw("currentcolor")),
    ))
}

fn decoration_lines(toks: &[Tok]) -> Option<u8> {
    let w = words(toks);
    if let [Tok::Ident(i)] = w.as_slice()
        && i.eq_ignore_ascii_case("none")
    {
        return Some(0);
    }
    let mut lines = 0u8;
    for t in &w {
        let Tok::Ident(i) = t else { return None };
        let bit = match i.to_ascii_lowercase().as_str() {
            "underline" => UNDERLINE,
            "overline" => OVERLINE,
            "line-through" => LINE_THROUGH,
            _ => return None,
        };
        if lines & bit != 0 {
            return None;
        }
        lines |= bit;
    }
    (lines != 0).then_some(lines)
}

fn decoration_parts(toks: &[Tok]) -> Option<(Vec<Tok>, Vec<Tok>, Vec<Tok>)> {
    let mut lines: Vec<Tok> = Vec::new();
    let mut solid = false;
    let mut color = None;
    let mut thickness = None;
    for t in words(toks) {
        let id = match t {
            Tok::Ident(i) => Some(i.to_ascii_lowercase()),
            _ => None,
        };
        match id.as_deref() {
            Some("none" | "underline" | "overline" | "line-through") => {
                if !lines.is_empty() {
                    lines.push(Tok::Ws);
                }
                lines.push(t.clone());
            }
            Some("solid") if !solid => solid = true,
            Some("auto" | "from-font") if thickness.is_none() => thickness = Some(tok_list(t)),
            _ if color.is_none() && color_token(t, Rgba::BLACK).is_some() => {
                color = Some(tok_list(t))
            }
            _ if thickness.is_none() && length_px(t).is_some() => thickness = Some(tok_list(t)),
            _ => return None,
        }
    }
    if !lines.is_empty() && decoration_lines(&lines).is_none() {
        return None;
    }
    Some((
        if lines.is_empty() { kw("none") } else { lines },
        color.unwrap_or_else(|| kw("currentcolor")),
        thickness.unwrap_or_else(|| kw("auto")),
    ))
}

impl ComputedStyle {
    pub(crate) fn propagate_decorations(&mut self, parent: &ComputedStyle) {
        let atomic = matches!(
            self.display,
            BoxDisplay::InlineBlock | BoxDisplay::InlineFlex | BoxDisplay::InlineGrid
        ) || matches!(self.layout.position, Position::Absolute | Position::Fixed);
        let mut out = if atomic {
            Vec::new()
        } else {
            parent.decorations.clone()
        };
        if self.decoration_line != 0 {
            out.push(Decoration {
                lines: self.decoration_line,
                color: self.decoration_color.unwrap_or(self.color),
                thickness: self.decoration_thickness,
            });
        }
        self.decorations = out;
    }
}

pub fn longhands_of(name: &str) -> Vec<&'static str> {
    match name {
        "margin" => MARGINS.to_vec(),
        "padding" => PADDINGS.to_vec(),
        "scroll-padding" => SCROLL_PADDINGS.to_vec(),
        "scroll-margin" => SCROLL_MARGINS.to_vec(),
        "scroll-padding-block" => vec!["scroll-padding-top", "scroll-padding-bottom"],
        "scroll-padding-inline" => vec!["scroll-padding-left", "scroll-padding-right"],
        "scroll-margin-block" => vec!["scroll-margin-top", "scroll-margin-bottom"],
        "scroll-margin-inline" => vec!["scroll-margin-left", "scroll-margin-right"],
        "inset" => vec!["top", "right", "bottom", "left"],
        "border-width" => BORDER_WIDTHS.to_vec(),
        "border-style" => BORDER_STYLES.to_vec(),
        "border-color" => BORDER_COLORS.to_vec(),
        "border-radius" => vec![
            "border-top-left-radius",
            "border-top-right-radius",
            "border-bottom-right-radius",
            "border-bottom-left-radius",
        ],
        "border" => {
            let mut v = BORDER_WIDTHS.to_vec();
            v.extend(BORDER_STYLES);
            v.extend(BORDER_COLORS);
            v
        }
        "border-top" | "border-right" | "border-bottom" | "border-left" => {
            let side = &name["border-".len()..];
            let i = SIDES.iter().position(|s| *s == side).unwrap_or(0);
            vec![BORDER_WIDTHS[i], BORDER_STYLES[i], BORDER_COLORS[i]]
        }
        "gap" => vec!["row-gap", "column-gap"],
        "contain-intrinsic-size" => vec!["contain-intrinsic-width", "contain-intrinsic-height"],
        "container" => vec!["container-name", "container-type"],
        "flex" => vec!["flex-grow", "flex-shrink", "flex-basis"],
        "flex-flow" => vec!["flex-direction", "flex-wrap"],
        "place-items" => vec!["align-items", "justify-items"],
        "place-content" => vec!["align-content", "justify-content"],
        "place-self" => vec!["align-self", "justify-self"],
        "grid-area" => vec![
            "grid-row-start",
            "grid-column-start",
            "grid-row-end",
            "grid-column-end",
        ],
        "grid-row" => vec!["grid-row-start", "grid-row-end"],
        "grid-column" => vec!["grid-column-start", "grid-column-end"],
        "overscroll-behavior" => vec!["overscroll-behavior-x", "overscroll-behavior-y"],
        "overflow" => vec!["overflow-x", "overflow-y"],
        "outline" => vec!["outline-width", "outline-style", "outline-color"],
        "text-decoration" => vec![
            "text-decoration-line",
            "text-decoration-color",
            "text-decoration-thickness",
        ],
        "background" => vec![
            "background-color",
            "background-image",
            "background-position",
            "background-size",
            "background-repeat",
            "background-clip",
        ],
        "font" => vec![
            "font-style",
            "font-weight",
            "font-size",
            "line-height",
            "font-family",
        ],
        "margin-block" => vec!["margin-top", "margin-bottom"],
        "margin-inline" => vec!["margin-left", "margin-right"],
        "padding-block" => vec!["padding-top", "padding-bottom"],
        "padding-inline" => vec!["padding-left", "padding-right"],
        "inset-block" => vec!["top", "bottom"],
        "inset-inline" => vec!["left", "right"],
        "transition" => crate::motion::spec::TRANSITION_LONGHANDS.to_vec(),
        "animation" => crate::motion::spec::ANIMATION_LONGHANDS.to_vec(),
        _ => Vec::new(),
    }
}

pub fn logical_alias(name: &str) -> Option<&'static str> {
    Some(match name {
        "margin-block-start" => "margin-top",
        "margin-block-end" => "margin-bottom",
        "margin-inline-start" => "margin-left",
        "margin-inline-end" => "margin-right",
        "padding-block-start" => "padding-top",
        "padding-block-end" => "padding-bottom",
        "padding-inline-start" => "padding-left",
        "padding-inline-end" => "padding-right",
        "scroll-padding-block-start" => "scroll-padding-top",
        "scroll-padding-block-end" => "scroll-padding-bottom",
        "scroll-padding-inline-start" => "scroll-padding-left",
        "scroll-padding-inline-end" => "scroll-padding-right",
        "scroll-margin-block-start" => "scroll-margin-top",
        "scroll-margin-block-end" => "scroll-margin-bottom",
        "scroll-margin-inline-start" => "scroll-margin-left",
        "scroll-margin-inline-end" => "scroll-margin-right",
        "inset-block-start" => "top",
        "inset-block-end" => "bottom",
        "inset-inline-start" => "left",
        "inset-inline-end" => "right",
        "inline-size" => "width",
        "block-size" => "height",
        "min-inline-size" => "min-width",
        "min-block-size" => "min-height",
        "max-inline-size" => "max-width",
        "max-block-size" => "max-height",
        "grid-gap" => "gap",
        "grid-row-gap" => "row-gap",
        "grid-column-gap" => "column-gap",
        "word-wrap" => "overflow-wrap",
        _ => return None,
    })
}

fn is_custom_ident(toks: &[Tok]) -> bool {
    matches!(words(toks).as_slice(), [Tok::Ident(i)] if !matches!(i.to_ascii_lowercase().as_str(), "auto" | "span"))
}

fn grid_lines(toks: &[Tok], parts: usize) -> Option<Vec<Vec<Tok>>> {
    let mut out: Vec<Vec<Tok>> = vec![Vec::new()];
    for t in toks {
        if matches!(t, Tok::Delim('/')) {
            out.push(Vec::new());
        } else if let Some(last) = out.last_mut() {
            last.push(t.clone());
        }
    }
    let out: Vec<Vec<Tok>> = out.into_iter().map(crate::css::token::trim).collect();
    if out.len() > parts || out.iter().any(|p| p.is_empty()) {
        return None;
    }
    Some(out)
}

pub fn expand(name: &str, toks: &[Tok]) -> Option<Option<Expansion>> {
    let names = longhands_of(name);
    if names.is_empty() {
        return None;
    }
    let zip = |vals: Vec<Vec<Tok>>| -> Option<Expansion> {
        (vals.len() == names.len()).then(|| names.iter().copied().zip(vals).collect())
    };
    Some(match name {
        "margin" | "padding" | "inset" | "border-width" | "border-style" | "border-color"
        | "border-radius" | "scroll-padding" | "scroll-margin" => {
            if words(toks).iter().any(|t| matches!(t, Tok::Delim('/'))) {
                None
            } else {
                boxes(toks).and_then(|b| zip(b.to_vec()))
            }
        }
        "scroll-padding-block"
        | "scroll-padding-inline"
        | "scroll-margin-block"
        | "scroll-margin-inline"
        | "margin-block"
        | "margin-inline"
        | "padding-block"
        | "padding-inline"
        | "inset-block"
        | "inset-inline"
        | "gap"
        | "overscroll-behavior"
        | "overflow" => pair(toks).and_then(|p| zip(p.to_vec())),
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
            border_parts(toks).and_then(|(w, s, c)| {
                let sides = names.len() / 3;
                let mut vals = vec![w; sides];
                vals.extend(vec![s; sides]);
                vals.extend(vec![c; sides]);
                zip(vals)
            })
        }
        "outline" => border_parts(toks).and_then(|(w, s, c)| zip(vec![w, s, c])),
        "text-decoration" => decoration_parts(toks).and_then(|(l, c, t)| zip(vec![l, c, t])),
        "contain-intrinsic-size" => {
            let w: Vec<Tok> = words(toks).into_iter().cloned().collect();
            let auto = |t: &Tok| matches!(t, Tok::Ident(i) if i.eq_ignore_ascii_case("auto"));
            let mut axes: Vec<Vec<Tok>> = Vec::new();
            let mut i = 0;
            while i < w.len() {
                if auto(&w[i]) && i + 1 < w.len() {
                    axes.push(vec![w[i].clone(), Tok::Ws, w[i + 1].clone()]);
                    i += 2;
                } else {
                    axes.push(vec![w[i].clone()]);
                    i += 1;
                }
            }
            match axes.len() {
                1 => zip(vec![axes[0].clone(), axes[0].clone()]),
                2 => zip(axes),
                _ => None,
            }
        }
        "container" => grid_lines(toks, 2).and_then(|parts| {
            if parts.iter().any(|p| css_wide(p).is_some()) {
                return None;
            }
            let ctype = parts.get(1).cloned().unwrap_or_else(|| kw("normal"));
            zip(vec![parts[0].clone(), ctype])
        }),
        "flex" => {
            let w = words(toks);
            let num = |t: &Tok| matches!(t, Tok::Number(_));
            let vals = match w.as_slice() {
                [Tok::Ident(i)] if i.eq_ignore_ascii_case("none") => {
                    Some(vec![kw("0"), kw("0"), kw("auto")])
                }
                [Tok::Ident(i)] if i.eq_ignore_ascii_case("auto") => {
                    Some(vec![kw("1"), kw("1"), kw("auto")])
                }
                [g] if num(g) => Some(vec![tok_list(g), kw("1"), vec![Tok::Percent(0.0)]]),
                [b] => Some(vec![kw("1"), kw("1"), tok_list(b)]),
                [g, s] if num(g) && num(s) => {
                    Some(vec![tok_list(g), tok_list(s), vec![Tok::Percent(0.0)]])
                }
                [g, b] if num(g) => Some(vec![tok_list(g), kw("1"), tok_list(b)]),
                [g, s, b] if num(g) && num(s) => Some(vec![tok_list(g), tok_list(s), tok_list(b)]),
                _ => None,
            };
            vals.map(|v| {
                v.into_iter()
                    .map(|t| match t.as_slice() {
                        [Tok::Ident(i)] if i.parse::<f32>().is_ok() => {
                            vec![Tok::Number(i.parse().unwrap_or(0.0))]
                        }
                        _ => t,
                    })
                    .collect()
            })
            .and_then(zip)
        }
        "flex-flow" => {
            let mut dir = None;
            let mut wrap = None;
            let mut ok = true;
            for t in words(toks) {
                match t {
                    Tok::Ident(i)
                        if matches!(
                            i.as_str(),
                            "row" | "row-reverse" | "column" | "column-reverse"
                        ) && dir.is_none() =>
                    {
                        dir = Some(tok_list(t))
                    }
                    Tok::Ident(i)
                        if matches!(i.as_str(), "nowrap" | "wrap" | "wrap-reverse")
                            && wrap.is_none() =>
                    {
                        wrap = Some(tok_list(t))
                    }
                    _ => ok = false,
                }
            }
            if ok && (dir.is_some() || wrap.is_some()) {
                zip(vec![
                    dir.unwrap_or_else(|| kw("row")),
                    wrap.unwrap_or_else(|| kw("nowrap")),
                ])
            } else {
                None
            }
        }
        "place-items" | "place-content" | "place-self" => {
            let w = words(toks);
            match w.as_slice() {
                [a] => zip(vec![tok_list(a), tok_list(a)]),
                [a, b] => zip(vec![tok_list(a), tok_list(b)]),
                _ => None,
            }
        }
        "grid-row" | "grid-column" => grid_lines(toks, 2).and_then(|parts| {
            let end = match parts.get(1) {
                Some(e) => e.clone(),
                None if is_custom_ident(&parts[0]) => parts[0].clone(),
                None => kw("auto"),
            };
            zip(vec![parts[0].clone(), end])
        }),
        "grid-area" => grid_lines(toks, 4).and_then(|parts| {
            let get = |i: usize, fallback: usize| -> Vec<Tok> {
                match parts.get(i) {
                    Some(p) => p.clone(),
                    None if is_custom_ident(&parts[fallback]) => parts[fallback].clone(),
                    None => kw("auto"),
                }
            };
            let row_start = parts[0].clone();
            let col_start = get(1, 0);
            let row_end = get(2, 0);
            let col_end = match parts.get(3) {
                Some(p) => p.clone(),
                None if is_custom_ident(&col_start) => col_start.clone(),
                None => kw("auto"),
            };
            zip(vec![row_start, col_start, row_end, col_end])
        }),
        "background" => {
            let reset = |c, i| {
                zip(vec![
                    c,
                    i,
                    vec![Tok::Percent(0.), Tok::Percent(0.)],
                    kw("auto"),
                    kw("repeat"),
                    kw("border-box"),
                ])
            };
            match words(toks).as_slice() {
                [
                    color @ ..,
                    image @ Tok::Url(_),
                    pos,
                    Tok::Delim('/'),
                    w,
                    h,
                    repeat,
                ] => {
                    let c = match color {
                        [] => kw("transparent"),
                        [t] if color_token(t, Rgba::BLACK).is_some() => tok_list(t),
                        _ => return Some(None),
                    };
                    zip(vec![
                        c,
                        tok_list(image),
                        tok_list(pos),
                        vec![(*w).clone(), (*h).clone()],
                        tok_list(repeat),
                        kw("border-box"),
                    ])
                }
                [t @ Tok::Url(_)] => reset(kw("transparent"), tok_list(t)),
                [Tok::Ident(i)] if i.eq_ignore_ascii_case("none") => {
                    reset(kw("transparent"), kw("none"))
                }
                [t] if color_token(t, Rgba::BLACK).is_some() => reset(tok_list(t), kw("none")),
                [image, Tok::Comma, c] | [image, c]
                    if color_token(c, Rgba::BLACK).is_some()
                        && crate::paint::is_valid_gradient(std::slice::from_ref(*image)) =>
                {
                    reset(tok_list(c), tok_list(image))
                }
                [c, image]
                    if color_token(c, Rgba::BLACK).is_some()
                        && crate::paint::is_valid_gradient(std::slice::from_ref(*image)) =>
                {
                    reset(tok_list(c), tok_list(image))
                }
                [Tok::Func(_, _)] if crate::paint::is_valid_gradient(toks) => {
                    reset(kw("transparent"), toks.to_vec())
                }
                _ => None,
            }
        }
        "font" => {
            let w = words(toks);
            let lower = |t: &Tok| match t {
                Tok::Ident(i) => Some(i.to_ascii_lowercase()),
                _ => None,
            };
            let mut style: Option<Vec<Tok>> = None;
            let mut weight: Option<Vec<Tok>> = None;
            let mut i = 0;
            while i < w.len() && i < 4 {
                let t = w[i];
                match (t, lower(t).as_deref()) {
                    (_, Some("italic" | "oblique")) if style.is_none() => style = Some(tok_list(t)),
                    (_, Some("bold" | "bolder" | "lighter")) | (Tok::Number(_), _)
                        if weight.is_none() && !matches!(t, Tok::Number(n) if *n == 0.0) =>
                    {
                        weight = Some(tok_list(t))
                    }
                    (_, Some("normal")) => {}
                    _ => break,
                }
                i += 1;
            }
            let size_tok = *w.get(i)?;
            let size_like = match size_tok {
                Tok::Dim(..) | Tok::Percent(_) => true,
                Tok::Number(n) => *n == 0.0,
                Tok::Func(name, _) => matches!(
                    name.to_ascii_lowercase().as_str(),
                    "calc" | "min" | "max" | "clamp"
                ),
                Tok::Ident(_) => FONT_SIZE_KEYWORDS.contains(&lower(size_tok)?.as_str()),
                _ => false,
            };
            if !size_like {
                return None;
            }
            let (line_height, family_at) = match (w.get(i + 1), w.get(i + 2)) {
                (Some(Tok::Delim('/')), Some(lh)) => (tok_list(lh), i + 3),
                (Some(Tok::Delim('/')), None) => return None,
                _ => (kw("normal"), i + 1),
            };
            let first_family = *w.get(family_at)?;
            let family_start = toks.iter().position(|t| std::ptr::eq(t, first_family))?;
            zip(vec![
                style.unwrap_or_else(|| kw("normal")),
                weight.unwrap_or_else(|| kw("normal")),
                tok_list(size_tok),
                line_height,
                toks[family_start..].to_vec(),
            ])
        }
        "transition" => crate::motion::spec::expand_transition(toks).and_then(zip),
        "animation" => crate::motion::spec::expand_animation(toks).and_then(zip),
        _ => None,
    })
}

pub const MAX_CONTAINER_NAMES: usize = 32;

pub fn is_valid_container_name(name: &str) -> bool {
    !name.is_empty()
        && !matches!(
            name.to_ascii_lowercase().as_str(),
            "none"
                | "and"
                | "not"
                | "or"
                | "initial"
                | "inherit"
                | "unset"
                | "revert"
                | "revert-layer"
                | "default"
        )
}

fn parse_container_names(toks: &[Tok]) -> Option<Vec<String>> {
    let w = words(toks);
    if w.is_empty() || w.len() > MAX_CONTAINER_NAMES {
        return None;
    }
    if let [Tok::Ident(i)] = w.as_slice()
        && i.eq_ignore_ascii_case("none")
    {
        return Some(Vec::new());
    }
    let mut names = Vec::with_capacity(w.len());
    for t in w {
        let Tok::Ident(name) = t else {
            return None;
        };
        if !is_valid_container_name(name) {
            return None;
        }
        names.push(name.clone());
    }
    Some(names)
}

pub(crate) fn invalid_transform(name: &str, value: &[Tok]) -> bool {
    fn invalid(tokens: &[Tok]) -> bool {
        tokens.iter().any(|t| match t {
            Tok::Ident(s) => super::value::math_constant(s).is_some_and(|n| !n.is_finite()),
            Tok::Func(name, _) if name == "var" => false,
            Tok::Func(name, args) => {
                matches!(
                    name.as_str(),
                    "matrix3d"
                        | "translate3d"
                        | "translatez"
                        | "scale3d"
                        | "scalez"
                        | "rotate3d"
                        | "rotatex"
                        | "rotatey"
                        | "rotatez"
                        | "perspective"
                ) || invalid(args)
            }
            Tok::Paren(args) => invalid(args),
            _ => false,
        })
    }
    matches!(
        name,
        "translate" | "rotate" | "scale" | "transform-style" | "transform-box" | "perspective"
    ) || (matches!(name, "transform" | "transform-origin") && invalid(value))
}

pub(crate) fn css_wide(toks: &[Tok]) -> Option<String> {
    match words(toks).as_slice() {
        [Tok::Ident(k)] => {
            let k = k.to_ascii_lowercase();
            matches!(
                k.as_str(),
                "initial" | "inherit" | "unset" | "revert" | "revert-layer"
            )
            .then_some(k)
        }
        _ => None,
    }
}

pub(crate) fn is_math(toks: &[Tok]) -> bool {
    matches!(words(toks).as_slice(), [Tok::Func(name, _)] if matches!(name.to_ascii_lowercase().as_str(), "calc" | "min" | "max" | "clamp"))
}

pub(crate) fn font_size_of(raw: &[Tok], parent_ctx: &LenCtx) -> Option<f32> {
    let value = super::value::absolutize(raw, parent_ctx);
    if is_math(raw) && matches!(words(&value).as_slice(), [Tok::Number(_)]) {
        return None;
    }
    font_size_px(&value, parent_ctx.font_size, parent_ctx.root_font_size).or_else(|| {
        match words(&value).as_slice() {
            [Tok::Dim(v, _) | Tok::Percent(v)] if is_math(raw) && *v < 0.0 => Some(0.0),
            [Tok::Func(name, inner)] if is_math(raw) => {
                CalcExpr::parse(name, inner).map(|e| e.eval(parent_ctx.font_size).max(0.0))
            }
            _ => None,
        }
    })
}

pub(crate) fn set_value(long: &str, raw: &[Tok], style: &mut ComputedStyle, ctx: &LenCtx) -> bool {
    let value = super::value::absolutize(raw, ctx);
    if !is_math(raw) {
        return set_longhand(long, &value, style, ctx);
    }
    let Some(range) = math_range(long) else {
        return set_longhand(long, &value, style, ctx);
    };
    let fixed = match words(&value).as_slice() {
        [Tok::Dim(v, u)] if range.kinds.contains(&MathKind::Length) => {
            Tok::Dim(v.clamp(range.min, range.max), u.clone())
        }
        [Tok::Percent(v)] if range.kinds.contains(&MathKind::Length) => {
            Tok::Percent(v.max(range.min.min(0.0)))
        }
        [Tok::Number(v)] if range.kinds.contains(&MathKind::Number) => {
            Tok::Number(v.clamp(f64::from(range.min), f64::from(range.max)))
        }
        [Tok::Number(v)] if range.kinds.contains(&MathKind::Integer) => Tok::Number(
            (v + 0.5)
                .floor()
                .clamp(f64::from(range.min), f64::from(range.max)),
        ),
        [Tok::Number(_)] => return false,
        _ => return set_longhand(long, &value, style, ctx),
    };
    set_longhand(long, &[fixed], style, ctx)
}

#[derive(Clone)]
pub(crate) enum FontPlan {
    Invalid,
    Wide(String),
    Set {
        size: f32,
        parts: Vec<(&'static str, Vec<Tok>)>,
    },
}

pub(crate) fn plan_font(
    value: Option<&[Tok]>,
    parent_ctx: &LenCtx,
    is_root: bool,
    scratch: &mut ComputedStyle,
) -> FontPlan {
    let Some(value) = value else {
        return FontPlan::Wide("unset".into());
    };
    if let Some(k) = css_wide(value) {
        return FontPlan::Wide(k);
    }
    let Some(parts) = expand("font", value).flatten() else {
        return FontPlan::Invalid;
    };
    if parts.iter().any(|(_, t)| css_wide(t).is_some()) {
        return FontPlan::Invalid;
    }
    let Some(size) = parts
        .iter()
        .find(|(n, _)| *n == "font-size")
        .and_then(|(_, t)| font_size_of(t, parent_ctx))
    else {
        return FontPlan::Invalid;
    };
    let ctx = LenCtx {
        font_size: size,
        root_font_size: if is_root {
            size
        } else {
            parent_ctx.root_font_size
        },
        ..*parent_ctx
    };
    let rest: Vec<(&'static str, Vec<Tok>)> = parts
        .into_iter()
        .filter(|(n, _)| *n != "font-size")
        .collect();
    if rest.iter().all(|(n, t)| set_value(n, t, scratch, &ctx)) {
        FontPlan::Set { size, parts: rest }
    } else {
        FontPlan::Invalid
    }
}

pub(crate) fn valid_var_syntax(toks: &[Tok], depth: usize) -> bool {
    if depth > super::value::MAX_VALUE_NESTING {
        return false;
    }
    for t in toks {
        match t {
            Tok::Func(name, inner) if name == "var" => {
                let (head, tail) = match inner.iter().position(|x| matches!(x, Tok::Comma)) {
                    Some(i) => (&inner[..i], Some(&inner[i + 1..])),
                    None => (inner.as_slice(), None),
                };
                if !matches!(words(head).as_slice(), [Tok::Ident(n)] if n.starts_with("--")) {
                    return false;
                }
                if let Some(fallback) = tail
                    && !valid_var_syntax(fallback, depth + 1)
                {
                    return false;
                }
            }
            Tok::Func(_, inner) | Tok::Paren(inner) | Tok::Square(inner)
                if !valid_var_syntax(inner, depth + 1) =>
            {
                return false;
            }
            _ => {}
        }
    }
    true
}

fn strip_important(toks: &[Tok]) -> Vec<Tok> {
    let mut out = crate::css::token::trim(toks.to_vec());
    let w: Vec<usize> = out
        .iter()
        .enumerate()
        .filter(|(_, t)| !matches!(t, Tok::Ws))
        .map(|(i, _)| i)
        .collect();
    if w.len() >= 2 {
        let (a, b) = (w[w.len() - 2], w[w.len() - 1]);
        if matches!(out[a], Tok::Delim('!'))
            && matches!(&out[b], Tok::Ident(i) if i.eq_ignore_ascii_case("important"))
        {
            out.truncate(a);
            out = crate::css::token::trim(out);
        }
    }
    out
}

pub fn supports_declaration(name: &str, raw_value: &[Tok]) -> bool {
    let value = strip_important(raw_value);
    if name.starts_with("--") {
        return true;
    }
    if value.is_empty() {
        return false;
    }
    let lowered = name.to_ascii_lowercase();
    if invalid_transform(&lowered, &value) {
        return false;
    }
    let canonical = logical_alias(&lowered).unwrap_or(lowered.as_str());
    if UNRENDERED.contains(&canonical) {
        return false;
    }
    let initial = ComputedStyle::default();
    let mut scratch = ComputedStyle::default();
    let shorthand = longhands_of(canonical);
    let known = !shorthand.is_empty() || transfer_longhand(canonical, &mut scratch, &initial);
    if !known {
        return false;
    }
    if css_wide(&value).is_some() {
        return true;
    }
    if super::value::has_var(&value) {
        return valid_var_syntax(&value, 0);
    }
    let ctx = LenCtx::default();
    if canonical == "font-size" {
        return font_size_of(&value, &ctx).is_some();
    }
    if canonical == "font" {
        return !matches!(
            plan_font(Some(&value), &ctx, false, &mut scratch),
            FontPlan::Invalid
        );
    }
    if !shorthand.is_empty() {
        let v = super::value::absolutize(&value, &ctx);
        let Some(pairs) = expand(canonical, &v).flatten() else {
            return false;
        };
        for (long, toks) in pairs {
            if UNRENDERED.contains(&long) {
                return false;
            }
            if long == "font-size" {
                if font_size_of(&toks, &ctx).is_none() {
                    return false;
                }
                continue;
            }
            if css_wide(&toks).is_some() {
                return false;
            }
            if !set_longhand(long, &toks, &mut scratch, &ctx) {
                return false;
            }
        }
        return true;
    }
    set_value(canonical, &value, &mut scratch, &ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::token::parse_str;

    fn apply(name: &str, css: &str) -> (bool, ComputedStyle) {
        let mut s = ComputedStyle::default();
        let ok = set_longhand(name, &parse_str(css), &mut s, &LenCtx::default());
        (ok, s)
    }

    #[test]
    fn every_longhand_named_by_a_shorthand_can_be_set_and_transferred() {
        for sh in [
            "margin",
            "padding",
            "scroll-padding",
            "scroll-margin",
            "scroll-padding-block",
            "scroll-margin-inline",
            "inset",
            "border",
            "border-radius",
            "gap",
            "container",
            "flex",
            "flex-flow",
            "place-items",
            "place-content",
            "place-self",
            "grid-area",
            "overflow",
            "outline",
            "background",
            "font",
        ] {
            for long in longhands_of(sh) {
                let mut a = ComputedStyle::default();
                let b = ComputedStyle::default();
                assert!(
                    transfer_longhand(long, &mut a, &b),
                    "{long} from {sh} cannot be transferred"
                );
            }
        }
    }

    #[test]
    fn inherited_properties_are_transferable() {
        for name in INHERITED {
            let mut a = ComputedStyle::default();
            assert!(
                transfer_longhand(name, &mut a, &ComputedStyle::default()),
                "{name}"
            );
        }
    }

    #[test]
    fn box_shorthands_follow_the_clockwise_rule() {
        let e = expand("margin", &parse_str("1px 2px 3px"))
            .flatten()
            .unwrap_or_default();
        let v: Vec<String> = e
            .iter()
            .map(|(n, t)| format!("{n}:{}", serialize(t)))
            .collect();
        assert_eq!(
            v,
            [
                "margin-top:1px",
                "margin-right:2px",
                "margin-bottom:3px",
                "margin-left:2px"
            ]
        );
        assert!(
            expand("margin", &parse_str("1px 2px 3px 4px 5px"))
                .flatten()
                .is_none()
        );
        assert!(
            expand("border-radius", &parse_str("4px / 2px"))
                .flatten()
                .is_none()
        );
    }

    #[test]
    fn border_shorthand_resets_missing_parts() {
        let e = expand("border", &parse_str("solid red"))
            .flatten()
            .unwrap_or_default();
        assert_eq!(e.len(), 12);
        assert_eq!(e[0], ("border-top-width", kw("medium")));
        assert_eq!(e[4].1, kw("solid"));
        assert!(
            expand("border", &parse_str("solid dashed"))
                .flatten()
                .is_none()
        );
    }

    #[test]
    fn flex_shorthand_matches_the_spec_table() {
        let f = |css: &str| {
            expand("flex", &parse_str(css)).flatten().map(|e| {
                e.iter()
                    .map(|(_, t)| serialize(t))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
        };
        assert_eq!(f("1").as_deref(), Some("1 1 0%"));
        assert_eq!(f("none").as_deref(), Some("0 0 auto"));
        assert_eq!(f("auto").as_deref(), Some("1 1 auto"));
        assert_eq!(f("2 3").as_deref(), Some("2 3 0%"));
        assert_eq!(f("0 0 240px").as_deref(), Some("0 0 240px"));
        assert_eq!(f("200px").as_deref(), Some("1 1 200px"));
    }

    #[test]
    fn grid_line_shorthands() {
        let g = |sh: &str, css: &str| {
            expand(sh, &parse_str(css))
                .flatten()
                .map(|e| e.iter().map(|(_, t)| serialize(t)).collect::<Vec<_>>())
        };
        assert_eq!(
            g("grid-column", "1 / -1"),
            Some(vec!["1".into(), "-1".into()])
        );
        assert_eq!(
            g("grid-column", "span 2"),
            Some(vec!["span 2".into(), "auto".into()])
        );
        assert_eq!(
            g("grid-row", "main"),
            Some(vec!["main".into(), "main".into()])
        );
        assert_eq!(
            g("grid-area", "side"),
            Some(vec![
                "side".into(),
                "side".into(),
                "side".into(),
                "side".into()
            ])
        );
        assert!(g("grid-column", "1 / 2 / 3").is_none());
    }

    #[test]
    fn font_shorthand_subset() {
        let e = expand(
            "font",
            &parse_str("italic 600 14px/1.4 \"Fraunces Variable\", serif"),
        )
        .flatten()
        .unwrap_or_default();
        let v: Vec<String> = e.iter().map(|(_, t)| serialize(t)).collect();
        assert_eq!(
            v,
            [
                "italic",
                "600",
                "14px",
                "1.4",
                "\"Fraunces Variable\", serif"
            ]
        );
        assert!(expand("font", &parse_str("bold")).flatten().is_none());
    }

    #[test]
    fn layout_longhands_reach_taffy() {
        let (ok, s) = apply(
            "grid-template-columns",
            "[full-start] repeat(auto-fill, minmax(192px, 1fr)) [full-end]",
        );
        assert!(ok);
        assert_eq!(s.layout.grid_template_columns.len(), 1);
        assert_eq!(s.layout.grid_template_column_names.len(), 2);
        let (ok, s) = apply("grid-template-columns", "max(0, 1fr) auto");
        assert!(!ok, "{:?}", s.layout.grid_template_columns);
        assert!(apply("width", "50%").0);
        assert!(apply("width", "fit-content(200px)").0);
        let (ok, s) = apply("width", "calc(100% - 52px)");
        assert!(ok && s.calcs.len() == 1);
        assert!(!apply("width", "calc(1px * 2px)").0);
        assert!(apply("max-width", "none").0);
        assert!(apply("align-items", "center").0);
        assert!(apply("justify-content", "space-between").0);
        assert!(apply("grid-column-start", "span 2").0);
        assert!(!apply("flex-grow", "-1").0);
        assert!(apply("grid-template-columns", "minmax(0, 1fr) auto").0);
        assert!(apply("margin-top", "0").0);
        assert!(apply("width", "0").0);
        assert!(!apply("width", "5").0);
        assert!(!apply("display", "table").0);
    }

    #[test]
    fn template_areas_must_be_rectangles() {
        let (ok, s) = apply("grid-template-areas", "\"head head\" \"side main\"");
        assert!(ok);
        let areas = s.layout.grid_template_areas.expect("areas parse");
        assert_eq!((areas.row_count, areas.column_count), (2, 2));
        let head = areas.areas.iter().find(|a| a.name == "head").cloned();
        assert_eq!(
            head.map(|a| (a.row_start, a.row_end, a.column_start, a.column_end)),
            Some((1, 2, 1, 3))
        );
        assert!(!apply("grid-template-areas", "\"a b\" \"b a\"").0);
        assert!(!apply("grid-template-areas", "\"a b\" \"c\"").0);
        assert!(apply("grid-template-areas", "\". a\" \". a\"").0);
        let wide = format!("\"{}\"", vec!["a"; 1001].join(" "));
        assert!(!apply("grid-template-areas", &wide).0);
        let tall = vec!["\"a\""; 1001].join(" ");
        assert!(!apply("grid-template-areas", &tall).0);
    }

    #[test]
    fn shadows() {
        let (ok, s) = apply(
            "box-shadow",
            "inset 0 1px 0 #fff, 0 0 0 3px rgba(0, 0, 0, .5)",
        );
        assert!(ok);
        assert_eq!(s.box_shadow.len(), 2);
        assert!(s.box_shadow[0].inset);
        assert_eq!(s.box_shadow[1].spread, 3.0);
        assert!(!apply("box-shadow", "1px").0);
        assert!(!apply("box-shadow", "0 0 -2px red").0);
        assert!(apply("box-shadow", "none").0);
    }

    #[test]
    fn font_size_resolution() {
        assert_eq!(font_size_px(&parse_str("1.5em"), 10.0, 16.0), Some(15.0));
        assert_eq!(font_size_px(&parse_str("2rem"), 10.0, 16.0), Some(32.0));
        assert_eq!(font_size_px(&parse_str("150%"), 10.0, 16.0), Some(15.0));
        assert_eq!(
            font_size_px(&parse_str("calc(1rem + 2px)"), 10.0, 16.0),
            Some(18.0)
        );
        assert_eq!(font_size_px(&parse_str("-1px"), 10.0, 16.0), None);
    }

    #[test]
    fn border_widths_only_count_when_a_style_draws() {
        let mut s = ComputedStyle::default();
        set_longhand(
            "border-top-width",
            &parse_str("2px"),
            &mut s,
            &LenCtx::default(),
        );
        s.finish();
        assert_eq!(s.used_border_widths(), [0.0; 4]);
        set_longhand(
            "border-top-style",
            &parse_str("solid"),
            &mut s,
            &LenCtx::default(),
        );
        s.finish();
        assert_eq!(s.used_border_widths(), [2.0, 0.0, 0.0, 0.0]);
    }
}
