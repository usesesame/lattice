use super::*;
use crate::dom::VirtualWindow;
use std::cell::OnceCell;
use std::collections::BTreeMap;
use taffy::util::ResolveOrZero;

const MAX_ROWS: usize = 1 << 24;
const MAX_MOUNTED: usize = 2048;
const MAX_MEASURED: usize = 4096;
const MAX_OVERSCAN: usize = 64;

#[derive(Clone, Copy, PartialEq)]
pub enum RowHeight {
    Fixed(f32),
    Uniform(f32),
    Estimated(f32),
}

fn bounded(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(1.0, 65536.0)
    } else {
        32.0
    }
}

#[derive(Clone, Default)]
struct Heights {
    rows: BTreeMap<usize, f32>,
    totals: OnceCell<Vec<(usize, f64)>>,
}

impl Heights {
    fn insert(&mut self, row: usize, height: f32) {
        if self.rows.insert(row, height) != Some(height) {
            self.totals.take();
        }
    }

    fn trim(&mut self, start: usize) {
        while self.rows.len() > MAX_MEASURED {
            self.totals.take();
            if self.rows.first_key_value().is_some_and(|(&i, _)| i < start) {
                self.rows.pop_first();
            } else {
                self.rows.pop_last();
            }
        }
    }

    fn before(&self, row: usize) -> (usize, f64) {
        let totals = self.totals.get_or_init(|| {
            let mut sum = 0.0;
            self.rows
                .iter()
                .map(|(&i, &h)| {
                    sum += f64::from(h);
                    (i, sum)
                })
                .collect()
        });
        let count = totals.partition_point(|&(i, _)| i < row);
        let sum = count.checked_sub(1).map_or(0.0, |last| totals[last].1);
        (count, sum)
    }
}

struct Items {
    count: usize,
    columns: usize,
    revision: u64,
    key: Rc<dyn Fn(usize) -> usize>,
    locate: Rc<dyn Fn(usize) -> Option<usize>>,
}

pub(super) struct Position {
    pub environment: Environment,
    columns: usize,
    revision: u64,
    height: RowHeight,
    uniform: Option<f32>,
    measured: Heights,
    gap: f32,
    port: f32,
    top: f32,
    bottom: f32,
    x: f32,
    delta: f64,
    fixed_range: Option<std::ops::Range<usize>>,
}

struct Geometry {
    items: Option<Items>,
    count: usize,
    height: RowHeight,
    overscan: usize,
    key: Box<dyn Fn(usize) -> usize>,
    locate: Box<dyn Fn(usize) -> Option<usize>>,
}

impl Geometry {
    fn item_row(&self, key: usize) -> Option<usize> {
        let Some(items) = &self.items else {
            return self.index(key);
        };
        let i = (items.locate)(key)?;
        if i >= items.count || (items.key)(i) != key {
            return None;
        }
        let row = i / items.columns;
        (row < self.count).then_some(row)
    }
    fn version(&self) -> (usize, u64) {
        self.items
            .as_ref()
            .map_or((1, 0), |items| (items.columns, items.revision))
    }

    fn index(&self, key: usize) -> Option<usize> {
        (self.locate)(key).filter(|&i| i < self.count && (self.key)(i) == key)
    }

    fn estimate(&self) -> f32 {
        match self.height {
            RowHeight::Fixed(h) | RowHeight::Uniform(h) | RowHeight::Estimated(h) => h,
        }
    }
}

pub(super) struct Spec<Msg> {
    geometry: Geometry,
    build: Rc<dyn Fn(usize) -> Child<Msg>>,
}

pub fn virtual_list<Msg: 'static, C: Into<Child<Msg>>>(
    count: usize,
    height: RowHeight,
    row: impl Fn(usize) -> C + 'static,
) -> El<Msg> {
    let mut list = el("div").attr("role", "list");
    list.list = Some(Box::new(Spec {
        geometry: Geometry {
            items: None,
            count: count.min(MAX_ROWS),
            height: match height {
                RowHeight::Fixed(h) => RowHeight::Fixed(bounded(h)),
                RowHeight::Uniform(h) => RowHeight::Uniform(bounded(h)),
                RowHeight::Estimated(h) => RowHeight::Estimated(bounded(h)),
            },
            overscan: 4,
            key: Box::new(|i| i),
            locate: Box::new(Some),
        },
        build: Rc::new(move |i| row(i).into()),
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

    pub fn collection_keys(
        mut self,
        count: usize,
        columns: usize,
        revision: u64,
        key: impl Fn(usize) -> usize + 'static,
        locate: impl Fn(usize) -> Option<usize> + 'static,
    ) -> Self {
        if let Some(list) = &mut self.list {
            let columns = columns.max(1);
            let g = &mut list.geometry;
            g.count = g.count.min(count.div_ceil(columns));
            let items = Items {
                count,
                columns,
                revision,
                key: Rc::new(key),
                locate: Rc::new(locate),
            };
            let keys = items.key.clone();
            let positions = items.locate.clone();
            g.key = Box::new(move |row| keys(row * columns));
            g.locate = Box::new(move |key| positions(key).map(|i| i / columns));
            g.items = Some(items);
        }
        self
    }

    pub fn memoize_rows<D: PartialEq + 'static>(
        mut self,
        dependency: impl Fn(usize) -> D + 'static,
    ) -> Self {
        if let Some(list) = &mut self.list {
            let build = list.build.clone();
            list.build = Rc::new(move |i| {
                let build = build.clone();
                memo(i, dependency(i), move || match build(i) {
                    Child::Element(e) => *e,
                    Child::Memo(m) => (m.build)(),
                    Child::Text(t) => el("div").text(t),
                })
            });
        }
        self
    }

    pub fn list_keys(
        mut self,
        key: impl Fn(usize) -> usize + 'static,
        locate: impl Fn(usize) -> Option<usize> + 'static,
    ) -> Self {
        if let Some(list) = &mut self.list {
            list.geometry.items = None;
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
            build: Rc::new(move |i| (self.build)(i).map_rc(&f)),
        }
    }
}

pub(super) struct List<Msg> {
    spec: Spec<Msg>,
    uniform: Option<f32>,
    measured: Heights,
    gap: f32,
    port: f32,
    top: f32,
    bottom: f32,
    offset: f64,
    pending: Option<f64>,
    pending_x: Option<f32>,
    environment: Option<Environment>,
    aim: Option<(usize, Option<f64>)>,
    fixed_range: Option<std::ops::Range<usize>>,
}

impl<Msg: 'static> List<Msg> {
    pub fn new(spec: Spec<Msg>) -> Self {
        Self {
            spec,
            uniform: None,
            measured: Heights::default(),
            gap: 0.0,
            port: 1.0,
            top: 0.0,
            bottom: 0.0,
            offset: 0.0,
            pending: None,
            pending_x: None,
            environment: None,
            aim: None,
            fixed_range: None,
        }
    }

    pub fn position(&self, key: usize, x: f32, window: Option<&VirtualWindow>) -> Option<Position> {
        let g = &self.spec.geometry;
        let row = g.item_row(key)?;
        let start = self.prefix(row) + f64::from(self.top);
        let end = self.prefix(row + 1) + f64::from(self.top - self.gap);
        if start >= self.offset + f64::from(self.port) || end <= self.offset {
            return None;
        }
        let (columns, revision) = g.version();
        Some(Position {
            environment: self.environment?,
            columns,
            revision,
            height: g.height,
            uniform: self.uniform,
            measured: self.measured.clone(),
            gap: self.gap,
            port: self.port,
            top: self.top,
            bottom: self.bottom,
            x,
            delta: self.offset - start,
            fixed_range: window
                .filter(|w| w.fixed.is_some())
                .map(|w| w.range.clone()),
        })
    }

    pub fn aim(
        &mut self,
        key: usize,
        saved: Option<Position>,
        env: Option<Environment>,
    ) -> Option<(usize, bool)> {
        let g = &self.spec.geometry;
        let row = g.item_row(key)?;
        let mut delta = None;
        self.fixed_range = None;
        if let Some(p) = saved.filter(|p| env.is_some_and(|e| e.doc == p.environment.doc)) {
            self.pending_x = Some(p.x);
            if Some(p.environment) == env
                && (p.columns, p.revision) == g.version()
                && p.height == g.height
            {
                self.uniform = p.uniform;
                self.measured = p.measured;
                self.gap = p.gap;
                self.port = p.port;
                self.top = p.top;
                self.bottom = p.bottom;
                self.environment = env;
                delta = Some(p.delta);
                self.fixed_range = p.fixed_range;
            }
        }
        self.aim = Some((row, delta));
        self.align();
        Some((row, delta.is_some()))
    }

    fn align(&mut self) {
        let Some((row, delta)) = self.aim else { return };
        let start = self.prefix(row) + f64::from(self.top);
        let end = self.prefix(row + 1) + f64::from(self.top - self.gap);
        let port = f64::from(self.port);
        let y = delta.map_or_else(
            || self.offset.clamp((end - port).min(start), start),
            |d| start + d,
        );
        self.offset = y.clamp(0., self.max_offset());
        self.pending = Some(self.offset);
    }

    fn prefix(&self, end: usize) -> f64 {
        let estimate = self
            .uniform
            .unwrap_or_else(|| self.spec.geometry.estimate()) as f64;
        let (known, sum) = self.measured.before(end);
        (estimate + self.gap as f64) * end as f64 + (sum - known as f64 * estimate)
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
            spec.geometry.item_row(key).map(|index| (index, delta))
        });
        self.aim = None;
        self.pending_x = None;
        if spec.geometry.height == self.spec.geometry.height
            && spec.geometry.version() == self.spec.geometry.version()
        {
            let rows = self
                .measured
                .rows
                .iter()
                .filter_map(|(&i, &h)| {
                    let key = (self.spec.geometry.key)(i);
                    Some((spec.geometry.index(key)?, h))
                })
                .collect();
            self.measured = Heights {
                rows,
                totals: OnceCell::new(),
            };
        } else {
            self.uniform = None;
            self.measured = Heights::default();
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
        if matches!(self.spec.geometry.height, RowHeight::Uniform(_)) {
            if let Some(row) = doc
                .children(node)
                .first()
                .and_then(|&id| frame.layout.get(id))
            {
                self.uniform = Some(bounded(row.border_box.height));
            }
        } else if matches!(self.spec.geometry.height, RowHeight::Estimated(_)) {
            for (i, &child) in window.range.clone().zip(doc.children(node)) {
                if let Some(row) = frame.layout.get(child) {
                    self.measured.insert(i, bounded(row.border_box.height));
                }
            }
            self.measured.trim(window.range.start);
        }
        if self.aim.is_some() {
            self.align();
        } else if let Some((i, delta)) = anchor {
            self.hold(i, delta);
        }
    }

    pub fn window(&self) -> VirtualWindow {
        let g = &self.spec.geometry;
        let total = (self.prefix(g.count) - f64::from(self.gap)).max(0.0);
        let offset = self.offset.min(self.max_offset());
        let y = offset - f64::from(self.top);
        let first = self.at(y);
        let mut start = first.saturating_sub(g.overscan);
        let last = self.at(y + f64::from(self.port) - 0.001);
        let mut end = last + 1;
        if matches!(g.height, RowHeight::Estimated(_))
            && !self.measured.rows.contains_key(&last)
            && last > first
        {
            let span = (self.prefix(last) - self.prefix(first)) as f32;
            let average = span / (last - first) as f32;
            let missing = (y + f64::from(self.port) - self.prefix(last)).max(0.0) as f32;
            end = end.max(last + (missing / average.max(1.0)).ceil() as usize);
        }
        end = (end + g.overscan).min(g.count).min(start + MAX_MOUNTED);
        if let Some(range) = &self.fixed_range
            && self.aim.is_some_and(|(row, _)| range.contains(&row))
            && range.end <= g.count
            && range.len() <= end - start
            && range.start <= first
            && range.end > last
        {
            start = range.start;
            end = range.end;
        }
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
    fn reset_document(&mut self);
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
    fn reset_document(&mut self) {
        self.navigation = Default::default();
        self.lists.clear();
        self.handlers.clear();
        self.mounted.clear();
        self.root_unique_keys = true;
    }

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
        state.measured.trim(index);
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
        state.aim = None;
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
            let env = view.list_environment();
            if list.environment.replace(env).is_some_and(|old| old != env) {
                let anchor = list.anchor();
                list.measured = Heights::default();
                list.uniform = None;
                if let Some((index, delta)) = anchor {
                    list.hold(index, delta);
                }
                list.align();
            }
            if list.pending.is_none() && list.offset as f32 != y {
                list.offset = f64::from(y);
            }
            if measured && let Some(frame) = view.frame() {
                list.measure(&view.doc, frame, node);
            }
            let next = (
                list.pending_x.take().unwrap_or(x),
                list.pending.take().map_or(y, |v| v as f32),
            );
            if next != (x, y) {
                view.set_list_offset(handle, next);
                changed = true;
            }
            let window = list.window();
            let old = view.doc.virtual_window(node);
            if old == Some(&window) {
                if measured && next == (x, y) {
                    list.aim = None;
                }
                continue;
            }
            if let Some(old) = old
                && list.aim.is_none()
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
                #[cfg(feature = "bench-metrics")]
                let updates = std::mem::take(&mut self.last_patch);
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
                #[cfg(feature = "bench-metrics")]
                view.count_list_changes(&std::mem::replace(&mut self.last_patch, updates));
            }
            view.doc.set_window(node, Some(window));
            changed = true;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shelf() -> List<()> {
        let list = virtual_list(10000, RowHeight::Estimated(20.), |_| el("div")).collection_keys(
            20000,
            2,
            1,
            |i| i,
            Some,
        );
        List::new(*list.list.unwrap())
    }

    #[test]
    fn saved_measurements_are_bounded_and_invalidated_by_font_changes() {
        let env = Environment {
            doc: 1,
            media: Default::default(),
            style: 1,
            fonts: 1,
            scale: 1f32.to_bits(),
        };
        let mut list = shelf();
        list.environment = Some(env);
        list.port = 120.;
        for i in 0..10000 {
            list.measured.insert(i, 24.);
            list.measured.trim(i);
        }
        list.offset = list.prefix(9995);
        let saved = list.position(19991, 0., None).unwrap();
        assert_eq!(saved.measured.rows.len(), MAX_MEASURED);
        let mut next = shelf();
        assert_eq!(next.aim(19991, Some(saved), Some(env)), Some((9995, true)));
        assert_eq!(next.measured.rows.len(), MAX_MEASURED);
        let saved = next.position(19991, 0., None).unwrap();
        let mut newer = shelf();
        assert_eq!(
            newer.aim(19991, Some(saved), Some(Environment { fonts: 2, ..env })),
            Some((9995, false))
        );
        assert_eq!(newer.measured.rows.len(), 0);
        assert_eq!(newer.aim, Some((9995, None)));
    }

    #[test]
    fn a_stale_reverse_lookup_cannot_focus_a_neighbour() {
        let mut list = shelf();
        list.spec.geometry.items.as_mut().unwrap().locate = Rc::new(|key| key.checked_add(1));
        for key in [0, 1, 19999, usize::MAX] {
            assert_eq!(list.aim(key, None, None), None);
            assert!(list.aim.is_none());
        }
    }

    fn keyed(keys: Vec<usize>) -> Spec<()> {
        let places: HashMap<usize, usize> = keys.iter().enumerate().map(|(i, &k)| (k, i)).collect();
        let list = virtual_list(keys.len(), RowHeight::Estimated(20.), |_| el("div"))
            .list_keys(move |i| keys[i], move |key| places.get(&key).copied());
        *list.list.unwrap()
    }

    fn check(list: &List<()>, step: usize) {
        let mut y = 0.0;
        let count = list.spec.geometry.count;
        for row in 0..count {
            assert_eq!(list.prefix(row), y, "step {step} row {row}");
            assert_eq!(list.at(y), row, "step {step} row {row}");
            let height = list.measured.rows.get(&row).copied().unwrap_or(20.);
            y += f64::from(height + list.gap);
        }
        assert_eq!(list.prefix(count), y, "step {step}");
    }

    #[test]
    fn positions_match_the_sum_of_every_row_through_random_changes() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut roll = |sides: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % sides as u64) as usize
        };
        let mut keys: Vec<usize> = (0..300).collect();
        let mut list = List::new(keyed(keys.clone()));
        list.gap = 4.;
        list.port = 200.;
        for step in 0..400 {
            let held = list.anchor();
            let key = held.map(|(row, _)| keys[row]);
            match roll(7) {
                0..=2 => {
                    let start = list.at(list.offset);
                    for row in start.saturating_sub(4)..(start + 12).min(keys.len()) {
                        list.measured.insert(row, [20., 24., 31.5, 57.25][roll(4)]);
                    }
                    if let Some((row, delta)) = held {
                        list.hold(row, delta);
                    }
                }
                3 => {
                    list.offset = list.max_offset() * roll(1000) as f64 / 999.;
                    check(&list, step);
                    continue;
                }
                4 if keys.len() > 40 => {
                    keys.remove(roll(keys.len()));
                    list.replace(keyed(keys.clone()));
                }
                5 => {
                    let moved = keys.remove(roll(keys.len()));
                    keys.insert(roll(keys.len() + 1), moved);
                    list.replace(keyed(keys.clone()));
                }
                6 if roll(4) == 0 => {
                    list.measured = Heights::default();
                    if let Some((row, delta)) = held {
                        list.hold(row, delta);
                    }
                }
                _ => {}
            }
            check(&list, step);
            if let (Some((_, delta)), Some(key)) = (held, key)
                && let Some(row) = keys.iter().position(|&k| k == key)
            {
                assert_eq!(list.offset, (list.prefix(row) + delta).max(0.0));
            }
        }
    }

    #[test]
    fn dropped_measurements_leave_the_running_totals() {
        let mut heights = Heights::default();
        for row in 0..MAX_MEASURED + 10 {
            heights.insert(row, 2.);
        }
        assert_eq!(heights.before(usize::MAX).0, MAX_MEASURED + 10);
        heights.trim(6);
        assert_eq!(heights.before(6), (0, 0.0));
        assert_eq!(heights.before(7), (1, 2.0));
        let all = (MAX_MEASURED, 2.0 * MAX_MEASURED as f64);
        assert_eq!(heights.before(usize::MAX), all);
    }

    #[test]
    fn running_totals_are_kept_until_a_measurement_changes() {
        let mut list = shelf();
        let totals = |list: &List<()>| {
            list.prefix(10000);
            list.measured.totals.get().unwrap().as_ptr()
        };
        for row in 0..6000 {
            list.measured.insert(row, 24.);
            list.measured.trim(row);
        }
        let kept = totals(&list);
        assert_eq!(list.measured.totals.get().unwrap().len(), MAX_MEASURED);
        assert_eq!(list.prefix(10000), 20. * 10000. + 4. * MAX_MEASURED as f64);
        for row in 5000..5020 {
            list.measured.insert(row, 24.);
            list.measured.trim(row);
        }
        assert_eq!(totals(&list), kept);
        list.measured.insert(5000, 25.);
        assert_eq!(
            list.prefix(10000),
            20. * 10000. + 4. * MAX_MEASURED as f64 + 1.
        );
    }
}
