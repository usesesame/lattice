use super::*;
use crate::dom::VirtualWindow;
use std::collections::BTreeMap;
use taffy::util::ResolveOrZero;

const MAX_ROWS: usize = 1 << 24;
const MAX_MOUNTED: usize = 2048;
const MAX_MEASURED: usize = 4096;
const MAX_OVERSCAN: usize = 64;

#[derive(Clone, Copy, PartialEq)]
pub enum RowHeight {
    Fixed(f32),
    Estimated(f32),
}

fn bounded(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(1.0, 65536.0)
    } else {
        32.0
    }
}

struct Geometry {
    count: usize,
    height: RowHeight,
    overscan: usize,
    key: Box<dyn Fn(usize) -> usize>,
    locate: Box<dyn Fn(usize) -> Option<usize>>,
}

impl Geometry {
    fn index(&self, key: usize) -> Option<usize> {
        (self.locate)(key).filter(|&i| i < self.count && (self.key)(i) == key)
    }

    fn estimate(&self) -> f32 {
        match self.height {
            RowHeight::Fixed(h) | RowHeight::Estimated(h) => h,
        }
    }
}

pub(super) struct Spec<Msg> {
    geometry: Geometry,
    build: Box<dyn Fn(usize) -> Child<Msg>>,
}

pub fn virtual_list<Msg: 'static, C: Into<Child<Msg>>>(
    count: usize,
    height: RowHeight,
    row: impl Fn(usize) -> C + 'static,
) -> El<Msg> {
    let mut list = el("div").attr("role", "list");
    list.list = Some(Box::new(Spec {
        geometry: Geometry {
            count: count.min(MAX_ROWS),
            height: match height {
                RowHeight::Fixed(h) => RowHeight::Fixed(bounded(h)),
                RowHeight::Estimated(h) => RowHeight::Estimated(bounded(h)),
            },
            overscan: 4,
            key: Box::new(|i| i),
            locate: Box::new(Some),
        },
        build: Box::new(move |i| row(i).into()),
    }));
    list
}

impl<Msg: 'static> El<Msg> {
    pub fn overscan(mut self, rows: usize) -> Self {
        if let Some(list) = &mut self.list {
            list.geometry.overscan = rows.min(MAX_OVERSCAN);
        }
        self
    }

    pub fn list_keys(
        mut self,
        key: impl Fn(usize) -> usize + 'static,
        locate: impl Fn(usize) -> Option<usize> + 'static,
    ) -> Self {
        if let Some(list) = &mut self.list {
            list.geometry.key = Box::new(key);
            list.geometry.locate = Box::new(locate);
        }
        self
    }
}

impl<Msg: 'static> Spec<Msg> {
    pub fn map<B: 'static>(self, f: Rc<dyn Fn(Msg) -> B>) -> Spec<B> {
        Spec {
            geometry: self.geometry,
            build: Box::new(move |i| (self.build)(i).map_rc(&f)),
        }
    }
}

pub(super) struct List<Msg> {
    spec: Spec<Msg>,
    measured: BTreeMap<usize, f32>,
    gap: f32,
    port: f32,
    top: f32,
    bottom: f32,
    offset: f64,
    pending: Option<f64>,
}

impl<Msg: 'static> List<Msg> {
    pub fn new(spec: Spec<Msg>) -> Self {
        Self {
            spec,
            measured: BTreeMap::new(),
            gap: 0.0,
            port: 1.0,
            top: 0.0,
            bottom: 0.0,
            offset: 0.0,
            pending: None,
        }
    }

    fn prefix(&self, end: usize) -> f64 {
        let estimate = self.spec.geometry.estimate() as f64;
        let delta: f64 = self
            .measured
            .range(..end)
            .map(|(_, &h)| h as f64 - estimate)
            .sum();
        (estimate + self.gap as f64) * end as f64 + delta
    }

    fn at(&self, y: f64) -> usize {
        let mut lo = 0;
        let mut hi = self.spec.geometry.count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.prefix(mid + 1) <= y {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo.min(self.spec.geometry.count.saturating_sub(1))
    }

    fn anchor(&self) -> Option<(usize, f64)> {
        if self.offset <= 0.0 || self.spec.geometry.count == 0 {
            return None;
        }
        let y = self.offset - f64::from(self.top);
        let mut i = self.at(y);
        if i + 1 < self.spec.geometry.count && y >= self.prefix(i + 1) - f64::from(self.gap) {
            i += 1;
        }
        Some((i, y - self.prefix(i)))
    }

    fn max_offset(&self) -> f64 {
        (self.prefix(self.spec.geometry.count) - f64::from(self.gap)
            + f64::from(self.top + self.bottom - self.port))
        .max(0.0)
    }

    fn hold(&mut self, index: usize, delta: f64) {
        let y = (self.prefix(index) + f64::from(self.top) + delta).max(0.0);
        if y != self.offset {
            self.pending = Some(y);
            self.offset = y;
        }
    }

    pub fn replace(&mut self, spec: Spec<Msg>) {
        let anchor = self.anchor().and_then(|(i, delta)| {
            let key = (self.spec.geometry.key)(i);
            spec.geometry.index(key).map(|index| (index, delta))
        });
        if spec.geometry.height == self.spec.geometry.height {
            self.measured = self
                .measured
                .iter()
                .filter_map(|(&i, &h)| {
                    let key = (self.spec.geometry.key)(i);
                    Some((spec.geometry.index(key)?, h))
                })
                .collect();
        } else {
            self.measured.clear();
        }
        self.spec = spec;
        if let Some((index, delta)) = anchor {
            self.hold(index, delta);
        } else if self.offset > 0.0 {
            self.offset = 0.0;
            self.pending = Some(0.0);
        }
    }

    fn measure(&mut self, doc: &Document, frame: &crate::Frame, node: NodeId) {
        let Some(b) = frame.layout.get(node) else {
            return;
        };
        let Some(window) = doc.virtual_window(node) else {
            return;
        };
        let anchor = self.anchor();
        self.port = bounded(b.padding_box().height);
        self.top = b.padding[0];
        self.bottom = b.padding[2];
        if let Some(s) = frame.styles.style(node) {
            self.gap = s
                .layout
                .gap
                .height
                .resolve_or_zero(Some(b.content_box().height), |handle, basis| {
                    s.calcs
                        .iter()
                        .find(|c| crate::layout::tree::calc_handle(c) == handle)
                        .map_or(0.0, |c| c.eval(basis))
                })
                .clamp(0.0, 65536.0);
        }
        if matches!(self.spec.geometry.height, RowHeight::Estimated(_)) {
            for (i, &child) in window.range.clone().zip(doc.children(node)) {
                if let Some(row) = frame.layout.get(child) {
                    self.measured.insert(i, bounded(row.border_box.height));
                }
            }
            self.trim(window.range.start);
        }
        if let Some((i, delta)) = anchor {
            self.hold(i, delta);
        }
    }

    fn trim(&mut self, start: usize) {
        while self.measured.len() > MAX_MEASURED {
            if self
                .measured
                .first_key_value()
                .is_some_and(|(&i, _)| i < start)
            {
                self.measured.pop_first();
            } else {
                self.measured.pop_last();
            }
        }
    }

    pub fn window(&self) -> VirtualWindow {
        let g = &self.spec.geometry;
        let total = (self.prefix(g.count) - f64::from(self.gap)).max(0.0);
        let offset = self.offset.min(self.max_offset());
        let y = offset - f64::from(self.top);
        let first = self.at(y);
        let start = first.saturating_sub(g.overscan);
        let last = self.at(y + f64::from(self.port) - 0.001);
        let mut end = last + 1;
        if matches!(g.height, RowHeight::Estimated(_))
            && !self.measured.contains_key(&last)
            && last > first
        {
            let span = (self.prefix(last) - self.prefix(first)) as f32;
            let average = span / (last - first) as f32;
            let missing = (y + f64::from(self.port) - self.prefix(last)).max(0.0) as f32;
            end = end.max(last + (missing / average.max(1.0)).ceil() as usize);
        }
        let end = (end + g.overscan).min(g.count).min(start + MAX_MOUNTED);
        VirtualWindow {
            range: start..end,
            count: g.count,
            prefix: self.prefix(start),
            residual: offset - f64::from(offset as f32),
            height: total,
            fixed: match g.height {
                RowHeight::Fixed(h) => Some(h),
                _ => None,
            },
            keys: (start..end).map(&g.key).collect(),
        }
    }

    pub fn children(&self, window: &VirtualWindow) -> Vec<Child<Msg>> {
        let mut seen = HashSet::new();
        window
            .range
            .clone()
            .zip(&window.keys)
            .map(|(i, &key)| {
                let id = if seen.insert(key) && self.spec.geometry.index(key) == Some(i) {
                    key.to_string()
                } else {
                    format!("duplicate-{key}-{i}")
                };
                match (self.spec.build)(i) {
                    Child::Element(mut el) => {
                        el.key = Some(id);
                        Child::Element(el)
                    }
                    Child::Memo(mut memo) => {
                        memo.key = id;
                        Child::Memo(memo)
                    }
                    Child::Text(text) => el("div").key(id).text(text).into(),
                }
            })
            .collect()
    }
}

pub(crate) trait ListDriver<M: TextMeasure> {
    fn sync(&mut self, view: &mut View<M>, measured: bool) -> bool;
    fn reveal(&mut self, list: NodeRef, index: usize) -> bool;
    fn scroll(&mut self, list: NodeRef, y: f32, relative: bool) -> Option<f32>;
    fn child_key(&self, doc: &Document, node: NodeId) -> Option<&str>;
    fn locate(&self, list: NodeRef, key: usize) -> Option<usize>;
    fn resize(&mut self, list: NodeRef, index: usize, height: f32) -> bool;
}

fn mounted_path(doc: &Document, node: NodeId) -> Vec<NodeId> {
    let mut path: Vec<_> = std::iter::once(node).chain(doc.ancestors(node)).collect();
    path.pop();
    path.reverse();
    path
}

impl<Msg: 'static, M: TextMeasure> ListDriver<M> for Tree<Msg> {
    fn locate(&self, list: NodeRef, key: usize) -> Option<usize> {
        self.lists.get(&list)?.spec.geometry.index(key)
    }

    fn resize(&mut self, list: NodeRef, index: usize, height: f32) -> bool {
        let Some(state) = self.lists.get_mut(&list) else {
            return false;
        };
        if !matches!(state.spec.geometry.height, RowHeight::Estimated(_))
            || index >= state.spec.geometry.count
        {
            return false;
        }
        let anchor = state.anchor();
        state.measured.insert(index, bounded(height));
        state.trim(index);
        if let Some((i, delta)) = anchor {
            state.hold(i, delta);
        }
        true
    }

    fn child_key(&self, doc: &Document, node: NodeId) -> Option<&str> {
        let mut children = &self.mounted;
        let mut key = None;
        for id in mounted_path(doc, node) {
            let item = children.iter().find(|m| m.node.id() == id)?;
            key = item.key.as_deref();
            children = &item.children;
        }
        key
    }

    fn scroll(&mut self, list: NodeRef, y: f32, relative: bool) -> Option<f32> {
        let state = self.lists.get_mut(&list)?;
        let max = state.max_offset();
        let next = if relative {
            (state.offset + f64::from(y)).clamp(0.0, max)
        } else if y == max as f32 {
            max
        } else {
            f64::from(y)
        };
        if state.offset == next && state.pending.is_none() {
            return None;
        }
        state.pending = None;
        state.offset = next;
        Some(next as f32)
    }

    fn reveal(&mut self, list: NodeRef, index: usize) -> bool {
        let Some(state) = self.lists.get_mut(&list) else {
            return false;
        };
        if index >= state.spec.geometry.count {
            return false;
        }
        let start = state.prefix(index) + f64::from(state.top);
        let end = state.prefix(index + 1) + f64::from(state.top - state.gap);
        let port = f64::from(state.port);
        let y = if start < state.offset
            || end - start >= port
            || (matches!(state.spec.geometry.height, RowHeight::Estimated(_))
                && end > state.offset + port)
        {
            start
        } else {
            state.offset.max(end - port)
        };
        state.offset = y.min(state.max_offset());
        state.pending = Some(state.offset);
        true
    }

    fn sync(&mut self, view: &mut View<M>, measured: bool) -> bool {
        if self.lists.is_empty() {
            return false;
        }
        let mut changed = false;
        for handle in self.lists.keys().copied().collect::<Vec<_>>() {
            let Some(node) = view.doc.resolve(handle) else {
                continue;
            };
            let Some(list) = self.lists.get_mut(&handle) else {
                continue;
            };
            let (x, y) = view.scroll_offset(node);
            if list.pending.is_none() && list.offset as f32 != y {
                list.offset = f64::from(y);
            }
            if measured && let Some(frame) = view.frame() {
                list.measure(&view.doc, frame, node);
            }
            if let Some(offset) = list.pending.take()
                && offset as f32 != y
            {
                view.set_list_offset(handle, (x, offset as f32));
                changed = true;
            }
            let window = list.window();
            let old = view.doc.virtual_window(node);
            if old == Some(&window) {
                continue;
            }
            if let Some(old) = old
                && old.fixed.is_some()
                && window.height == old.height
                && old.range.len() <= window.range.len()
                && old.residual == window.residual
                && list.offset >= old.prefix + f64::from(list.top)
                && list.offset + f64::from(list.port)
                    <= list.prefix(old.range.end) + f64::from(list.top)
            {
                continue;
            }
            if old.is_none_or(|old| old.range != window.range) {
                let children = list.children(&window);
                let mut roots = std::mem::take(&mut self.mounted);
                let mut path = mounted_path(&view.doc, node);
                path.pop();
                let parent = path.into_iter().try_fold(&mut roots, |items, id| {
                    Some(&mut items.iter_mut().find(|m| m.node.id() == id)?.children)
                });
                if let Some(m) =
                    parent.and_then(|items| items.iter_mut().find(|m| m.node == handle))
                {
                    (m.children, m.unique_keys) = self.patch_children(
                        &mut view.doc,
                        node,
                        m.unique_keys,
                        std::mem::take(&mut m.children),
                        children,
                    );
                }
                self.mounted = roots;
                self.warnings.truncate(256);
            }
            view.doc.set_window(node, Some(window));
            changed = true;
        }
        changed
    }
}
