use crate::damage::{Damage, Summary, diff, summarize};
use crate::dom::{Document, NodeId, NodeRef, State};
use crate::layout::TextMeasure;
use crate::platform::{Button, Cursor, Event, Key, KeyEvent, Reply};
use crate::raster::{Canvas, PixelRect};
use crate::scroll::{Offsets, Scroller, bar_width};
use crate::style::cascade::Stylist;
use crate::{Frame, render_scrolled, rerender_scrolled};
use std::collections::HashMap;

const LINE_PX: f32 = 40.0;
const THUMB_GRAB_PX: f32 = 4.0;

struct Drag {
    scroller: NodeRef,
    vertical: bool,
    grab: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Click(NodeId),
    Key {
        target: Option<NodeId>,
        event: KeyEvent,
    },
    FocusChanged(Option<NodeId>),
    CloseRequested,
}

pub struct View<M: TextMeasure> {
    pub doc: Document,
    pub stylist: Stylist,
    pub measure: M,
    frame: Option<Frame>,
    frame_revision: u64,
    viewport: (f32, f32),
    hovered: Vec<NodeRef>,
    pressed: Option<NodeRef>,
    focused: Option<NodeRef>,
    pointer: Option<(f32, f32)>,
    queued: Vec<Action>,
    scroll: HashMap<NodeRef, (f32, f32)>,
    drag: Option<Drag>,
    active: Vec<NodeRef>,
    drawn: Option<(Summary, u64)>,
}

impl<M: TextMeasure> View<M> {
    pub fn new(doc: Document, stylist: Stylist, measure: M) -> View<M> {
        let viewport = (stylist.env.width, stylist.env.height);
        View {
            doc,
            stylist,
            measure,
            frame: None,
            frame_revision: 0,
            viewport,
            hovered: Vec::new(),
            pressed: None,
            focused: None,
            pointer: None,
            queued: Vec::new(),
            scroll: HashMap::new(),
            drag: None,
            active: Vec::new(),
            drawn: None,
        }
    }

    pub fn focused(&self) -> Option<NodeId> {
        self.focused.and_then(|f| self.doc.resolve(f))
    }

    fn prune(&mut self) {
        if self.focused.is_some() && self.focused().is_none() {
            self.focused = None;
            self.queued.push(Action::FocusChanged(None));
        }
    }

    pub fn frame(&self) -> Option<&Frame> {
        self.frame.as_ref()
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<NodeId> {
        self.frame.as_ref()?.display_list.hit_test(x, y)
    }

    pub fn update(&mut self) -> Result<(), crate::layout::LayoutError> {
        self.prune();
        self.frame_revision = self.doc.revision();
        self.render_frame()?;
        let lost_focus = self
            .focused()
            .is_some_and(|f| !self.focusable(f) || !self.rendered(f))
            && self.focus(None, false);
        if lost_focus {
            self.queued.push(Action::FocusChanged(None));
        }
        let hover_moved = self
            .pointer
            .is_some_and(|(x, y)| self.set_hover(self.hit_test(x, y)));
        if lost_focus || hover_moved {
            self.render_frame()?;
        }
        Ok(())
    }

    fn render_frame(&mut self) -> Result<(), crate::layout::LayoutError> {
        let doc = &self.doc;
        let mut offsets = Offsets(
            self.scroll
                .iter()
                .filter_map(|(h, o)| Some((doc.resolve(*h)?, *o)))
                .collect(),
        );
        let next = match self.frame.take() {
            Some(previous) => rerender_scrolled(
                previous,
                &self.doc,
                &self.stylist,
                self.viewport,
                &mut self.measure,
                &mut offsets,
            ),
            None => render_scrolled(
                &self.doc,
                &self.stylist,
                self.viewport,
                &mut self.measure,
                &mut offsets,
            ),
        }?;
        self.frame = Some(next);
        let doc = &self.doc;
        self.scroll = offsets
            .0
            .into_iter()
            .filter_map(|(n, o)| Some((doc.handle(n)?, o)))
            .collect();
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
        let Some(sc) = self.scroller(node).copied() else {
            return false;
        };
        let Some(h) = self.doc.handle(node) else {
            return false;
        };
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
        let next = (
            clamp(x, now.0, sc.max.0, sc.axes.0),
            clamp(y, now.1, sc.max.1, sc.axes.1),
        );
        if next == now {
            return false;
        }
        self.scroll.insert(h, next);
        true
    }

    pub fn scroll_by(&mut self, node: NodeId, dx: f32, dy: f32) -> bool {
        if !dx.is_finite() || !dy.is_finite() {
            return false;
        }
        let now = self.scroll_offset(node);
        self.scroll_to(node, now.0 + dx, now.1 + dy)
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
            .and_then(|f| f.styles.style(node))
            .is_some_and(|s| s.layout.position == taffy::Position::Fixed)
    }

    fn scroll_chain(&mut self, start: Option<NodeId>, dx: f32, dy: f32) -> bool {
        let mut chain = self.containers(start);
        if let Some(root) = self.frame.as_ref().map(|f| f.layout.root)
            && !chain.contains(&root)
        {
            chain.push(root);
        }
        for n in chain {
            if self.scroller(n).is_some() && self.scroll_by(n, dx, dy) {
                return true;
            }
        }
        false
    }

    pub fn scroll_into_view(&mut self, node: NodeId) -> bool {
        let Some(mut rect) = self
            .frame
            .as_ref()
            .and_then(|f| f.layout.get(node))
            .map(|b| b.border_box)
        else {
            return false;
        };
        let mut moved = false;
        let chain = self.containers(Some(node));
        let pinned = chain.iter().position(|n| self.fixed(*n));
        let reach = pinned.map_or(chain.len(), |i| i + 1);
        for &n in chain.iter().take(reach).skip(1) {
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
            let need = |start: f32, len: f32, port: f32, plen: f32| {
                if start < port {
                    start - port
                } else if start + len > port + plen {
                    (start + len - (port + plen)).min(start - port)
                } else {
                    0.0
                }
            };
            let dx = need(r.x, r.width, sc.port.x, sc.port.width);
            let dy = need(r.y, r.height, sc.port.y, sc.port.height);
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
        candidates.extend(root);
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

    fn thumb_at(&self, x: f32, y: f32) -> Option<(NodeRef, bool, f32)> {
        let frame = self.frame.as_ref()?;
        let top = frame.display_list.hit_test(x, y);
        let above = self.containers(top);
        let on_top = |n: NodeId| above.contains(&n);
        for sc in frame.layout.scrollers.iter().rev() {
            let Some(width) = frame
                .styles
                .style(sc.node)
                .and_then(|s| bar_width(s.scrollbar_width))
            else {
                continue;
            };
            if !on_top(sc.node) {
                continue;
            }
            for vertical in [true, false] {
                let Some(t) = sc.thumb(vertical, width) else {
                    continue;
                };
                let g = THUMB_GRAB_PX;
                let inside =
                    x >= t.x - g && x < t.x + t.width + g && y >= t.y - g && y < t.y + t.height + g;
                if inside {
                    let grab = if vertical { y - t.y } else { x - t.x };
                    return Some((self.doc.handle(sc.node)?, vertical, grab));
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
            return false;
        };
        let Some(width) = self
            .frame
            .as_ref()
            .and_then(|f| f.styles.style(node))
            .and_then(|s| bar_width(s.scrollbar_width))
        else {
            return false;
        };
        let at = if vertical { y } else { x } - grab;
        let Some(v) = sc.offset_for_thumb(vertical, width, at) else {
            return false;
        };
        let now = self.scroll_offset(node);
        if vertical {
            self.scroll_to(node, now.0, v)
        } else {
            self.scroll_to(node, v, now.1)
        }
    }

    pub fn draw(&mut self, canvas: &mut Canvas) -> Vec<PixelRect> {
        if let Err(e) = self.update() {
            eprintln!("lattice: layout failed: {}", e.0);
        }
        let Some(frame) = &self.frame else {
            return Vec::new();
        };
        let area = crate::damage::area_of(canvas);
        let summary = summarize(&frame.display_list, canvas);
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
        if !areas.is_empty() {
            canvas.redraw(&frame.display_list, &areas);
        }
        self.drawn = Some((summary, canvas.stamp()));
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
        for h in std::mem::take(&mut self.hovered) {
            if let Some(n) = self.doc.resolve(h) {
                self.doc.set_state(n, State::HOVER, false);
            }
        }
        for h in &chain {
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
        self.chain(node).into_iter().any(|n| self.disabled(n))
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
            _ => false,
        }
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
        self.frame
            .as_ref()
            .is_some_and(|f| f.layout.get(node).is_some())
    }

    pub fn focus(&mut self, node: Option<NodeId>, visible: bool) -> bool {
        let node = node.filter(|n| self.doc.is_live(*n) && self.focusable(*n));
        let current = self.focused();
        if node == current && (node.is_some() || self.focused.is_none()) {
            if let Some(n) = node {
                self.doc.set_state(n, State::FOCUS_VISIBLE, visible);
            }
            return false;
        }
        self.focused = None;
        if let Some(old) = current {
            self.doc.set_state(old, State::FOCUS, false);
            self.doc.set_state(old, State::FOCUS_VISIBLE, false);
        }
        if let Some(n) = node {
            self.doc.set_state(n, State::FOCUS, true);
            self.doc.set_state(n, State::FOCUS_VISIBLE, visible);
        }
        self.focused = node.and_then(|n| self.doc.handle(n));
        true
    }

    fn tab_order(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![self.doc.root()];
        while let Some(n) = stack.pop() {
            if self.focusable(n) && self.rendered(n) && self.tab_index(n).unwrap_or(0) >= 0 {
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

    fn move_focus(&mut self, back: bool) -> bool {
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

    fn cursor_at(&self, node: Option<NodeId>) -> Cursor {
        node.and_then(|n| self.frame.as_ref()?.styles.style(n))
            .map_or(Cursor::Default, |s| Cursor::from_css(&s.cursor))
    }

    pub fn handle(&mut self, event: &Event, actions: &mut Vec<Action>) -> Reply {
        self.prune();
        if self.frame.is_some()
            && self.frame_revision != self.doc.revision()
            && let Err(e) = self.update()
        {
            eprintln!("lattice: layout failed: {}", e.0);
        }
        actions.append(&mut self.queued);
        let mut reply = Reply::default();
        match event {
            Event::Resized { width, height, .. } => {
                self.viewport = (*width, *height);
                self.stylist.env.width = *width;
                self.stylist.env.height = *height;
                reply.redraw = true;
            }
            Event::PointerMoved { x, y } if self.drag.is_some() => {
                self.pointer = Some((*x, *y));
                reply.redraw = self.drag_to(*x, *y);
                reply.cursor = Some(Cursor::Default);
            }
            Event::PointerMoved { x, y } => {
                self.pointer = Some((*x, *y));
                let hit = self.hit_test(*x, *y);
                reply.redraw = self.set_hover(hit);
                reply.cursor = Some(self.cursor_at(hit));
            }
            Event::PointerLeft => {
                self.pointer = None;
                self.drag = None;
                reply.redraw = self.set_hover(None);
            }
            Event::PointerButton {
                button: Button::Left,
                pressed: true,
            } if let Some((scroller, vertical, grab)) =
                self.pointer.and_then(|(x, y)| self.thumb_at(x, y)) =>
            {
                self.drag = Some(Drag {
                    scroller,
                    vertical,
                    grab,
                });
                reply.redraw = true;
            }
            Event::PointerButton {
                button: Button::Left,
                pressed: false,
            } if self.drag.is_some() => {
                self.drag = None;
                reply.redraw = true;
            }
            Event::Scroll { dx, dy } => {
                let start = self.pointer.and_then(|(x, y)| self.hit_test(x, y));
                reply.redraw = self.scroll_chain(start, *dx, *dy);
            }
            Event::PointerButton {
                button: Button::Left,
                pressed: true,
            } => {
                let hit = self
                    .pointer
                    .and_then(|(x, y)| self.hit_test(x, y))
                    .filter(|h| !self.inert(Some(*h)));
                self.pressed = hit.and_then(|h| self.doc.handle(h));
                self.set_active(hit);
                let target =
                    hit.and_then(|h| self.chain(Some(h)).into_iter().find(|n| self.focusable(*n)));
                if self.focus(target, false) {
                    actions.push(Action::FocusChanged(self.focused()));
                }
                reply.redraw = true;
            }
            Event::PointerButton {
                button: Button::Left,
                pressed: false,
            } => {
                let hit = self.pointer.and_then(|(x, y)| self.hit_test(x, y));
                self.clear_active();
                if let Some(p) = self.pressed.take().and_then(|p| self.doc.resolve(p)) {
                    let released = self.chain(hit);
                    if let Some(target) = self
                        .chain(Some(p))
                        .into_iter()
                        .find(|n| released.contains(n))
                        && !self.inert(Some(target))
                    {
                        actions.push(Action::Click(target));
                    }
                }
                reply.redraw = true;
            }
            Event::Key(key) if key.pressed => {
                let moved = key.key == Key::Tab
                    && !key.modifiers.ctrl
                    && !key.modifiers.alt
                    && self.move_focus(key.modifiers.shift);
                if moved {
                    if let Some(f) = self.focused() {
                        self.scroll_into_view(f);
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
            Event::Focus(false) => {
                self.drag = None;
                self.pressed = None;
                self.clear_active();
                reply.redraw = true;
            }
            Event::CloseRequested => actions.push(Action::CloseRequested),
            _ => {}
        }
        reply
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
