use crate::Frame;
use crate::css::sheet::MediaEnv;
use crate::damage::{Damage, Summary, diff, summarize};
use crate::dom::{Document, NodeId, NodeRef, State};
use crate::field::{self, Edit, Field, Motion, Rules};
use crate::layout::{Rect, TextMeasure};
use crate::motion::blink::{Blink, BlinkSettings, Next};
use crate::motion::{Engine, Need, wake_after};
use crate::platform::ime::{self, CursorRect, ImeEvent, MAX_IME_TEXT, Preedit, Purpose, TextInput};
use crate::platform::{Button, ClipboardRequest, Cursor, Event, Key, KeyEvent, Modifiers, Reply};
use crate::raster::{Canvas, PixelRect, SurfaceInfo};
use crate::scroll::{BarFade, Offsets, Scroller};
use crate::secret::Secret;
use crate::style::cascade::{StyleResult, Stylist};
use std::collections::HashMap;
use std::time::{Duration, Instant};

mod access;
mod controls;
mod gesture;
mod glide;
pub use gesture::{ContextRequest, ContextSource, HOLD_DELAY, TOUCH_SLOP};

pub use access::is_secret;

const LINE_PX: f32 = 40.0;
const THUMB_GRAB_PX: f32 = 4.0;

struct RowFocus {
    list: NodeRef,
    index: usize,
    key: usize,
    path: Vec<FocusChild>,
}

struct FocusChild {
    tag: String,
    id: Option<String>,
    key: Option<String>,
}

impl RowFocus {
    fn resolve<M: TextMeasure>(
        &self,
        doc: &Document,
        lists: &dyn crate::ui::ListDriver<M>,
    ) -> Option<NodeId> {
        let parent = doc.resolve(self.list)?;
        let w = doc.virtual_window(parent)?;
        let mut matches = w
            .keys
            .iter()
            .enumerate()
            .filter(|(_, key)| **key == self.key);
        let (slot, _) = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        let mut n = *doc.children(parent).get(slot)?;
        for step in self.path.iter().rev() {
            if step.id.is_none() && step.key.is_none() {
                return None;
            }
            let mut candidates = doc.children(n).iter().copied().filter(|&child| {
                doc.element(child)
                    .is_some_and(|el| el.tag == step.tag && el.id == step.id)
                    && lists.child_key(doc, child) == step.key.as_deref()
            });
            n = candidates.next()?;
            if candidates.next().is_some() {
                return None;
            }
        }
        Some(n)
    }
}

enum BarHit {
    Track,
    Thumb(Drag),
    Page { node: NodeId, dx: f32, dy: f32 },
}

#[derive(Clone, Copy)]
struct ResizeDrag {
    document: u64,
    owner: NodeRef,
    inverse: crate::transform::Matrix,
    offset: f32,
}

struct Drag {
    scroller: NodeRef,
    vertical: bool,
    grab: f32,
}

#[derive(Clone, PartialEq)]
pub enum Action {
    Click(NodeId),
    Context(ContextRequest),
    Dismiss(NodeRef),
    Key {
        target: Option<NodeId>,
        event: KeyEvent,
    },
    Input {
        target: NodeId,
        value: crate::secret::Secret,
    },
    FocusChanged(Option<NodeId>),
    CloseRequested,
}

impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Action::Context(req) => req.fmt(f),
            Action::Dismiss(h) => f.debug_tuple("Dismiss").field(h).finish(),
            Action::Click(n) => f.debug_tuple("Click").field(n).finish(),
            Action::Key { target, event } => f
                .debug_struct("Key")
                .field("target", target)
                .field("event", event)
                .finish(),
            Action::Input { target, .. } => f
                .debug_struct("Input")
                .field("target", target)
                .finish_non_exhaustive(),
            Action::FocusChanged(n) => f.debug_tuple("FocusChanged").field(n).finish(),
            Action::CloseRequested => f.write_str("CloseRequested"),
        }
    }
}

type StyleKey = (u64, MediaEnv, u64);

#[derive(Clone, PartialEq)]
struct FieldKey {
    handle: NodeRef,
    anchor: usize,
    caret: usize,
    scroll: u32,
    upstream: bool,
    first: Option<usize>,
}

#[derive(Clone, PartialEq)]
struct FrameKey {
    doc_id: u64,
    doc_revision: u64,
    env: MediaEnv,
    stylist_gen: u64,
    viewport: (u32, u32),
    scale: u32,
    measure_gen: u64,
    focused: Option<NodeRef>,
    window_focused: bool,
    preedit: Option<(NodeRef, Preedit)>,
    caret_alpha: u32,
    fields: Vec<FieldKey>,
    scroll: Vec<(NodeRef, u32, u32)>,
    bars: Vec<(NodeRef, u32)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SurfaceKey {
    width: usize,
    height: usize,
    scale: u32,
    background: [u32; 4],
}

impl SurfaceKey {
    fn of(surface: SurfaceInfo) -> SurfaceKey {
        SurfaceKey {
            width: surface.width,
            height: surface.height,
            scale: surface.scale.to_bits(),
            background: [
                surface.background.r.to_bits(),
                surface.background.g.to_bits(),
                surface.background.b.to_bits(),
                surface.background.a.to_bits(),
            ],
        }
    }
}

#[derive(Debug)]
pub enum PreparedFrame<'a> {
    Empty,
    Unchanged {
        display_list: &'a crate::paint::DisplayList,
        frame_serial: u64,
    },
    Ready {
        display_list: &'a crate::paint::DisplayList,
        frame_serial: u64,
        surface: SurfaceInfo,
    },
}

struct ModalReturn {
    root: NodeRef,
    invoker: Option<NodeRef>,
    fallback: String,
    visible: bool,
}

pub struct View<M: TextMeasure> {
    pub doc: Document,
    pub(crate) lists: Option<std::rc::Rc<std::cell::RefCell<dyn crate::ui::ListDriver<M>>>>,
    parked: Option<RowFocus>,
    list_measurement_pending: bool,
    pub stylist: Stylist,
    pub measure: M,
    frame: Option<Frame>,
    frame_revision: u64,
    viewport: (f32, f32),
    hovered: Vec<NodeRef>,
    gestures: gesture::Gestures,
    pressed: Option<NodeRef>,
    modal_return: Vec<ModalReturn>,
    focused: Option<NodeRef>,
    pointer: Option<(f32, f32)>,
    queued: Vec<Action>,
    scroll: HashMap<NodeRef, (f32, f32)>,
    bars: HashMap<NodeRef, BarFade>,
    glide: Option<glide::Glide>,
    forgotten: u64,
    drag: Option<Drag>,
    touch_pan: Option<(u64, NodeRef, [bool; 2])>,
    resizing: Option<ResizeDrag>,
    active: Vec<NodeRef>,
    drawn: Option<(Summary, u64)>,
    drawn_serial: Option<(u64, u64)>,
    prepared: Option<(u64, SurfaceKey)>,
    last_frame_key: Option<FrameKey>,
    motion_idle: bool,
    fields: HashMap<NodeRef, Field>,
    selecting: Option<NodeRef>,
    modifiers: Modifiers,
    window_focused: bool,
    pending_paste: Option<NodeRef>,
    clipboard: Vec<ClipboardRequest>,
    frame_serial: u64,
    scale: f32,
    access: access::Sent,
    ime_target: Option<NodeRef>,
    preedit: Option<(NodeRef, Preedit)>,
    ime_expect: Option<(Secret, usize, usize)>,
    origin: Instant,
    now: f64,
    motion: Engine,
    base: Option<(StyleKey, u64, StyleResult)>,
    wake: Option<f64>,
    blink: Blink,
    blink_settings: BlinkSettings,
    blink_seen: Option<NodeRef>,
    drawing: bool,
    caret_alpha: f32,
    #[cfg(feature = "bench-metrics")]
    render_metrics: crate::metrics::RenderMetrics,
    #[cfg(feature = "bench-metrics")]
    last_draw: crate::metrics::DrawMetrics,
    #[cfg(feature = "bench-metrics")]
    work: crate::metrics::RenderMetrics,
}

impl<M: TextMeasure> View<M> {
    pub fn new(doc: Document, stylist: Stylist, measure: M) -> View<M> {
        let viewport = (stylist.env.width, stylist.env.height);
        let doc_id = doc.doc_id();
        View {
            doc,
            lists: None,
            parked: None,
            list_measurement_pending: false,
            stylist,
            measure,
            frame: None,
            frame_revision: 0,
            viewport,
            hovered: Vec::new(),
            gestures: gesture::Gestures::new(doc_id),
            pressed: None,
            modal_return: Vec::new(),
            focused: None,
            pointer: None,
            queued: Vec::new(),
            scroll: HashMap::new(),
            bars: HashMap::new(),
            glide: None,
            forgotten: 0,
            drag: None,
            touch_pan: None,
            resizing: None,
            active: Vec::new(),
            drawn: None,
            drawn_serial: None,
            prepared: None,
            last_frame_key: None,
            motion_idle: false,
            fields: HashMap::new(),
            selecting: None,
            modifiers: Modifiers::default(),
            window_focused: true,
            pending_paste: None,
            clipboard: Vec::new(),
            frame_serial: 0,
            scale: 1.0,
            access: access::Sent::default(),
            ime_target: None,
            preedit: None,
            ime_expect: None,
            origin: Instant::now(),
            now: 0.0,
            motion: Engine::default(),
            base: None,
            wake: None,
            blink: Blink::default(),
            blink_settings: BlinkSettings::default(),
            blink_seen: None,
            drawing: false,
            caret_alpha: 1.0,
            #[cfg(feature = "bench-metrics")]
            render_metrics: crate::metrics::RenderMetrics::default(),
            #[cfg(feature = "bench-metrics")]
            last_draw: crate::metrics::DrawMetrics::default(),
            #[cfg(feature = "bench-metrics")]
            work: crate::metrics::RenderMetrics::default(),
        }
    }

    #[cfg(feature = "bench-metrics")]
    pub fn take_render_metrics(&mut self) -> crate::metrics::RenderMetrics {
        let metrics = std::mem::take(&mut self.render_metrics);
        self.work.accumulate(&metrics);
        metrics
    }

    #[cfg(feature = "bench-metrics")]
    pub fn take_work(&mut self) -> crate::metrics::RenderMetrics {
        self.take_render_metrics();
        std::mem::take(&mut self.work)
    }

    #[cfg(feature = "bench-metrics")]
    pub(crate) fn count_list_changes(&mut self, changes: &crate::metrics::PatchMetrics) {
        self.render_metrics.lists.accumulate(changes);
    }

    #[cfg(feature = "bench-metrics")]
    pub fn last_draw_metrics(&self) -> &crate::metrics::DrawMetrics {
        &self.last_draw
    }

    pub fn origin(&self) -> Instant {
        self.origin
    }

    pub fn tick(&mut self, now: Instant) {
        let t = now.saturating_duration_since(self.origin).as_secs_f64();
        if t.is_finite() && t > self.now {
            self.now = t;
        }
    }

    pub fn clock(&self) -> f64 {
        self.now
    }

    pub fn motion(&self) -> &Engine {
        &self.motion
    }

    pub fn wake(&self) -> Option<Instant> {
        let t = self.wake?;
        Duration::try_from_secs_f64(t.max(0.0))
            .ok()
            .and_then(|d| self.origin.checked_add(d))
    }

    pub fn caret_alpha(&self) -> f32 {
        self.caret_alpha
    }

    pub fn wake_time(&self) -> Option<f64> {
        self.wake
    }

    pub fn set_settings(&mut self, settings: crate::platform::Settings) -> bool {
        let changed = self.stylist.env.reduced_motion != settings.reduced_motion
            || self.blink_settings != settings.blink;
        self.stylist.env.reduced_motion = settings.reduced_motion;
        self.blink_settings = settings.blink;
        changed
    }

    pub(crate) fn prime_container(
        &mut self,
        handle: NodeRef,
        size: crate::css::sheet::ContainerSize,
    ) {
        let Some(node) = self.doc.resolve(handle) else {
            return;
        };
        if self
            .frame
            .as_ref()
            .and_then(|f| f.styles.container_sizes().get(&node))
            == Some(&size)
        {
            return;
        }
        #[cfg(feature = "bench-metrics")]
        let start = Instant::now();
        let styles = self.stylist.compute_with_container(&self.doc, node, size);
        #[cfg(feature = "bench-metrics")]
        {
            self.render_metrics.style += start.elapsed();
            self.render_metrics.style_full_cascades += 1;
            self.render_metrics.nodes_restyled += styles.restyled();
        }
        let key = (
            self.doc.doc_id(),
            self.stylist.env,
            self.stylist.generation(),
        );
        self.base = Some((key, self.doc.revision(), styles));
    }

    fn base_styles(&mut self) -> StyleResult {
        #[cfg(feature = "bench-metrics")]
        let started = Instant::now();
        let key = (
            self.doc.doc_id(),
            self.stylist.env,
            self.stylist.generation(),
        );
        let revision = self.doc.revision();
        let styles = match &self.base {
            Some((k, r, styles)) if *k == key && *r == revision => {
                #[cfg(feature = "bench-metrics")]
                {
                    self.render_metrics.style += started.elapsed();
                    self.render_metrics.style_cache_hits += 1;
                }
                return styles.clone();
            }
            Some((k, _, styles)) if *k == key => {
                let next = self.stylist.restyle(&self.doc, styles);
                #[cfg(feature = "bench-metrics")]
                {
                    if next.was_full_cascade() {
                        self.render_metrics.style_full_cascades += 1;
                    } else {
                        self.render_metrics.style_incremental += 1;
                    }
                    self.render_metrics.nodes_restyled += next.restyled();
                }
                next
            }
            _ => {
                let next = self.stylist.compute(&self.doc);
                #[cfg(feature = "bench-metrics")]
                {
                    self.render_metrics.style_full_cascades += 1;
                    self.render_metrics.nodes_restyled += next.restyled();
                }
                next
            }
        };
        #[cfg(feature = "bench-metrics")]
        {
            self.render_metrics.style += started.elapsed();
        }
        self.base = Some((key, revision, styles.clone()));
        styles
    }

    fn blink_target(&self) -> Option<(NodeRef, bool)> {
        if !self.window_focused {
            return None;
        }
        let node = self.focused()?;
        let el = self
            .doc
            .element(node)
            .filter(|el| field::is_text_field(el))?;
        if el.get_attr("readonly").is_some() || self.doc.is_disabled(node) {
            return None;
        }
        let h = self.doc.handle(node)?;
        let f = self.fields.get(&h)?;
        Some((h, f.anchor == f.caret))
    }

    fn update_blink(&mut self) -> f32 {
        let target = self.blink_target();
        let composing =
            target.is_some_and(|t| self.preedit.as_ref().is_some_and(|(h, _)| *h == t.0));
        let handle = target.map(|t| t.0);
        if self.blink_seen.is_some() && handle.is_some() && self.blink_seen != handle {
            self.blink.restart(self.now);
        }
        self.blink_seen = handle;
        let eligible = target.is_some_and(|t| t.1)
            && !composing
            && !self.stylist.env.reduced_motion
            && self.blink_settings.enabled;
        self.blink.update(eligible, self.now);
        self.blink.alpha(self.now, &self.blink_settings).0
    }

    fn pend_blink(&mut self) {
        self.blink.pend(self.now, &self.blink_settings);
    }

    fn project_bounds(
        &self,
        owner: NodeId,
        mut rect: Rect,
        mut radii: crate::paint::Radii,
        moving: Option<NodeId>,
    ) -> Rect {
        let Some(frame) = &self.frame else {
            return rect;
        };
        let layout = &frame.layout;
        let mut current = Some(owner);
        let mut matrix = crate::transform::Matrix::ID;
        while let Some(n) = current {
            let (Some(b), Some(s)) = (layout.get(n), frame.styles.style(n)) else {
                break;
            };
            let axes = crate::scroll::clips(s);
            if n != owner && n != layout.root && (axes.0 || axes.1) {
                rect = matrix.rounded_bounds(rect, radii);
                matrix = crate::transform::Matrix::ID;
                radii = Default::default();
                let port = b.padding_box();
                if axes.0 {
                    let left = rect.x.max(port.x);
                    rect.width = ((rect.x + rect.width).min(port.x + port.width) - left).max(0.);
                    rect.x = left;
                }
                if axes.1 {
                    let top = rect.y.max(port.y);
                    rect.height = ((rect.y + rect.height).min(port.y + port.height) - top).max(0.);
                    rect.y = top;
                }
                if rect.width <= 0. || rect.height <= 0. {
                    let (x, y) = layout.matrix(n).point(rect.x, rect.y);
                    return Rect {
                        x,
                        y,
                        ..Default::default()
                    };
                }
            }
            if layout.transformed[n] {
                let local = s.transform.at(b.border_box, s.transform_origin);
                if moving == Some(n)
                    && let Some(h) = self.doc.handle(n)
                {
                    let ink = matrix.rounded_bounds(rect, radii);
                    let mut swept = local.compose(matrix).rounded_bounds(rect, radii);
                    for target in self.motion.transform_targets(h) {
                        let t = target.at(b.border_box, s.transform_origin);
                        swept = crate::damage::union(
                            swept,
                            t.compose(matrix).rounded_bounds(rect, radii),
                        );
                        if let Some(turn) = s.transform.rotation_extent(
                            target,
                            b.border_box,
                            s.transform_origin,
                            ink,
                            radii,
                        ) {
                            swept = crate::damage::union(swept, turn);
                        }
                    }
                    matrix = crate::transform::Matrix::ID;
                    radii = Default::default();
                    rect = swept;
                } else {
                    matrix = local.compose(matrix);
                }
            }
            if let Some((root, Some(offset))) = layout.overlay
                && n == root
            {
                matrix = offset.compose(matrix);
                break;
            }
            current = layout.containing_block(n);
        }
        matrix.rounded_bounds(rect, radii)
    }
    fn on_screen(&self, node: NodeId) -> bool {
        let Some(frame) = &self.frame else {
            return true;
        };
        let view = Rect {
            x: 0.0,
            y: 0.0,
            width: self.viewport.0,
            height: self.viewport.1,
        };
        for d in self.doc.descendants(node) {
            let (Some(b), Some(s)) = (frame.layout.get(d), frame.styles.style(d)) else {
                continue;
            };
            let shadow = s
                .box_shadow
                .iter()
                .map(|sh| sh.x.abs().max(sh.y.abs()) + 2.0 * sh.blur.max(0.0) + sh.spread.abs())
                .fold(0.0f32, f32::max);
            let grow = s.outline_width.max(0.0) + s.outline_offset.abs() + shadow;
            let grow = if grow.is_finite() { grow } else { f32::MAX };
            let visible = s.layout.overflow.x == taffy::Overflow::Visible
                && s.layout.overflow.y == taffy::Overflow::Visible;
            let ink = frame
                .layout
                .graphics
                .get(&d)
                .filter(|_| visible)
                .and_then(|g| crate::svg::resolve(g, s, b.content_box()))
                .and_then(|drawing| crate::svg::local_ink(&drawing));
            let r = match ink {
                Some(ink) => crate::damage::union(b.border_box, ink),
                None => b.border_box,
            };
            let r = Rect {
                x: r.x - grow,
                y: r.y - grow,
                width: r.width + 2.0 * grow,
                height: r.height + 2.0 * grow,
            };
            let radii = if grow == 0. {
                crate::paint::resolve_radii(&s.radii, r)
            } else {
                Default::default()
            };
            let projected = self.project_bounds(d, r, radii, Some(node));
            if projected.width > 0. && projected.height > 0. && overlaps(projected, view) {
                return true;
            }
        }
        false
    }

    fn plan_wake(&mut self, needs: &[Need]) {
        let mut at: Option<f64> = None;
        let mut soon = |t: f64| at = Some(at.map_or(t, |a: f64| a.min(t)));
        let mut checked: HashMap<NodeId, bool> = HashMap::new();
        for need in needs {
            match *need {
                Need::At(t) => soon(t),
                Need::Frame { layout: true, .. } => soon(self.now),
                Need::Frame { node, .. } => {
                    let visible = *checked.entry(node).or_insert_with(|| self.on_screen(node));
                    if visible {
                        soon(self.now);
                    }
                }
            }
        }
        match self.blink.alpha(self.now, &self.blink_settings).1 {
            Next::Frame => soon(self.now),
            Next::At(t) => soon(t),
            Next::Never => {}
        }
        for fade in self.bars.values() {
            if let Some(t) = fade.next_change(self.now) {
                soon(t);
            }
        }
        if self.gliding() {
            soon(self.now);
        }
        if self.list_measurement_pending || self.frame.as_ref().is_some_and(|f| f.relevance_pending)
        {
            soon(self.now);
        }
        self.wake = at.map(|t| wake_after(self.now, t));
    }

    pub fn focused(&self) -> Option<NodeId> {
        self.focused.and_then(|f| self.doc.resolve(f))
    }

    pub(crate) fn reset_session(&mut self, document: Document) {
        self.doc = document;
        self.sync_document();
        self.fields.clear();
        self.scroll.clear();
        self.bars.clear();
        self.glide = None;
        self.clipboard.clear();
        self.ime_target = None;
        self.ime_expect = None;
        self.preedit = None;
        self.modifiers = Default::default();
        self.blink = Default::default();
        self.blink_seen = None;
        self.caret_alpha = 1.0;
        self.motion.clear();
        self.motion_idle = false;
        self.list_measurement_pending = false;
        self.wake = None;
        self.drawn = None;
        self.drawn_serial = None;
        self.prepared = None;
        self.last_frame_key = None;
        self.base = None;
        self.frame = None;
        self.stylist.forget_styles();
        self.measure.forget();
    }

    pub(crate) fn forget_text(&mut self) {
        self.measure.forget();
        self.forgotten += 1;
        if let Some(frame) = &mut self.frame {
            frame.layout.kept = None;
        }
        let _ = self.update();
    }

    pub(crate) fn sync_document(&mut self) {
        if self.gestures.document != self.doc.doc_id() {
            if let Some(lists) = &self.lists {
                lists.borrow_mut().reset_document();
            }
            self.active.clear();
            self.hovered.clear();
            self.focused = None;
            self.parked = None;
            self.pointer = None;
            self.pending_paste = None;
            self.queued.clear();
            self.modal_return.clear();
            self.access = Default::default();
            self.reset_inputs();
        }
    }

    fn prune(&mut self) {
        self.sync_document();
        if self.focused.is_some() && self.focused().is_none() {
            self.focused = None;
            self.queued.push(Action::FocusChanged(None));
        }
    }

    pub fn frame(&self) -> Option<&Frame> {
        self.frame.as_ref()
    }

    pub fn frame_serial(&self) -> u64 {
        self.frame_serial
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<NodeId> {
        if !self.valid_point(x, y) {
            return None;
        }
        self.frame
            .as_ref()?
            .display_list
            .hit_test(x, y)
            .filter(|&n| self.doc.in_modal(n))
    }

    fn frame_key(&self, caret_alpha: f32) -> FrameKey {
        let mut fields: Vec<FieldKey> = self
            .fields
            .iter()
            .map(|(&h, f)| FieldKey {
                handle: h,
                anchor: f.anchor,
                caret: f.caret,
                scroll: f.scroll.to_bits(),
                upstream: f.upstream,
                first: f.area.as_ref().filter(|a| a.manual).map(|a| a.first),
            })
            .collect();
        fields.sort_unstable_by_key(|k| (k.handle.id(), k.handle.generation()));
        let mut scroll: Vec<(NodeRef, u32, u32)> = self
            .scroll
            .iter()
            .map(|(&h, &(x, y))| (h, x.to_bits(), y.to_bits()))
            .collect();
        scroll.sort_unstable_by_key(|(h, _, _)| (h.id(), h.generation()));
        let mut bars: Vec<(NodeRef, u32)> = self
            .bars
            .iter()
            .map(|(&h, f)| (h, f.alpha(self.now).to_bits()))
            .collect();
        bars.sort_unstable_by_key(|(h, _)| (h.id(), h.generation()));
        FrameKey {
            doc_id: self.doc.doc_id(),
            doc_revision: self.doc.revision(),
            env: self.stylist.env,
            stylist_gen: self.stylist.generation(),
            viewport: (self.viewport.0.to_bits(), self.viewport.1.to_bits()),
            scale: self.scale.to_bits(),
            measure_gen: self.measure.generation(),
            focused: self.focused,
            window_focused: self.window_focused,
            preedit: self.preedit.clone(),
            caret_alpha: caret_alpha.to_bits(),
            fields,
            scroll,
            bars,
        }
    }

    pub(crate) fn list_environment(&self) -> crate::ui::Environment {
        crate::ui::Environment {
            doc: self.doc.doc_id(),
            media: self.stylist.env,
            style: self.stylist.generation(),
            fonts: self.measure.generation(),
            scale: self.scale.to_bits(),
        }
    }

    pub(crate) fn set_list_offset(&mut self, list: NodeRef, offset: (f32, f32)) {
        self.scroll.insert(list, offset);
    }

    pub fn set_row_height(&mut self, node: NodeId, index: usize, height: f32) -> bool {
        let Some(handle) = self.doc.handle(node) else {
            return false;
        };
        self.lists
            .as_ref()
            .is_some_and(|lists| lists.borrow_mut().resize(handle, index, height))
    }

    pub fn scroll_to_index(&mut self, node: NodeId, index: usize) -> bool {
        let Some(handle) = self.doc.handle(node) else {
            return false;
        };
        self.glide = self.glide.filter(|glide| glide.node != handle);
        if (self.frame.is_none() || self.frame_revision != self.doc.revision())
            && self.update().is_err()
        {
            return false;
        }
        let Some(lists) = self.lists.clone() else {
            return false;
        };
        for _ in 0..8 {
            if !lists.borrow_mut().reveal(handle, index) {
                return false;
            }
            self.show_bars(node);
            if self.update().is_err() || self.doc.resolve(handle).is_none() {
                return false;
            }
            if let Some(w) = self.doc.virtual_window(node)
                && w.range.contains(&index)
                && let Some(&row) = self.doc.children(node).get(index - w.range.start)
                && let Some(frame) = self.frame()
                && let Some(port) = frame.layout.get(node).map(|b| b.padding_box())
                && let Some(item) = frame.layout.get(row).map(|b| b.border_box)
                && item.y < port.y + port.height
                && item.y + item.height > port.y
            {
                return true;
            }
        }
        false
    }

    pub fn update(&mut self) -> Result<(), crate::layout::LayoutError> {
        self.sync_document();
        self.list_measurement_pending = false;
        let Some(lists) = self.lists.clone() else {
            return self.update_frame();
        };
        if !self.doc.has_windows() {
            self.parked = None;
            return self.update_frame();
        }
        let focus = self
            .focused()
            .and_then(|n| Some((self.doc.handle(n)?, self.row_focus(n)?)));
        lists.borrow_mut().sync(self, false);
        let mut changed = false;
        for _ in 0..8 {
            self.update_frame()?;
            changed = lists.borrow_mut().sync(self, true);
            if !changed {
                break;
            }
        }
        if changed {
            self.list_measurement_pending = true;
            self.update_frame()?;
        }
        if self.focused().is_some() {
            self.parked = None;
        } else {
            if let Some((handle, focus)) = focus
                && self.doc.resolve(handle).is_none()
            {
                self.parked = Some(focus);
            }
            if let Some(parked) = &mut self.parked {
                let Some(index) = lists.borrow().locate(parked.list, parked.key) else {
                    self.parked = None;
                    return Ok(());
                };
                parked.index = index;
                let target = parked.resolve(&self.doc, &*lists.borrow());
                if let Some(target) = target {
                    if self.focus(Some(target), true) {
                        self.queued.push(Action::FocusChanged(Some(target)));
                        self.update_frame()?;
                    }
                } else if self
                    .doc
                    .resolve(parked.list)
                    .and_then(|n| self.doc.virtual_window(n))
                    .is_none_or(|w| w.range.contains(&index))
                {
                    self.parked = None;
                }
            }
        }
        Ok(())
    }

    fn sync_modal(&mut self) -> bool {
        let find = |view: &Self, root, id: &str| {
            view.doc.descendants(root).into_iter().find(|&n| {
                view.doc
                    .element(n)
                    .is_some_and(|e| e.id.as_deref() == Some(id))
                    && view.focusable(n)
                    && view.rendered(n)
            })
        };
        let stack = self.doc.modals();
        if stack.is_empty() && self.modal_return.is_empty() {
            return false;
        }
        let shared = stack
            .iter()
            .zip(&self.modal_return)
            .take_while(|(m, r)| m.root == r.root)
            .count();
        let entering = shared < stack.len();
        let mut restore = None;
        while self.modal_return.len() > shared {
            restore = self.modal_return.pop();
        }
        if entering || restore.is_some() {
            self.cancel_press();
        }
        let visible = restore
            .as_ref()
            .map_or_else(|| self.focus_visible(), |r| r.visible);
        let mut invoker = restore.as_ref().map_or(self.focused, |r| r.invoker);
        for (i, m) in self.doc.modals().iter().enumerate() {
            if i < shared {
                if self.modal_return[i].fallback != m.fallback {
                    self.modal_return[i].fallback.clone_from(&m.fallback);
                }
            } else {
                self.modal_return.push(ModalReturn {
                    root: m.root,
                    invoker: invoker.take(),
                    fallback: m.fallback.clone(),
                    visible,
                });
            }
        }
        if self
            .focused()
            .is_some_and(|n| self.focusable(n) && self.rendered(n))
        {
            return false;
        }
        let root = self.doc.modal().map_or(self.doc.root(), |m| m.root.id());
        let target = restore
            .filter(|_| !entering)
            .and_then(|r| {
                r.invoker
                    .and_then(|h| self.doc.resolve(h))
                    .filter(|&n| self.focusable(n) && self.rendered(n))
                    .or_else(|| find(self, root, &r.fallback))
            })
            .or_else(|| {
                self.doc.modal().and_then(|m| {
                    find(self, root, &m.initial)
                        .or_else(|| self.tab_order().first().copied())
                        .or(Some(root))
                })
            });
        let visible = visible
            || target.is_some_and(|n| self.doc.element(n).is_some_and(field::is_text_field));
        let changed = self.focus(target, visible);
        if let Some(n) = target {
            self.scroll_into_view(n);
        }
        changed
    }

    fn update_frame(&mut self) -> Result<(), crate::layout::LayoutError> {
        self.prune();
        self.frame_revision = self.doc.revision();
        let skipped = if self.frame.as_ref().is_some_and(|f| !f.relevance_pending)
            && self.motion_idle
            && !self.fields.values().any(|f| f.pending().is_some())
            && self.last_frame_key.as_ref().is_some_and(|k| {
                k.doc_id == self.doc.doc_id() && k.doc_revision == self.doc.revision()
            }) {
            let alpha = self.update_blink();
            let key = self.frame_key(alpha);
            if self.last_frame_key.as_ref() == Some(&key) {
                if let Some(f) = &mut self.frame {
                    f.layout_reused = true;
                }
                self.caret_alpha = alpha;
                self.plan_wake(&[]);
                true
            } else {
                false
            }
        } else {
            false
        };
        let resized_overlay = self.doc.overlay().is_some()
            && self.last_frame_key.as_ref().is_some_and(|k| {
                k.env.height != self.stylist.env.height || k.env.width != self.stylist.env.width
            });
        if !skipped {
            self.render_frame()?;
        }
        let revealed = if resized_overlay
            && let Some(n) = self.focused()
            && let Some(o) = self.doc.overlay()
            && crate::overlay::within(&self.doc, n, o.root.id())
        {
            self.scroll_into_view(n)
        } else {
            false
        };
        let scope_changed = self.sync_modal();
        self.validate_controls();
        let lost_focus = self
            .focused()
            .is_some_and(|f| !self.focusable(f) || !self.rendered(f))
            && self.focus(None, false);
        if lost_focus {
            self.queued.push(Action::FocusChanged(None));
        }
        let hover_moved = !self.gliding()
            && self
                .pointer
                .is_some_and(|(x, y)| self.set_hover(self.hit_test(x, y)));
        let settled = !(revealed || scope_changed || lost_focus);
        if !settled || hover_moved || self.thumb_hover_changed() {
            let revision = self.doc.revision();
            self.render_frame()?;
            if settled {
                self.frame_revision = revision;
            }
        }
        Ok(())
    }

    fn render_frame(&mut self) -> Result<(), crate::layout::LayoutError> {
        #[cfg(feature = "bench-metrics")]
        {
            self.render_metrics.passes += 1;
        }
        let mut base = self.base_styles();
        let initial_base_serial = base.serial();
        #[cfg(feature = "bench-metrics")]
        let motion_started = Instant::now();
        let before_motion = (self.stylist.has_container_queries()
            || !base.container_nodes().is_empty()
            || !base.container_sizes().is_empty())
        .then(|| self.motion.clone());
        let mut out = self
            .motion
            .update(&self.doc, &base, &self.stylist, self.now, self.drawing);
        let hovered_thumb = self.hovered_thumb();
        let mut styles = if out.overrides.is_empty() {
            base.clone()
        } else {
            crate::motion::apply(&self.doc, &base, &out.overrides)
        };
        #[cfg(feature = "bench-metrics")]
        {
            self.render_metrics.motion += motion_started.elapsed();
        }
        styles.hovered_thumb = hovered_thumb;
        self.fields.retain(|h, _| {
            self.doc
                .resolve(*h)
                .and_then(|n| self.doc.element(n))
                .is_some_and(field::is_text_field)
        });
        let text_fields: Vec<NodeId> = self.doc.text_fields().collect();
        for &node in &text_fields {
            self.field_at(node);
        }
        let alpha = self.update_blink();
        self.caret_alpha = alpha;
        let doc = &self.doc;
        let mut offsets = Offsets(
            self.scroll
                .iter()
                .filter_map(|(h, o)| Some((doc.resolve(*h)?, *o)))
                .collect(),
            self.bars
                .iter()
                .filter_map(|(h, f)| Some((doc.resolve(*h)?, f.alpha(self.now))))
                .collect(),
        );
        let focused = self.focused.filter(|_| self.window_focused);
        let composing = self.ime_field().and_then(|n| doc.handle(n));
        let preedit = self
            .preedit
            .as_ref()
            .filter(|(h, _)| Some(*h) == composing)
            .cloned();
        let mut live = HashMap::new();
        let mut areas = field::area::Areas::new();
        for &node in &text_fields {
            let Some(h) = doc.handle(node) else {
                continue;
            };
            let Some(f) = self.fields.get_mut(&h) else {
                continue;
            };
            if doc
                .element(node)
                .is_some_and(|el| el.tag == "textarea" && !field::is_masked(el))
            {
                let mut area = f.area.take().unwrap_or_default();
                area.upstream = f.upstream;
                areas.insert(node, area);
            }
            live.insert(
                node,
                field::Live {
                    anchor: f.anchor,
                    caret: f.caret,
                    focused: focused == Some(h),
                    scroll: f.scroll,
                    preedit: preedit
                        .as_ref()
                        .filter(|(p, _)| *p == h)
                        .map(|(_, p)| p.clone()),
                    caret_dim: if focused == Some(h) { 1.0 - alpha } else { 0.0 },
                },
            );
        }
        let mut sample = |target: &crate::style::cascade::StyleResult| {
            if let Some(before) = &before_motion {
                self.motion.clone_from(before);
            }
            out = self
                .motion
                .update(doc, target, &self.stylist, self.now, self.drawing);
            let mut styles = if out.overrides.is_empty() {
                target.clone()
            } else {
                crate::motion::apply(doc, target, &out.overrides)
            };
            styles.hovered_thumb = hovered_thumb;
            styles
        };
        let next = crate::render_view_frame(
            self.frame.take(),
            &self.doc,
            &self.stylist,
            &mut base,
            &mut sample,
            styles,
            self.viewport,
            &mut self.measure,
            &mut offsets,
            &mut live,
            &mut areas,
            #[cfg(feature = "bench-metrics")]
            &mut self.render_metrics,
        )?;
        if base.serial() != initial_base_serial {
            let key = (
                self.doc.doc_id(),
                self.stylist.env,
                self.stylist.generation(),
            );
            self.base = Some((key, self.doc.revision(), base));
        }
        self.frame = Some(next);
        self.track_bars();
        self.plan_wake(&out.needs);
        self.frame_serial += 1;
        let doc = &self.doc;
        for (node, l) in live {
            if let Some(f) = doc.handle(node).and_then(|h| self.fields.get_mut(&h)) {
                f.scroll = l.scroll;
                f.area = areas.remove(&node);
            }
        }
        self.scroll = offsets
            .0
            .into_iter()
            .filter_map(|(n, o)| Some((doc.handle(n)?, o)))
            .collect();
        self.motion_idle = out.overrides.is_empty()
            && out.needs.is_empty()
            && self.motion.transition_count() == 0
            && self.motion.animation_count() == 0;
        self.last_frame_key = Some(self.frame_key(alpha));
        Ok(())
    }

    pub fn scrollers(&self) -> &[Scroller] {
        self.frame
            .as_ref()
            .map_or(&[][..], |f| f.layout.scrollers.as_slice())
    }

    fn scroller(&self, node: NodeId) -> Option<&Scroller> {
        self.scrollers().iter().find(|s| s.node == node)
    }

    pub fn scroll_offset(&self, node: NodeId) -> (f32, f32) {
        self.doc
            .handle(node)
            .and_then(|h| self.scroll.get(&h).copied())
            .unwrap_or((0.0, 0.0))
    }

    pub fn scroll_to(&mut self, node: NodeId, x: f32, y: f32) -> bool {
        self.scroll_position(node, x, y, false)
    }

    fn scroll_position(&mut self, node: NodeId, x: f32, y: f32, relative: bool) -> bool {
        let Some(sc) = self.scroller(node).copied() else {
            return false;
        };
        let Some(h) = self.doc.handle(node) else {
            return false;
        };
        self.glide = self.glide.filter(|glide| glide.node != h);
        let now = self.scroll.get(&h).copied().unwrap_or(sc.offset);
        let clamp = |v: f32, current: f32, max: f32, on: bool| {
            if !on {
                0.0
            } else if v.is_finite() {
                v.clamp(0.0, max)
            } else {
                current
            }
        };
        let mut next = (
            clamp(x, now.0, sc.max.0, sc.axes.0),
            clamp(
                if relative { now.1 + y } else { y },
                now.1,
                sc.max.1,
                sc.axes.1,
            ),
        );
        let virtual_list = self.doc.virtual_window(node).is_some();
        let mut moved = false;
        if virtual_list
            && sc.axes.1
            && (if relative { y != 0.0 } else { next.1 != now.1 })
            && let Some(lists) = &self.lists
        {
            let offset = lists
                .borrow_mut()
                .scroll(h, if relative { y } else { next.1 }, relative);
            if let Some(offset) = offset {
                next.1 = offset;
                moved = true;
            }
        }
        if !moved && next == now {
            return false;
        }
        self.scroll.insert(h, next);
        if virtual_list {
            if moved
                && let Some(focus) = self.focused().and_then(|n| self.row_focus(n))
                && focus.list == h
            {
                self.parked = Some(focus);
            }
            self.frame_revision = u64::MAX;
        }
        self.show_bars(node);
        true
    }

    fn show_bars(&mut self, node: NodeId) -> bool {
        let now = self.now;
        let Some(fade) = self.doc.handle(node).and_then(|h| self.bars.get_mut(&h)) else {
            return false;
        };
        let before = *fade;
        fade.show(now);
        *fade != before
    }

    fn track_bars(&mut self) {
        let Some(frame) = &self.frame else {
            self.bars.clear();
            return;
        };
        let mut seen = HashMap::new();
        for sc in &frame.layout.scrollers {
            let drawn = frame
                .styles
                .style(sc.node)
                .filter(|s| s.scrollbar_parts.is_none())
                .and_then(|s| sc.bars(s))
                .is_some_and(|bars| bars.track(true).is_some() || bars.track(false).is_some());
            if let (true, Some(h)) = (drawn, self.doc.handle(sc.node)) {
                let fade = self
                    .bars
                    .get(&h)
                    .copied()
                    .unwrap_or_else(|| BarFade::appeared(self.now));
                seen.insert(h, fade);
            }
        }
        self.bars = seen;
    }

    pub fn scroll_by(&mut self, node: NodeId, dx: f32, dy: f32) -> bool {
        if !dx.is_finite() || !dy.is_finite() {
            return false;
        }
        let now = self.scroll_offset(node);
        self.scroll_position(node, now.0 + dx, dy, true)
    }

    fn containers(&self, start: Option<NodeId>) -> Vec<NodeId> {
        let Some(frame) = &self.frame else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut at = start.filter(|n| self.doc.is_live(*n));
        while let Some(n) = at {
            if out.len() > self.doc.len() {
                break;
            }
            if !self.doc.in_modal(n) {
                break;
            }
            out.push(n);
            at = if frame.layout.get(n).is_some() {
                frame.layout.containing_block(n)
            } else {
                self.doc.parent(n)
            };
        }
        out
    }

    fn fixed(&self, node: NodeId) -> bool {
        self.frame
            .as_ref()
            .is_some_and(|f| f.layout.pinned(&f.styles, node))
    }

    pub fn begin_touch_pan(&mut self, x: f32, y: f32) -> bool {
        self.end_touch_pan();
        if self.frame_revision != self.doc.revision()
            || self
                .last_frame_key
                .as_ref()
                .is_none_or(|key| key.doc_id != self.doc.doc_id())
        {
            return false;
        }
        let Some(node) = self.hit_test(x, y) else {
            return false;
        };
        let Some(owner) = self
            .containers(Some(node))
            .into_iter()
            .find(|&n| self.scroller(n).is_some())
        else {
            return false;
        };
        let Some(handle) = self.doc.handle(owner) else {
            return false;
        };
        let mut pan = [true, true];
        for n in self.chain(Some(node)) {
            if let Some(s) = self.frame.as_ref().and_then(|f| f.styles.style(n)) {
                pan[0] &= s.touch_pan[0];
                pan[1] &= s.touch_pan[1];
            }
            if n == owner {
                break;
            }
        }
        if pan == [false, false] {
            return false;
        }
        self.pressed = None;
        self.touch_pan = Some((self.doc.doc_id(), handle, pan));
        true
    }

    pub fn touch_pan_by(&mut self, dx: f32, dy: f32) -> bool {
        let Some((id, h, pan)) = self.touch_pan else {
            return false;
        };
        let Some(n) = self.doc.resolve(h).filter(|_| id == self.doc.doc_id()) else {
            self.end_touch_pan();
            return false;
        };
        if self
            .last_frame_key
            .as_ref()
            .is_none_or(|k| k.doc_id != id || k.doc_revision != self.doc.revision())
            || !self.rendered(n)
        {
            return false;
        }
        self.scroll_chain(
            Some(n),
            if pan[0] { dx } else { 0. },
            if pan[1] { dy } else { 0. },
        )
    }

    pub fn end_touch_pan(&mut self) {
        if self.touch_pan.take().is_some() {
            self.clear_active();
        }
    }

    fn scroll_chain(&mut self, start: Option<NodeId>, dx: f32, dy: f32) -> bool {
        self.along_chain(start, dx, dy, |view, node, dx, dy| {
            view.scroll_by(node, dx, dy)
        })
    }

    fn along_chain(
        &mut self,
        start: Option<NodeId>,
        dx: f32,
        dy: f32,
        mut take: impl FnMut(&mut Self, NodeId, f32, f32) -> bool,
    ) -> bool {
        let mut chain = self.containers(start);
        if let Some(o) = self.doc.overlay() {
            if let Some(i) = chain.iter().position(|&n| n == o.root.id()) {
                chain.truncate(i + 1)
            } else {
                return false;
            }
        }
        if self.doc.overlay().is_none()
            && self.doc.modal().is_none()
            && let Some(root) = self.frame.as_ref().map(|f| f.layout.root)
            && !chain.contains(&root)
        {
            chain.push(root);
        }
        let (mut dx, mut dy) = (dx, dy);
        for n in chain {
            if self.scroller(n).is_none() {
                continue;
            }
            if take(self, n, dx, dy) {
                return true;
            }
            if let Some(s) = self.frame.as_ref().and_then(|f| f.styles.style(n)) {
                if !s.chain_x {
                    dx = 0.;
                }
                if !s.chain_y {
                    dy = 0.;
                }
                if dx == 0. && dy == 0. {
                    break;
                }
            }
        }
        false
    }

    pub(crate) fn bring_into_view(&mut self, node: NodeId) -> bool {
        if !self.rendered(node) && self.reachable(node) {
            let owner = match self.doc.text(node) {
                Some(_) => self.doc.parent(node).unwrap_or(node),
                None => node,
            };
            self.doc.set_state(owner, State::REVEAL, true);
            if let Err(e) = self.update() {
                eprintln!("lattice: layout failed: {}", e.0);
            }
            self.doc.set_state(owner, State::REVEAL, false);
        }
        self.scroll_into_view(node)
    }

    pub fn scroll_into_view(&mut self, node: NodeId) -> bool {
        self.reveal_control(node, crate::scroll::MIN_INTERSECT_FOR_REVEAL, f32::INFINITY)
    }

    pub(crate) fn reveal_column(&mut self, node: NodeId) -> bool {
        self.reveal_control(node, f32::INFINITY, 0.)
    }

    fn reveal_control(&mut self, node: NodeId, enough_x: f32, enough_y: f32) -> bool {
        let Some((mut rect, margin)) = self.frame.as_ref().and_then(|f| {
            let b = f.layout.get(node)?.border_box;
            let m = f.styles.style(node).map_or([0.0; 4], |s| s.scroll_margin);
            Some((b, m))
        }) else {
            return false;
        };
        rect = crate::layout::Rect {
            x: rect.x - margin[3],
            y: rect.y - margin[0],
            width: (rect.width + margin[1] + margin[3]).max(0.0),
            height: (rect.height + margin[0] + margin[2]).max(0.0),
        };
        let mut moved = false;
        let chain = self.containers(Some(node));
        let pinned = chain.iter().position(|n| self.fixed(*n));
        let reach = pinned.map_or(chain.len(), |i| i + 1);
        for pair in chain[..reach].windows(2) {
            let (child, n) = (pair[0], pair[1]);
            if let Some(frame) = &self.frame
                && frame.layout.transformed[child]
                && let (Some(b), Some(s)) = (frame.layout.get(child), frame.styles.style(child))
            {
                rect = s
                    .transform
                    .at(b.border_box, s.transform_origin)
                    .bounds(rect);
            }
            let Some(sc) = self.scroller(n).copied() else {
                continue;
            };
            let now = self.scroll_offset(n);
            let shown = (now.0 - sc.offset.0, now.1 - sc.offset.1);
            let r = crate::layout::Rect {
                x: rect.x - shown.0,
                y: rect.y - shown.1,
                ..rect
            };
            let pad = self
                .frame
                .as_ref()
                .and_then(|f| f.styles.style(n))
                .map_or([Default::default(); 4], |s| s.scroll_padding);
            let inset =
                |c: crate::style::computed::Corner, len: f32| c.px + c.percent / 100.0 * len;
            let (top, bottom) = (inset(pad[0], sc.port.height), inset(pad[2], sc.port.height));
            let (left, right) = (inset(pad[3], sc.port.width), inset(pad[1], sc.port.width));
            let dx = crate::scroll::reveal(
                (r.x, r.width),
                (sc.port.x + left, (sc.port.width - left - right).max(0.0)),
                enough_x,
            );
            let dy = crate::scroll::reveal(
                (r.y, r.height),
                (sc.port.y + top, (sc.port.height - top - bottom).max(0.0)),
                enough_y,
            );
            let snap = |at: f32, d: f32| if d == 0.0 { 0.0 } else { (at + d).round() - at };
            let (dx, dy) = (snap(now.0, dx), snap(now.1, dy));
            let before = self.scroll_offset(n);
            if self.scroll_by(n, dx, dy) {
                moved = true;
                let after = self.scroll_offset(n);
                rect.x -= after.0 - before.0;
                rect.y -= after.1 - before.1;
            }
        }
        moved
    }

    pub fn default_key(&mut self, key: &KeyEvent) -> bool {
        if !key.pressed || key.modifiers.alt || key.modifiers.ctrl {
            return false;
        }
        let focused = self.focused();
        if focused.is_some_and(|f| self.accepts_text(f)) {
            return false;
        }
        let root = self.frame.as_ref().map(|f| f.layout.root);
        if self.navigate_row(&key.key, false) {
            return true;
        }
        let mut candidates: Vec<NodeId> = self
            .containers(focused)
            .into_iter()
            .filter(|n| Some(*n) != root)
            .collect();
        let under = self.pointer.and_then(|(x, y)| self.hit_test(x, y));
        candidates.extend(
            self.containers(under)
                .into_iter()
                .filter(|n| Some(*n) != root),
        );
        candidates.extend(root.filter(|&n| self.doc.in_modal(n)));
        if let Some(o) = self.doc.overlay() {
            candidates.retain(|&n| crate::overlay::within(&self.doc, n, o.root.id()));
        }
        let far = f32::MAX / 4.0;
        let known = matches!(
            key.key,
            Key::Up
                | Key::Down
                | Key::Left
                | Key::Right
                | Key::PageUp
                | Key::PageDown
                | Key::Space
                | Key::Home
                | Key::End
        );
        if !known {
            return false;
        }
        for n in candidates {
            let Some(sc) = self.scroller(n).copied() else {
                continue;
            };
            let page = (sc.port.height * 0.875).max(LINE_PX);
            let (dx, dy) = match key.key {
                Key::Up => (0.0, -LINE_PX),
                Key::Down => (0.0, LINE_PX),
                Key::Left => (-LINE_PX, 0.0),
                Key::Right => (LINE_PX, 0.0),
                Key::PageUp => (0.0, -page),
                Key::Space if key.modifiers.shift => (0.0, -page),
                Key::PageDown | Key::Space => (0.0, page),
                Key::Home => (0.0, -far),
                _ => (0.0, far),
            };
            if self.scroll_by(n, dx, dy) {
                return true;
            }
        }
        false
    }

    fn hovered_thumb(&self) -> Option<(NodeId, bool)> {
        if !self.window_focused {
            return None;
        }
        if let Some(drag) = &self.drag {
            return Some((self.doc.resolve(drag.scroller)?, drag.vertical));
        }
        let (x, y) = self.pointer?;
        let BarHit::Thumb(d) = self.bar_at(x, y, false)? else {
            return None;
        };
        Some((self.doc.resolve(d.scroller)?, d.vertical))
    }

    fn thumb_hover_changed(&self) -> bool {
        self.frame
            .as_ref()
            .is_some_and(|f| f.styles.hovered_thumb != self.hovered_thumb())
    }

    fn bar_at(&self, x: f32, y: f32, pressing: bool) -> Option<BarHit> {
        let g = if pressing { THUMB_GRAB_PX } else { 0. };
        let frame = self.frame.as_ref()?;
        let top = frame.display_list.hit_test(x, y);
        let above = self.containers(top);
        let on_top = |n: NodeId| self.doc.in_modal(n) && above.contains(&n);
        for sc in frame.layout.scrollers.iter().rev() {
            let Some(style) = frame.styles.style(sc.node) else {
                continue;
            };
            let Some(bars) = sc.bars(style) else {
                continue;
            };
            let Some(inv) = frame.layout.matrix(sc.node).inverse() else {
                continue;
            };
            let (x, y) = inv.point(x, y);
            if !on_top(sc.node) {
                continue;
            }
            for vertical in [true, false] {
                let Some(track) = bars.track(vertical) else {
                    continue;
                };
                let (at, page, midpoint) = if vertical {
                    (y, sc.port.height, track.y + track.height / 2.)
                } else {
                    (x, sc.port.width, track.x + track.width / 2.)
                };
                let mut start = midpoint;
                if let Some(t) = bars.thumb(vertical) {
                    start = if vertical { t.y } else { t.x };
                    if t.contains(x, y)
                        || (style.scrollbar_parts.is_none()
                            && x >= t.x - g
                            && x < t.x + t.width + g
                            && y >= t.y - g
                            && y < t.y + t.height + g)
                    {
                        if pressing && !bars.draggable {
                            if !bars.track_visible {
                                continue;
                            }
                            return Some(BarHit::Track);
                        }
                        return Some(BarHit::Thumb(Drag {
                            scroller: self.doc.handle(sc.node)?,
                            vertical,
                            grab: at - start,
                        }));
                    }
                }
                if bars.track_visible
                    && sc.displayed_alpha(style, frame.styles.hovered_thumb) > 0.
                    && track.contains(x, y)
                {
                    let delta = page * if at < start { -0.875 } else { 0.875 };
                    let (dx, dy) = if vertical { (0., delta) } else { (delta, 0.) };
                    return Some(BarHit::Page {
                        node: sc.node,
                        dx,
                        dy,
                    });
                }
            }
        }
        None
    }

    fn drag_to(&mut self, x: f32, y: f32) -> bool {
        let Some(d) = &self.drag else {
            return false;
        };
        let (h, vertical, grab) = (d.scroller, d.vertical, d.grab);
        let Some(node) = self.doc.resolve(h) else {
            self.drag = None;
            return false;
        };
        let Some(sc) = self.scroller(node).copied() else {
            self.drag = None;
            return false;
        };
        let Some(bars) = self
            .frame
            .as_ref()
            .and_then(|f| f.styles.style(node))
            .and_then(|s| sc.bars(s))
        else {
            self.drag = None;
            return false;
        };
        let Some(inv) = self
            .frame
            .as_ref()
            .and_then(|f| f.layout.matrix(node).inverse())
        else {
            return false;
        };
        let (x, y) = inv.point(x, y);
        let at = if vertical { y } else { x } - grab;
        let Some(v) = bars.offset_for_thumb(vertical, at) else {
            self.drag = None;
            return false;
        };
        let now = self.scroll_offset(node);
        if vertical {
            self.scroll_to(node, now.0, v)
        } else {
            self.scroll_to(node, v, now.1)
        }
    }

    pub fn prepare(&mut self, surface: SurfaceInfo) -> PreparedFrame<'_> {
        #[cfg(feature = "bench-metrics")]
        {
            self.take_render_metrics();
        }
        self.advance_glide();
        self.drawing = true;
        let updated = self.update();
        self.drawing = false;
        if let Err(e) = updated {
            self.frame = None;
            self.prepared = None;
            self.reset_inputs();
            eprintln!("lattice: layout failed: {}", e.0);
        }
        let Some(frame) = &mut self.frame else {
            return PreparedFrame::Empty;
        };
        frame.display_list.forgotten = self.forgotten;
        let key = SurfaceKey::of(surface);
        let frame = self.frame.as_ref().expect("frame present");
        if self.prepared == Some((self.frame_serial, key)) {
            return PreparedFrame::Unchanged {
                display_list: &frame.display_list,
                frame_serial: self.frame_serial,
            };
        }
        self.prepared = Some((self.frame_serial, key));
        let frame = self.frame.as_ref().expect("frame present");
        PreparedFrame::Ready {
            display_list: &frame.display_list,
            frame_serial: self.frame_serial,
            surface,
        }
    }

    pub fn draw(&mut self, canvas: &mut Canvas) -> Vec<PixelRect> {
        #[cfg(feature = "bench-metrics")]
        let draw_started = Instant::now();
        canvas.glyphs.forget_moved(self.forgotten);
        let surface = canvas.surface_info();
        let frame_serial = match self.prepare(surface) {
            PreparedFrame::Empty => {
                #[cfg(feature = "bench-metrics")]
                {
                    let render_metrics = self.take_render_metrics();
                    self.last_draw = crate::metrics::DrawMetrics {
                        total: draw_started.elapsed(),
                        render: render_metrics,
                        ..Default::default()
                    };
                }
                return Vec::new();
            }
            PreparedFrame::Unchanged { frame_serial, .. }
            | PreparedFrame::Ready { frame_serial, .. } => frame_serial,
        };
        #[cfg(feature = "bench-metrics")]
        let render_metrics = self.take_render_metrics();
        if self.drawn_serial == Some((frame_serial, canvas.stamp())) {
            #[cfg(feature = "bench-metrics")]
            {
                self.last_draw = crate::metrics::DrawMetrics {
                    total: draw_started.elapsed(),
                    render: render_metrics,
                    ..Default::default()
                };
            }
            return Vec::new();
        }
        let Some(frame) = &self.frame else {
            return Vec::new();
        };
        #[cfg(feature = "bench-metrics")]
        let damage_started = Instant::now();
        let area = crate::damage::area_of(surface);
        let summary = summarize(&frame.display_list, surface, &mut canvas.ink_metrics());
        let damage = match &self.drawn {
            Some((old, stamp)) if *stamp == canvas.stamp() => diff(old, &summary, area),
            _ => Damage::Full,
        };
        let areas: Vec<PixelRect> = match damage {
            Damage::Full => vec![canvas.full()],
            Damage::Rects(rects) => rects
                .into_iter()
                .filter_map(|r| canvas.to_pixels(r))
                .collect(),
        };
        #[cfg(feature = "bench-metrics")]
        let damage_time = damage_started.elapsed();
        #[cfg(feature = "bench-metrics")]
        let raster_started = Instant::now();
        if !areas.is_empty() {
            canvas.redraw(&frame.display_list, &areas);
        }
        #[cfg(feature = "bench-metrics")]
        let raster_time = raster_started.elapsed();
        self.drawn = Some((summary, canvas.stamp()));
        self.drawn_serial = Some((frame_serial, canvas.stamp()));
        #[cfg(feature = "bench-metrics")]
        {
            let damage_pixels = areas.iter().map(|a| a.width * a.height).sum();
            self.last_draw = crate::metrics::DrawMetrics {
                total: draw_started.elapsed(),
                render: render_metrics,
                damage: damage_time,
                raster: raster_time,
                damage_areas: areas.len(),
                damage_pixels,
            };
        }
        areas
    }

    fn chain(&self, node: Option<NodeId>) -> Vec<NodeId> {
        let Some(n) = node.filter(|n| self.doc.is_live(*n)) else {
            return Vec::new();
        };
        std::iter::once(n).chain(self.doc.ancestors(n)).collect()
    }

    fn set_hover(&mut self, node: Option<NodeId>) -> bool {
        let chain: Vec<NodeRef> = self
            .chain(node)
            .into_iter()
            .filter_map(|n| self.doc.handle(n))
            .collect();
        if chain == self.hovered {
            return false;
        }
        let shared = self
            .hovered
            .iter()
            .rev()
            .zip(chain.iter().rev())
            .take_while(|(old, new)| old == new)
            .count();
        for &h in &self.hovered[..self.hovered.len() - shared] {
            if let Some(n) = self.doc.resolve(h) {
                self.doc.set_state(n, State::HOVER, false);
            }
        }
        for h in &chain[..chain.len() - shared] {
            self.doc.set_state(h.id(), State::HOVER, true);
        }
        self.hovered = chain;
        true
    }

    fn set_active(&mut self, node: Option<NodeId>) {
        self.clear_active();
        for n in self.chain(node) {
            self.doc.set_state(n, State::ACTIVE, true);
            if let Some(h) = self.doc.handle(n) {
                self.active.push(h);
            }
        }
    }

    pub(crate) fn cancel_press(&mut self) {
        self.cancel_gesture();
        self.pressed = None;
        self.clear_active();
    }

    fn clear_active(&mut self) {
        for h in std::mem::take(&mut self.active) {
            if let Some(n) = self.doc.resolve(h) {
                self.doc.set_state(n, State::ACTIVE, false);
            }
        }
    }

    fn activates(&self, node: NodeId, key: &Key) -> bool {
        let Some(el) = self.doc.element(node) else {
            return false;
        };
        let kind = el
            .get_attr("type")
            .map(|t| t.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let role = el
            .get_attr("role")
            .map(|r| r.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let space = matches!(key, Key::Space);
        match el.tag.as_str() {
            "button" | "summary" => return true,
            "a" if !space && el.get_attr("href").is_some() => return true,
            "input" => {
                return match kind.as_str() {
                    "submit" | "button" | "reset" | "image" => true,
                    "checkbox" | "radio" => space,
                    _ => false,
                };
            }
            _ => {}
        }
        match role.as_str() {
            "button" | "tab" | "menuitem" | "menuitemcheckbox" | "menuitemradio" | "option" => true,
            "link" => !space,
            "checkbox" | "radio" | "switch" => space,
            _ => false,
        }
    }

    fn disabled(&self, node: NodeId) -> bool {
        self.doc.is_disabled(node) && self.doc.element(node).is_some_and(|e| e.tag != "fieldset")
    }

    fn inert(&self, node: Option<NodeId>) -> bool {
        node.is_some_and(|n| !self.doc.in_modal(n))
            || self.chain(node).into_iter().any(|n| self.disabled(n))
    }

    fn tab_index(&self, node: NodeId) -> Option<i32> {
        self.doc
            .element(node)
            .and_then(|el| el.get_attr("tabindex"))
            .and_then(html_integer)
    }

    pub fn focusable(&self, node: NodeId) -> bool {
        if !self.doc.is_live(node) || self.inert(Some(node)) {
            return false;
        }
        let Some(el) = self.doc.element(node) else {
            return false;
        };
        if self
            .frame
            .as_ref()
            .and_then(|f| f.styles.style(node))
            .is_some_and(|s| !s.visible)
        {
            return false;
        }
        if el.tag == "input"
            && el
                .get_attr("type")
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("hidden"))
        {
            return false;
        }
        if self.tab_index(node).is_some() || self.editable(node) {
            return true;
        }
        match el.tag.as_str() {
            "button" | "input" | "select" | "textarea" => true,
            "a" => el.get_attr("href").is_some(),
            "summary" => self.disclosure(node),
            _ => false,
        }
    }

    pub(crate) fn disclosure(&self, node: NodeId) -> bool {
        let Some(parent) = self.doc.parent(node) else {
            return false;
        };
        self.doc.element(parent).is_some_and(|e| e.tag == "details")
            && self
                .doc
                .children(parent)
                .iter()
                .find(|c| self.doc.element(**c).is_some_and(|e| e.tag == "summary"))
                == Some(&node)
    }

    fn takes_typing(&self, node: NodeId) -> bool {
        self.editable(node)
            || self
                .doc
                .element(node)
                .is_some_and(|el| field::is_text_field(el) || el.tag == "textarea")
    }

    fn editable(&self, node: NodeId) -> bool {
        self.doc
            .element(node)
            .and_then(|el| el.get_attr("contenteditable"))
            .is_some_and(|v| {
                matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "" | "true" | "plaintext-only"
                )
            })
    }

    fn rendered(&self, node: NodeId) -> bool {
        if let Some((root, None)) = self.frame.as_ref().and_then(|f| f.layout.overlay)
            && crate::overlay::within(&self.doc, node, root)
        {
            return false;
        }
        self.frame
            .as_ref()
            .is_some_and(|f| f.layout.get(node).is_some())
    }

    pub(crate) fn placed_box(&self, node: NodeId) -> Option<(NodeId, crate::layout::Rect)> {
        let f = self.frame.as_ref()?;
        if let Some(b) = f.layout.get(node) {
            let owner = match self.doc.text(node) {
                Some(_) => self.doc.parent(node).unwrap_or(node),
                None => node,
            };
            return Some((owner, b.border_box));
        }
        if !self.skipped_until_relevant(node) {
            return None;
        }
        let mut at = self.doc.parent(node);
        while let Some(a) = at {
            if f.layout.skipped.contains_key(&a) {
                return f.layout.get(a).map(|b| (a, b.border_box));
            }
            at = self.doc.parent(a);
        }
        None
    }

    pub(crate) fn reachable(&self, node: NodeId) -> bool {
        self.rendered(node) || self.skipped_until_relevant(node)
    }

    fn skipped_until_relevant(&self, node: NodeId) -> bool {
        use crate::style::computed::{BoxDisplay, ContentVisibility};
        let Some(f) = &self.frame else {
            return false;
        };
        let shown = |n: NodeId| {
            f.styles
                .style(n)
                .is_some_and(|s| s.display != BoxDisplay::None)
        };
        if !shown(node) {
            return false;
        }
        let mut at = self.doc.parent(node);
        while let Some(a) = at {
            if f.layout.skipped.contains_key(&a) {
                return f
                    .styles
                    .style(a)
                    .is_some_and(|s| s.content_visibility == ContentVisibility::Auto)
                    && self.reachable(a);
            }
            if !shown(a) {
                return false;
            }
            at = self.doc.parent(a);
        }
        false
    }

    fn row_focus(&self, node: NodeId) -> Option<RowFocus> {
        if !self.doc.has_windows() {
            return None;
        }
        let mut path = Vec::new();
        let mut child = node;
        for parent in self.doc.ancestors(node) {
            let position = self.doc.children(parent).iter().position(|&n| n == child)?;
            if let Some(window) = self.doc.virtual_window(parent) {
                return Some(RowFocus {
                    list: self.doc.handle(parent)?,
                    key: *window.keys.get(position)?,
                    index: window.range.start + position,
                    path,
                });
            }
            let el = self.doc.element(child)?;
            path.push(FocusChild {
                tag: el.tag.clone(),
                id: el.id.clone(),
                key: self
                    .lists
                    .as_ref()?
                    .borrow()
                    .child_key(&self.doc, child)
                    .map(str::to_owned),
            });
            child = parent;
        }
        None
    }

    pub fn focus(&mut self, node: Option<NodeId>, visible: bool) -> bool {
        if node.is_some_and(|n| !self.doc.in_modal(n)) {
            return false;
        }
        self.parked = None;
        let node = node.filter(|n| self.doc.is_live(*n) && self.focusable(*n));
        let current = self.focused();
        if node == current && (node.is_some() || self.focused.is_none()) {
            if let Some(n) = node {
                self.doc.set_state(n, State::FOCUS_VISIBLE, visible);
            }
            return false;
        }
        self.focused = None;
        self.preedit = None;
        if let Some(old) = current {
            if let Some(f) = self.doc.handle(old).and_then(|h| self.fields.get_mut(&h)) {
                f.boundary();
            }
            self.doc.set_state(old, State::FOCUS, false);
            self.doc.set_state(old, State::FOCUS_VISIBLE, false);
        }
        if let Some(n) = node {
            self.doc.set_state(n, State::FOCUS, true);
            self.doc.set_state(n, State::FOCUS_VISIBLE, visible);
        }
        self.focused = node.and_then(|n| self.doc.handle(n));
        if self.pending_paste != self.focused {
            self.pending_paste = None;
        }
        true
    }

    fn tab_order(&self) -> Vec<NodeId> {
        let mut order = self.focus_order();
        self.group_tab_stops(&mut order);
        order
    }

    fn focus_order(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![self.doc.modal().map_or(self.doc.root(), |m| m.root.id())];
        while let Some(n) = stack.pop() {
            if self.focusable(n) && self.reachable(n) && self.tab_index(n).unwrap_or(0) >= 0 {
                out.push(n);
            }
            stack.extend(self.doc.children(n).iter().rev().copied());
        }
        let (mut first, rest): (Vec<NodeId>, Vec<NodeId>) = out
            .into_iter()
            .partition(|n| self.tab_index(*n).unwrap_or(0) > 0);
        first.sort_by_key(|n| self.tab_index(*n).unwrap_or(0));
        first.extend(rest);
        first
    }

    fn navigate_row(&mut self, key: &Key, back: bool) -> bool {
        let focused = self.focused();
        let current = focused.and_then(|n| self.row_focus(n));
        let Some(row) = current.as_ref().or(self.parked.as_ref()) else {
            return false;
        };
        let Some(list) = self.doc.resolve(row.list) else {
            return false;
        };
        let Some(window) = self.doc.virtual_window(list) else {
            return false;
        };
        let index = row.index;
        let reverse = back || *key == Key::Up;
        let target = match key {
            Key::Home => 0,
            Key::End => window.count.saturating_sub(1),
            Key::Up | Key::Down | Key::Tab => {
                if reverse && index == 0 {
                    return false;
                }
                if reverse { index - 1 } else { index + 1 }
            }
            _ => return false,
        };
        if target >= window.count {
            return false;
        }
        if *key == Key::Tab
            && let Some(n) = focused
        {
            let order = self.tab_order();
            if let Some(at) = order.iter().position(|&id| id == n) {
                let next = if back {
                    at.checked_sub(1)
                } else {
                    Some(at + 1)
                };
                let next = next.and_then(|i| order.get(i)).copied();
                if self.tab_index(n).unwrap_or(0) > 0
                    || next.and_then(|id| self.tab_index(id)).unwrap_or(0) > 0
                    || next
                        .and_then(|id| self.row_focus(id))
                        .is_some_and(|other| other.list == row.list && other.index == index)
                {
                    return false;
                }
            }
        }
        if !self.scroll_to_index(list, target) {
            return false;
        }
        let Some(w) = self.doc.virtual_window(list) else {
            return false;
        };
        let Some(&node) = self.doc.children(list).get(target - w.range.start) else {
            return false;
        };
        let mut candidates = self.doc.descendants(node).into_iter().filter(|&n| {
            self.focusable(n) && self.reachable(n) && self.tab_index(n).unwrap_or(0) >= 0
        });
        let target = if reverse {
            candidates.next_back()
        } else {
            candidates.next()
        };
        target.is_some_and(|n| self.focus(Some(n), true))
    }

    pub(crate) fn move_focus(&mut self, back: bool) -> bool {
        if self.navigate_row(&Key::Tab, back) {
            return true;
        }
        let order = self.tab_order();
        if order.is_empty() {
            return false;
        }
        let focused = self.focused();
        let at = focused.and_then(|f| order.iter().position(|n| *n == f));
        let tree = self.tree_order();
        let rank = |n: NodeId| tree.get(n).copied().unwrap_or(usize::MAX);
        let from = focused.map(rank);
        let next = match (at, back) {
            (None, false) => from
                .and_then(|f| order.iter().position(|n| rank(*n) > f))
                .unwrap_or(0),
            (None, true) => from
                .and_then(|f| order.iter().rposition(|n| rank(*n) < f))
                .unwrap_or(order.len() - 1),
            (Some(i), false) => (i + 1) % order.len(),
            (Some(i), true) => (i + order.len() - 1) % order.len(),
        };
        self.focus(Some(order[next]), true);
        true
    }

    fn tree_order(&self) -> Vec<usize> {
        let mut rank = vec![usize::MAX; self.doc.len()];
        let mut stack = vec![self.doc.root()];
        let mut i = 0;
        while let Some(n) = stack.pop() {
            rank[n] = i;
            i += 1;
            stack.extend(self.doc.children(n).iter().rev().copied());
        }
        rank
    }

    fn resize_at(&self, x: f32, y: f32) -> Option<ResizeDrag> {
        let f = self.frame.as_ref()?;
        let n = self.hit_test(x, y)?;
        let s = f.styles.style(n)?;
        if !s.resize_vertical || self.doc.is_disabled(n) {
            return None;
        }
        let b = f.layout.get(n)?;
        let inverse = f.layout.matrix(n).inverse()?;
        let (x, y) = inverse.point(x, y);
        if !b.resize_grip()?.contains(x, y) {
            return None;
        }
        let height = if s.layout.box_sizing == taffy::BoxSizing::BorderBox {
            b.border_box.height
        } else {
            b.content_box().height
        };
        Some(ResizeDrag {
            document: self.doc.doc_id(),
            owner: self.doc.handle(n)?,
            inverse,
            offset: height - y,
        })
    }

    fn cursor_at(&self, node: Option<NodeId>) -> Cursor {
        node.and_then(|n| self.frame.as_ref()?.styles.style(n))
            .map_or(Cursor::Default, |s| Cursor::from_css(&s.cursor))
    }

    pub fn handle(&mut self, event: &Event, actions: &mut Vec<Action>) -> Reply {
        self.prune();
        let passed = match *event {
            Event::PointerPassed { x, y } => Some((x, y)),
            _ => None,
        };
        if passed.is_some() && !self.press_pending() {
            return Reply::default();
        }
        if event.interrupts_paste() {
            self.pending_paste = None;
        }
        if matches!(
            event,
            Event::PointerButton { pressed: true, .. } | Event::TouchDown { .. }
        ) {
            self.glide = None;
        }
        if (self.frame.is_none()
            || self.frame_revision != self.doc.revision()
            || self
                .last_frame_key
                .as_ref()
                .is_none_or(|k| k.doc_id != self.doc.doc_id() || k.env != self.stylist.env))
            && needs_fresh_frame(event)
            && let Err(e) = self.update()
        {
            self.frame = None;
            self.reset_inputs();
            eprintln!("lattice: layout failed: {}", e.0);
            return Reply::default();
        }
        actions.append(&mut self.queued);
        let mut reply = Reply::default();
        if let Some((x, y)) = passed {
            reply.redraw = self.pass_over(x, y);
            return reply;
        }
        if self.overlay_event(event, actions) || self.gesture(event, actions) {
            reply.redraw = true;
            return reply;
        }
        match event {
            Event::Resized {
                width,
                height,
                scale,
            } => {
                if scale.is_finite() && *scale > 0.0 {
                    self.scale = *scale;
                }
                self.cancel_press();
                self.viewport = (*width, *height);
                self.stylist.env.width = *width;
                self.stylist.env.height = *height;
                reply.redraw = true;
            }
            Event::PointerMoved { x, y } if let Some(drag) = self.resizing => {
                self.pointer = Some((*x, *y));
                if self.doc.doc_id() == drag.document
                    && let Some(n) = self.doc.resolve(drag.owner)
                    && let Some(f) = &self.frame
                    && f.styles.style(n).is_some_and(|s| s.resize_vertical)
                    && f.layout.get(n).is_some()
                    && !self.doc.is_disabled(n)
                {
                    let height = drag.inverse.point(*x, *y).1 + drag.offset;
                    if height.is_finite() {
                        self.doc
                            .resize_height(n, height.clamp(0., crate::style::value::MAX_PX));
                        reply.redraw = true;
                    }
                } else {
                    self.resizing = None;
                }
            }
            Event::PointerButton {
                button: Button::Left,
                pressed: false,
            } if self.resizing.take().is_some() => {
                reply.redraw = true;
            }
            Event::PointerButton {
                button: Button::Left,
                pressed: true,
            } if let Some(start) = self.pointer.and_then(|(x, y)| self.resize_at(x, y)) => {
                self.resizing = Some(start);
                reply.redraw = true;
            }
            Event::PointerMoved { x, y } if self.drag.is_some() => {
                self.pointer = Some((*x, *y));
                reply.redraw = self.drag_to(*x, *y);
                reply.cursor = Some(Cursor::Default);
            }
            Event::PointerMoved { x, y } => {
                self.pointer = Some((*x, *y));
                let selected = self.drag_field(*x, *y);
                let hit = self.hit_test(*x, *y);
                let mut shown = false;
                for n in self.containers(hit) {
                    shown |= self.show_bars(n);
                }
                reply.redraw =
                    self.set_hover(hit) || selected || shown || self.thumb_hover_changed();
                reply.cursor = Some(self.cursor_at(hit));
            }
            Event::PointerLeft => {
                self.cancel_press();
                self.pointer = None;
                self.drag = None;
                self.resizing = None;
                self.selecting = None;
                reply.redraw = self.set_hover(None) || self.thumb_hover_changed();
            }
            Event::PointerButton {
                button: Button::Left,
                pressed: true,
            } if let Some(hit) = self.pointer.and_then(|(x, y)| self.bar_at(x, y, true)) => {
                reply.redraw = self.press_bar(hit);
            }
            Event::PointerButton {
                button: Button::Left,
                pressed: false,
            } if self.drag.is_some() => {
                self.drag = None;
                reply.redraw = true;
            }
            Event::Scroll { dx, dy } | Event::Wheel { dx, dy } => {
                let start = self.pointer.and_then(|(x, y)| self.hit_test(x, y));
                let scrolled = start
                    .filter(|&n| !self.inert(Some(n)))
                    .and_then(|n| self.doc.handle(n))
                    .and_then(|h| self.fields.get_mut(&h))
                    .and_then(|f| f.area.as_mut())
                    .is_some_and(|a| a.scroll(*dy));
                reply.redraw = scrolled
                    || if matches!(event, Event::Wheel { .. }) {
                        self.wheel(start, *dx, *dy)
                    } else {
                        self.scroll_chain(start, *dx, *dy)
                    };
                if reply.redraw {
                    self.cancel_press();
                }
            }
            Event::PointerButton {
                button: Button::Left,
                pressed: true,
            } => {
                let hit = self
                    .pointer
                    .and_then(|(x, y)| self.hit_test(x, y))
                    .filter(|h| !self.inert(Some(*h)));
                self.pressed = hit
                    .filter(|&n| {
                        !self
                            .doc
                            .element(n)
                            .is_some_and(|el| crate::control::input(el, "range"))
                    })
                    .and_then(|h| self.doc.handle(h));
                self.gestures.label = hit
                    .and_then(|n| self.label_target(n))
                    .and_then(|n| self.doc.handle(n));
                self.set_active(hit);
                let target =
                    hit.and_then(|h| self.chain(Some(h)).into_iter().find(|n| self.focusable(*n)));
                let typed = target.is_some_and(|t| self.takes_typing(t));
                if self.focus(target, typed) {
                    actions.push(Action::FocusChanged(self.focused()));
                }
                if let Some(t) = target.filter(|t| self.focused() == Some(*t)) {
                    if let Some((x, y)) = self.pointer
                        && let Some(drag) = self.range_drag(t, x, y)
                    {
                        self.gestures.range = Some(drag);
                        self.track_range(drag, x, y, true, actions);
                    } else {
                        if let Some((x, y)) = self.pointer {
                            self.press_field(t, x, y);
                        }
                    }
                }
                reply.redraw = true;
            }
            Event::PointerButton {
                button: Button::Left,
                pressed: false,
            } => {
                let hit = self.pointer.and_then(|(x, y)| self.hit_test(x, y));
                self.selecting = None;
                self.clear_active();
                let label = self.gestures.label.take();
                if let Some(p) = self.pressed.take().and_then(|p| self.doc.resolve(p)) {
                    let released = self.chain(hit);
                    if let Some(target) = self
                        .chain(Some(p))
                        .into_iter()
                        .find(|n| released.contains(n))
                        && !self.inert(Some(target))
                    {
                        self.click_control(target, label, actions);
                    }
                }
                reply.redraw = true;
            }
            Event::Modifiers(m) => self.modifiers = *m,
            Event::Key(key) if key.pressed && key.key == Key::Enter && self.preedit.is_some() => {}
            Event::Key(key) if key.pressed && self.control_key(key, actions) => {
                reply.redraw = true;
            }
            Event::Key(key) if key.pressed => {
                let moved = key.key == Key::Tab
                    && !key.modifiers.ctrl
                    && !key.modifiers.alt
                    && self.move_focus(key.modifiers.shift);
                if moved {
                    if let Some(f) = self.focused() {
                        self.bring_into_view(f);
                        if let Some(field) = self.field_at(f) {
                            let end = field.value().len();
                            field.select(0, end);
                        }
                    }
                    actions.push(Action::FocusChanged(self.focused()));
                } else if matches!(key.key, Key::Enter | Key::Space)
                    && !key.modifiers.ctrl
                    && !key.modifiers.alt
                    && let Some(f) = self.focused()
                    && self.activates(f, &key.key)
                    && !self.inert(Some(f))
                {
                    if !key.repeat {
                        actions.push(Action::Click(f));
                    }
                } else {
                    actions.push(Action::Key {
                        target: self.focused(),
                        event: key.clone(),
                    });
                }
                reply.redraw = true;
            }
            Event::Focus(focused) => {
                self.window_focused = *focused;
                self.end_touch_pan();
                if !focused {
                    self.preedit = None;
                    if let Some(f) = self.focused.and_then(|h| self.fields.get_mut(&h)) {
                        f.boundary();
                    }
                }
                self.modifiers = Modifiers::default();
                self.drag = None;
                self.resizing = None;
                self.selecting = None;
                self.cancel_press();
                reply.redraw = true;
            }
            Event::Settings(settings) => reply.redraw = self.set_settings(*settings),
            Event::CloseRequested => actions.push(Action::CloseRequested),
            Event::Pasted(text) => reply.redraw = self.paste(text, actions),
            Event::Access(request) => reply.redraw = self.access_action(request, actions),
            Event::Ime(event) => reply.redraw = self.ime_event(event, actions),
            _ => {}
        }
        reply
    }

    fn field_rules(&self, node: NodeId) -> Option<Rules> {
        let el = self
            .doc
            .element(node)
            .filter(|el| field::is_text_field(el))?;
        Some(Rules {
            multiline: el.tag == "textarea" && !field::is_masked(el),
            masked: field::is_masked(el),
            read_only: el.get_attr("readonly").is_some(),
            max_units: el
                .get_attr("maxlength")
                .and_then(html_integer)
                .and_then(|n| usize::try_from(n).ok()),
        })
    }

    fn field_at(&mut self, node: NodeId) -> Option<&mut Field> {
        let el = self
            .doc
            .element(node)
            .filter(|el| field::is_text_field(el))?;
        let history = if self.doc.state(node).contains(State::EDIT_HISTORY)
            && !is_secret(el)
            && !self.chain(Some(node)).into_iter().any(|n| self.disabled(n))
        {
            self.field_rules(node).filter(|r| !r.read_only)
        } else {
            None
        };
        let value = field::value_of(el);
        let f = self
            .fields
            .entry(self.doc.handle(node)?)
            .or_insert_with(|| Field::new(value));
        f.sync_controlled(value, history);
        Some(f)
    }

    pub fn field_count(&self) -> usize {
        self.fields.len()
    }

    pub fn field(&self, node: NodeId) -> Option<&Field> {
        self.doc.handle(node).and_then(|h| self.fields.get(&h))
    }

    pub fn edit_key(&mut self, key: &KeyEvent, actions: &mut Vec<Action>) -> bool {
        if !key.pressed {
            return false;
        }
        let Some(node) = self.focused().filter(|f| !self.inert(Some(*f))) else {
            return false;
        };
        if self.doc.element(node).is_some_and(field::is_text_field) {
            self.pend_blink();
        }
        if let Some(clip) = clipboard_key(key) {
            return self.clipboard_key(node, clip, actions, None);
        }
        let Some(rules) = self.field_rules(node) else {
            return false;
        };
        let m = key.modifiers;
        if m.ctrl
            && !m.alt
            && !m.logo
            && let Key::Char(c) = key.key
            && (c.eq_ignore_ascii_case(&'z') || (!m.shift && c.eq_ignore_ascii_case(&'y')))
            && self.doc.state(node).contains(State::EDIT_HISTORY)
        {
            let redo = m.shift || c.eq_ignore_ascii_case(&'y');
            if self.preedit.is_none()
                && let Some(value) = self.field_at(node).and_then(|f| f.replay(redo))
            {
                actions.push(Action::Input {
                    target: node,
                    value,
                });
            }
            return true;
        }
        if rules.multiline
            && !m.ctrl
            && !m.alt
            && !m.logo
            && matches!(
                key.key,
                Key::Up | Key::Down | Key::Home | Key::End | Key::PageUp | Key::PageDown
            )
        {
            if self.preedit.is_none() {
                self.move_in_area(node, key);
            }
            return true;
        }
        let edit = if rules.multiline
            && key.key == Key::Enter
            && !key.modifiers.ctrl
            && !key.modifiers.alt
            && !key.modifiers.logo
        {
            Some(Edit::Insert(Secret::from("\n")))
        } else {
            field_edit(key)
        };
        let Some(edit) = edit else {
            return false;
        };
        let now = self.now;
        let Some(f) = self.field_at(node) else {
            return false;
        };
        if let Some(value) = f.keyboard(&edit, rules, now) {
            actions.push(Action::Input {
                target: node,
                value,
            });
        }
        true
    }

    pub fn take_clipboard(&mut self) -> Vec<ClipboardRequest> {
        std::mem::take(&mut self.clipboard)
    }

    pub(crate) fn cut_selection(
        &mut self,
        write: &mut dyn FnMut(&Secret) -> bool,
        actions: &mut Vec<Action>,
    ) {
        if self.preedit.is_none()
            && let Some(node) = self.focused().filter(|n| !self.inert(Some(*n)))
        {
            self.clipboard_key(node, Clip::Cut, actions, Some(write));
            if !actions.is_empty() {
                self.pend_blink();
            }
        }
    }

    fn clipboard_key(
        &mut self,
        node: NodeId,
        clip: Clip,
        actions: &mut Vec<Action>,
        write: Option<&mut dyn FnMut(&Secret) -> bool>,
    ) -> bool {
        let Some(rules) = self.field_rules(node) else {
            return false;
        };
        if clip == Clip::Paste {
            if !rules.read_only
                && let Some(field) = self.field_at(node)
            {
                field.request_paste();
                self.pending_paste = self.doc.handle(node);
                self.clipboard.push(ClipboardRequest::Paste);
            }
            return true;
        }
        if self.doc.element(node).is_some_and(is_secret) {
            return true;
        }
        let Some(f) = self.field_at(node) else {
            return true;
        };
        let (start, end) = f.selection();
        if start == end {
            return true;
        }
        let text = Secret::from(&f.value()[start..end]);
        let queued = if let Some(write) = write {
            if !write(&text) {
                return true;
            }
            None
        } else {
            Some(ClipboardRequest::Copy {
                text,
                sensitive: false,
                clear_after: None,
            })
        };
        let cut = (clip == Clip::Cut)
            .then(|| f.apply(&Edit::Delete { word: false }, rules))
            .flatten();
        self.clipboard.extend(queued);
        if let Some(value) = cut {
            actions.push(Action::Input {
                target: node,
                value,
            });
        }
        true
    }

    fn paste(&mut self, text: &Secret, actions: &mut Vec<Action>) -> bool {
        let Some(node) = self
            .pending_paste
            .take()
            .filter(|h| Some(*h) == self.focused)
            .and_then(|h| self.doc.resolve(h))
        else {
            return false;
        };
        let Some(rules) = self.field_rules(node) else {
            return false;
        };
        let Some(f) = self.field_at(node) else {
            return false;
        };
        let Some(value) = f.paste(text, rules) else {
            return false;
        };
        actions.push(Action::Input {
            target: node,
            value,
        });
        self.pend_blink();
        true
    }

    fn move_in_area(&mut self, node: NodeId, key: &KeyEvent) -> Option<()> {
        self.field_at(node)?;
        let style = self.frame.as_ref()?.styles.style(node)?;
        let f = self.fields.get_mut(&self.doc.handle(node)?)?;
        let area = f.area.as_ref()?;
        let active = area.index(f.caret, f.upstream);
        let row = area.rows.get(active)?;
        let text = f.value();
        let mut preferred = None;
        let (to, upstream) = match key.key {
            Key::Home => (row.start, false),
            Key::End => (row.end, true),
            _ => {
                let x = f.preferred_x.or_else(|| {
                    self.measure
                        .caret_xs(
                            text.get(row.clone())?,
                            style,
                            &[f.caret.saturating_sub(row.start)],
                        )
                        .first()
                        .copied()
                })?;
                preferred = Some(x);
                let up = matches!(key.key, Key::Up | Key::PageUp);
                let step = if matches!(key.key, Key::PageUp | Key::PageDown) {
                    area.count
                } else {
                    1
                };
                let index = if up {
                    active.saturating_sub(step)
                } else {
                    active.saturating_add(step).min(area.rows.len() - 1)
                };
                if index == active {
                    (if up { 0 } else { text.len() }, false)
                } else {
                    let target = &area.rows[index];
                    let at = target.start
                        + field::area::nearest(
                            text.get(target.clone())?,
                            x,
                            style,
                            &mut self.measure,
                        );
                    (at, at == target.end)
                }
            }
        };
        f.place(to, key.modifiers.shift);
        f.preferred_x = preferred;
        f.upstream = upstream;
        Some(())
    }

    fn caret_at(&mut self, node: NodeId, x: f32, y: f32) -> Option<(usize, bool)> {
        let frame = self.frame.as_ref()?;
        let b = frame.layout.get(node)?;
        let style = frame.styles.style(node)?;
        let el = self.doc.element(node)?;
        let value = field::value_of(el);
        let masked = field::is_masked(el);
        let (x, y) = frame.layout.matrix(node).inverse()?.point(x, y);
        if el.tag == "textarea" && !masked {
            if value.is_empty() {
                return Some((0, false));
            }
            let f = self.fields.get(&self.doc.handle(node)?)?;
            let area = f.area.as_ref()?;
            let content = b.content_box();
            let offset = if y >= content.y + content.height {
                area.count.min(isize::MAX as usize) as isize
            } else if y < content.y {
                -1
            } else {
                (((y - content.y) / area.line) as usize).min(area.count.saturating_sub(1)) as isize
            };
            let row = area.first.saturating_add_signed(offset);
            let Some(range) = area.rows.get(row) else {
                return Some((value.len(), false));
            };
            let text = value.get(range.clone())?;
            let scroll = if row == area.active || area.nowrap {
                f.scroll
            } else {
                0.
            };
            let at = range.start
                + field::area::nearest(text, x - content.x + scroll, style, &mut self.measure);
            return Some((at, at == range.end));
        }
        let (bounds, at) = field::stops(value, masked);
        let xs = self
            .measure
            .caret_xs(&field::display(value, masked), style, &at);
        let scroll = self
            .doc
            .handle(node)
            .and_then(|h| self.fields.get(&h))
            .map_or(0.0, |f| f.scroll);
        let local = x - b.content_box().x + scroll;
        let local = if local.is_nan() { 0.0 } else { local };
        let best = xs
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1 - local).abs().total_cmp(&(b.1 - local).abs()))
            .map_or(0, |(i, _)| i);
        bounds.get(best).map(|p| (*p, false))
    }

    fn press_bar(&mut self, hit: BarHit) -> bool {
        match hit {
            BarHit::Track => false,
            BarHit::Thumb(d) => {
                self.drag = Some(d);
                true
            }
            BarHit::Page { node, dx, dy } => self.scroll_by(node, dx, dy),
        }
    }

    fn press_field(&mut self, node: NodeId, x: f32, y: f32) {
        if self.field_rules(node).is_none() {
            return;
        }
        let extend = self.modifiers.shift;
        if let Some((at, upstream)) = self.caret_at(node, x, y)
            && let Some(f) = self.field_at(node)
        {
            f.place(at, extend);
            f.upstream = upstream;
            self.selecting = self.doc.handle(node);
        }
        self.blink.reset(self.now);
    }

    fn drag_field(&mut self, x: f32, y: f32) -> bool {
        let Some(node) = self.selecting.and_then(|h| self.doc.resolve(h)) else {
            return false;
        };
        let Some((at, upstream)) = self.caret_at(node, x, y) else {
            return false;
        };
        self.field_at(node).is_some_and(|f| {
            let moved = f.caret != at || f.upstream != upstream;
            f.place(at, true);
            f.upstream = upstream;
            moved
        })
    }

    fn ime_field(&self) -> Option<NodeId> {
        if !self.window_focused {
            return None;
        }
        let node = self.focused()?;
        let el = self
            .doc
            .element(node)
            .filter(|el| field::is_text_field(el))?;
        let off = is_secret(el) || el.get_attr("readonly").is_some();
        (!off).then_some(node)
    }

    pub fn text_input(&mut self) -> Option<TextInput> {
        let Some((node, handle)) = self
            .ime_field()
            .and_then(|n| Some((n, self.doc.handle(n)?)))
        else {
            self.ime_target = None;
            self.preedit = None;
            self.ime_expect = None;
            return None;
        };
        self.ime_target = Some(handle);
        let purpose = Purpose::for_type(self.doc.element(node)?.get_attr("type"));
        self.field_at(node)?;
        let f = self.fields.get(&handle)?;
        let from_input_method = self
            .ime_expect
            .take()
            .is_some_and(|(v, a, c)| v.expose() == f.value() && (a, c) == (f.anchor, f.caret));
        let (text, cursor, anchor) = ime::surrounding(f.value(), f.anchor, f.caret);
        Some(TextInput {
            field: handle.generation(),
            purpose,
            text,
            cursor,
            anchor,
            rect: self.caret_rect(node, handle),
            from_input_method,
        })
    }

    fn caret_rect(&mut self, node: NodeId, handle: NodeRef) -> CursorRect {
        let (Some(frame), Some(el), Some(f)) = (
            self.frame.as_ref(),
            self.doc.element(node),
            self.fields.get(&handle),
        ) else {
            return CursorRect::default();
        };
        let (Some(b), Some(style)) = (frame.layout.get(node), frame.styles.style(node)) else {
            return CursorRect::default();
        };
        let live = field::Live {
            anchor: f.anchor,
            caret: f.caret,
            focused: true,
            scroll: f.scroll,
            preedit: self
                .preedit
                .as_ref()
                .filter(|(h, _)| *h == handle)
                .map(|(_, p)| p.clone()),
            caret_dim: 0.0,
        };
        let paint = crate::field_paint(el, &live);
        let insert = paint.underline.map(|u| u.0).or(paint.caret).unwrap_or(0);
        let caret = paint.caret.unwrap_or(insert);
        let mut content = b.content_box();
        let (text, caret, insert) = if paint.multiline {
            let Some(area) = &f.area else {
                return CursorRect::default();
            };
            let index = area.index(caret, f.upstream && paint.underline.is_none());
            let Some(range) = area.rows.get(index) else {
                return CursorRect::default();
            };
            let Some(text) = paint.text.get(range.clone()) else {
                return CursorRect::default();
            };
            content.y += index
                .saturating_sub(area.first)
                .min(area.count.saturating_sub(1)) as f32
                * area.line;
            content.height = area.line.min(content.height);
            (
                text,
                caret.saturating_sub(range.start).min(text.len()),
                insert.saturating_sub(range.start).min(text.len()),
            )
        } else {
            (paint.text.as_str(), caret, insert)
        };
        let xs = self.measure.caret_xs(text, style, &[caret, insert]);
        let x_of = |i: usize| xs.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let full = self.measure.measure(text, style, None).0;
        let scroll =
            crate::paint::field_scroll(f.scroll, paint.caret.map(|_| x_of(0)), full, content.width);
        let (top, line) = crate::paint::field_line(content, style);
        let r = frame.layout.matrix(node).bounds(Rect {
            x: content.x - scroll + x_of(1),
            y: top,
            width: 1.,
            height: line,
        });
        CursorRect::around(r.x, r.y, r.width, r.height)
    }

    fn ime_event(&mut self, event: &ImeEvent, actions: &mut Vec<Action>) -> bool {
        let had = self.preedit.take().is_some();
        let ImeEvent::Done {
            preedit,
            commit,
            delete,
        } = event
        else {
            return had;
        };
        let Some(target) = self
            .ime_target
            .filter(|t| self.window_focused && self.focused == Some(*t))
        else {
            return had;
        };
        let Some(node) = self.doc.resolve(target) else {
            return had;
        };
        let Some(rules) = self.field_rules(node) else {
            return had;
        };
        let secret = self.doc.element(node).is_some_and(is_secret);
        let text = commit.as_ref().filter(|c| c.len() <= MAX_IME_TEXT);
        if text.is_some() || *delete != (0, 0) {
            let edit = Edit::Compose {
                before: delete.0,
                after: delete.1,
                text: text.cloned().unwrap_or_default(),
            };
            if let Some(f) = self.field_at(node)
                && let Some(value) = f.apply(&edit, rules)
            {
                self.ime_expect = f.pending().map(|(v, a, c)| (v.clone(), a, c));
                actions.push(Action::Input {
                    target: node,
                    value,
                });
            }
            self.pend_blink();
        }
        if !secret && !rules.read_only {
            self.preedit = preedit
                .as_ref()
                .filter(|p| !p.text.is_empty() && p.text.len() <= MAX_IME_TEXT)
                .map(|p| (target, p.clone()));
        }
        true
    }

    fn accepts_text(&self, node: NodeId) -> bool {
        self.doc.element(node).is_some_and(|el| {
            let text_input = el.tag == "input"
                && el.get_attr("type").is_none_or(|t| {
                    !matches!(
                        t.trim().to_ascii_lowercase().as_str(),
                        "checkbox"
                            | "radio"
                            | "button"
                            | "submit"
                            | "reset"
                            | "image"
                            | "file"
                            | "color"
                            | "range"
                            | "hidden"
                    )
                });
            text_input
                || el.tag == "textarea"
                || self.editable(node)
                || el.get_attr("role") == Some("textbox")
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Clip {
    Copy,
    Cut,
    Paste,
}

pub(crate) fn clipboard_key(key: &KeyEvent) -> Option<Clip> {
    let m = key.modifiers;
    if m.alt || m.logo {
        return None;
    }
    match &key.key {
        Key::Char(c) if m.ctrl && !m.shift => match c.to_ascii_lowercase() {
            'c' => Some(Clip::Copy),
            'x' => Some(Clip::Cut),
            'v' => Some(Clip::Paste),
            _ => None,
        },
        Key::Insert if m.ctrl && !m.shift => Some(Clip::Copy),
        Key::Insert if m.shift && !m.ctrl => Some(Clip::Paste),
        Key::Delete if m.shift && !m.ctrl => Some(Clip::Cut),
        _ => None,
    }
}

fn field_edit(key: &KeyEvent) -> Option<Edit> {
    let m = key.modifiers;
    if m.alt || m.logo {
        return None;
    }
    let to = |motion| {
        Some(Edit::Move {
            to: motion,
            extend: m.shift,
        })
    };
    match &key.key {
        Key::Left if m.ctrl => to(Motion::WordLeft),
        Key::Left => to(Motion::Left),
        Key::Right if m.ctrl => to(Motion::WordRight),
        Key::Right => to(Motion::Right),
        Key::Home | Key::Up => to(Motion::Start),
        Key::End | Key::Down => to(Motion::End),
        Key::Backspace => Some(Edit::Backspace { word: m.ctrl }),
        Key::Delete => Some(Edit::Delete { word: m.ctrl }),
        Key::Char(c) if m.ctrl => {
            (c.eq_ignore_ascii_case(&'a') && !m.shift).then_some(Edit::SelectAll)
        }
        _ if m.ctrl => None,
        _ => key
            .text
            .as_ref()
            .map(|t| field::clean_secret(t.expose()))
            .filter(|t| !t.is_empty())
            .map(Edit::Insert),
    }
}

pub fn html_integer(value: &str) -> Option<i32> {
    let t = value.trim_start_matches([' ', '\t', '\n', '\r', '\x0c']);
    let (negative, digits) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let end = digits
        .bytes()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    let magnitude = digits[..end].bytes().fold(0i64, |acc, b| {
        (acc * 10 + (b - b'0') as i64).min(i32::MAX as i64 + 1)
    });
    let v = if negative { -magnitude } else { magnitude };
    Some(v.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
}

fn needs_fresh_frame(event: &Event) -> bool {
    matches!(
        event,
        Event::PointerMoved { .. }
            | Event::PointerPassed { .. }
            | Event::PointerButton { .. }
            | Event::TouchDown { .. }
            | Event::TouchMoved { .. }
            | Event::TouchUp { .. }
            | Event::Scroll { .. }
            | Event::Wheel { .. }
            | Event::Access(_)
    ) || matches!(event, Event::Key(key) if key.pressed)
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}
