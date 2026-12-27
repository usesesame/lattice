use crate::dom::{Document, NodeId};
use crate::style::cascade::StyleResult;
use crate::style::computed::{BoxDisplay, ComputedStyle, WhiteSpace};
mod ids;
pub mod inline;
mod reuse;
pub(crate) mod tree;

use ids::{NodeMap, NodeSet};
use reuse::{Inputs, Kept};
use std::collections::{HashMap, HashSet};
use taffy::{AvailableSpace, Dimension, Size};
use tree::Nodes;

pub trait TextMeasure {
    fn measure(&mut self, text: &str, style: &ComputedStyle, max_width: Option<f32>) -> (f32, f32);

    fn min_content(&mut self, text: &str, style: &ComputedStyle) -> (f32, f32) {
        self.measure(text, style, Some(0.0))
    }

    fn inline_min_content(&mut self, input: &inline::InlineInput<'_>) -> inline::InlineOutput {
        self.inline(input, Some(0.0))
    }

    fn shape(
        &mut self,
        _text: &str,
        _style: &ComputedStyle,
        _width: f32,
    ) -> Option<crate::text::ShapedText> {
        None
    }

    fn generation(&self) -> u64 {
        0
    }

    fn forget(&mut self) {}

    fn inline(
        &mut self,
        input: &inline::InlineInput<'_>,
        max_width: Option<f32>,
    ) -> inline::InlineOutput {
        input.fallback(self, max_width)
    }

    fn grapheme_widths(&mut self, text: &str, style: &ComputedStyle, bounds: &[usize]) -> Vec<f32> {
        bounds
            .windows(2)
            .map(|p| {
                text.get(p[0]..p[1])
                    .map_or(0., |s| self.measure(s, style, None).0)
            })
            .collect()
    }

    fn caret_xs(&mut self, text: &str, style: &ComputedStyle, at: &[usize]) -> Vec<f32> {
        at.iter()
            .map(|&b| {
                if b == 0 || !text.is_char_boundary(b) {
                    0.0
                } else {
                    self.measure(&text[..b], style, None).0
                }
            })
            .collect()
    }
}

pub struct FixedAdvance;

impl TextMeasure for FixedAdvance {
    fn measure(&mut self, text: &str, style: &ComputedStyle, max_width: Option<f32>) -> (f32, f32) {
        let advance = style.font_size * 0.5 + style.letter_spacing;
        let line = style.line_height_px();
        let wraps = !matches!(style.white_space, WhiteSpace::Nowrap | WhiteSpace::Pre);
        let mut lines = 0usize;
        let mut widest = 0.0f32;
        for paragraph in text.split('\n') {
            let mut width = 0.0f32;
            lines += 1;
            for (i, word) in paragraph.split(' ').enumerate() {
                let w = word.chars().count() as f32 * advance;
                let space = if i == 0 { 0.0 } else { advance };
                match max_width {
                    Some(max) if wraps && width > 0.0 && width + space + w > max => {
                        widest = widest.max(width);
                        lines += 1;
                        width = w;
                    }
                    _ => width += space + w,
                }
            }
            widest = widest.max(width);
        }
        (widest, lines as f32 * line)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutBox {
    pub node: NodeId,
    pub border_box: Rect,
    pub border: [f32; 4],
    pub padding: [f32; 4],
    pub children: Vec<NodeId>,
    pub text: Option<String>,
}

impl LayoutBox {
    pub(crate) fn resize_grip(&self) -> Option<Rect> {
        let r = self.padding_box();
        if r.width < 6. || r.height < 6. {
            return None;
        }
        let width = r.width.min(12.);
        let height = r.height.min(12.);
        Some(Rect {
            x: r.x + r.width - width,
            y: r.y + r.height - height,
            width,
            height,
        })
    }

    pub fn padding_box(&self) -> Rect {
        let b = self.border_box;
        Rect {
            x: b.x + self.border[3],
            y: b.y + self.border[0],
            width: (b.width - self.border[1] - self.border[3]).max(0.0),
            height: (b.height - self.border[0] - self.border[2]).max(0.0),
        }
    }

    pub fn content_box(&self) -> Rect {
        let p = self.padding_box();
        Rect {
            x: p.x + self.padding[3],
            y: p.y + self.padding[0],
            width: (p.width - self.padding[1] - self.padding[3]).max(0.0),
            height: (p.height - self.padding[0] - self.padding[2]).max(0.0),
        }
    }
}

#[derive(Debug, Default)]
pub struct LayoutResult {
    pub(crate) overlay: Option<(NodeId, Option<crate::transform::Matrix>)>,
    pub boxes: Vec<Option<LayoutBox>>,
    pub root: NodeId,
    pub warnings: Vec<String>,
    pub(crate) containing: Vec<Option<NodeId>>,
    pub(crate) order: Vec<NodeId>,
    pub(crate) shift: Vec<(f32, f32)>,
    pub(crate) transformed: Vec<bool>,
    pub(crate) world: Vec<crate::transform::Matrix>,
    pub scrollers: Vec<crate::scroll::Scroller>,
    pub(crate) graphics: HashMap<NodeId, std::sync::Arc<crate::svg::Graphic>>,
    pub(crate) skipped: HashMap<NodeId, Size<f32>>,
    pub(crate) contained: HashMap<NodeId, (f32, f32)>,
    pub(crate) flow_runs: HashMap<NodeId, Vec<crate::text::GlyphRun>>,
    pub(crate) fragments: HashMap<NodeId, Vec<Rect>>,
    pub(crate) exact_widths: Vec<f32>,
    pub(crate) exact_dy: Vec<f32>,
    pub(crate) kept: Option<Box<Kept>>,
}

#[derive(Clone)]
struct IconLeaf {
    graphic: Option<std::sync::Arc<crate::svg::Graphic>>,
}

impl IconLeaf {
    const DEFAULT: Size<f32> = Size {
        width: 300.0,
        height: 150.0,
    };

    fn size(&self, known: Size<Option<f32>>) -> Size<f32> {
        let ratio = self.graphic.as_ref().map(|g| g.view_box().ratio());
        match (known.width, known.height, ratio) {
            (Some(width), Some(height), _) => Size { width, height },
            (Some(width), None, Some(r)) => Size {
                width,
                height: width / r,
            },
            (None, Some(height), Some(r)) => Size {
                width: height * r,
                height,
            },
            (Some(width), None, None) => Size {
                width,
                height: Self::DEFAULT.height,
            },
            (None, Some(height), None) => Size {
                width: Self::DEFAULT.width,
                height,
            },
            (None, None, Some(r)) => Size {
                width: Self::DEFAULT.width,
                height: Self::DEFAULT.width / r,
            },
            (None, None, None) => Self::DEFAULT,
        }
    }
}

pub const MAX_BOX_DEPTH: usize = 128;

impl LayoutResult {
    pub fn matrix(&self, node: NodeId) -> crate::transform::Matrix {
        self.world
            .get(node)
            .copied()
            .unwrap_or(crate::transform::Matrix::ID)
    }
    pub(crate) fn pinned(&self, styles: &StyleResult, node: NodeId) -> bool {
        styles
            .style(node)
            .is_some_and(|s| s.layout.position == taffy::Position::Fixed)
            && !self
                .containing_block(node)
                .is_some_and(|p| self.transformed[p] || self.contained.contains_key(&p))
    }
    pub(crate) fn update_matrices(&mut self, styles: &StyleResult) {
        for &node in &self.order {
            let parent =
                self.containing[node].map_or(crate::transform::Matrix::ID, |n| self.world[n]);
            self.world[node] = if self.transformed[node] {
                let s = styles.style(node).unwrap();
                parent.compose(
                    s.transform
                        .at(self.get(node).unwrap().border_box, s.transform_origin),
                )
            } else {
                parent
            };
        }
    }

    pub fn get(&self, node: NodeId) -> Option<&LayoutBox> {
        self.boxes.get(node).and_then(|b| b.as_ref())
    }

    pub fn line_fragments(&self, node: NodeId) -> Option<Vec<Rect>> {
        let b = self.get(node)?.border_box;
        let fragments = self.fragments.get(&node)?;
        Some(
            fragments
                .iter()
                .map(|r| Rect {
                    x: r.x + b.x,
                    y: r.y + b.y,
                    ..*r
                })
                .collect(),
        )
    }

    pub fn containing_block(&self, node: NodeId) -> Option<NodeId> {
        self.containing.get(node).copied().flatten()
    }

    pub fn exact_content_width(&self, node: NodeId) -> Option<f32> {
        self.exact_widths.get(node).copied()
    }

    pub(crate) fn exact_offset_y(&self, node: NodeId) -> f32 {
        self.exact_dy.get(node).copied().unwrap_or(0.0)
    }
}

#[derive(Debug)]
pub struct LayoutError(pub String);

pub(crate) fn intrinsic_width(width: f32, room: Option<f32>) -> f32 {
    let up = (width * 64.0 - 1e-3).ceil() / 64.0;
    match room {
        Some(r) if width <= r => up.min(r),
        _ => up,
    }
}

fn collapse_whitespace(text: &str, mode: WhiteSpace) -> Option<String> {
    match mode {
        WhiteSpace::Pre | WhiteSpace::PreWrap | WhiteSpace::BreakSpaces => {
            (!text.is_empty()).then(|| text.to_string())
        }
        WhiteSpace::PreLine => {
            let lines: Vec<String> = text
                .split('\n')
                .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
                .collect();
            let joined = lines.join("\n");
            (!joined.trim().is_empty()).then_some(joined)
        }
        WhiteSpace::Normal | WhiteSpace::Nowrap => {
            let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
            (!joined.is_empty()).then_some(joined)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    Inline,
    Atom,
    Block,
    Out,
}

#[derive(Clone, Copy, Debug)]
enum Flow {
    Open(NodeId),
    Close(NodeId),
    Text(NodeId),
    Atom(NodeId),
    Space(Option<NodeId>, f32),
}

struct FlowSpec {
    container: NodeId,
    items: Vec<Flow>,
    atom_items: Vec<usize>,
}

enum Piece {
    Child(NodeId),
    Run(usize, Vec<NodeId>),
}

fn no_calc(_: taffy::CalcHandle, _: f32) -> f32 {
    0.0
}

fn edges(s: &ComputedStyle) -> (taffy::Rect<f32>, taffy::Rect<f32>, taffy::Rect<f32>) {
    use taffy::util::ResolveOrZero;
    (
        s.layout.margin.resolve_or_zero(None, no_calc),
        s.layout.padding.resolve_or_zero(None, no_calc),
        s.layout.border.resolve_or_zero(None, no_calc),
    )
}

fn collapsible(mode: WhiteSpace) -> bool {
    matches!(
        mode,
        WhiteSpace::Normal | WhiteSpace::Nowrap | WhiteSpace::PreLine
    )
}

fn collapse_in_flow(raw: &str, mode: WhiteSpace, space: &mut bool) -> String {
    if !collapsible(mode) {
        if !raw.is_empty() {
            *space = false;
        }
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch == '\n' && mode == WhiteSpace::PreLine {
            while out.ends_with(' ') {
                out.pop();
            }
            out.push('\n');
            *space = true;
        } else if matches!(ch, ' ' | '\t' | '\n' | '\r' | '\x0c') {
            if !*space {
                out.push(' ');
                *space = true;
            }
        } else {
            out.push(ch);
            *space = false;
        }
    }
    out
}

struct Builder<'a> {
    doc: &'a Document,
    styles: &'a StyleResult,
    skipped: &'a HashMap<NodeId, Size<f32>>,
    nodes: Nodes,
    inputs: Inputs,
    contained: NodeSet,
    children: NodeMap<Vec<NodeId>>,
    levels: NodeMap<Level>,
    too_deep: usize,
    root_width_override: Option<f32>,
    root_skipped: Option<Size<f32>>,
    viewport_root: bool,
}

impl Builder<'_> {
    fn own_children(&self, node: NodeId) -> Vec<NodeId> {
        let [before, after] = self.styles.pseudo_of(node);
        let mut out: Vec<NodeId> = before.into_iter().collect();
        if self.styles.pseudo(node).is_none() {
            out.extend_from_slice(self.doc.children(node));
        }
        out.extend(after);
        out
    }

    fn box_children(&mut self, node: NodeId) -> Vec<NodeId> {
        let mut items: Vec<(i32, NodeId)> = Vec::new();
        for child in self.own_children(node) {
            let Some(style) = self.styles.style(child) else {
                continue;
            };
            if self.doc.text(child).is_some() {
                if let Some(text) = self
                    .doc
                    .text(child)
                    .and_then(|t| collapse_whitespace(t, style.white_space))
                {
                    self.inputs.texts.insert(child, text);
                    items.push((0, child));
                }
                continue;
            }
            if self.styles.pseudo(child).is_some() {
                items.push((style.order, child));
                continue;
            }
            match style.display {
                BoxDisplay::None => {}
                BoxDisplay::Contents if self.doc.element(child).is_some_and(|e| e.is_graphic()) => {
                }
                BoxDisplay::Contents => {
                    for grandchild in self.box_children(child) {
                        items.push((
                            self.styles.style(grandchild).map_or(0, |s| s.order),
                            grandchild,
                        ));
                    }
                }
                _ => items.push((style.order, child)),
            }
        }
        let parent_display = self.styles.style(node).map(|s| s.display);
        if matches!(
            parent_display,
            Some(
                BoxDisplay::Flex
                    | BoxDisplay::InlineFlex
                    | BoxDisplay::Grid
                    | BoxDisplay::InlineGrid
            )
        ) {
            items.sort_by_key(|(order, _)| *order);
        }
        items.into_iter().map(|(_, n)| n).collect()
    }

    fn flow_children(&self, node: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        for child in self.own_children(node) {
            let Some(style) = self.styles.style(child) else {
                continue;
            };
            if self.doc.text(child).is_some() || self.styles.pseudo(child).is_some() {
                out.push(child);
                continue;
            }
            match style.display {
                BoxDisplay::None => {}
                BoxDisplay::Contents if self.doc.element(child).is_some_and(|e| e.is_graphic()) => {
                }
                BoxDisplay::Contents => out.extend(self.flow_children(child)),
                _ => out.push(child),
            }
        }
        out
    }

    fn level(&mut self, node: NodeId, depth: usize) -> Level {
        if let Some(&l) = self.levels.get(&node) {
            return l;
        }
        let l = self.find_level(node, depth);
        self.levels.insert(node, l);
        l
    }

    fn find_level(&mut self, node: NodeId, depth: usize) -> Level {
        if self.doc.text(node).is_some() {
            return Level::Inline;
        }
        let Some(s) = self.styles.style(node) else {
            return Level::Block;
        };
        if s.layout.position.is_out_of_flow() {
            return Level::Out;
        }
        match s.display {
            BoxDisplay::InlineBlock | BoxDisplay::InlineFlex | BoxDisplay::InlineGrid => {
                return Level::Atom;
            }
            BoxDisplay::Inline => {}
            _ => return Level::Block,
        }
        if self.styles.pseudo(node).is_some() {
            return Level::Inline;
        }
        let atomic = self
            .doc
            .element(node)
            .is_some_and(|e| e.is_graphic() || e.tag == "button" || crate::field::is_text_field(e));
        if atomic || self.skipped.contains_key(&node) {
            return Level::Atom;
        }
        if depth > MAX_BOX_DEPTH {
            return Level::Block;
        }
        for child in self.flow_children(node) {
            if !matches!(self.level(child, depth + 1), Level::Inline | Level::Atom) {
                return Level::Block;
            }
        }
        Level::Inline
    }

    fn plan(&mut self, container: NodeId, kids: &[NodeId], depth: usize) -> Vec<Piece> {
        let mut pieces = Vec::new();
        let mut run = Vec::new();
        for &kid in kids {
            match self.level(kid, depth + 1) {
                Level::Inline | Level::Atom => run.push(kid),
                Level::Out => pieces.push(Piece::Child(kid)),
                Level::Block => {
                    self.flush(container, &mut run, &mut pieces);
                    pieces.push(Piece::Child(kid));
                }
            }
        }
        self.flush(container, &mut run, &mut pieces);
        pieces
    }

    fn flush(&mut self, container: NodeId, run: &mut Vec<NodeId>, pieces: &mut Vec<Piece>) {
        if run.is_empty() {
            return;
        }
        let nodes = std::mem::take(run);
        let mut items = Vec::new();
        let mut atoms = Vec::new();
        let mut space = true;
        self.collect_items(&nodes, &mut items, &mut atoms, &mut space);
        self.trim_end(&mut items);
        let content = items.iter().any(|i| match i {
            Flow::Text(_) | Flow::Atom(_) => true,
            Flow::Space(_, w) => *w > 0.0,
            _ => false,
        });
        if !content {
            return;
        }
        if let [Flow::Text(t)] = items[..]
            && self.doc.text(t).is_some()
        {
            pieces.push(Piece::Child(t));
            return;
        }
        let atom_items = items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| matches!(item, Flow::Atom(_)).then_some(i))
            .collect();
        self.inputs.flows.push(FlowSpec {
            container,
            items,
            atom_items,
        });
        pieces.push(Piece::Run(self.inputs.flows.len() - 1, atoms));
    }

    fn collect_items(
        &mut self,
        nodes: &[NodeId],
        items: &mut Vec<Flow>,
        atoms: &mut Vec<NodeId>,
        space: &mut bool,
    ) {
        for &n in nodes {
            let Some(style) = self.styles.style(n) else {
                continue;
            };
            if let Some(raw) = self.doc.text(n) {
                let text = collapse_in_flow(raw, style.white_space, space);
                if text.is_empty() {
                    self.inputs.texts.remove(&n);
                } else {
                    self.inputs.texts.insert(n, text);
                    items.push(Flow::Text(n));
                }
                continue;
            }
            match self.levels.get(&n).copied() {
                Some(Level::Atom) => {
                    items.push(Flow::Atom(n));
                    atoms.push(n);
                    *space = false;
                }
                Some(Level::Inline) => {
                    let (margin, padding, border) = edges(style);
                    let pseudo = self.styles.pseudo(n).is_some();
                    if margin.left != 0.0 {
                        items.push(Flow::Space(None, margin.left));
                    }
                    items.push(Flow::Open(n));
                    if padding.left + border.left != 0.0 {
                        items.push(Flow::Space(Some(n), padding.left + border.left));
                    }
                    if pseudo {
                        let raw = style.content.clone().unwrap_or_default();
                        let text = collapse_in_flow(&raw, style.white_space, space);
                        if text.is_empty() {
                            self.inputs.texts.remove(&n);
                        } else {
                            self.inputs.texts.insert(n, text);
                            items.push(Flow::Text(n));
                        }
                    } else {
                        let kids = self.flow_children(n);
                        self.collect_items(&kids, items, atoms, space);
                        self.children.insert(n, kids);
                    }
                    if padding.right + border.right != 0.0 {
                        items.push(Flow::Space(Some(n), padding.right + border.right));
                    }
                    items.push(Flow::Close(n));
                    if margin.right != 0.0 {
                        items.push(Flow::Space(None, margin.right));
                    }
                }
                _ => {}
            }
        }
    }

    fn trim_end(&mut self, items: &mut Vec<Flow>) {
        let mut i = items.len();
        while i > 0 {
            i -= 1;
            match items[i] {
                Flow::Text(n) => {
                    let mode = self.styles.style(n).map(|s| s.white_space);
                    if !mode.is_some_and(collapsible) {
                        return;
                    }
                    let Some(text) = self.inputs.texts.get_mut(&n) else {
                        continue;
                    };
                    while text.ends_with(' ') {
                        text.pop();
                    }
                    if !text.is_empty() {
                        return;
                    }
                    self.inputs.texts.remove(&n);
                    items.remove(i);
                }
                Flow::Atom(_) => return,
                _ => {}
            }
        }
    }

    fn own_layout(&self, node: NodeId) -> taffy::Style {
        self.styles
            .style(node)
            .map(|s| s.layout.clone())
            .unwrap_or_else(|| ComputedStyle::default().layout)
    }

    fn add(
        &mut self,
        style: taffy::Style,
        children: Vec<taffy::NodeId>,
        node: NodeId,
        leaf: bool,
    ) -> taffy::NodeId {
        let mut style = style;
        if self.doc.is_live(node)
            && let Some(window) = self
                .doc
                .parent(node)
                .and_then(|p| self.doc.virtual_window(p))
        {
            style.flex_shrink = 0.0;
            if let Some(height) = window.fixed {
                self.nodes.fix_row_height(&mut style, height);
            }
        }
        let id = self.nodes.push(style, children, leaf.then_some(node));
        if self.styles.pseudo(node).is_none()
            && let Some(s) = self.styles.style(node)
            && s.container_type != crate::style::computed::ContainerType::Normal
        {
            if !leaf {
                self.nodes.set_containment(
                    id,
                    s.container_type,
                    [
                        s.contain_intrinsic[0].map(|i| i.px),
                        s.contain_intrinsic[1].map(|i| i.px),
                    ],
                );
            }
            self.contained.insert(node);
        }
        self.inputs.dom_of.push(node);
        self.inputs.anon.push(false);
        self.inputs.map.insert(node, id);
        id
    }

    fn container_layout(&self, node: NodeId, root: NodeId, viewport: Size<f32>) -> taffy::Style {
        let mut layout = self.own_layout(node);
        if layout.display == taffy::Display::Block
            && self.doc.element(node).is_some_and(|e| e.tag == "button")
        {
            layout.display = taffy::Display::Flex;
            layout.flex_direction = taffy::FlexDirection::Column;
            layout.justify_content = taffy::JustifyContent::CENTER;
            layout.align_items = taffy::AlignItems::STRETCH;
        }
        if node == root {
            if self.viewport_root {
                if layout.size.width == Dimension::auto() {
                    layout.size.width = Dimension::length(viewport.width);
                }
                if layout.size.height == Dimension::auto() {
                    layout.size.height = Dimension::length(viewport.height);
                }
            } else if let Some(w) = self.root_width_override
                && layout.size.width == Dimension::auto()
            {
                layout.size.width = Dimension::length(w);
            }
        }
        layout
    }

    fn build(&mut self, root: NodeId, viewport: Size<f32>) -> taffy::NodeId {
        enum Step {
            Enter(NodeId, usize),
            Leave(NodeId, Vec<NodeId>),
            Flow(NodeId, Vec<Piece>),
        }
        let mut stack = vec![Step::Enter(root, 0)];
        while let Some(step) = stack.pop() {
            match step {
                Step::Enter(node, depth) => {
                    if depth > MAX_BOX_DEPTH {
                        self.too_deep += 1;
                        continue;
                    }
                    let style = self.styles.style(node);
                    if let Some(s) = style {
                        self.nodes.add_calcs(&s.calcs);
                    }
                    if self.styles.pseudo(node).is_some()
                        && !self.inputs.texts.contains_key(&node)
                        && let Some(t) = style.and_then(|s| {
                            s.content
                                .as_deref()
                                .and_then(|c| collapse_whitespace(c, s.white_space))
                        })
                    {
                        self.inputs.texts.insert(node, t);
                    }
                    if self.inputs.texts.contains_key(&node) {
                        let leaf = if self.styles.pseudo(node).is_some() {
                            self.own_layout(node)
                        } else {
                            let mut leaf = taffy::Style::DEFAULT;
                            leaf.display = taffy::Display::Block;
                            leaf
                        };
                        self.add(leaf, Vec::new(), node, true);
                        continue;
                    }
                    if node == root
                        && let Some(size) = self.root_skipped
                    {
                        let mut own = self.own_layout(node);
                        if let Some(w) = self.root_width_override
                            && own.size.width == Dimension::auto()
                        {
                            own.size.width = Dimension::length(w);
                        }
                        self.inputs.intrinsic.insert(node, size);
                        self.add(own, Vec::new(), node, true);
                        continue;
                    }
                    if self
                        .doc
                        .element(node)
                        .is_some_and(crate::field::is_text_field)
                    {
                        let own = self.own_layout(node);
                        self.inputs.fields.insert(node);
                        self.add(own, Vec::new(), node, true);
                        continue;
                    }
                    if let Some(&size) = self.skipped.get(&node)
                        && node != root
                        && self.doc.element(node).is_some()
                    {
                        let own = self.own_layout(node);
                        self.inputs.intrinsic.insert(node, size);
                        self.add(own, Vec::new(), node, true);
                        continue;
                    }
                    if let Some(e) = self.doc.element(node).filter(|e| e.is_graphic()) {
                        let mut own = self.own_layout(node);
                        own.item_is_replaced = true;
                        own.overflow = taffy::Point {
                            x: taffy::Overflow::Visible,
                            y: taffy::Overflow::Visible,
                        };
                        self.inputs.icons.insert(
                            node,
                            IconLeaf {
                                graphic: e.graphic.clone(),
                            },
                        );
                        self.add(own, Vec::new(), node, true);
                        continue;
                    }
                    let flowing = style.is_some_and(|s| {
                        matches!(
                            s.layout.display,
                            taffy::Display::Block | taffy::Display::FlowRoot
                        )
                    });
                    if flowing {
                        let kids = self.flow_children(node);
                        let pieces = self.plan(node, &kids, depth);
                        let mut build = Vec::new();
                        for piece in &pieces {
                            match piece {
                                Piece::Child(c) => build.push(*c),
                                Piece::Run(_, atoms) => build.extend(atoms.iter().copied()),
                            }
                        }
                        self.children.insert(node, kids);
                        stack.push(Step::Flow(node, pieces));
                        stack.extend(build.into_iter().rev().map(|k| Step::Enter(k, depth + 1)));
                        continue;
                    }
                    let kids = self.box_children(node);
                    stack.push(Step::Leave(node, kids.clone()));
                    stack.extend(kids.into_iter().rev().map(|k| Step::Enter(k, depth + 1)));
                }
                Step::Flow(node, pieces) => {
                    let layout = self.container_layout(node, root, viewport);
                    let single = (!self.viewport_root || node != root)
                        && layout.display != taffy::Display::Flex
                        && matches!(pieces[..], [Piece::Run(..)]);
                    if single {
                        let Some(Piece::Run(flow, atoms)) = pieces.into_iter().next() else {
                            continue;
                        };
                        let ids: Vec<taffy::NodeId> = atoms
                            .iter()
                            .filter_map(|a| self.inputs.map.get(a).copied())
                            .collect();
                        let id = self.add(layout, ids.clone(), node, false);
                        self.nodes.set_flow(id, flow, ids);
                        continue;
                    }
                    let mut ids = Vec::new();
                    for piece in pieces {
                        match piece {
                            Piece::Child(c) => ids.extend(self.inputs.map.get(&c).copied()),
                            Piece::Run(flow, atoms) => {
                                let inner: Vec<taffy::NodeId> = atoms
                                    .iter()
                                    .filter_map(|a| self.inputs.map.get(a).copied())
                                    .collect();
                                let mut anon = taffy::Style::DEFAULT;
                                anon.display = taffy::Display::Block;
                                let id = self.nodes.push(anon, inner.clone(), None);
                                self.inputs.dom_of.push(node);
                                self.inputs.anon.push(true);
                                self.nodes.set_flow(id, flow, inner);
                                ids.push(id);
                            }
                        }
                    }
                    self.add(layout, ids, node, false);
                }
                Step::Leave(node, kids) => {
                    let layout = self.container_layout(node, root, viewport);
                    let kids: Vec<NodeId> = kids
                        .into_iter()
                        .filter(|k| self.inputs.map.contains_key(k))
                        .collect();
                    if layout.display == taffy::Display::Grid {
                        for k in &kids {
                            if let Some(&id) = self.inputs.map.get(k) {
                                let child = self.nodes.style_mut(id);
                                if child.position.is_out_of_flow()
                                    && child.justify_self.is_none()
                                    && (child.inset.left.is_auto() || child.inset.right.is_auto())
                                {
                                    child.justify_self = Some(taffy::AlignItems::START);
                                }
                            }
                        }
                    }
                    let ids = kids
                        .iter()
                        .filter_map(|k| self.inputs.map.get(k).copied())
                        .collect();
                    self.add(layout, ids, node, false);
                    self.children.insert(node, kids);
                }
            }
        }
        self.inputs
            .map
            .get(&root)
            .copied()
            .unwrap_or(taffy::NodeId::from(0usize))
    }
}

struct Host<'a> {
    styles: &'a StyleResult,
    measure: &'a mut dyn TextMeasure,
    inputs: &'a Inputs,
}

impl tree::Measure for Host<'_> {
    fn measure(
        &mut self,
        node: usize,
        known: Size<Option<f32>>,
        available: Size<AvailableSpace>,
    ) -> Size<f32> {
        if let Some(&size) = self.inputs.intrinsic.get(&node) {
            return Size {
                width: known.width.unwrap_or(size.width),
                height: known.height.unwrap_or(size.height),
            };
        }
        if let Some(icon) = self.inputs.icons.get(&node) {
            let own = self.styles.style(node).map(|s| s.layout.size);
            return icon.size(Size {
                width: known
                    .width
                    .or_else(|| own.and_then(|s| s.width.into_option())),
                height: known
                    .height
                    .or_else(|| own.and_then(|s| s.height.into_option())),
            });
        }
        if self.inputs.fields.contains(&node) {
            let Some(style) = self.styles.style(node) else {
                return Size::ZERO;
            };
            return Size {
                width: known.width.unwrap_or(style.font_size * 10.0),
                height: known.height.unwrap_or(style.line_height_px()),
            };
        }
        let (Some(text), Some(style)) = (
            self.inputs.texts.get(&node).map(String::as_str),
            self.styles.style(node),
        ) else {
            return Size::ZERO;
        };
        let max = match available.width {
            AvailableSpace::Definite(w) => Some(w),
            AvailableSpace::MinContent => Some(0.0),
            AvailableSpace::MaxContent => None,
        };
        let (w, h) = if available.width == AvailableSpace::MinContent {
            self.measure.min_content(text, style)
        } else {
            self.measure.measure(text, style, max)
        };
        let mut w = intrinsic_width(w, max);
        if let (None, Some(room)) = (known.width, max)
            && w < room
        {
            w = self.measure.measure(text, style, None).0.min(room).max(w);
        }
        Size {
            width: known.width.unwrap_or(w),
            height: known.height.unwrap_or(h),
        }
    }

    fn baseline(&mut self, node: usize) -> Option<f32> {
        let text = self.inputs.texts.get(&node).map(String::as_str)?;
        let style = self.styles.style(node)?;
        let input = inline::InlineInput {
            root: style,
            items: vec![inline::InlineItem::Text { node, text, style }],
        };
        self.measure.inline(&input, None).first_baseline
    }

    fn flow(
        &mut self,
        flow: usize,
        atoms: &[tree::AtomSize],
        available: AvailableSpace,
    ) -> inline::InlineOutput {
        let Some(spec) = self.inputs.flows.get(flow) else {
            return inline::InlineOutput::default();
        };
        let fallback = ComputedStyle::default();
        let root = self.styles.style(spec.container).unwrap_or(&fallback);
        let mut next = 0usize;
        let items = spec
            .items
            .iter()
            .map(|item| match *item {
                Flow::Open(node) => inline::InlineItem::Open {
                    node,
                    style: self.styles.style(node).unwrap_or(root),
                },
                Flow::Close(_) => inline::InlineItem::Close,
                Flow::Text(node) => inline::InlineItem::Text {
                    node,
                    text: self
                        .inputs
                        .texts
                        .get(&node)
                        .map(String::as_str)
                        .unwrap_or(""),
                    style: self.styles.style(node).unwrap_or(root),
                },
                Flow::Atom(node) => {
                    let size = atoms.get(next).copied().unwrap_or_default();
                    next += 1;
                    inline::InlineItem::Atom {
                        node,
                        width: size.width,
                        height: size.height,
                        baseline: size.baseline,
                    }
                }
                Flow::Space(_, width) => inline::InlineItem::Space {
                    node: spec.container,
                    width,
                },
            })
            .collect();
        let input = inline::InlineInput { root, items };
        let mut out = match available {
            AvailableSpace::MinContent => self.measure.inline_min_content(&input),
            AvailableSpace::Definite(w) => self.measure.inline(&input, Some(w.max(0.0))),
            AvailableSpace::MaxContent => self.measure.inline(&input, None),
        };
        out.atoms = spec
            .atom_items
            .iter()
            .map(|&i| out.pieces.get(i).and_then(|p| p.rect))
            .collect();
        out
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

fn relative_runs(runs: &[crate::text::GlyphRun], dx: f32, dy: f32) -> Vec<crate::text::GlyphRun> {
    runs.iter()
        .map(|run| {
            let mut run = run.clone();
            for g in &mut run.glyphs {
                g.x -= dx;
                g.y -= dy;
            }
            run
        })
        .collect()
}

trait PlaceSink {
    fn set_box(&mut self, node: NodeId, b: LayoutBox);
    fn set_containing(&mut self, node: NodeId, cb: Option<NodeId>);
    fn set_exact_dy(&mut self, node: NodeId, dy: f32);
    fn push_order(&mut self, node: NodeId);
    fn insert_flow_runs(&mut self, node: NodeId, runs: Vec<crate::text::GlyphRun>);
    fn insert_fragments(&mut self, node: NodeId, fragments: Vec<Rect>);
}

impl PlaceSink for LayoutResult {
    fn set_box(&mut self, node: NodeId, b: LayoutBox) {
        self.boxes[node] = Some(b);
    }
    fn set_containing(&mut self, node: NodeId, cb: Option<NodeId>) {
        self.containing[node] = cb;
    }
    fn set_exact_dy(&mut self, node: NodeId, dy: f32) {
        self.exact_dy[node] = dy;
    }
    fn push_order(&mut self, node: NodeId) {
        self.order.push(node);
    }
    fn insert_flow_runs(&mut self, node: NodeId, runs: Vec<crate::text::GlyphRun>) {
        self.flow_runs.insert(node, runs);
    }
    fn insert_fragments(&mut self, node: NodeId, fragments: Vec<Rect>) {
        self.fragments.insert(node, fragments);
    }
}

#[derive(Default)]
struct SubtreeResult {
    boxes: HashMap<NodeId, LayoutBox>,
    containing: HashMap<NodeId, Option<NodeId>>,
    order: Vec<NodeId>,
    transformed: HashMap<NodeId, bool>,
    contained: HashMap<NodeId, (f32, f32)>,
    graphics: HashMap<NodeId, std::sync::Arc<crate::svg::Graphic>>,
    flow_runs: HashMap<NodeId, Vec<crate::text::GlyphRun>>,
    fragments: HashMap<NodeId, Vec<Rect>>,
    exact_widths: HashMap<NodeId, f32>,
    exact_dy: HashMap<NodeId, f32>,
    too_deep: usize,
}

impl PlaceSink for SubtreeResult {
    fn set_box(&mut self, node: NodeId, b: LayoutBox) {
        self.boxes.insert(node, b);
    }
    fn set_containing(&mut self, node: NodeId, cb: Option<NodeId>) {
        self.containing.insert(node, cb);
    }
    fn set_exact_dy(&mut self, node: NodeId, dy: f32) {
        self.exact_dy.insert(node, dy);
    }
    fn push_order(&mut self, node: NodeId) {
        self.order.push(node);
    }
    fn insert_flow_runs(&mut self, node: NodeId, runs: Vec<crate::text::GlyphRun>) {
        self.flow_runs.insert(node, runs);
    }
    fn insert_fragments(&mut self, node: NodeId, fragments: Vec<Rect>) {
        self.fragments.insert(node, fragments);
    }
}

struct Placing<'a> {
    styles: &'a StyleResult,
    texts: &'a NodeMap<String>,
    children: &'a NodeMap<Vec<NodeId>>,
}

impl Placing<'_> {
    fn place(
        &self,
        result: &mut impl PlaceSink,
        spec: &FlowSpec,
        out: &inline::InlineOutput,
        origin: (f32, f32),
        dy: f32,
    ) {
        let mut open: Vec<(NodeId, Option<Rect>)> = Vec::new();
        let mut pending: Vec<(NodeId, Rect, Vec<crate::text::GlyphRun>)> = Vec::new();
        let container = spec.container;
        for (i, item) in spec.items.iter().enumerate() {
            let piece = out.pieces.get(i);
            let rect = piece.and_then(|p| p.rect).map(|r| Rect {
                x: r.x + origin.0,
                y: r.y + origin.1,
                ..r
            });
            match *item {
                Flow::Open(n) => open.push((n, None)),
                Flow::Close(n) => {
                    let Some((_, inner)) = open.pop() else {
                        continue;
                    };
                    let (_, padding, border) = self.styles.style(n).map(edges).unwrap_or((
                        taffy::Rect::zero(),
                        taffy::Rect::zero(),
                        taffy::Rect::zero(),
                    ));
                    let mut r = inner.unwrap_or(Rect {
                        x: origin.0,
                        y: origin.1,
                        width: 0.0,
                        height: 0.0,
                    });
                    r.y -= padding.top + border.top;
                    r.height += padding.top + border.top + padding.bottom + border.bottom;
                    let mut text = None;
                    if let Some(at) = pending.iter().position(|p| p.0 == n) {
                        let (_, _, runs) = pending.swap_remove(at);
                        if !runs.is_empty() {
                            result.insert_flow_runs(
                                n,
                                relative_runs(&runs, r.x - origin.0, r.y - origin.1),
                            );
                        }
                        text = self.texts.get(&n).cloned();
                    }
                    result.set_box(
                        n,
                        LayoutBox {
                            node: n,
                            border_box: r,
                            border: [border.top, border.right, border.bottom, border.left],
                            padding: [padding.top, padding.right, padding.bottom, padding.left],
                            children: self.children.get(&n).cloned().unwrap_or_default(),
                            text,
                        },
                    );
                    result.set_containing(n, Some(container));
                    result.push_order(n);
                    if let Some(top) = open.last_mut() {
                        top.1 = Some(union(top.1, r));
                    }
                }
                Flow::Text(n) => {
                    let Some(r) = rect else { continue };
                    let runs = piece.map(|p| p.runs.as_slice()).unwrap_or(&[]);
                    result.set_exact_dy(n, dy);
                    if self.styles.pseudo(n).is_some() {
                        pending.push((n, r, runs.to_vec()));
                    } else {
                        if !runs.is_empty() {
                            result.insert_flow_runs(
                                n,
                                relative_runs(runs, r.x - origin.0, r.y - origin.1),
                            );
                        }
                        if let Some(p) = piece {
                            result.insert_fragments(
                                n,
                                p.lines
                                    .iter()
                                    .map(|(_, l)| Rect {
                                        x: l.x + origin.0 - r.x,
                                        y: l.y + origin.1 - r.y,
                                        ..*l
                                    })
                                    .collect(),
                            );
                        }
                        result.set_box(
                            n,
                            LayoutBox {
                                node: n,
                                border_box: r,
                                border: [0.0; 4],
                                padding: [0.0; 4],
                                children: Vec::new(),
                                text: self.texts.get(&n).cloned(),
                            },
                        );
                        result.set_containing(n, Some(container));
                        result.push_order(n);
                    }
                    if let Some(top) = open.last_mut() {
                        top.1 = Some(union(top.1, r));
                    }
                }
                Flow::Atom(_) | Flow::Space(Some(_), _) => {
                    if let (Some(r), Some(top)) = (rect, open.last_mut()) {
                        top.1 = Some(union(top.1, r));
                    }
                }
                Flow::Space(None, _) => {}
            }
        }
    }
}

pub fn layout(
    doc: &Document,
    styles: &StyleResult,
    viewport: (f32, f32),
    measure: &mut dyn TextMeasure,
) -> Result<LayoutResult, LayoutError> {
    layout_skipping(
        doc,
        styles,
        viewport,
        measure,
        &std::collections::HashMap::new(),
    )
}

pub fn layout_skipping(
    doc: &Document,
    styles: &StyleResult,
    viewport: (f32, f32),
    measure: &mut dyn TextMeasure,
    skipped: &HashMap<NodeId, Size<f32>>,
) -> Result<LayoutResult, LayoutError> {
    layout_again(doc, styles, viewport, measure, skipped, None)
}

pub(crate) fn layout_again(
    doc: &Document,
    styles: &StyleResult,
    viewport: (f32, f32),
    measure: &mut dyn TextMeasure,
    skipped: &HashMap<NodeId, Size<f32>>,
    previous: Option<LayoutResult>,
) -> Result<LayoutResult, LayoutError> {
    let generation = measure.generation();
    let total = styles.styles.len().max(doc.len());
    let mut b = Builder {
        doc,
        styles,
        skipped,
        nodes: Nodes::default(),
        inputs: Inputs::default(),
        contained: NodeSet::default(),
        children: NodeMap::default(),
        levels: NodeMap::default(),
        too_deep: 0,
        root_width_override: None,
        root_skipped: None,
        viewport_root: true,
    };
    let size = Size {
        width: viewport.0,
        height: viewport.1,
    };
    let root = b.build(doc.root(), size);
    let Builder {
        nodes,
        inputs,
        contained,
        children,
        too_deep,
        ..
    } = b;
    let graphics: HashMap<NodeId, std::sync::Arc<crate::svg::Graphic>> = inputs
        .icons
        .iter()
        .filter_map(|(&n, i)| Some((n, i.graphic.clone()?)))
        .collect();
    let mut tree = nodes.into_tree(Host {
        styles,
        measure,
        inputs: &inputs,
    });
    let mut transformed = vec![false; total];
    let mut item = NodeSet::default();
    for (&n, kids) in &children {
        if styles.style(n).is_some_and(|s| {
            matches!(
                s.layout.display,
                taffy::Display::Flex | taffy::Display::Grid
            )
        }) {
            for &k in kids {
                item.insert(k);
            }
        }
    }
    for (i, &n) in inputs.dom_of.iter().enumerate() {
        if inputs.anon[i] {
            continue;
        }
        if let Some(s) = styles.style(n) {
            transformed[n] = s.transform.active()
                && (n == doc.root()
                    || item.contains(&n)
                    || inputs.fields.contains(&n)
                    || graphics.contains_key(&n)
                    || s.layout.position.is_out_of_flow()
                    || s.display != crate::style::computed::BoxDisplay::Inline);
            tree.nodes[i].transformed = transformed[n];
        }
    }
    if let Some(kept) = previous.and_then(|l| l.kept) {
        kept.hand_over(&mut tree, &inputs, styles, generation);
    }
    tree.compute(
        root,
        Size {
            width: AvailableSpace::Definite(viewport.0),
            height: AvailableSpace::Definite(viewport.1),
        },
    );

    let mut result = LayoutResult {
        overlay: None,
        boxes: vec![None; total],
        root: doc.root(),
        warnings: Vec::new(),
        containing: vec![None; total],
        order: Vec::new(),
        shift: vec![(0.0, 0.0); total],
        scrollers: Vec::new(),
        transformed,
        world: vec![crate::transform::Matrix::ID; total],
        graphics,
        skipped: skipped.clone(),
        contained: HashMap::new(),
        flow_runs: HashMap::new(),
        fragments: HashMap::new(),
        exact_widths: vec![0.0; total],
        exact_dy: vec![0.0; total],
        kept: None,
    };
    if too_deep > 0 {
        result.warnings.push(format!(
            "{too_deep} boxes nested deeper than {MAX_BOX_DEPTH} levels were not laid out"
        ));
    }
    let placing = Placing {
        styles,
        texts: &inputs.texts,
        children: &children,
    };
    let mut stack = vec![(root, 0.0f32, 0.0f32, None, 0.0f32)];
    while let Some((tid, ox, oy, cb, exact_oy)) = stack.pop() {
        let i = usize::from(tid);
        let n = tree.node(tid);
        let node = inputs.dom_of[i];
        let l = n.final_layout;
        let x = ox + l.location.x;
        let y = oy + l.location.y;
        let u = n.unrounded;
        let exact_y = exact_oy + u.location.y;
        if !inputs.anon[i] {
            result.exact_dy[node] = exact_y - y;
            let exact_w =
                (u.size.width - u.border.left - u.border.right - u.padding.left - u.padding.right)
                    .max(0.0);
            result.exact_widths[node] = exact_w;
            if contained.contains(&node) {
                let exact_h = (u.size.height
                    - u.border.top
                    - u.border.bottom
                    - u.padding.top
                    - u.padding.bottom)
                    .max(0.0);
                result.contained.insert(node, (exact_w, exact_h));
            }
            result.containing[node] = cb;
            result.order.push(node);
            result.boxes[node] = Some(LayoutBox {
                node,
                border_box: Rect {
                    x,
                    y,
                    width: l.size.width,
                    height: l.size.height,
                },
                border: [l.border.top, l.border.right, l.border.bottom, l.border.left],
                padding: [
                    l.padding.top,
                    l.padding.right,
                    l.padding.bottom,
                    l.padding.left,
                ],
                children: children.get(&node).cloned().unwrap_or_default(),
                text: inputs.texts.get(&node).cloned(),
            });
        }
        if let (Some((flow, _)), Some(out)) = (&n.flow, tree.done.get(&i))
            && let Some(spec) = inputs.flows.get(*flow)
        {
            let origin = (
                x + l.border.left + l.padding.left,
                y + l.border.top + l.padding.top,
            );
            let dy = exact_y + u.border.top + u.padding.top - origin.1;
            placing.place(&mut result, spec, out, origin, dy);
        }
        let parent = if inputs.anon[i] { cb } else { Some(node) };
        for &c in n.children.iter().rev() {
            if !tree.node(c).style.position.is_out_of_flow() {
                stack.push((c, x, y, parent, exact_y));
            }
        }
        for &c in n.hoisted.iter().rev() {
            stack.push((c, x, y, Some(node), exact_y));
        }
    }
    result.update_matrices(styles);
    let (nodes, calcs, done) = tree.into_parts();
    result.kept = Some(Box::new(Kept::new(
        (nodes, calcs, done),
        inputs,
        styles,
        generation,
    )));
    Ok(result)
}

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-3
}

fn approx4(a: [f32; 4], b: [f32; 4]) -> bool {
    approx(a[0], b[0]) && approx(a[1], b[1]) && approx(a[2], b[2]) && approx(a[3], b[3])
}

fn parent_stretches_width(
    parent: &ComputedStyle,
    child: &ComputedStyle,
    old_width: f32,
    parent_content_width: f32,
) -> bool {
    match parent.layout.display {
        taffy::Display::Block | taffy::Display::FlowRoot => true,
        taffy::Display::Flex
            if matches!(
                parent.layout.flex_direction,
                taffy::FlexDirection::Column | taffy::FlexDirection::ColumnReverse
            ) =>
        {
            let align = child.layout.align_self.unwrap_or(parent.layout.align_items);
            align == taffy::AlignItems::STRETCH || align == taffy::AlignItems::default()
        }
        taffy::Display::Grid => {
            let justify = child
                .layout
                .justify_self
                .unwrap_or(parent.layout.justify_items);
            (justify == taffy::AlignItems::STRETCH || justify == taffy::AlignItems::default())
                && (!parent.layout.grid_template_columns.is_empty()
                    || old_width >= parent_content_width - 1e-3)
        }
        _ => false,
    }
}

fn can_shift_vertical_siblings(
    layout: &LayoutResult,
    styles: &StyleResult,
    cb: NodeId,
    total_delta: f32,
) -> bool {
    if layout.transformed[cb] {
        return false;
    }
    let (Some(ps), Some(pb)) = (styles.style(cb), layout.get(cb)) else {
        return false;
    };
    if !crate::scroll::clips(ps).1 {
        return false;
    }
    let fixed_height = ps.layout.size.height != Dimension::auto()
        || (ps.layout.flex_grow > 0.0
            && ps.layout.min_size.height == taffy::LengthPercentageAuto::length(0.0)
            && layout
                .scrollers
                .iter()
                .any(|sc| sc.node == cb && sc.max.1 > 0.0 && sc.max.1 + total_delta > 0.0));
    if !fixed_height {
        return false;
    }
    match ps.layout.display {
        taffy::Display::Grid => {
            let align = ps.layout.align_content;
            if ps.layout.grid_template_columns.len() > 1
                || !ps.layout.grid_template_rows.is_empty()
                || ps.layout.grid_auto_flow != taffy::GridAutoFlow::Row
                || (align != taffy::AlignContent::default()
                    && align != taffy::AlignContent::START
                    && align != taffy::AlignContent::FLEX_START)
            {
                return false;
            }
            pb.children.iter().all(|&c| {
                styles.style(c).is_some_and(|s| {
                    !s.layout.position.is_out_of_flow() && s.layout.grid_row == taffy::Line::auto()
                })
            })
        }
        taffy::Display::Flex => {
            let justify = ps.layout.justify_content;
            if ps.layout.flex_direction != taffy::FlexDirection::Column
                || ps.layout.flex_wrap != taffy::FlexWrap::NoWrap
                || (justify != taffy::JustifyContent::default()
                    && justify != taffy::JustifyContent::START
                    && justify != taffy::JustifyContent::FLEX_START)
            {
                return false;
            }
            pb.children.iter().all(|&c| {
                styles.style(c).is_some_and(|s| {
                    !s.layout.position.is_out_of_flow()
                        && s.layout.flex_grow == 0.0
                        && s.layout.flex_shrink == 0.0
                })
            })
        }
        _ => false,
    }
}

fn has_pinned_descendant(layout: &LayoutResult, styles: &StyleResult, root: NodeId) -> bool {
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if layout.pinned(styles, n) {
            return true;
        }
        if let Some(b) = layout.get(n) {
            stack.extend(b.children.iter().copied());
        }
    }
    false
}

fn shift_subtree_y(layout: &mut LayoutResult, root: NodeId, dy: f32) {
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if let Some(b) = layout.boxes[n].as_mut() {
            b.border_box.y += dy;
            stack.extend(b.children.iter().copied());
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_subtree(
    doc: &Document,
    styles: &StyleResult,
    measure: &mut dyn TextMeasure,
    skipped: &HashMap<NodeId, Size<f32>>,
    row: NodeId,
    available_w: AvailableSpace,
    root_width_override: Option<f32>,
    root_skipped: Option<Size<f32>>,
) -> SubtreeResult {
    let mut b = Builder {
        doc,
        styles,
        skipped,
        nodes: Nodes::default(),
        inputs: Inputs::default(),
        contained: NodeSet::default(),
        children: NodeMap::default(),
        levels: NodeMap::default(),
        too_deep: 0,
        root_width_override,
        root_skipped,
        viewport_root: false,
    };
    let root = b.build(
        row,
        Size {
            width: available_w.into_option().unwrap_or(0.0),
            height: 0.0,
        },
    );
    let Builder {
        nodes,
        inputs,
        contained,
        children,
        too_deep,
        ..
    } = b;
    let graphics: HashMap<NodeId, std::sync::Arc<crate::svg::Graphic>> = inputs
        .icons
        .iter()
        .filter_map(|(&n, i)| Some((n, i.graphic.clone()?)))
        .collect();
    let mut tree = nodes.into_tree(Host {
        styles,
        measure,
        inputs: &inputs,
    });
    let mut transformed: HashMap<NodeId, bool> = HashMap::new();
    let mut item = NodeSet::default();
    for (&n, kids) in &children {
        if styles.style(n).is_some_and(|s| {
            matches!(
                s.layout.display,
                taffy::Display::Flex | taffy::Display::Grid
            )
        }) {
            for &k in kids {
                item.insert(k);
            }
        }
    }
    for (i, &n) in inputs.dom_of.iter().enumerate() {
        if inputs.anon[i] {
            continue;
        }
        if let Some(s) = styles.style(n) {
            let t = s.transform.active()
                && (n == doc.root()
                    || item.contains(&n)
                    || inputs.fields.contains(&n)
                    || graphics.contains_key(&n)
                    || s.layout.position.is_out_of_flow()
                    || s.display != crate::style::computed::BoxDisplay::Inline);
            transformed.insert(n, t);
            tree.nodes[i].transformed = t;
        }
    }
    tree.compute(
        root,
        Size {
            width: available_w,
            height: AvailableSpace::MaxContent,
        },
    );

    let mut result = SubtreeResult {
        transformed,
        contained: HashMap::new(),
        graphics,
        too_deep,
        ..SubtreeResult::default()
    };
    let placing = Placing {
        styles,
        texts: &inputs.texts,
        children: &children,
    };
    let mut stack = vec![(root, 0.0f32, 0.0f32, None, 0.0f32)];
    while let Some((tid, ox, oy, cb, exact_oy)) = stack.pop() {
        let i = usize::from(tid);
        let n = tree.node(tid);
        let node = inputs.dom_of[i];
        let l = n.final_layout;
        let x = ox + l.location.x;
        let y = oy + l.location.y;
        let u = n.unrounded;
        let exact_y = exact_oy + u.location.y;
        if !inputs.anon[i] {
            result.exact_dy.insert(node, exact_y - y);
            let exact_w =
                (u.size.width - u.border.left - u.border.right - u.padding.left - u.padding.right)
                    .max(0.0);
            result.exact_widths.insert(node, exact_w);
            if contained.contains(&node) {
                let exact_h = (u.size.height
                    - u.border.top
                    - u.border.bottom
                    - u.padding.top
                    - u.padding.bottom)
                    .max(0.0);
                result.contained.insert(node, (exact_w, exact_h));
            }
            result.containing.insert(node, cb);
            result.order.push(node);
            result.boxes.insert(
                node,
                LayoutBox {
                    node,
                    border_box: Rect {
                        x,
                        y,
                        width: l.size.width,
                        height: l.size.height,
                    },
                    border: [l.border.top, l.border.right, l.border.bottom, l.border.left],
                    padding: [
                        l.padding.top,
                        l.padding.right,
                        l.padding.bottom,
                        l.padding.left,
                    ],
                    children: children.get(&node).cloned().unwrap_or_default(),
                    text: inputs.texts.get(&node).cloned(),
                },
            );
        }
        if let (Some((flow, _)), Some(out)) = (&n.flow, tree.done.get(&i))
            && let Some(spec) = inputs.flows.get(*flow)
        {
            let origin = (
                x + l.border.left + l.padding.left,
                y + l.border.top + l.padding.top,
            );
            let dy = exact_y + u.border.top + u.padding.top - origin.1;
            placing.place(&mut result, spec, out, origin, dy);
        }
        let parent = if inputs.anon[i] { cb } else { Some(node) };
        for &c in n.children.iter().rev() {
            if !tree.node(c).style.position.is_out_of_flow() {
                stack.push((c, x, y, parent, exact_y));
            }
        }
        for &c in n.hoisted.iter().rev() {
            stack.push((c, x, y, Some(node), exact_y));
        }
    }
    result
}

pub(crate) fn patch_skips(
    layout: &mut LayoutResult,
    doc: &Document,
    styles: &StyleResult,
    measure: &mut dyn TextMeasure,
    old_skips: &HashMap<NodeId, Size<f32>>,
    new_skips: &HashMap<NodeId, Size<f32>>,
) -> Result<bool, LayoutError> {
    let total = styles.styles.len().max(doc.len());
    if total > layout.boxes.len() {
        return Ok(false);
    }
    let mut newly_hidden: Vec<(NodeId, Size<f32>)> = Vec::new();
    let mut newly_revealed: Vec<NodeId> = Vec::new();
    for (&node, &size) in new_skips {
        match old_skips.get(&node) {
            Some(&prev) if prev == size => {}
            Some(_) => return Ok(false),
            None => newly_hidden.push((node, size)),
        }
    }
    for &node in old_skips.keys() {
        if !new_skips.contains_key(&node) {
            newly_revealed.push(node);
        }
    }
    if newly_hidden.is_empty() && newly_revealed.is_empty() {
        return Ok(true);
    }
    if newly_hidden.len() + newly_revealed.len() > 256 {
        return Ok(false);
    }
    let mut changed_set: HashSet<NodeId> =
        HashSet::with_capacity(newly_hidden.len() + newly_revealed.len());
    for &(n, _) in &newly_hidden {
        changed_set.insert(n);
    }
    for &n in &newly_revealed {
        changed_set.insert(n);
    }
    for &n in &changed_set {
        if doc.ancestors(n).any(|a| changed_set.contains(&a)) {
            return Ok(false);
        }
    }

    let width_override = |old_b: &LayoutBox, style: &ComputedStyle, stretched: bool| {
        if !stretched {
            return None;
        }
        Some(match style.layout.box_sizing {
            taffy::BoxSizing::BorderBox => old_b.border_box.width,
            taffy::BoxSizing::ContentBox => old_b.content_box().width,
        })
    };

    let mut hidden_descendants: HashSet<NodeId> = HashSet::new();
    let mut height_deltas: HashMap<NodeId, HashMap<NodeId, f32>> = HashMap::new();
    for &(row, new_size) in &newly_hidden {
        if row == layout.root || doc.element(row).is_none() || layout.transformed[row] {
            return Ok(false);
        }
        let (Some(old_b), Some(style), Some(cb)) = (
            layout.get(row),
            styles.style(row),
            layout.containing_block(row),
        ) else {
            return Ok(false);
        };
        let (Some(parent_style), Some(parent_b)) = (styles.style(cb), layout.get(cb)) else {
            return Ok(false);
        };
        if style.layout.position.is_out_of_flow()
            || style.display == BoxDisplay::Inline
            || style.layout.flex_grow != 0.0
            || style.layout.flex_basis != Dimension::auto()
            || doc
                .element(row)
                .is_some_and(|e| e.is_graphic() || crate::field::is_text_field(e))
        {
            return Ok(false);
        }
        let parent_w = parent_b.content_box().width;
        let stretched =
            parent_stretches_width(parent_style, style, old_b.border_box.width, parent_w);
        let track_w = if parent_style.layout.display == taffy::Display::Grid {
            old_b.border_box.width
        } else {
            parent_w
        };
        let sub = layout_subtree(
            doc,
            styles,
            measure,
            new_skips,
            row,
            AvailableSpace::Definite(track_w),
            width_override(old_b, style, stretched),
            Some(new_size),
        );
        let Some(sub_b) = sub.boxes.get(&row) else {
            return Ok(false);
        };
        if !approx(sub_b.border_box.width, old_b.border_box.width)
            || !approx4(sub_b.border, old_b.border)
            || !approx4(sub_b.padding, old_b.padding)
        {
            return Ok(false);
        }
        if !approx(sub_b.border_box.height, old_b.border_box.height) {
            height_deltas
                .entry(cb)
                .or_default()
                .insert(row, sub_b.border_box.height - old_b.border_box.height);
        }
        if parent_style.layout.display == taffy::Display::Grid
            && parent_style.layout.grid_template_columns.is_empty()
            && old_b.border_box.width > parent_w + 0.5
        {
            return Ok(false);
        }
        let mut owned: HashSet<NodeId> = HashSet::new();
        owned.insert(row);
        let mut stack: Vec<NodeId> = old_b.children.clone();
        while let Some(d) = stack.pop() {
            if !owned.insert(d) {
                continue;
            }
            let Some(db) = layout.get(d) else {
                continue;
            };
            if styles
                .style(d)
                .is_some_and(|s| s.layout.position == taffy::Position::Fixed)
            {
                return Ok(false);
            }
            if let Some(dcb) = layout.containing_block(d)
                && !owned.contains(&dcb)
            {
                return Ok(false);
            }
            hidden_descendants.insert(d);
            stack.extend(db.children.iter().copied());
        }
    }

    let mut revealed_subs: HashMap<NodeId, SubtreeResult> =
        HashMap::with_capacity(newly_revealed.len());
    for &row in &newly_revealed {
        if row == layout.root || doc.element(row).is_none() || layout.transformed[row] {
            return Ok(false);
        }
        let (Some(old_b), Some(style), Some(cb)) = (
            layout.get(row),
            styles.style(row),
            layout.containing_block(row),
        ) else {
            return Ok(false);
        };
        let (Some(parent_style), Some(parent_b)) = (styles.style(cb), layout.get(cb)) else {
            return Ok(false);
        };
        if !old_b.children.is_empty()
            || style.layout.position.is_out_of_flow()
            || style.display == BoxDisplay::Inline
            || style.layout.flex_grow != 0.0
            || style.layout.flex_basis != Dimension::auto()
            || doc
                .element(row)
                .is_some_and(|e| e.is_graphic() || crate::field::is_text_field(e))
        {
            return Ok(false);
        }
        let parent_w = parent_b.content_box().width;
        let stretched =
            parent_stretches_width(parent_style, style, old_b.border_box.width, parent_w);
        let track_w = if parent_style.layout.display == taffy::Display::Grid {
            old_b.border_box.width
        } else {
            parent_w
        };
        let sub = layout_subtree(
            doc,
            styles,
            measure,
            new_skips,
            row,
            AvailableSpace::Definite(track_w),
            width_override(old_b, style, stretched),
            None,
        );
        if sub.too_deep > 0 {
            return Ok(false);
        }
        let Some(sub_b) = sub.boxes.get(&row) else {
            return Ok(false);
        };
        if !approx(sub_b.border_box.width, old_b.border_box.width)
            || !approx4(sub_b.border, old_b.border)
            || !approx4(sub_b.padding, old_b.padding)
        {
            return Ok(false);
        }
        if !approx(sub_b.border_box.height, old_b.border_box.height) {
            height_deltas
                .entry(cb)
                .or_default()
                .insert(row, sub_b.border_box.height - old_b.border_box.height);
        }
        if parent_style.layout.display == taffy::Display::Grid
            && parent_style.layout.grid_template_columns.is_empty()
        {
            let natural = layout_subtree(
                doc,
                styles,
                measure,
                new_skips,
                row,
                AvailableSpace::MaxContent,
                None,
                None,
            );
            let Some(nat_b) = natural.boxes.get(&row) else {
                return Ok(false);
            };
            if nat_b.border_box.width > old_b.border_box.width + 0.5 {
                return Ok(false);
            }
        }
        let row_is_cb = style.layout.position != taffy::Position::Static;
        for &d in sub.order.iter().skip(1) {
            if let Some(ds) = styles.style(d) {
                if ds.layout.position == taffy::Position::Fixed {
                    return Ok(false);
                }
                if !row_is_cb && ds.layout.position == taffy::Position::Absolute {
                    return Ok(false);
                }
            }
        }
        revealed_subs.insert(row, sub);
    }

    for (&cb, deltas) in &height_deltas {
        let total_delta: f32 = deltas.values().sum();
        if !can_shift_vertical_siblings(layout, styles, cb, total_delta) {
            return Ok(false);
        }
        let Some(pb) = layout.get(cb) else {
            return Ok(false);
        };
        let mut shifting = false;
        for &c in &pb.children {
            if shifting
                && !hidden_descendants.contains(&c)
                && has_pinned_descendant(layout, styles, c)
            {
                return Ok(false);
            }
            if deltas.contains_key(&c) {
                shifting = true;
            }
        }
    }

    for &d in &hidden_descendants {
        layout.boxes[d] = None;
        layout.containing[d] = None;
        layout.shift[d] = (0.0, 0.0);
        layout.transformed[d] = false;
        layout.world[d] = crate::transform::Matrix::ID;
        layout.contained.remove(&d);
        layout.graphics.remove(&d);
        layout.flow_runs.remove(&d);
        layout.fragments.remove(&d);
        layout.exact_widths[d] = 0.0;
        layout.exact_dy[d] = 0.0;
    }
    for &(row, _) in &newly_hidden {
        layout.contained.remove(&row);
        if let Some(b) = layout.boxes[row].as_mut() {
            b.children.clear();
        }
        layout.flow_runs.remove(&row);
        layout.fragments.remove(&row);
    }

    for (cb, deltas) in height_deltas {
        let kids = layout.boxes[cb]
            .as_ref()
            .map(|b| b.children.clone())
            .unwrap_or_default();
        let mut cum_dy = 0.0f32;
        for c in kids {
            if cum_dy != 0.0 {
                shift_subtree_y(layout, c, cum_dy);
            }
            if let Some(&delta) = deltas.get(&c) {
                if let Some(b) = layout.boxes[c].as_mut() {
                    b.border_box.height += delta;
                }
                cum_dy += delta;
            }
        }
    }

    let mut splice_orders: HashMap<NodeId, Vec<NodeId>> =
        HashMap::with_capacity(revealed_subs.len());
    for (row, mut sub) in revealed_subs {
        let old_b = layout.boxes[row].as_ref().unwrap();
        let old_x = old_b.border_box.x;
        let old_y = old_b.border_box.y;
        let row_shift = layout.shift[row];
        let row_exact_dy = layout.exact_dy[row];
        let sub_root = sub.boxes.remove(&row).unwrap();
        let dx = old_x - sub_root.border_box.x;
        let dy = old_y - sub_root.border_box.y;
        let sub_root_exact_dy = sub.exact_dy.get(&row).copied().unwrap_or(0.0);
        if let Some(b) = layout.boxes[row].as_mut() {
            b.children = sub_root.children;
        }
        if let Some(w) = sub.exact_widths.get(&row).copied() {
            layout.exact_widths[row] = w;
        }
        if let Some(&sz) = sub.contained.get(&row) {
            layout.contained.insert(row, sz);
        } else {
            layout.contained.remove(&row);
        }
        let desc_order: Vec<NodeId> = sub.order.into_iter().skip(1).collect();
        for &d in &desc_order {
            if let Some(&sz) = sub.contained.get(&d) {
                layout.contained.insert(d, sz);
            } else {
                layout.contained.remove(&d);
            }
            if let Some(mut db) = sub.boxes.remove(&d) {
                db.border_box.x += dx;
                db.border_box.y += dy;
                layout.boxes[d] = Some(db);
            }
            layout.containing[d] = sub.containing.get(&d).copied().flatten();
            layout.shift[d] = row_shift;
            layout.transformed[d] = sub.transformed.get(&d).copied().unwrap_or(false);
            layout.world[d] = crate::transform::Matrix::ID;
            if let Some(g) = sub.graphics.remove(&d) {
                layout.graphics.insert(d, g);
            } else {
                layout.graphics.remove(&d);
            }
            if let Some(runs) = sub.flow_runs.remove(&d) {
                layout.flow_runs.insert(d, runs);
            } else {
                layout.flow_runs.remove(&d);
            }
            if let Some(frags) = sub.fragments.remove(&d) {
                layout.fragments.insert(d, frags);
            } else {
                layout.fragments.remove(&d);
            }
            layout.exact_widths[d] = sub.exact_widths.get(&d).copied().unwrap_or(0.0);
            layout.exact_dy[d] =
                sub.exact_dy.get(&d).copied().unwrap_or(0.0) + row_exact_dy - sub_root_exact_dy;
        }
        splice_orders.insert(row, desc_order);
    }

    let mut next_order = Vec::with_capacity(layout.order.len());
    for &n in &layout.order {
        if hidden_descendants.contains(&n) {
            continue;
        }
        next_order.push(n);
        if let Some(extra) = splice_orders.get(&n) {
            next_order.extend_from_slice(extra);
        }
    }
    layout.order = next_order;
    layout.skipped = new_skips.clone();
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::sheet::{MediaEnv, Stylesheet};
    use crate::dom::Element;
    use crate::style::cascade::Stylist;

    fn lay(
        css: &str,
        build: impl FnOnce(&mut Document) -> Vec<NodeId>,
    ) -> (LayoutResult, Vec<NodeId>) {
        let mut doc = Document::new();
        let ids = build(&mut doc);
        let mut stylist = Stylist::new(MediaEnv::default());
        let sheet = Stylesheet::parse(css);
        assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
        stylist.add_stylesheet(sheet);
        let styles = stylist.compute(&doc);
        let l = layout(&doc, &styles, (800.0, 600.0), &mut FixedAdvance).expect("layout");
        (l, ids)
    }

    fn rect(l: &LayoutResult, n: NodeId) -> (f32, f32, f32, f32) {
        let b = l.get(n).expect("box").border_box;
        (b.x, b.y, b.width, b.height)
    }

    #[test]
    fn the_root_fills_the_viewport_and_blocks_stack() {
        let (l, ids) = lay(
            ".a { height: 50px } .b { height: 30px; margin: 10px 20px }",
            |d| {
                vec![
                    d.append(d.root(), Element::new("div").class("a")),
                    d.append(d.root(), Element::new("div").class("b")),
                ]
            },
        );
        assert_eq!(rect(&l, l.root), (0.0, 0.0, 800.0, 600.0));
        assert_eq!(rect(&l, ids[0]), (0.0, 0.0, 800.0, 50.0));
        assert_eq!(rect(&l, ids[1]), (20.0, 60.0, 760.0, 30.0));
    }

    #[test]
    fn flex_row_with_gap_grow_and_order() {
        let (l, ids) = lay(
            ".row { display: flex; gap: 10px; padding: 5px; height: 40px } .fixed { width: 100px } .grow { flex: 1 } .first { order: -1; width: 50px }",
            |d| {
                let row = d.append(d.root(), Element::new("div").class("row"));
                let fixed = d.append(row, Element::new("div").class("fixed"));
                let grow = d.append(row, Element::new("div").class("grow"));
                let first = d.append(row, Element::new("div").class("first"));
                vec![row, fixed, grow, first]
            },
        );
        assert_eq!(rect(&l, ids[3]), (5.0, 5.0, 50.0, 40.0));
        assert_eq!(rect(&l, ids[1]), (65.0, 5.0, 100.0, 40.0));
        assert_eq!(rect(&l, ids[2]), (175.0, 5.0, 620.0, 40.0));
    }

    #[test]
    fn grid_with_template_areas_places_items_by_name() {
        let (l, ids) = lay(
            ".shell { display: grid; grid-template-columns: 200px 1fr; grid-template-rows: 40px 1fr; grid-template-areas: \"head head\" \"side main\"; height: 400px } .head { grid-area: head } .side { grid-area: side } .main { grid-area: main }",
            |d| {
                let shell = d.append(d.root(), Element::new("div").class("shell"));
                let main = d.append(shell, Element::new("div").class("main"));
                let side = d.append(shell, Element::new("div").class("side"));
                let head = d.append(shell, Element::new("div").class("head"));
                vec![head, side, main]
            },
        );
        assert_eq!(rect(&l, ids[0]), (0.0, 0.0, 800.0, 40.0));
        assert_eq!(rect(&l, ids[1]), (0.0, 40.0, 200.0, 360.0));
        assert_eq!(rect(&l, ids[2]), (200.0, 40.0, 600.0, 360.0));
    }

    #[test]
    fn grid_repeat_minmax_from_custom_properties() {
        let (l, ids) = lay(
            ":root { --card: 12rem } .g { display: grid; grid-template-columns: repeat(auto-fill, minmax(var(--card), 1fr)); gap: 8px } .g > div { height: 10px }",
            |d| {
                let g = d.append(d.root(), Element::new("div").class("g"));
                let a = d.append(g, Element::new("div"));
                let b = d.append(g, Element::new("div"));
                vec![a, b]
            },
        );
        let (_, _, w, _) = rect(&l, ids[0]);
        assert!((w - 194.0).abs() < 0.5, "{w}");
        assert_eq!(rect(&l, ids[1]).0, 202.0);
    }

    #[test]
    fn display_none_and_contents() {
        let (l, ids) = lay(
            ".row { display: flex } .gone { display: none } .pass { display: contents } .row div { width: 10px; height: 10px }",
            |d| {
                let row = d.append(d.root(), Element::new("div").class("row"));
                let gone = d.append(row, Element::new("div").class("gone"));
                let pass = d.append(row, Element::new("section").class("pass"));
                let inner = d.append(pass, Element::new("div"));
                let after = d.append(row, Element::new("div"));
                vec![gone, pass, inner, after]
            },
        );
        assert!(l.get(ids[0]).is_none());
        assert!(l.get(ids[1]).is_none());
        assert_eq!(rect(&l, ids[2]).0, 0.0);
        assert_eq!(rect(&l, ids[3]).0, 10.0);
    }

    #[test]
    fn text_is_measured_and_wraps_in_its_container() {
        let (l, ids) = lay(
            ".box { width: 60px; font-size: 10px; line-height: 12px }",
            |d| {
                let b = d.append(d.root(), Element::new("div").class("box"));
                let t = d.append_text(b, "  aaaa   bbbb cccc ");
                vec![b, t]
            },
        );
        assert_eq!(
            l.get(ids[1]).and_then(|b| b.text.clone()).as_deref(),
            Some("aaaa bbbb cccc")
        );
        assert_eq!(rect(&l, ids[0]).3, 24.0);
    }

    #[test]
    fn whitespace_only_text_makes_no_box() {
        let (l, ids) = lay(".row { display: flex }", |d| {
            let row = d.append(d.root(), Element::new("div").class("row"));
            vec![d.append_text(row, " \n\t ")]
        });
        assert!(l.get(ids[0]).is_none());
    }

    #[test]
    fn borders_count_only_with_a_style() {
        let (l, ids) = lay(
            ".a { border: 2px solid red; padding: 3px; width: 50px; box-sizing: border-box } .b { border-width: 4px; width: 50px }",
            |d| {
                vec![
                    d.append(d.root(), Element::new("div").class("a")),
                    d.append(d.root(), Element::new("div").class("b")),
                ]
            },
        );
        let a = l.get(ids[0]).cloned().expect("a");
        assert_eq!(a.border, [2.0; 4]);
        assert_eq!(a.content_box().width, 40.0);
        assert_eq!(l.get(ids[1]).map(|b| b.border), Some([0.0; 4]));
    }

    #[test]
    fn absolute_positioning_inside_a_relative_parent() {
        let (l, ids) = lay(
            ".p { position: relative; margin-left: 100px; height: 100px } .c { position: absolute; top: 10px; right: 0; width: 20px; height: 20px }",
            |d| {
                let p = d.append(d.root(), Element::new("div").class("p"));
                vec![d.append(p, Element::new("div").class("c"))]
            },
        );
        assert_eq!(rect(&l, ids[0]), (780.0, 10.0, 20.0, 20.0));
    }

    #[test]
    fn calc_mixing_percent_and_pixels_resolves_in_layout() {
        let (l, ids) = lay(
            ".wrap { position: relative; width: 400px; height: 100px; padding-left: calc(10% - 20px) } .a { width: calc(100% - 52px); height: 10px } .b { width: min(100%, 300px); height: 10px; margin-left: max(5%, 4px) } .pop { position: absolute; top: calc(100% + 5px); left: 0; width: 10px; height: 10px } .n { width: calc(100% - 2 * max(1, 2) * 10px); height: 10px }",
            |d| {
                let w = d.append(d.root(), Element::new("div").class("wrap"));
                vec![
                    d.append(w, Element::new("div").class("a")),
                    d.append(w, Element::new("div").class("b")),
                    d.append(w, Element::new("div").class("pop")),
                    d.append(w, Element::new("div").class("n")),
                ]
            },
        );
        assert_eq!(rect(&l, ids[3]), (60.0, 20.0, 360.0, 10.0));
        assert_eq!(rect(&l, ids[0]), (60.0, 0.0, 348.0, 10.0));
        assert_eq!(rect(&l, ids[1]), (80.0, 10.0, 300.0, 10.0));
        assert_eq!(rect(&l, ids[2]), (0.0, 105.0, 10.0, 10.0));
    }

    #[test]
    fn absolute_boxes_are_placed_against_a_positioned_ancestor_beyond_the_parent() {
        let (l, ids) = lay(
            ".p { position: relative; width: 300px; height: 200px; margin-top: 7px } .mid { margin-left: 40px; padding-top: 30px } .c { position: absolute; bottom: 0; right: 0; width: 20px; height: 20px }",
            |d| {
                let p = d.append(d.root(), Element::new("div").class("p"));
                let mid = d.append(p, Element::new("div").class("mid"));
                vec![d.append(mid, Element::new("div").class("c"))]
            },
        );
        assert_eq!(rect(&l, ids[0]), (280.0, 187.0, 20.0, 20.0));
    }

    #[test]
    fn calc_that_goes_negative_clamps_at_layout_time() {
        let (l, ids) = lay(
            ".p { width: 100px } .c { padding-top: calc(10px - 50%); width: calc(20px - 50%); height: 5px }",
            |d| {
                let p = d.append(d.root(), Element::new("div").class("p"));
                vec![d.append(p, Element::new("div").class("c"))]
            },
        );
        let b = l.get(ids[0]).expect("box");
        assert_eq!(b.padding[0], 0.0);
        assert_eq!(b.border_box.width, 0.0);
    }

    #[test]
    fn overflowing_grid_rows_keep_their_content_height() {
        let (l, ids) = lay(
            ".list { display: grid; height: 100px; overflow-y: auto; align-content: start; gap: 2px }
             .row { display: flex; align-items: center; padding: 12px }
             .av { width: 32px; height: 32px; flex: none }
             .title { display: grid; min-width: 0; gap: 1px }
             strong { display: block; overflow: hidden; white-space: nowrap; font-size: 15px; line-height: 19px }
             small { display: flex; font-size: 13px; line-height: 16px }",
            |d| {
                let list = d.append(d.root(), Element::new("div").class("list"));
                let mut v = vec![];
                for _ in 0..4 {
                    let row = d.append(list, Element::new("div").class("row"));
                    d.append(row, Element::new("span").class("av"));
                    let t = d.append(row, Element::new("span").class("title"));
                    let s = d.append(t, Element::new("strong"));
                    d.append_text(s, "Name");
                    let m = d.append(t, Element::new("small"));
                    d.append_text(m, "user");
                    v.push(row);
                    v.push(s);
                }
                v
            },
        );
        for pair in ids.chunks(2) {
            assert_eq!(rect(&l, pair[0]).3, 60.0);
            assert_eq!(rect(&l, pair[1]).3, 19.0);
        }
        assert_eq!(rect(&l, ids[2]).1, 62.0);
    }

    #[test]
    fn absolute_children_of_a_grid_ignore_its_justify_items() {
        let (l, ids) = lay(
            ".g { display: grid; width: 48px; justify-items: center; align-items: center; height: 80px }
             .a { position: absolute; width: 16px; height: 4px }
             .f { display: flex; width: 48px; height: 80px; align-items: center }",
            |d| {
                let g = d.append(d.root(), Element::new("div").class("g"));
                let a = d.append(g, Element::new("p").class("a"));
                let f = d.append(d.root(), Element::new("div").class("f"));
                let b = d.append(f, Element::new("p").class("a"));
                vec![a, b]
            },
        );
        assert_eq!(rect(&l, ids[0]), (0.0, 38.0, 16.0, 4.0));
        assert_eq!(rect(&l, ids[1]).1, 118.0);
    }

    #[test]
    fn a_flow_button_centres_its_content_vertically() {
        let (l, ids) = lay(
            "button { display: block; height: 34px; width: 80px; line-height: 16px; padding: 0 12px }
             .tall { height: 10px; line-height: 16px }
             .flex { display: flex; height: 34px }",
            |d| {
                let b = d.append(d.root(), Element::new("button"));
                let t = d.append_text(b, "Select");
                let s = d.append(d.root(), Element::new("button").class("tall"));
                let u = d.append_text(s, "Over");
                let f = d.append(d.root(), Element::new("button").class("flex"));
                let v = d.append_text(f, "Flex");
                vec![b, t, s, u, f, v]
            },
        );
        assert_eq!(rect(&l, ids[1]), (12.0, 9.0, 56.0, 16.0));
        assert_eq!(rect(&l, ids[3]).1, 31.0);
        assert_eq!(rect(&l, ids[5]).1, 44.0);
    }
    #[test]
    fn wrapped_text_fills_the_width_its_shrink_to_fit_box_was_offered() {
        let (l, ids) = lay(
            ".g { display: grid; width: 300px; justify-items: center; place-content: center }
             p { max-width: 100px; margin: 0; font-size: 10px; line-height: 10px }
             .long { max-width: 20px }",
            |d| {
                let g = d.append(d.root(), Element::new("div").class("g"));
                let leaf = d.append(g, Element::new("p"));
                d.append_text(leaf, "aaaaa bbbbb ccccc ddddd");
                let flow = d.append(g, Element::new("p"));
                let span = d.append(flow, Element::new("span"));
                d.append_text(span, "aaaaa bbbbb");
                d.append_text(flow, " ccccc ddddd");
                let short = d.append(g, Element::new("p"));
                d.append_text(short, "aaaaa");
                let long = d.append(g, Element::new("p").class("long"));
                d.append_text(long, "aaaaaaaa");
                vec![leaf, flow, short, long]
            },
        );
        assert_eq!(rect(&l, ids[0]), (100.0, 0.0, 100.0, 20.0));
        assert_eq!(rect(&l, ids[1]), (100.0, 20.0, 100.0, 20.0));
        assert_eq!(rect(&l, ids[2]).2, 25.0);
        assert_eq!(rect(&l, ids[3]).2, 20.0);
    }

    #[test]
    fn form_controls_start_from_the_webkitgtk_box_defaults() {
        let (l, ids) = lay(
            "button { display: grid; width: 32px; height: 32px; place-items: center; border: 1px solid transparent }
             .c { display: block; width: 17px; height: 17px }
             .flat { padding: 0 }
             input, textarea { display: block; width: 100px; height: 20px; border: 0 }",
            |d| {
                let b = d.append(d.root(), Element::new("button"));
                let c = d.append(b, Element::new("span").class("c"));
                let f = d.append(d.root(), Element::new("button").class("flat"));
                let g = d.append(f, Element::new("span").class("c"));
                let i = d.append(d.root(), Element::new("input"));
                let t = d.append(d.root(), Element::new("textarea"));
                vec![b, c, f, g, i, t]
            },
        );
        let (bx, by, bw, bh) = rect(&l, ids[0]);
        assert_eq!((bw, bh), (32.0, 32.0));
        let (cx, cy, _, _) = rect(&l, ids[1]);
        assert_eq!((cx - bx, cy - by), (8.0, 7.0));
        let (fx, fy, _, _) = rect(&l, ids[2]);
        let (gx, gy, _, _) = rect(&l, ids[3]);
        assert_eq!((gx - fx, gy - fy), (8.0, 8.0));
        assert_eq!(rect(&l, ids[4]).2, 102.0);
        assert_eq!(rect(&l, ids[5]).2, 104.0);
    }

    #[test]
    fn inline_elements_shrink_to_their_text() {
        let (l, ids) = lay("p { font-size: 10px; line-height: 20px }", |d| {
            let p = d.append(d.root(), Element::new("p"));
            let bdi = d.append(p, Element::new("bdi"));
            d.append_text(bdi, "abcd");
            vec![p, bdi]
        });
        assert_eq!(rect(&l, ids[0]), (0.0, 0.0, 800.0, 20.0));
        assert_eq!(rect(&l, ids[1]), (0.0, 0.0, 20.0, 20.0));
    }

    #[test]
    fn spaces_between_inline_elements_collapse_to_one() {
        let (l, ids) = lay("p { font-size: 10px; line-height: 20px }", |d| {
            let p = d.append(d.root(), Element::new("p"));
            d.append_text(p, "  ");
            let b = d.append(p, Element::new("b"));
            d.append_text(b, "ab ");
            d.append_text(p, "  ");
            let i = d.append(p, Element::new("i"));
            d.append_text(i, " cd");
            d.append_text(p, " ");
            vec![b, i]
        });
        assert_eq!(rect(&l, ids[0]).0, 0.0);
        assert_eq!(rect(&l, ids[1]).0, 15.0);
        assert_eq!(rect(&l, ids[1]).2, 10.0);
    }

    #[test]
    fn before_content_takes_inline_space_with_its_margin() {
        let (l, ids) = lay(
            "p { font-size: 10px; line-height: 20px } p::before { content: \"\u{b7}\"; margin-right: 6px }",
            |d| {
                let p = d.append(d.root(), Element::new("p"));
                let bdi = d.append(p, Element::new("bdi"));
                d.append_text(bdi, "ab");
                vec![p, bdi]
            },
        );
        assert_eq!(rect(&l, ids[1]), (11.0, 0.0, 10.0, 20.0));
        let before = l
            .boxes
            .iter()
            .flatten()
            .find(|b| b.text.as_deref() == Some("\u{b7}"))
            .expect("before box");
        assert_eq!(before.border_box.x, 0.0);
        assert_eq!(before.border_box.width, 5.0);
    }

    #[test]
    fn inline_block_buttons_shrink_to_fit_on_the_line() {
        let (l, ids) = lay(
            "div { font-size: 10px; line-height: 20px } button { padding: 0 4px; font: inherit } .m { display: inline-flex; gap: 2px } .m i { width: 3px }",
            |d| {
                let div = d.append(d.root(), Element::new("div"));
                d.append_text(div, "x ");
                let button = d.append(div, Element::new("button"));
                d.append_text(button, "Go");
                let m = d.append(div, Element::new("span").class("m"));
                d.append(m, Element::new("i"));
                d.append(m, Element::new("i"));
                vec![div, button, m]
            },
        );
        assert_eq!(rect(&l, ids[1]).0, 10.0);
        assert_eq!(rect(&l, ids[1]).2, 18.0);
        assert_eq!(rect(&l, ids[2]).0, 28.0);
        assert_eq!(rect(&l, ids[2]).2, 8.0);
        assert_eq!(rect(&l, ids[0]).2, 800.0);
    }

    #[test]
    fn text_beside_a_block_gets_its_own_line_box() {
        let (l, ids) = lay("div { font-size: 10px; line-height: 20px }", |d| {
            let outer = d.append(d.root(), Element::new("div"));
            let s = d.append(outer, Element::new("strong"));
            d.append_text(s, "Name");
            let inner = d.append(outer, Element::new("div"));
            d.append_text(inner, "x");
            vec![outer, s, inner]
        });
        assert_eq!(rect(&l, ids[1]), (0.0, 0.0, 20.0, 20.0));
        assert_eq!(rect(&l, ids[2]), (0.0, 20.0, 800.0, 20.0));
        assert_eq!(rect(&l, ids[0]).3, 40.0);
    }
}
