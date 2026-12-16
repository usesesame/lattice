use super::*;

pub const HOLD_DELAY: Duration = Duration::from_millis(500);
pub const TOUCH_SLOP: f32 = 8.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextSource {
    Pointer,
    Keyboard,
    Accessibility,
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContextRequest {
    pub target: NodeRef,
    pub source: ContextSource,
    pub x: f32,
    pub y: f32,
    pub(crate) document: u64,
}

#[derive(Default)]
pub(super) struct Gestures {
    pub keyboard: bool,
    pub document: u64,
    buttons: u8,
    secondary: Option<(NodeRef, f32, f32)>,
    touch: Option<Contact>,
    contacts: Vec<i32>,
    overflow: bool,
}

#[derive(Clone, Copy)]
struct Contact {
    id: i32,
    start: (f32, f32),
    last: (f32, f32),
    mode: Mode,
}
#[derive(Clone, Copy)]
enum Mode {
    Pending(NodeRef, Option<Instant>),
    Pan,
    Drag,
}

impl<M: TextMeasure> View<M> {
    pub fn focus_visible(&self) -> bool {
        self.gestures.keyboard
    }

    pub fn hold_deadline(&self) -> Option<Instant> {
        if let Mode::Pending(_, deadline) = self.gestures.touch?.mode {
            deadline
        } else {
            None
        }
    }

    pub(super) fn valid_point(&self, x: f32, y: f32) -> bool {
        x >= 0. && y >= 0. && x < self.viewport.0 && y < self.viewport.1
    }
    pub(crate) fn eligible(&self, n: NodeId) -> bool {
        self.doc.is_live(n)
            && self.doc.state(n).contains(State::CONTEXT_MENU)
            && !self.inert(Some(n))
            && crate::overlay::available(&self.doc, n)
            && self.visible_bounds(n).is_some()
    }
    pub fn visible_bounds(&self, n: NodeId) -> Option<Rect> {
        let frame = self.frame.as_ref()?;
        let hit = frame.display_list.hits.iter().find(|h| h.node == n)?;
        let mut r = crate::damage::intersect(
            hit.matrix.bounds(hit.rect),
            Rect {
                width: self.viewport.0,
                height: self.viewport.1,
                ..Default::default()
            },
        )?;
        for clip in hit.clip.iter() {
            r = crate::damage::intersect(r, clip.matrix.bounds(clip.rect))?;
        }
        Some(r)
    }
    fn handler(&self, n: NodeId) -> Option<NodeId> {
        if self.inert(Some(n)) {
            return None;
        }
        self.chain(Some(n)).into_iter().find(|&a| self.eligible(a))
    }

    pub(super) fn context_request(
        &mut self,
        n: NodeId,
        source: ContextSource,
        point: Option<(f32, f32)>,
        actions: &mut Vec<Action>,
    ) -> bool {
        let Some(target) = self.handler(n) else {
            return false;
        };
        let Some(bounds) = self.visible_bounds(target) else {
            return false;
        };
        let (x, y) = point.unwrap_or((
            bounds.x + bounds.width * 0.5,
            bounds.y + bounds.height * 0.5,
        ));
        if !self.valid_point(x, y) {
            return false;
        }
        self.cancel_press();
        self.gestures.keyboard = matches!(
            source,
            ContextSource::Keyboard | ContextSource::Accessibility
        );
        actions.push(Action::Context(ContextRequest {
            source,
            target: self.doc.handle(target).unwrap(),
            x,
            y,
            document: self.doc.doc_id(),
        }));
        true
    }

    pub(crate) fn fire_hold(&mut self, now: Instant) -> Option<Action> {
        if self.hold_deadline()? > now {
            return None;
        }
        let contact = self.gestures.touch.take()?;
        let Mode::Pending(h, _) = contact.mode else {
            return None;
        };
        if self.gestures.document != self.doc.doc_id() {
            return None;
        }
        self.update().ok()?;
        let n = self.doc.resolve(h)?;
        let (x, y) = contact.start;
        if self.hit_test(x, y) != Some(n) {
            return None;
        }
        let mut actions = vec![];
        self.context_request(n, ContextSource::Hold, Some((x, y)), &mut actions);
        actions.pop()
    }

    fn touch_down(&mut self, id: i32, x: f32, y: f32, actions: &mut Vec<Action>) {
        let first = self.gestures.contacts.is_empty();
        if self.gestures.contacts.len() >= 16 {
            self.gestures.overflow = true;
        }
        if !self.gestures.overflow && !self.gestures.contacts.contains(&id) {
            self.gestures.contacts.push(id);
        }
        self.cancel_press();
        if !first || self.gestures.buttons != 0 || self.gestures.overflow || !self.valid_point(x, y)
        {
            return;
        }
        let Some(n) = self.hit_test(x, y) else { return };
        let Some(node) = self.doc.handle(n) else {
            return;
        };
        self.gestures.keyboard = false;
        let mode = if let Some(hit) = self.bar_at(x, y, true) {
            self.press_bar(hit);
            Mode::Drag
        } else if let Some(field) = self
            .chain(Some(n))
            .into_iter()
            .find(|&a| self.takes_typing(a) && self.focusable(a))
        {
            if self.focus(Some(field), true) {
                actions.push(Action::FocusChanged(Some(field)));
            }
            self.press_field(field, x);
            Mode::Drag
        } else {
            let deadline = self.handler(n).and_then(|_| {
                self.origin
                    .checked_add(Duration::from_secs_f64(self.now))?
                    .checked_add(HOLD_DELAY)
            });
            Mode::Pending(node, deadline)
        };
        self.gestures.touch = Some(Contact {
            id,
            start: (x, y),
            last: (x, y),
            mode,
        });
    }

    fn touch_move(&mut self, id: i32, x: f32, y: f32) {
        let Some(mut contact) = self.gestures.touch.filter(|t| t.id == id) else {
            return;
        };
        if !x.is_finite() || !y.is_finite() {
            self.cancel_press();
            return;
        }
        let (sx, sy) = contact.start;
        if let Mode::Pending(h, _) = contact.mode {
            if (x - sx).hypot(y - sy) <= TOUCH_SLOP {
                return;
            }
            if self.doc.resolve(h) != self.hit_test(sx, sy) || !self.begin_touch_pan(sx, sy) {
                self.cancel_press();
                return;
            }
            contact.mode = Mode::Pan;
        }
        if matches!(contact.mode, Mode::Drag) {
            if self.drag.is_some() {
                self.drag_to(x, y);
            } else {
                self.drag_field(x);
            }
        } else {
            self.touch_pan_by(contact.last.0 - x, contact.last.1 - y);
        }
        contact.last = (x, y);
        self.gestures.touch = Some(contact);
    }

    fn touch_up(&mut self, id: i32, actions: &mut Vec<Action>) {
        self.gestures.contacts.retain(|i| *i != id);
        let Some(t) = self.gestures.touch.filter(|t| t.id == id) else {
            return;
        };
        self.cancel_press();
        if let Mode::Pending(h, _) = t.mode
            && let Some(n) = self.doc.resolve(h)
            && self.hit_test(t.start.0, t.start.1) == Some(n)
            && !self.inert(Some(n))
        {
            let target = self.chain(Some(n)).into_iter().find(|a| self.focusable(*a));
            if self.focus(target, false) {
                actions.push(Action::FocusChanged(target));
            }
            actions.push(Action::Click(n));
        }
    }

    pub(super) fn reset_inputs(&mut self) {
        self.cancel_press();
        self.gestures.buttons = 0;
        self.gestures.contacts.clear();
        self.gestures.overflow = false;
        self.gestures.document = self.doc.doc_id();
    }

    pub(super) fn cancel_gesture(&mut self) {
        self.gestures.touch = None;
        self.gestures.secondary = None;
        self.drag = None;
        self.resizing = None;
        self.selecting = None;
        self.end_touch_pan();
    }

    pub(super) fn gesture(&mut self, event: &Event, actions: &mut Vec<Action>) -> bool {
        match *event {
            Event::TouchDown { id, x, y } => self.touch_down(id, x, y, actions),
            Event::TouchMoved { id, x, y } => self.touch_move(id, x, y),
            Event::TouchUp { id } => self.touch_up(id, actions),
            Event::TouchCancel => self.reset_inputs(),
            Event::PointerMoved { x, y } => {
                if !x.is_finite() || !y.is_finite() {
                    self.pointer = None;
                    self.reset_inputs();
                    self.set_hover(None);
                    return true;
                }
                if let Some((_, sx, sy)) = self.gestures.secondary
                    && (x - sx).hypot(y - sy) > TOUCH_SLOP
                {
                    self.gestures.secondary = None;
                }
                if let Some(p) = self.pressed.and_then(|h| self.doc.resolve(h)) {
                    let path = self.chain(self.hit_test(x, y));
                    self.pressed = self
                        .chain(Some(p))
                        .into_iter()
                        .find(|n| path.contains(n))
                        .and_then(|n| self.doc.handle(n));
                }
                return false;
            }
            Event::PointerButton { button, pressed } => {
                let bit = match button {
                    Button::Left => 1,
                    Button::Right => 2,
                    Button::Middle => 4,
                    Button::Other(_) => 8,
                };
                let old = self.gestures.buttons;
                if pressed {
                    self.gestures.buttons |= bit;
                    self.gestures.keyboard = false;
                    if old != 0 || !self.gestures.contacts.is_empty() {
                        self.cancel_press();
                        return true;
                    }
                } else {
                    self.gestures.buttons &= !bit;
                }
                if button != Button::Right {
                    return false;
                }
                if pressed {
                    if let Some((x, y)) = self.pointer
                        && self.bar_at(x, y, true).is_none()
                        && let Some(n) = self.hit_test(x, y)
                        && let Some(target) = self.handler(n)
                    {
                        self.gestures.secondary = self.doc.handle(target).map(|h| (h, x, y));
                    }
                } else if let Some((h, x, y)) = self.gestures.secondary.take()
                    && let Some(n) = self.doc.resolve(h)
                    && self.hit_test(x, y).and_then(|hit| self.handler(hit)) == Some(n)
                {
                    self.context_request(n, ContextSource::Pointer, Some((x, y)), actions);
                }
            }
            Event::Key(ref k) if k.pressed => {
                self.gestures.keyboard = true;
                if let Some(n) = self.focused() {
                    self.doc.set_state(n, State::FOCUS_VISIBLE, true);
                    if !k.modifiers.ctrl
                        && !k.modifiers.logo
                        && !k.modifiers.alt
                        && (k.key == Key::Menu || k.key == Key::F10 && k.modifiers.shift)
                    {
                        if !k.repeat {
                            self.context_request(n, ContextSource::Keyboard, None, actions);
                        }
                        return true;
                    }
                }
                return false;
            }
            Event::PointerLeft | Event::Focus(false) | Event::Resized { .. } => {
                self.reset_inputs();
                return false;
            }
            Event::Scroll { .. } => {
                self.cancel_press();
                return false;
            }
            _ => return false,
        }
        true
    }
}
impl Gestures {
    pub(super) fn new(document: u64) -> Self {
        Self {
            keyboard: true,
            document,
            ..Default::default()
        }
    }
}
impl<M: TextMeasure> View<M> {
    pub(super) fn overlay_event(&mut self, event: &Event, actions: &mut Vec<Action>) -> bool {
        let Some(o) = self.doc.overlay() else {
            return false;
        };
        let root = o.root;
        if self
            .frame
            .as_ref()
            .is_some_and(|f| f.layout.overlay == Some((root.id(), None)))
        {
            self.cancel_press();
            actions.push(Action::Dismiss(root));
            return matches!(
                event,
                Event::PointerButton { .. } | Event::TouchDown { .. } | Event::Access(_)
            ) || matches!(event,Event::Key(k) if !k.modifiers.ctrl && !k.modifiers.logo);
        }
        let inside = |x, y| {
            self.hit_test(x, y)
                .is_some_and(|n| crate::overlay::within(&self.doc, n, root.id()))
        };
        match event {
            Event::PointerButton {
                pressed: true,
                button,
            } => {
                let Some((x, y)) = self.pointer else {
                    return true;
                };
                if inside(x, y) {
                    return false;
                }
                if *button == Button::Right
                    && self.hit_test(x, y).and_then(|n| self.handler(n)).is_some()
                {
                    return false;
                }
                self.gestures.keyboard = false;
            }
            Event::TouchDown { x, y, .. } if !inside(*x, *y) => self.gestures.keyboard = false,
            Event::Key(k) if k.pressed && k.key == Key::Tab => self.gestures.keyboard = true,
            Event::Focus(false) => {
                actions.push(Action::Dismiss(root));
                return false;
            }
            _ => return false,
        }
        self.cancel_press();
        actions.push(Action::Dismiss(root));
        true
    }

    pub(crate) fn menu_key(&mut self, key: &KeyEvent) -> bool {
        if key.modifiers.ctrl || key.modifiers.alt || key.modifiers.logo {
            return false;
        }
        let Some(o) = self.doc.overlay() else {
            return false;
        };
        let root = o.root.id();
        if self.focused().is_some_and(|n| self.takes_typing(n)) {
            return false;
        }
        let mut order = self.doc.descendants(root);
        let ranks = self.tree_order();
        order.retain(|&n| {
            self.rendered(n)
                && self.focusable(n)
                && self.doc.element(n).is_some_and(|e| {
                    matches!(
                        e.get_attr("role"),
                        Some("menuitem" | "menuitemcheckbox" | "menuitemradio" | "option")
                    ) && crate::overlay::available(&self.doc, n)
                })
        });
        order.sort_by_key(|&n| ranks[n]);
        let len = order.len();
        if len == 0 {
            return false;
        }
        let at = order
            .iter()
            .position(|&n| Some(n) == self.focused())
            .unwrap_or(len - 1);
        let index = match key.key {
            Key::Down => (at + 1) % len,
            Key::Up => (at + len - 1) % len,
            Key::Home => 0,
            Key::End => len - 1,
            Key::Char(c) => {
                let initial = c.to_lowercase().to_string();
                let Some(i) = (1..=len).map(|d| (at + d) % len).find(|&i| {
                    let n = order[i];
                    self.doc
                        .element(n)
                        .and_then(|el| el.get_attr("aria-label"))
                        .or_else(|| {
                            self.doc
                                .descendants(n)
                                .into_iter()
                                .find_map(|k| self.doc.text(k))
                        })
                        .is_some_and(|s| s.trim_start().to_lowercase().starts_with(&initial))
                }) else {
                    return true;
                };
                i
            }
            _ => return false,
        };
        let n = order[index];
        self.focus(Some(n), true);
        self.scroll_into_view(n);
        true
    }
}
