use super::{NodeId, View};
use crate::dom::NodeRef;
use crate::layout::TextMeasure;

const STIFFNESS: f64 = 36.0;
const FIRST_STEP: f64 = 1.0 / 120.0;

#[derive(Clone, Copy, Debug, Default)]
struct Axis {
    left: f64,
    speed: f64,
    held: f64,
}

impl Axis {
    fn push(&mut self, by: f64) {
        if by * self.left < 0.0 {
            *self = Self::default();
        }
        self.left += by;
    }

    fn advance(&mut self, time: f64, scale: f64) -> f64 {
        let lean = self.speed - STIFFNESS * self.left;
        let fade = (-STIFFNESS * time).exp();
        let left = -(lean * time - self.left) * fade;
        let done = left * self.left <= 0.0 || left.abs() * scale < 0.5;
        let moved = if done { self.left } else { self.left - left };
        self.speed = if done {
            0.0
        } else {
            (self.speed - STIFFNESS * lean * time) * fade
        };
        self.left -= moved;
        self.held += moved;
        let shown = if done {
            self.held
        } else {
            (self.held * scale).round() / scale
        };
        self.held -= shown;
        shown
    }

    fn done(&self) -> bool {
        self.left == 0.0
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Glide {
    pub(super) node: NodeRef,
    x: Axis,
    y: Axis,
    at: Option<f64>,
}

impl<M: TextMeasure> View<M> {
    pub(super) fn wheel(&mut self, start: Option<NodeId>, dx: f32, dy: f32) -> bool {
        if !dx.is_finite() || !dy.is_finite() {
            return false;
        }
        if self.stylist.env.reduced_motion {
            return self.scroll_chain(start, dx, dy);
        }
        let mut target = None;
        self.along_chain(start, dx, dy, |view, node, dx, dy| {
            let room = view.has_room(node, dx, dy);
            if room {
                target = view.doc.handle(node).map(|handle| (handle, dx, dy));
            }
            room
        });
        let Some((node, dx, dy)) = target else {
            return false;
        };
        let glide = self
            .glide
            .take()
            .filter(|glide| glide.node == node)
            .unwrap_or(Glide {
                node,
                x: Axis::default(),
                y: Axis::default(),
                at: None,
            });
        let glide = self.glide.insert(glide);
        glide.x.push(f64::from(dx));
        glide.y.push(f64::from(dy));
        true
    }

    fn has_room(&self, node: NodeId, dx: f32, dy: f32) -> bool {
        let Some(scroller) = self.scroller(node) else {
            return false;
        };
        let now = self.scroll_offset(node);
        let room = |on: bool, by: f32, at: f32, max: f32| {
            on && ((by > 0.0 && at < max) || (by < 0.0 && at > 0.0))
        };
        room(scroller.axes.0, dx, now.0, scroller.max.0)
            || room(scroller.axes.1, dy, now.1, scroller.max.1)
    }

    pub(super) fn advance_glide(&mut self) {
        let Some(mut glide) = self.glide.take() else {
            return;
        };
        if let Some((x, y)) = self.pointer
            && self.frame_revision == self.doc.revision()
        {
            self.set_hover(self.hit_test(x, y));
        }
        let Some(node) = self
            .doc
            .resolve(glide.node)
            .filter(|&node| self.doc.in_modal(node))
        else {
            return;
        };
        let time = glide.at.map_or(FIRST_STEP, |at| (self.now - at).max(0.0));
        glide.at = Some(self.now);
        let scale = f64::from(self.scale).max(f64::MIN_POSITIVE);
        let dx = glide.x.advance(time, scale) as f32;
        let dy = glide.y.advance(time, scale) as f32;
        let still = dx == 0.0 && dy == 0.0;
        let moved = !still && self.scroll_by(node, dx, dy);
        let done = glide.x.done() && glide.y.done();
        self.glide = (!done && (still || moved)).then_some(glide);
    }

    pub(crate) fn end_glide(&mut self, node: NodeRef) {
        self.glide.take_if(|glide| glide.node == node);
    }

    pub(super) fn gliding(&self) -> bool {
        self.glide.is_some()
    }
}
