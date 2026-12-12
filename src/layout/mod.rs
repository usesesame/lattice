use crate::dom::{Document, NodeId};
use crate::style::cascade::StyleResult;
use crate::style::computed::{BoxDisplay, ComputedStyle, WhiteSpace};
pub mod inline;
pub(crate) mod tree;

use taffy::{AvailableSpace, Dimension, Size};
use tree::Nodes;

pub trait TextMeasure {
    fn measure(&mut self, text: &str, style: &ComputedStyle, max_width: Option<f32>) -> (f32, f32);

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

    fn inline(
        &mut self,
        input: &inline::InlineInput<'_>,
        max_width: Option<f32>,
    ) -> inline::InlineOutput {
        input.fallback(self, max_width)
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
    pub boxes: Vec<Option<LayoutBox>>,
    pub root: NodeId,
    pub warnings: Vec<String>,
    pub(crate) containing: Vec<Option<NodeId>>,
    pub(crate) order: Vec<NodeId>,
    pub(crate) shift: Vec<(f32, f32)>,
    pub(crate) transformed: Vec<bool>,
    pub(crate) world: Vec<crate::transform::Matrix>,
    pub scrollers: Vec<crate::scroll::Scroller>,
    pub(crate) graphics: Vec<Option<std::sync::Arc<crate::svg::Graphic>>>,
    pub(crate) skipped: std::collections::HashMap<NodeId, Size<f32>>,
    pub(crate) flow_runs: std::collections::HashMap<NodeId, Vec<crate::text::GlyphRun>>,
    pub(crate) fragments: std::collections::HashMap<NodeId, Vec<Rect>>,
    pub(crate) exact_widths: Vec<f32>,
    pub(crate) exact_dy: Vec<f32>,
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
                .is_some_and(|p| self.transformed[p])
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
    skipped: &'a std::collections::HashMap<NodeId, Size<f32>>,
    intrinsic: Vec<Option<Size<f32>>>,
    nodes: Nodes,
    map: Vec<Option<taffy::NodeId>>,
    texts: Vec<Option<String>>,
    fields: Vec<bool>,
    icons: Vec<Option<IconLeaf>>,
    children: Vec<Vec<NodeId>>,
    dom_of: Vec<NodeId>,
    anon: Vec<bool>,
    levels: Vec<Option<Level>>,
    flows: Vec<FlowSpec>,
    too_deep: usize,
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
                    self.texts[child] = Some(text);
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
                BoxDisplay::Contents if self.doc.element(child).is_some_and(|e| e.tag == "svg") => {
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
                BoxDisplay::Contents if self.doc.element(child).is_some_and(|e| e.tag == "svg") => {
                }
                BoxDisplay::Contents => out.extend(self.flow_children(child)),
                _ => out.push(child),
            }
        }
        out
    }

    fn level(&mut self, node: NodeId, depth: usize) -> Level {
        if let Some(l) = self.levels[node] {
            return l;
        }
        let l = self.find_level(node, depth);
        self.levels[node] = Some(l);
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
            .is_some_and(|e| e.tag == "svg" || e.tag == "button" || crate::field::is_text_field(e));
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
        self.flows.push(FlowSpec {
            container,
            items,
            atom_items,
        });
        pieces.push(Piece::Run(self.flows.len() - 1, atoms));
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
                    self.texts[n] = None;
                } else {
                    self.texts[n] = Some(text);
                    items.push(Flow::Text(n));
                }
                continue;
            }
            match self.levels[n] {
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
                            self.texts[n] = None;
                        } else {
                            self.texts[n] = Some(text);
                            items.push(Flow::Text(n));
                        }
                    } else {
                        let kids = self.flow_children(n);
                        self.collect_items(&kids, items, atoms, space);
                        self.children[n] = kids;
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
                    let Some(text) = self.texts[n].as_mut() else {
                        continue;
                    };
                    while text.ends_with(' ') {
                        text.pop();
                    }
                    if !text.is_empty() {
                        return;
                    }
                    self.texts[n] = None;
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
        let id = self.nodes.push(style, children, leaf.then_some(node));
        self.dom_of.push(node);
        self.anon.push(false);
        self.map[node] = Some(id);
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
            if layout.size.width == Dimension::auto() {
                layout.size.width = Dimension::length(viewport.width);
            }
            if layout.size.height == Dimension::auto() {
                layout.size.height = Dimension::length(viewport.height);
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
                    if self.texts[node].is_some() {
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
                    if self
                        .doc
                        .element(node)
                        .is_some_and(crate::field::is_text_field)
                    {
                        let own = self.own_layout(node);
                        self.fields[node] = true;
                        self.add(own, Vec::new(), node, true);
                        continue;
                    }
                    if let Some(&size) = self.skipped.get(&node)
                        && node != root
                        && self.doc.element(node).is_some()
                    {
                        let own = self.own_layout(node);
                        self.intrinsic[node] = Some(size);
                        self.add(own, Vec::new(), node, true);
                        continue;
                    }
                    if let Some(e) = self.doc.element(node).filter(|e| e.tag == "svg") {
                        let mut own = self.own_layout(node);
                        own.item_is_replaced = true;
                        own.overflow = taffy::Point {
                            x: taffy::Overflow::Visible,
                            y: taffy::Overflow::Visible,
                        };
                        self.icons[node] = Some(IconLeaf {
                            graphic: e.graphic.clone(),
                        });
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
                        self.children[node] = kids;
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
                    let single = node != root
                        && layout.display != taffy::Display::Flex
                        && matches!(pieces[..], [Piece::Run(..)]);
                    if single {
                        let Some(Piece::Run(flow, atoms)) = pieces.into_iter().next() else {
                            continue;
                        };
                        let ids: Vec<taffy::NodeId> =
                            atoms.iter().filter_map(|a| self.map[*a]).collect();
                        let id = self.add(layout, ids.clone(), node, false);
                        self.nodes.set_flow(id, flow, ids);
                        continue;
                    }
                    let mut ids = Vec::new();
                    for piece in pieces {
                        match piece {
                            Piece::Child(c) => ids.extend(self.map[c]),
                            Piece::Run(flow, atoms) => {
                                let inner: Vec<taffy::NodeId> =
                                    atoms.iter().filter_map(|a| self.map[*a]).collect();
                                let mut anon = taffy::Style::DEFAULT;
                                anon.display = taffy::Display::Block;
                                let id = self.nodes.push(anon, inner.clone(), None);
                                self.dom_of.push(node);
                                self.anon.push(true);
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
                        .filter(|k| self.map[*k].is_some())
                        .collect();
                    if layout.display == taffy::Display::Grid {
                        for k in &kids {
                            if let Some(id) = self.map[*k] {
                                let child = self.nodes.style_mut(id);
                                if child.position.is_out_of_flow() && child.justify_self.is_none() {
                                    child.justify_self = Some(taffy::AlignItems::START);
                                }
                            }
                        }
                    }
                    let ids = kids.iter().filter_map(|k| self.map[*k]).collect();
                    self.add(layout, ids, node, false);
                    self.children[node] = kids;
                }
            }
        }
        self.map[root].unwrap_or(taffy::NodeId::from(0usize))
    }
}

struct Host<'a> {
    styles: &'a StyleResult,
    measure: &'a mut dyn TextMeasure,
    intrinsic: Vec<Option<Size<f32>>>,
    icons: Vec<Option<IconLeaf>>,
    fields: Vec<bool>,
    texts: &'a [Option<String>],
    flows: &'a [FlowSpec],
}

impl tree::Measure for Host<'_> {
    fn measure(
        &mut self,
        node: usize,
        known: Size<Option<f32>>,
        available: Size<AvailableSpace>,
    ) -> Size<f32> {
        if let Some(size) = self.intrinsic.get(node).copied().flatten() {
            return Size {
                width: known.width.unwrap_or(size.width),
                height: known.height.unwrap_or(size.height),
            };
        }
        if let Some(icon) = self.icons.get(node).and_then(|i| i.as_ref()) {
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
        if self.fields.get(node).copied().unwrap_or(false) {
            let Some(style) = self.styles.style(node) else {
                return Size::ZERO;
            };
            return Size {
                width: known.width.unwrap_or(style.font_size * 10.0),
                height: known.height.unwrap_or(style.line_height_px()),
            };
        }
        let (Some(text), Some(style)) = (
            self.texts.get(node).and_then(|t| t.as_deref()),
            self.styles.style(node),
        ) else {
            return Size::ZERO;
        };
        let max = match available.width {
            AvailableSpace::Definite(w) => Some(w),
            AvailableSpace::MinContent => Some(0.0),
            AvailableSpace::MaxContent => None,
        };
        let (w, h) = self.measure.measure(text, style, max);
        let mut w = intrinsic_width(w, max);
        if let (None, Some(room)) = (known.width, max)
            && w < room
        {
            w = intrinsic_width(self.measure.measure(text, style, None).0, None)
                .min(room)
                .max(w);
        }
        Size {
            width: known.width.unwrap_or(w),
            height: known.height.unwrap_or(h),
        }
    }

    fn baseline(&mut self, node: usize) -> Option<f32> {
        let text = self.texts.get(node)?.as_deref()?;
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
        max_width: Option<f32>,
    ) -> inline::InlineOutput {
        let Some(spec) = self.flows.get(flow) else {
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
                        .texts
                        .get(node)
                        .and_then(|t| t.as_deref())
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
        let mut out = self.measure.inline(&input, max_width);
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

struct Placing<'a> {
    styles: &'a StyleResult,
    texts: &'a [Option<String>],
    children: &'a [Vec<NodeId>],
}

impl Placing<'_> {
    fn place(
        &self,
        result: &mut LayoutResult,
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
                            result
                                .flow_runs
                                .insert(n, relative_runs(&runs, r.x - origin.0, r.y - origin.1));
                        }
                        text = self.texts.get(n).cloned().flatten();
                    }
                    result.boxes[n] = Some(LayoutBox {
                        node: n,
                        border_box: r,
                        border: [border.top, border.right, border.bottom, border.left],
                        padding: [padding.top, padding.right, padding.bottom, padding.left],
                        children: self.children.get(n).cloned().unwrap_or_default(),
                        text,
                    });
                    result.containing[n] = Some(container);
                    result.order.push(n);
                    if let Some(top) = open.last_mut() {
                        top.1 = Some(union(top.1, r));
                    }
                }
                Flow::Text(n) => {
                    let Some(r) = rect else { continue };
                    let runs = piece.map(|p| p.runs.as_slice()).unwrap_or(&[]);
                    result.exact_dy[n] = dy;
                    if self.styles.pseudo(n).is_some() {
                        pending.push((n, r, runs.to_vec()));
                    } else {
                        if !runs.is_empty() {
                            result
                                .flow_runs
                                .insert(n, relative_runs(runs, r.x - origin.0, r.y - origin.1));
                        }
                        if let Some(p) = piece {
                            result.fragments.insert(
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
                        result.boxes[n] = Some(LayoutBox {
                            node: n,
                            border_box: r,
                            border: [0.0; 4],
                            padding: [0.0; 4],
                            children: Vec::new(),
                            text: self.texts.get(n).cloned().flatten(),
                        });
                        result.containing[n] = Some(container);
                        result.order.push(n);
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
    skipped: &std::collections::HashMap<NodeId, Size<f32>>,
) -> Result<LayoutResult, LayoutError> {
    let total = styles.styles.len().max(doc.len());
    let mut b = Builder {
        doc,
        styles,
        skipped,
        intrinsic: vec![None; total],
        nodes: Nodes::default(),
        map: vec![None; total],
        texts: vec![None; total],
        fields: vec![false; total],
        icons: vec![None; total],
        children: vec![Vec::new(); total],
        dom_of: Vec::new(),
        anon: Vec::new(),
        levels: vec![None; total],
        flows: Vec::new(),
        too_deep: 0,
    };
    for (id, text) in b.texts.iter_mut().enumerate().skip(styles.first_pseudo) {
        *text = styles.style(id).and_then(|s| {
            s.content
                .as_deref()
                .and_then(|c| collapse_whitespace(c, s.white_space))
        });
    }
    let size = Size {
        width: viewport.0,
        height: viewport.1,
    };
    let root = b.build(doc.root(), size);
    let Builder {
        nodes,
        intrinsic,
        texts,
        fields,
        icons,
        children,
        dom_of,
        anon,
        flows,
        too_deep,
        ..
    } = b;
    let graphics: Vec<Option<std::sync::Arc<crate::svg::Graphic>>> = icons
        .iter()
        .map(|i| i.as_ref().and_then(|i| i.graphic.clone()))
        .collect();
    let mut tree = nodes.into_tree(Host {
        styles,
        measure,
        intrinsic,
        icons,
        fields: fields.clone(),
        texts: &texts,
        flows: &flows,
    });
    let mut transformed = vec![false; total];
    let mut item = vec![false; total];
    for (n, kids) in children.iter().enumerate() {
        if styles.style(n).is_some_and(|s| {
            matches!(
                s.layout.display,
                taffy::Display::Flex | taffy::Display::Grid
            )
        }) {
            for &k in kids {
                item[k] = true;
            }
        }
    }
    let replaced: Vec<bool> = graphics.iter().map(|g| g.is_some()).collect();
    for (i, &n) in dom_of.iter().enumerate() {
        if anon[i] {
            continue;
        }
        if let Some(s) = styles.style(n) {
            transformed[n] = s.transform.active()
                && (n == doc.root()
                    || item[n]
                    || fields[n]
                    || replaced[n]
                    || s.layout.position.is_out_of_flow()
                    || s.display != crate::style::computed::BoxDisplay::Inline);
            tree.nodes[i].transformed = transformed[n];
        }
    }
    tree.compute(
        root,
        Size {
            width: AvailableSpace::Definite(viewport.0),
            height: AvailableSpace::Definite(viewport.1),
        },
    );

    let mut result = LayoutResult {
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
        flow_runs: std::collections::HashMap::new(),
        fragments: std::collections::HashMap::new(),
        exact_widths: vec![0.0; total],
        exact_dy: vec![0.0; total],
    };
    if too_deep > 0 {
        result.warnings.push(format!(
            "{too_deep} boxes nested deeper than {MAX_BOX_DEPTH} levels were not laid out"
        ));
    }
    let placing = Placing {
        styles,
        texts: &texts,
        children: &children,
    };
    let mut stack = vec![(root, 0.0f32, 0.0f32, None, 0.0f32)];
    while let Some((tid, ox, oy, cb, exact_oy)) = stack.pop() {
        let i = usize::from(tid);
        let n = tree.node(tid);
        let node = dom_of[i];
        let l = n.final_layout;
        let x = ox + l.location.x;
        let y = oy + l.location.y;
        let u = n.unrounded;
        let exact_y = exact_oy + u.location.y;
        if !anon[i] {
            result.exact_dy[node] = exact_y - y;
            result.exact_widths[node] =
                (u.size.width - u.border.left - u.border.right - u.padding.left - u.padding.right)
                    .max(0.0);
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
                children: children[node].clone(),
                text: texts[node].clone(),
            });
        }
        if let (Some((flow, _)), Some(out)) = (&n.flow, tree.done.get(&i))
            && let Some(spec) = flows.get(*flow)
        {
            let origin = (
                x + l.border.left + l.padding.left,
                y + l.border.top + l.padding.top,
            );
            let dy = exact_y + u.border.top + u.padding.top - origin.1;
            placing.place(&mut result, spec, out, origin, dy);
        }
        let parent = if anon[i] { cb } else { Some(node) };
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
    Ok(result)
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
