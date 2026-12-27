use super::inline::InlineOutput;
use crate::style::calc::CalcExpr;
use crate::style::computed::ContainerType;
use crate::style::value::MAX_PX;
use std::collections::HashMap;
use std::rc::Rc;
use taffy::util::ResolveOrZero;
use taffy::{
    AvailableSpace, BlockContext, Cache, CacheTree, CalcHandle, DetailedGridInfo,
    DetailedLayoutInfo, Display, Layout, LayoutBlockContainer, LayoutContainingBlock,
    LayoutFlexboxContainer, LayoutGridContainer, LayoutInput, LayoutOutput, LayoutPartialTree,
    NodeId, RoundTree, RunMode, Size, Style, TraversePartialTree, TraverseTree,
    compute_block_layout, compute_cached_layout, compute_flexbox_layout, compute_grid_layout,
    compute_hidden_layout, compute_leaf_layout, compute_oof_layout, compute_root_layout,
    round_layout,
};
use taffy::{Line, OofCandidates, OofPositioningArea, RequestedAxis, SizingMode};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AtomSize {
    pub width: f32,
    pub height: f32,
    pub baseline: Option<f32>,
}

pub trait Measure {
    fn measure(
        &mut self,
        node: usize,
        known: Size<Option<f32>>,
        available: Size<AvailableSpace>,
    ) -> Size<f32>;

    fn baseline(&mut self, _node: usize) -> Option<f32> {
        None
    }

    fn flow(&mut self, flow: usize, atoms: &[AtomSize], available: AvailableSpace) -> InlineOutput;
}

pub struct Node {
    pub style: Style,
    pub transformed: bool,
    pub container_type: ContainerType,
    pub contain_intrinsic: [Option<f32>; 2],
    pub children: Vec<NodeId>,
    pub leaf: Option<usize>,
    pub hoisted: Vec<NodeId>,
    pub flow: Option<(usize, Rc<[NodeId]>)>,
    pub final_layout: Layout,
    pub(crate) unrounded: Layout,
    cache: Cache,
    detail: DetailedLayoutInfo,
}

#[derive(Default)]
pub struct Nodes {
    nodes: Vec<Node>,
    calcs: HashMap<u64, Rc<CalcExpr>>,
}

pub(super) type Calcs = Rc<HashMap<u64, Rc<CalcExpr>>>;

pub struct Tree<M> {
    pub nodes: Vec<Node>,
    calcs: Calcs,
    measure: M,
    pub done: HashMap<usize, InlineOutput>,
}

impl Node {
    pub(super) fn same_inputs(&self, other: &Node) -> bool {
        self.transformed == other.transformed
            && self.container_type == other.container_type
            && self.contain_intrinsic == other.contain_intrinsic
            && self.style == other.style
    }

    pub(super) fn take_results(
        &mut self,
        from: &mut Node,
        renumber: impl Fn(NodeId) -> Option<NodeId>,
    ) {
        let Some(hoisted) = from.hoisted.iter().map(|&n| renumber(n)).collect() else {
            return;
        };
        self.hoisted = hoisted;
        self.unrounded = from.unrounded;
        self.detail = std::mem::replace(&mut from.detail, DetailedLayoutInfo::None);
        self.cache = std::mem::take(&mut from.cache);
        self.cache.carry_over(renumber);
    }
}

fn eval(calcs: &Calcs, handle: CalcHandle, basis: f32) -> f32 {
    calcs.get(&handle.to_bits()).map_or(0.0, |c| c.eval(basis))
}

fn calc_key(expr: &Rc<CalcExpr>) -> u64 {
    calc_handle(expr).to_bits()
}

pub fn calc_handle(expr: &Rc<CalcExpr>) -> CalcHandle {
    CalcHandle::from_ptr(Rc::as_ptr(expr) as *const ())
}

impl Nodes {
    pub fn fix_row_height(&mut self, style: &mut Style, height: f32) {
        use taffy::{BoxSizing, CompactLength, Dimension, LengthPercentageAuto};
        if style.box_sizing == BoxSizing::ContentBox {
            let edges = [
                style.padding.left,
                style.padding.right,
                style.border.left,
                style.border.right,
            ];
            let mut outer_width = |width: CompactLength| -> Option<LengthPercentageAuto> {
                if !width.is_length_percentage_or_calc()
                    || edges.iter().all(|edge| edge.into_raw().is_zero())
                {
                    return None;
                }
                let mut terms = Vec::new();
                let mut px = 0.0;
                let mut percent = 0.0;
                for value in std::iter::once(width).chain(edges.map(|v| v.into_raw())) {
                    match value.tag() {
                        CompactLength::LENGTH_TAG => px += f64::from(value.value()),
                        CompactLength::PERCENT_TAG => percent += f64::from(value.value()) * 100.0,
                        _ => terms.push(
                            self.calcs
                                .get(&value.calc_value().to_bits())?
                                .as_ref()
                                .clone(),
                        ),
                    }
                }
                if terms.is_empty() && percent == 0.0 {
                    return Some(LengthPercentageAuto::length(px as f32));
                }
                terms.push(CalcExpr::Linear { px, percent });
                let sum = Rc::new(CalcExpr::Sum(terms));
                let handle = calc_handle(&sum);
                self.add_calcs([&sum]);
                Some(LengthPercentageAuto::calc(handle))
            };
            if let Some(width) = outer_width(style.size.width.into_raw()) {
                style.size.width = width.into();
            }
            for width in [&mut style.min_size.width, &mut style.max_size.width] {
                if let Some(outer) = outer_width(width.into_raw()) {
                    *width = outer;
                }
            }
            style.box_sizing = BoxSizing::BorderBox;
        }
        style.size.height = Dimension::length(height);
        style.min_size.height = LengthPercentageAuto::length(height);
        style.max_size.height = LengthPercentageAuto::length(height);
    }

    pub fn add_calcs<'c>(&mut self, calcs: impl IntoIterator<Item = &'c Rc<CalcExpr>>) {
        for c in calcs {
            self.calcs.entry(calc_key(c)).or_insert_with(|| c.clone());
        }
    }

    pub fn push(&mut self, style: Style, children: Vec<NodeId>, leaf: Option<usize>) -> NodeId {
        self.nodes.push(Node {
            style,
            transformed: false,
            container_type: ContainerType::Normal,
            contain_intrinsic: [None, None],
            children,
            leaf,
            hoisted: Vec::new(),
            flow: None,
            final_layout: Layout::new(),
            unrounded: Layout::new(),
            cache: Cache::new(),
            detail: DetailedLayoutInfo::None,
        });
        NodeId::from(self.nodes.len() - 1)
    }

    pub fn set_containment(
        &mut self,
        id: NodeId,
        container_type: ContainerType,
        contain_intrinsic: [Option<f32>; 2],
    ) {
        let n = &mut self.nodes[usize::from(id)];
        n.container_type = container_type;
        n.contain_intrinsic = contain_intrinsic;
    }

    pub fn style_mut(&mut self, id: NodeId) -> &mut Style {
        &mut self.nodes[usize::from(id)].style
    }

    pub fn set_flow(&mut self, id: NodeId, flow: usize, atoms: Vec<NodeId>) {
        self.nodes[usize::from(id)].flow = Some((flow, atoms.into()));
    }

    pub fn into_tree<M: Measure>(self, measure: M) -> Tree<M> {
        Tree {
            nodes: self.nodes,
            calcs: Rc::new(self.calcs),
            measure,
            done: HashMap::new(),
        }
    }
}

impl<M: Measure> Tree<M> {
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[usize::from(id)]
    }

    fn node_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[usize::from(id)]
    }

    pub(super) fn into_parts(self) -> (Vec<Node>, Calcs, HashMap<usize, InlineOutput>) {
        (self.nodes, self.calcs, self.done)
    }

    pub fn compute(&mut self, root: NodeId, available: Size<AvailableSpace>) {
        compute_root_layout(self, root, available);
        round_layout(self, root);
    }

    fn resolve(&self, handle: CalcHandle, basis: f32) -> f32 {
        eval(&self.calcs, handle, basis)
    }

    fn size_atom(&mut self, atom: NodeId, max: Option<f32>) -> (AtomSize, taffy::Rect<f32>) {
        let calcs = self.calcs.clone();
        let resolve = |h: CalcHandle, basis: f32| eval(&calcs, h, basis);
        let style = &self.node(atom).style;
        let margin = style.margin.resolve_or_zero(max, resolve);
        let replaced = style.item_is_replaced;
        let clipped = style.overflow.x != taffy::Overflow::Visible
            || style.overflow.y != taffy::Overflow::Visible;
        let flex = matches!(style.display, Display::Flex | Display::Grid);
        let parent = Size {
            width: max,
            height: None,
        };
        let probe = |tree: &mut Self, width: AvailableSpace| {
            tree.compute_child_layout(
                atom,
                LayoutInput {
                    run_mode: RunMode::ComputeSize,
                    sizing_mode: SizingMode::InherentSize,
                    axis: RequestedAxis::Horizontal,
                    known_dimensions: Size::NONE,
                    known_dimensions_are_definite: Size {
                        width: true,
                        height: true,
                    },
                    parent_size: parent,
                    available_space: Size {
                        width,
                        height: AvailableSpace::MaxContent,
                    },
                    vertical_margins_are_collapsible: Line::FALSE,
                },
            )
            .size
            .width
        };
        let least = probe(self, AvailableSpace::MinContent);
        let most = probe(self, AvailableSpace::MaxContent);
        let outer = margin.left + margin.right;
        let width = match max {
            Some(m) => most.min((m - outer).max(0.0)).max(least),
            None => most,
        };
        let out = self.compute_child_layout(
            atom,
            LayoutInput {
                run_mode: RunMode::PerformLayout,
                sizing_mode: SizingMode::InherentSize,
                axis: RequestedAxis::Both,
                known_dimensions: Size {
                    width: Some(width),
                    height: None,
                },
                known_dimensions_are_definite: Size {
                    width: true,
                    height: true,
                },
                parent_size: parent,
                available_space: Size {
                    width: AvailableSpace::Definite(width),
                    height: AvailableSpace::MaxContent,
                },
                vertical_margins_are_collapsible: Line::FALSE,
            },
        );
        let baseline = if replaced || clipped {
            None
        } else if flex {
            out.baselines.first
        } else {
            out.baselines.last.or(out.baselines.first)
        };
        (
            AtomSize {
                width: out.size.width + outer,
                height: out.size.height + margin.top + margin.bottom,
                baseline: baseline.map(|b| b + margin.top),
            },
            margin,
        )
    }

    fn compute_flow(
        &mut self,
        id: NodeId,
        inputs: LayoutInput,
        flow: usize,
        atoms: &[NodeId],
    ) -> LayoutOutput {
        let style = self.node(id).style.clone();
        let calcs = self.calcs.clone();
        let resolve = |h: CalcHandle, basis: f32| eval(&calcs, h, basis);
        let parent_width = inputs.parent_size.width;
        let padding = style.padding.resolve_or_zero(parent_width, resolve);
        let border = style.border.resolve_or_zero(parent_width, resolve);
        let origin = taffy::Point {
            x: padding.left + border.left,
            y: padding.top + border.top,
        };
        let mut kept = None;
        let mut output = compute_leaf_layout(inputs, &style, resolve, |known, available| {
            let max = match available.width {
                AvailableSpace::Definite(w) => Some(w.max(0.0)),
                AvailableSpace::MinContent => Some(0.0),
                AvailableSpace::MaxContent => None,
            };
            let sized: Vec<(AtomSize, taffy::Rect<f32>)> =
                atoms.iter().map(|&a| self.size_atom(a, max)).collect();
            let sizes: Vec<AtomSize> = sized.iter().map(|s| s.0).collect();
            let out = self.measure.flow(flow, &sizes, available.width);
            let mut width = super::intrinsic_width(out.width, max);
            if let (None, Some(room)) = (known.width, max)
                && width < room
            {
                let widest: Vec<AtomSize> =
                    atoms.iter().map(|&a| self.size_atom(a, None).0).collect();
                width = self
                    .measure
                    .flow(flow, &widest, AvailableSpace::MaxContent)
                    .width
                    .min(room)
                    .max(width);
            }
            let size = Size {
                width,
                height: out.height,
            };
            kept = Some((out, sized, max));
            size
        });
        let Some((out, sized, max)) = kept else {
            return output;
        };
        output.baselines.first = out.first_baseline.map(|b| b + origin.y);
        if inputs.run_mode == RunMode::PerformLayout {
            let mut candidates = OofCandidates::new();
            for (k, (&atom, (size, margin))) in atoms.iter().zip(&sized).enumerate() {
                let at = out.atoms.get(k).copied().flatten().unwrap_or_default();
                let known = Size {
                    width: (size.width - margin.left - margin.right).max(0.0),
                    height: (size.height - margin.top - margin.bottom).max(0.0),
                };
                let mut laid = self.compute_child_layout(
                    atom,
                    LayoutInput {
                        run_mode: RunMode::PerformLayout,
                        sizing_mode: SizingMode::InherentSize,
                        axis: RequestedAxis::Both,
                        known_dimensions: known.map(Some),
                        known_dimensions_are_definite: Size {
                            width: true,
                            height: true,
                        },
                        parent_size: Size {
                            width: max,
                            height: None,
                        },
                        available_space: known.map(AvailableSpace::Definite),
                        vertical_margins_are_collapsible: Line::FALSE,
                    },
                );
                let location = taffy::Point {
                    x: origin.x + at.x + margin.left,
                    y: origin.y + at.y + margin.top,
                };
                let child = &self.node(atom).style;
                let child_padding = child.padding.resolve_or_zero(max, resolve);
                let child_border = child.border.resolve_or_zero(max, resolve);
                self.set_unrounded_layout(
                    atom,
                    &Layout {
                        order: k as u32,
                        location,
                        size: laid.size,
                        scrollable_overflow_rect: laid.scrollable_overflow_rect,
                        scrollbar_size: Size::ZERO,
                        border: child_border,
                        padding: child_padding,
                        margin: *margin,
                    },
                );
                if !laid.oof_candidates.is_empty() {
                    laid.oof_candidates.translate(location);
                    candidates.append(&mut laid.oof_candidates);
                }
            }
            output.oof_candidates = candidates;
            output.oof_positioning_area = Some(OofPositioningArea {
                size: Size {
                    width: (output.size.width - border.left - border.right).max(0.0),
                    height: (output.size.height - border.top - border.bottom).max(0.0),
                },
                offset: taffy::Point {
                    x: border.left,
                    y: border.top,
                },
            });
            self.done.insert(usize::from(id), out);
        }
        output
    }

    fn layout_node(
        &mut self,
        id: NodeId,
        mut inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        inputs.known_dimensions = inputs.known_dimensions.map(|v| v.map(bound_extent));
        inputs.parent_size = inputs.parent_size.map(|v| v.map(bound_extent));
        inputs.available_space = inputs.available_space.map(|v| match v {
            AvailableSpace::Definite(x) => AvailableSpace::Definite(bound_offset(x)),
            other => other,
        });
        if inputs.available_space.height == AvailableSpace::MinContent {
            inputs.available_space.height = AvailableSpace::MaxContent;
        }
        if inputs.run_mode == RunMode::PerformHiddenLayout {
            self.node_mut(id).final_layout = Layout::with_order(0);
            return compute_hidden_layout(self, id);
        }
        compute_cached_layout(self, id, inputs, |tree, id, mut inputs| {
            let display = tree.node(id).style.display;
            let container_type = tree.node(id).container_type;
            let ci = tree.node(id).contain_intrinsic;
            let iw = ci[0].unwrap_or(0.0);
            let ih = ci[1].unwrap_or(0.0);
            let mut forced_size: Option<Size<Option<f32>>> = None;
            if display != Display::None && container_type != ContainerType::Normal {
                let calcs = tree.calcs.clone();
                let resolve = |h: CalcHandle, basis: f32| eval(&calcs, h, basis);
                let style = &tree.nodes[usize::from(id)].style;
                match container_type {
                    ContainerType::Size => {
                        let contained =
                            compute_leaf_layout(inputs, style, resolve, |known, _| Size {
                                width: known.width.unwrap_or(iw),
                                height: known.height.unwrap_or(ih),
                            })
                            .size
                            .map(bound_extent);
                        if inputs.run_mode == RunMode::ComputeSize {
                            return LayoutOutput::from_outer_size(contained);
                        }
                        inputs.known_dimensions = Size {
                            width: Some(contained.width),
                            height: Some(contained.height),
                        };
                        inputs.known_dimensions_are_definite = Size {
                            width: true,
                            height: true,
                        };
                        inputs.available_space = Size {
                            width: AvailableSpace::Definite(contained.width),
                            height: AvailableSpace::Definite(contained.height),
                        };
                        forced_size = Some(Size {
                            width: Some(contained.width),
                            height: Some(contained.height),
                        });
                    }
                    ContainerType::InlineSize => {
                        let probe = LayoutInput {
                            run_mode: RunMode::ComputeSize,
                            axis: RequestedAxis::Horizontal,
                            ..inputs
                        };
                        let contained_w = bound_extent(
                            compute_leaf_layout(probe, style, resolve, |known, _| Size {
                                width: known.width.unwrap_or(iw),
                                height: known.height.unwrap_or(0.0),
                            })
                            .size
                            .width,
                        );
                        if inputs.run_mode == RunMode::ComputeSize
                            && inputs.axis == RequestedAxis::Horizontal
                        {
                            return LayoutOutput::from_outer_size(Size {
                                width: contained_w,
                                height: 0.0,
                            });
                        }
                        inputs.known_dimensions.width = Some(contained_w);
                        inputs.known_dimensions_are_definite.width = true;
                        inputs.available_space.width = AvailableSpace::Definite(contained_w);
                        forced_size = Some(Size {
                            width: Some(contained_w),
                            height: None,
                        });
                    }
                    ContainerType::Normal => {}
                }
            }
            let has_children = !tree.node(id).children.is_empty();
            let flow = tree.node(id).flow.clone();
            let block_ctx = if container_type != ContainerType::Normal {
                None
            } else {
                block_ctx
            };
            let mut output =
                match (display, has_children) {
                    (Display::None, _) => compute_hidden_layout(tree, id),
                    (_, _) if let Some((flow, atoms)) = flow => {
                        tree.compute_flow(id, inputs, flow, &atoms)
                    }
                    (Display::Block, true) => compute_block_layout(tree, id, inputs, block_ctx),
                    (Display::FlowRoot, true) => compute_block_layout(tree, id, inputs, None),
                    (Display::Flex, true) => compute_flexbox_layout(tree, id, inputs),
                    (Display::Grid, true) => compute_grid_layout(tree, id, inputs),
                    (_, false) => {
                        let leaf = tree.node(id).leaf;
                        let Tree {
                            nodes,
                            calcs,
                            measure,
                            ..
                        } = tree;
                        let style = &nodes[usize::from(id)].style;
                        let resolve = |h: CalcHandle, basis: f32| eval(calcs, h, basis);
                        let mut out =
                            compute_leaf_layout(inputs, style, resolve, |known, available| {
                                match leaf {
                                    Some(n) => measure.measure(n, known, available),
                                    None => Size::ZERO,
                                }
                            });
                        if let Some(b) = leaf.and_then(|n| measure.baseline(n)) {
                            let width = inputs.parent_size.width;
                            out.baselines.first = Some(
                                b + style.padding.top.resolve_or_zero(width, resolve)
                                    + style.border.top.resolve_or_zero(width, resolve),
                            );
                        }
                        out
                    }
                };
            if inputs.run_mode == RunMode::PerformLayout {
                compute_oof_layout(tree, id, &mut output);
            }
            if let Some(forced) = forced_size {
                if let Some(w) = forced.width {
                    output.size.width = w;
                }
                if let Some(h) = forced.height {
                    output.size.height = h;
                }
            }
            output.size = output.size.map(bound_extent);
            output
        })
    }
}

fn bound_extent(v: f32) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(0.0, MAX_PX)
    }
}

fn bound_offset(v: f32) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-MAX_PX, MAX_PX)
    }
}

pub struct ChildIter<'a>(std::slice::Iter<'a, NodeId>);

impl Iterator for ChildIter<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        self.0.next().copied()
    }
}

impl<M: Measure> TraversePartialTree for Tree<M> {
    type ChildIter<'a>
        = ChildIter<'a>
    where
        Self: 'a;

    fn child_ids(&self, parent: NodeId) -> Self::ChildIter<'_> {
        ChildIter(self.node(parent).children.iter())
    }

    fn child_count(&self, parent: NodeId) -> usize {
        self.node(parent).children.len()
    }

    fn get_child_id(&self, parent: NodeId, index: usize) -> NodeId {
        self.node(parent).children[index]
    }
}

impl<M: Measure> TraverseTree for Tree<M> {}

impl<M: Measure> LayoutPartialTree for Tree<M> {
    type CoreContainerStyle<'a>
        = &'a Node
    where
        Self: 'a;
    type CustomIdent = String;

    fn get_core_container_style(&self, id: NodeId) -> Self::CoreContainerStyle<'_> {
        self.node(id)
    }

    fn resolve_calc_value(&self, val: CalcHandle, basis: f32) -> f32 {
        self.resolve(val, basis)
    }

    fn set_unrounded_layout(&mut self, id: NodeId, layout: &Layout) {
        self.node_mut(id).unrounded = *layout;
    }

    fn compute_child_layout(&mut self, id: NodeId, inputs: LayoutInput) -> LayoutOutput {
        self.layout_node(id, inputs, None)
    }
}

impl<M: Measure> LayoutContainingBlock for Tree<M> {
    type OofItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_oof_item_style(&self, id: NodeId) -> Self::OofItemStyle<'_> {
        &self.node(id).style
    }

    fn clear_hoisted_children(&mut self, id: NodeId) {
        self.node_mut(id).hoisted.clear();
    }

    fn add_hoisted_children(&mut self, id: NodeId, hoisted: &[NodeId]) {
        self.node_mut(id).hoisted.extend_from_slice(hoisted);
    }

    fn get_detailed_layout_info(&self, id: NodeId) -> &DetailedLayoutInfo {
        &self.node(id).detail
    }
}

impl<M: Measure> CacheTree for Tree<M> {
    fn cache_get(&self, id: NodeId, input: &LayoutInput) -> Option<LayoutOutput> {
        self.node(id).cache.get(input)
    }

    fn cache_store(&mut self, id: NodeId, input: &LayoutInput, output: LayoutOutput) {
        self.node_mut(id).cache.store(input, output)
    }

    fn cache_clear(&mut self, id: NodeId) {
        self.node_mut(id).cache.clear();
    }
}

impl<M: Measure> LayoutBlockContainer for Tree<M> {
    type BlockContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type BlockItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_block_container_style(&self, id: NodeId) -> Self::BlockContainerStyle<'_> {
        &self.node(id).style
    }

    fn get_block_child_style(&self, id: NodeId) -> Self::BlockItemStyle<'_> {
        &self.node(id).style
    }

    fn compute_block_child_layout(
        &mut self,
        id: NodeId,
        inputs: LayoutInput,
        block_ctx: Option<&mut BlockContext<'_>>,
    ) -> LayoutOutput {
        self.layout_node(id, inputs, block_ctx)
    }
}

impl<M: Measure> LayoutFlexboxContainer for Tree<M> {
    type FlexboxContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type FlexboxItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_flexbox_container_style(&self, id: NodeId) -> Self::FlexboxContainerStyle<'_> {
        &self.node(id).style
    }

    fn get_flexbox_child_style(&self, id: NodeId) -> Self::FlexboxItemStyle<'_> {
        &self.node(id).style
    }
}

impl<M: Measure> LayoutGridContainer for Tree<M> {
    type GridContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type GridItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_grid_container_style(&self, id: NodeId) -> Self::GridContainerStyle<'_> {
        &self.node(id).style
    }

    fn get_grid_child_style(&self, id: NodeId) -> Self::GridItemStyle<'_> {
        &self.node(id).style
    }

    fn set_detailed_grid_info(&mut self, id: NodeId, info: DetailedGridInfo) {
        self.node_mut(id).detail = DetailedLayoutInfo::Grid(Box::new(info));
    }
}

impl<M: Measure> RoundTree for Tree<M> {
    fn get_unrounded_layout(&self, id: NodeId) -> Layout {
        self.node(id).unrounded
    }

    fn set_final_layout(&mut self, id: NodeId, layout: &Layout) {
        self.node_mut(id).final_layout = *layout;
    }

    fn is_out_of_flow(&self, id: NodeId) -> bool {
        let style = &self.node(id).style;
        style.position.is_out_of_flow() && style.display != Display::None
    }

    fn hoisted_child_count(&self, id: NodeId) -> usize {
        self.node(id).hoisted.len()
    }

    fn get_hoisted_child_id(&self, id: NodeId, index: usize) -> NodeId {
        self.node(id).hoisted[index]
    }
}
use taffy::geometry::{Point, Rect};
use taffy::style::{
    BoxGenerationMode, BoxSizing, Contain, ContainingBlockClaims, CoreStyle, Dimension, Direction,
    LengthPercentage, LengthPercentageAuto, Overflow, Position,
};
impl CoreStyle for &Node {
    type CustomIdent = String;
    fn is_containing_block(&self) -> ContainingBlockClaims {
        let contained = self.style.contain.contains(Contain::LAYOUT);
        ContainingBlockClaims {
            absolute: self.transformed || contained || self.style.position.is_positioned(),
            fixed: self.transformed || contained,
        }
    }
    fn box_generation_mode(&self) -> BoxGenerationMode {
        self.style.box_generation_mode()
    }
    fn is_block(&self) -> bool {
        self.style.is_block()
    }
    fn is_compressible_replaced(&self) -> bool {
        self.style.is_compressible_replaced()
    }
    fn is_replaced(&self) -> bool {
        self.style.is_replaced()
    }
    fn box_sizing(&self) -> BoxSizing {
        self.style.box_sizing()
    }
    fn direction(&self) -> Direction {
        self.style.direction()
    }
    fn overflow(&self) -> Point<Overflow> {
        self.style.overflow()
    }
    fn scrollbar_width(&self) -> f32 {
        self.style.scrollbar_width()
    }
    fn position(&self) -> Position {
        self.style.position()
    }
    fn inset(&self) -> Rect<LengthPercentageAuto> {
        self.style.inset()
    }
    fn size(&self) -> Size<Dimension> {
        self.style.size()
    }
    fn min_size(&self) -> Size<LengthPercentageAuto> {
        self.style.min_size()
    }
    fn max_size(&self) -> Size<LengthPercentageAuto> {
        self.style.max_size()
    }
    fn aspect_ratio(&self) -> Option<f32> {
        self.style.aspect_ratio()
    }
    fn margin(&self) -> Rect<LengthPercentageAuto> {
        self.style.margin()
    }
    fn padding(&self) -> Rect<LengthPercentage> {
        self.style.padding()
    }
    fn border(&self) -> Rect<LengthPercentage> {
        self.style.border()
    }
    fn contain(&self) -> Contain {
        self.style.contain()
    }
}
