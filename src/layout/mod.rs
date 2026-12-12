use crate::dom::{Document, NodeId};
use crate::style::cascade::StyleResult;
use crate::style::computed::{BoxDisplay, ComputedStyle, WhiteSpace};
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

    pub fn containing_block(&self, node: NodeId) -> Option<NodeId> {
        self.containing.get(node).copied().flatten()
    }
}

#[derive(Debug)]
pub struct LayoutError(pub String);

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
    too_deep: usize,
}

impl Builder<'_> {
    fn box_children(&mut self, node: NodeId) -> Vec<NodeId> {
        let mut items: Vec<(i32, NodeId)> = Vec::new();
        for &child in self.doc.children(node) {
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

    fn add(
        &mut self,
        style: taffy::Style,
        children: Vec<taffy::NodeId>,
        node: NodeId,
        leaf: bool,
    ) -> taffy::NodeId {
        let id = self.nodes.push(style, children, leaf.then_some(node));
        self.dom_of.push(node);
        self.map[node] = Some(id);
        id
    }

    fn build(&mut self, root: NodeId, viewport: Size<f32>) -> taffy::NodeId {
        enum Step {
            Enter(NodeId, usize),
            Leave(NodeId, Vec<NodeId>),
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
                        let mut leaf = taffy::Style::DEFAULT;
                        leaf.display = taffy::Display::Block;
                        self.add(leaf, Vec::new(), node, true);
                        continue;
                    }
                    if self
                        .doc
                        .element(node)
                        .is_some_and(crate::field::is_text_field)
                    {
                        let own = style
                            .map(|s| s.layout.clone())
                            .unwrap_or_else(|| ComputedStyle::default().layout);
                        self.fields[node] = true;
                        self.add(own, Vec::new(), node, true);
                        continue;
                    }
                    if let Some(&size) = self.skipped.get(&node)
                        && node != root
                        && self.doc.element(node).is_some()
                    {
                        let own = style
                            .map(|s| s.layout.clone())
                            .unwrap_or_else(|| ComputedStyle::default().layout);
                        self.intrinsic[node] = Some(size);
                        self.add(own, Vec::new(), node, true);
                        continue;
                    }
                    if let Some(e) = self.doc.element(node).filter(|e| e.tag == "svg") {
                        let mut own = style
                            .map(|s| s.layout.clone())
                            .unwrap_or_else(|| ComputedStyle::default().layout);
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
                    let kids = self.box_children(node);
                    stack.push(Step::Leave(node, kids.clone()));
                    stack.extend(kids.into_iter().rev().map(|k| Step::Enter(k, depth + 1)));
                }
                Step::Leave(node, kids) => {
                    let mut layout = self
                        .styles
                        .style(node)
                        .map(|s| s.layout.clone())
                        .unwrap_or_else(|| ComputedStyle::default().layout);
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
    let mut b = Builder {
        doc,
        styles,
        skipped,
        intrinsic: vec![None; doc.len()],
        nodes: Nodes::default(),
        map: vec![None; doc.len()],
        texts: vec![None; doc.len()],
        fields: vec![false; doc.len()],
        icons: vec![None; doc.len()],
        children: vec![Vec::new(); doc.len()],
        dom_of: Vec::new(),
        too_deep: 0,
    };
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
        too_deep,
        ..
    } = b;
    let graphics: Vec<Option<std::sync::Arc<crate::svg::Graphic>>> = icons
        .iter()
        .map(|i| i.as_ref().and_then(|i| i.graphic.clone()))
        .collect();
    let mut tree = nodes.into_tree(
        |node: usize, known: Size<Option<f32>>, available: Size<AvailableSpace>| {
            if let Some(size) = intrinsic.get(node).copied().flatten() {
                return Size {
                    width: known.width.unwrap_or(size.width),
                    height: known.height.unwrap_or(size.height),
                };
            }
            if let Some(icon) = icons.get(node).and_then(|i| i.as_ref()) {
                let own = styles.style(node).map(|s| s.layout.size);
                return icon.size(Size {
                    width: known
                        .width
                        .or_else(|| own.and_then(|s| s.width.into_option())),
                    height: known
                        .height
                        .or_else(|| own.and_then(|s| s.height.into_option())),
                });
            }
            if fields.get(node).copied().unwrap_or(false) {
                let Some(style) = styles.style(node) else {
                    return Size::ZERO;
                };
                return Size {
                    width: known.width.unwrap_or(style.font_size * 10.0),
                    height: known.height.unwrap_or(style.line_height_px()),
                };
            }
            let (Some(text), Some(style)) = (texts[node].as_deref(), styles.style(node)) else {
                return Size::ZERO;
            };
            let max = known.width.or(match available.width {
                AvailableSpace::Definite(w) => Some(w),
                AvailableSpace::MinContent => Some(0.0),
                AvailableSpace::MaxContent => None,
            });
            let (w, h) = measure.measure(text, style, max);
            Size {
                width: known.width.unwrap_or(w),
                height: known.height.unwrap_or(h),
            }
        },
    );
    let mut transformed = vec![false; doc.len()];
    let mut item = vec![false; doc.len()];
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
    for (i, &n) in dom_of.iter().enumerate() {
        if let Some(s) = styles.style(n) {
            transformed[n] = s.transform.active()
                && (n == doc.root()
                    || item[n]
                    || fields[n]
                    || icons[n].is_some()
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
        boxes: vec![None; doc.len()],
        root: doc.root(),
        warnings: Vec::new(),
        containing: vec![None; doc.len()],
        order: Vec::new(),
        shift: vec![(0.0, 0.0); doc.len()],
        scrollers: Vec::new(),
        transformed,
        world: vec![crate::transform::Matrix::ID; doc.len()],
        graphics,
        skipped: skipped.clone(),
    };
    if too_deep > 0 {
        result.warnings.push(format!(
            "{too_deep} boxes nested deeper than {MAX_BOX_DEPTH} levels were not laid out"
        ));
    }
    let mut stack = vec![(root, 0.0f32, 0.0f32, None)];
    while let Some((tid, ox, oy, cb)) = stack.pop() {
        let n = tree.node(tid);
        let node = dom_of[usize::from(tid)];
        result.containing[node] = cb;
        result.order.push(node);
        let l = n.final_layout;
        let x = ox + l.location.x;
        let y = oy + l.location.y;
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
        for &c in n.children.iter().rev() {
            if !tree.node(c).style.position.is_out_of_flow() {
                stack.push((c, x, y, Some(node)));
            }
        }
        for &c in n.hoisted.iter().rev() {
            stack.push((c, x, y, Some(node)));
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
        assert_eq!(rect(&l, ids[1]), (12.0, 9.0, 80.0, 16.0));
        assert_eq!(rect(&l, ids[3]).1, 31.0);
        assert_eq!(rect(&l, ids[5]).1, 44.0);
    }
}
