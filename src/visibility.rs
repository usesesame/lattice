use crate::dom::{Document, NodeId, NodeRef, State};
use crate::layout::{LayoutResult, Rect};
use crate::style::cascade::StyleResult;
use crate::style::computed::{ComputedStyle, ContentVisibility};
use std::collections::{HashMap, HashSet};
use taffy::Size;

pub const MAX_PASSES: usize = 4;
pub const MAX_PENDING_FRAMES: usize = 16;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Visibility {
    relevant: HashSet<NodeRef>,
    remembered: HashMap<NodeRef, (f32, f32)>,
    pending_frames: usize,
}

fn intrinsic(style: &ComputedStyle, remembered: Option<(f32, f32)>) -> Size<f32> {
    let axis = |i: usize, last: Option<f32>| match style.contain_intrinsic[i] {
        Some(s) if s.remembered => last.unwrap_or(s.px),
        Some(s) => s.px,
        None => 0.0,
    };
    Size {
        width: axis(0, remembered.map(|r| r.0)),
        height: axis(1, remembered.map(|r| r.1)),
    }
}

fn reaches(a: Rect, b: Rect) -> bool {
    a.x <= b.x + b.width && b.x <= a.x + a.width && a.y <= b.y + b.height && b.y <= a.y + a.height
}

fn clipped(a: Rect, clip: Rect, axes: (bool, bool)) -> Rect {
    let mut r = a;
    if axes.0 {
        let x0 = r.x.max(clip.x);
        let x1 = (r.x + r.width).min(clip.x + clip.width);
        r.x = x0;
        r.width = x1 - x0;
    }
    if axes.1 {
        let y0 = r.y.max(clip.y);
        let y1 = (r.y + r.height).min(clip.y + clip.height);
        r.y = y0;
        r.height = y1 - y0;
    }
    r
}

impl Visibility {
    pub fn settle(&mut self, unsettled: bool) -> bool {
        self.pending_frames = if unsettled {
            self.pending_frames.saturating_add(1)
        } else {
            0
        };
        unsettled && self.pending_frames < MAX_PENDING_FRAMES
    }

    pub fn is_empty(&self) -> bool {
        self.relevant.is_empty() && self.remembered.is_empty()
    }

    pub fn skips(&self, doc: &Document, styles: &StyleResult) -> HashMap<NodeId, Size<f32>> {
        let mut out = HashMap::new();
        for node in 0..doc.len() {
            let Some(style) = styles.style(node) else {
                continue;
            };
            if doc.element(node).is_none() || node == doc.root() {
                continue;
            }
            let Some(handle) = doc.handle(node) else {
                continue;
            };
            let skip = match style.content_visibility {
                ContentVisibility::Visible => false,
                ContentVisibility::Hidden => true,
                ContentVisibility::Auto => !self.relevant.contains(&handle),
            };
            if skip {
                out.insert(
                    node,
                    intrinsic(style, self.remembered.get(&handle).copied()),
                );
            }
        }
        out
    }

    pub fn observe(
        &mut self,
        doc: &Document,
        styles: &StyleResult,
        layout: &LayoutResult,
        viewport: (f32, f32),
        skipped: &HashMap<NodeId, Size<f32>>,
    ) -> bool {
        let screen = Rect {
            x: 0.0,
            y: 0.0,
            width: viewport.0,
            height: viewport.1,
        };
        let mut focused: HashSet<NodeId> = HashSet::new();
        for node in 0..doc.len() {
            if doc.element(node).is_some()
                && (doc.state(node).contains(State::FOCUS)
                    || doc.state(node).contains(State::REVEAL))
            {
                let mut at = Some(node);
                while let Some(n) = at {
                    if !focused.insert(n) {
                        break;
                    }
                    at = doc.parent(n);
                }
            }
        }
        let mut relevant = HashSet::new();
        for node in 0..doc.len() {
            let Some(style) = styles.style(node) else {
                continue;
            };
            if style.content_visibility != ContentVisibility::Auto || doc.element(node).is_none() {
                continue;
            }
            let (Some(handle), Some(b)) = (doc.handle(node), layout.get(node)) else {
                continue;
            };
            if !skipped.contains_key(&node) {
                let c = b.content_box();
                self.remembered.insert(handle, (c.width, c.height));
            }
            let mut rect = b.border_box;
            let mut shown = true;
            let mut at = layout.containing_block(node);
            while let Some(a) = at {
                if let (Some(ab), Some(astyle)) = (layout.get(a), styles.style(a)) {
                    let axes = crate::scroll::clips(astyle);
                    if axes.0 || axes.1 {
                        let clip = ab.padding_box();
                        if !reaches(rect, clip) {
                            shown = false;
                            break;
                        }
                        rect = clipped(rect, clip, axes);
                    }
                }
                at = layout.containing_block(a);
            }
            if (shown && reaches(rect, screen)) || focused.contains(&node) {
                relevant.insert(handle);
            }
        }
        self.remembered
            .retain(|h, _| doc.resolve(*h).is_some_and(|n| doc.element(n).is_some()));
        let changed = relevant != self.relevant;
        self.relevant = relevant;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_cap_counts_only_unsettled_frames_in_a_row() {
        let mut v = Visibility::default();
        for _ in 1..MAX_PENDING_FRAMES {
            assert!(v.settle(true));
        }
        assert!(!v.settle(true));
        assert!(!v.settle(false));
        assert!(v.settle(true));
    }
}
