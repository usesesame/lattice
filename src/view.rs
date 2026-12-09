use crate::dom::{Document, NodeId, NodeRef, State};
use crate::layout::TextMeasure;
use crate::platform::{Button, Cursor, Event, Key, KeyEvent, Reply};
use crate::raster::Canvas;
use crate::style::cascade::Stylist;
use crate::{Frame, render, rerender};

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
        let next = match self.frame.take() {
            Some(previous) => rerender(
                previous,
                &self.doc,
                &self.stylist,
                self.viewport,
                &mut self.measure,
            ),
            None => render(&self.doc, &self.stylist, self.viewport, &mut self.measure),
        }?;
        self.frame = Some(next);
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
        if (lost_focus || hover_moved)
            && let Some(previous) = self.frame.take()
        {
            self.frame = Some(rerender(
                previous,
                &self.doc,
                &self.stylist,
                self.viewport,
                &mut self.measure,
            )?);
        }
        Ok(())
    }

    pub fn draw(&mut self, canvas: &mut Canvas) {
        if let Err(e) = self.update() {
            eprintln!("lattice: layout failed: {}", e.0);
        }
        if let Some(frame) = &self.frame {
            canvas.draw(&frame.display_list);
        }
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

    fn set_active(&mut self, node: Option<NodeId>, on: bool) {
        for n in self.chain(node) {
            self.doc.set_state(n, State::ACTIVE, on);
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
            Event::PointerMoved { x, y } => {
                self.pointer = Some((*x, *y));
                let hit = self.hit_test(*x, *y);
                reply.redraw = self.set_hover(hit);
                reply.cursor = Some(self.cursor_at(hit));
            }
            Event::PointerLeft => {
                self.pointer = None;
                reply.redraw = self.set_hover(None);
            }
            Event::PointerButton {
                button: Button::Left,
                pressed: true,
            } => {
                let hit = self
                    .pointer
                    .and_then(|(x, y)| self.hit_test(x, y))
                    .filter(|h| !self.inert(Some(*h)));
                let pressed = self.pressed.and_then(|p| self.doc.resolve(p));
                self.set_active(pressed, false);
                self.pressed = hit.and_then(|h| self.doc.handle(h));
                self.set_active(hit, true);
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
                if let Some(p) = self.pressed.take().and_then(|p| self.doc.resolve(p)) {
                    self.set_active(Some(p), false);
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
                    actions.push(Action::FocusChanged(self.focused()));
                } else if matches!(key.key, Key::Enter | Key::Space)
                    && !key.repeat
                    && let Some(f) = self.focused()
                    && !self.accepts_text(f)
                    && !self.inert(Some(f))
                {
                    actions.push(Action::Click(f));
                } else {
                    actions.push(Action::Key {
                        target: self.focused(),
                        event: key.clone(),
                    });
                }
                reply.redraw = true;
            }
            Event::Focus(false) => {
                let pressed = self.pressed.take().and_then(|p| self.doc.resolve(p));
                self.set_active(pressed, false);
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
