use super::*;
use crate::control::{Range, THUMB, input};

#[derive(Clone, Copy)]
pub(super) struct RangeDrag {
    pub handle: NodeRef,
    offset: Option<f32>,
}

impl<M: TextMeasure> View<M> {
    pub(super) fn available_control(&self, n: NodeId) -> bool {
        self.focusable(n)
            && self.reachable(n)
            && self
                .doc
                .overlay()
                .is_none_or(|o| crate::overlay::within(&self.doc, n, o.root.id()))
            && !self.doc.element(n).is_some_and(|el| {
                el.get_attr("aria-disabled")
                    .is_some_and(|s| s.eq_ignore_ascii_case("true"))
            })
    }

    pub(super) fn range_at(&self, n: NodeId) -> Option<Range> {
        let el = self.doc.element(n)?;
        let range = Range::from_element(el)?;
        (self.available_control(n)
            && el.get_attr("readonly").is_none()
            && el
                .get_attr("aria-readonly")
                .is_none_or(|s| !s.eq_ignore_ascii_case("true")))
        .then_some(range)
    }

    pub(super) fn range_change(
        &self,
        n: NodeId,
        range: Range,
        value: f64,
        actions: &mut Vec<Action>,
    ) -> bool {
        if !value.is_finite() {
            return false;
        }
        let next = range.snap(value);
        if next == range.value {
            return false;
        }
        actions.push(Action::Input {
            target: n,
            value: Secret::from(next.to_string().as_str()),
        });
        true
    }

    fn range_position(&self, n: NodeId, x: f32, y: f32) -> Option<(f32, f32, f32)> {
        let frame = self.frame.as_ref()?;
        let r = frame.layout.get(n)?.content_box();
        let diameter = r.width.min(r.height).min(THUMB);
        let width = r.width - diameter;
        let local = frame.layout.matrix(n).inverse()?.point(x, y).0;
        (local.is_finite() && width > 0. && diameter > 0.).then_some((
            local - r.x - diameter * 0.5,
            width,
            diameter,
        ))
    }

    pub(super) fn range_drag(&self, n: NodeId, x: f32, y: f32) -> Option<RangeDrag> {
        let range = self.range_at(n)?;
        let (position, width, diameter) = self.range_position(n, x, y)?;
        let delta = position - range.fraction() * width;
        Some(RangeDrag {
            handle: self.doc.handle(n)?,
            offset: (delta.abs() <= diameter * 0.5).then_some(delta),
        })
    }

    pub(super) fn track_range(
        &self,
        drag: RangeDrag,
        x: f32,
        y: f32,
        start: bool,
        actions: &mut Vec<Action>,
    ) -> bool {
        let Some(n) = self.doc.resolve(drag.handle) else {
            return false;
        };
        let Some(range) = self.range_at(n) else {
            return false;
        };
        if start && drag.offset.is_some() {
            return true;
        }
        let Some((position, width, _)) = self.range_position(n, x, y) else {
            return false;
        };
        let fraction = ((position - drag.offset.unwrap_or_default()) / width).clamp(0., 1.);
        self.range_change(
            n,
            range,
            range.min + f64::from(fraction) * (range.max - range.min),
            actions,
        );
        true
    }

    fn radio_group(&self, n: NodeId) -> Option<(Option<NodeId>, &str)> {
        let el = self.doc.element(n)?;
        if !input(el, "radio") {
            return None;
        }
        let name = el.get_attr("name").filter(|s| !s.is_empty())?;
        let owner = self
            .doc
            .ancestors(n)
            .find(|&a| self.doc.element(a).is_some_and(|e| e.tag == "form"));
        Some((owner, name))
    }

    pub(super) fn group_tab_stops(&self, order: &mut Vec<NodeId>) {
        let mut stops = HashMap::new();
        for &n in order.iter() {
            if let Some(group) = self.radio_group(n) {
                let stop = stops.entry(group).or_insert(n);
                if self.doc.state(n).contains(State::CHECKED) {
                    *stop = n;
                }
            }
        }
        if !stops.is_empty() {
            order.retain(|&n| self.radio_group(n).is_none_or(|g| stops[&g] == n));
        }
    }

    pub(super) fn control_key(&mut self, key: &KeyEvent, actions: &mut Vec<Action>) -> bool {
        if key.modifiers.ctrl || key.modifiers.alt || key.modifiers.logo {
            return false;
        }
        let Some(n) = self.focused() else {
            return false;
        };
        if let Some(r) = self.range_at(n) {
            let next = match key.key {
                Key::Home => r.min,
                Key::End => r.max,
                Key::PageDown => r.value - r.jump(),
                Key::PageUp => r.value + r.jump(),
                Key::Left | Key::Down => r.value - r.increment(),
                Key::Right | Key::Up => r.value + r.increment(),
                _ => return false,
            };
            self.range_change(n, r, next, actions);
            return true;
        }
        let back = match key.key {
            Key::Left | Key::Up => true,
            Key::Right | Key::Down => false,
            _ => return false,
        };
        let Some(group) = self.radio_group(n) else {
            return false;
        };
        if !self.available_control(n) {
            return false;
        }
        let members: Vec<_> = self
            .focus_order()
            .into_iter()
            .filter(|&m| self.radio_group(m) == Some(group) && self.available_control(m))
            .collect();
        let Some(i) = members.iter().position(|&m| m == n) else {
            return false;
        };
        let next = members[(i + if back { members.len() - 1 } else { 1 }) % members.len()];
        if next != n && self.focus(Some(next), true) {
            self.bring_into_view(next);
            actions.push(Action::FocusChanged(Some(next)));
            actions.push(Action::Click(next));
        }
        true
    }

    pub(super) fn label_target(&self, n: NodeId) -> Option<NodeId> {
        for a in std::iter::once(n).chain(self.doc.ancestors(n)) {
            let Some(el) = self.doc.element(a) else {
                continue;
            };
            if el.tag == "label" {
                let target = if let Some(id) = el.get_attr("for") {
                    if id.is_empty() {
                        return None;
                    }
                    let mut matches =
                        self.doc
                            .descendants(self.doc.root())
                            .into_iter()
                            .filter(|&m| {
                                self.doc
                                    .element(m)
                                    .is_some_and(|e| e.id.as_deref() == Some(id))
                            });
                    let target = matches.next()?;
                    if matches.next().is_some() {
                        return None;
                    }
                    target
                } else {
                    let mut matches = self.doc.descendants(a).into_iter().filter(|&m| {
                        self.doc.element(m).is_some_and(|e| {
                            matches!(e.tag.as_str(), "input" | "textarea" | "select" | "button")
                                && !input(e, "hidden")
                        })
                    });
                    let target = matches.next()?;
                    if matches.next().is_some() {
                        return None;
                    }
                    target
                };
                let control = self.doc.element(target)?;
                return (matches!(
                    control.tag.as_str(),
                    "input" | "textarea" | "select" | "button"
                ) && self.available_control(target))
                .then_some(target);
            }
            if self.tab_index(a).is_some()
                || self.editable(a)
                || matches!(
                    el.tag.as_str(),
                    "button" | "input" | "select" | "textarea" | "a" | "summary"
                )
                || el.get_attr("role").is_some_and(|role| {
                    matches!(role, "button" | "link" | "switch" | "checkbox" | "radio")
                })
            {
                break;
            }
        }
        None
    }

    pub(super) fn click_control(
        &mut self,
        n: NodeId,
        label: Option<NodeRef>,
        actions: &mut Vec<Action>,
    ) {
        if self.doc.element(n).is_some_and(|el| input(el, "range")) {
            return;
        }
        let target = self.label_target(n);
        if label != target.and_then(|m| self.doc.handle(m)) {
            return;
        }
        if let Some(target) = target {
            if self.focus(Some(target), self.takes_typing(target)) {
                actions.push(Action::FocusChanged(self.focused()));
            }
            self.bring_into_view(target);
            if self.activates(target, &Key::Space) {
                actions.push(Action::Click(target));
            }
        } else {
            actions.push(Action::Click(n));
        }
    }
}
