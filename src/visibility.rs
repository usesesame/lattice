use crate::dom::{Document, NodeId, NodeRef};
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

#[derive(Clone, Copy)]
enum ClipChain {
    Box(Option<Rect>),
    Slow,
}

fn intersect_rects(a: Rect, b: Rect) -> Option<Rect> {
    let x0 = a.x.max(b.x);
    let x1 = (a.x + a.width).min(b.x + b.width);
    let y0 = a.y.max(b.y);
    let y1 = (a.y + a.height).min(b.y + b.height);
    (x0 <= x1 && y0 <= y1).then_some(Rect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

fn resolve_clip_chain(
    start: NodeId,
    styles: &StyleResult,
    layout: &LayoutResult,
    screen: Rect,
    cache: &mut HashMap<NodeId, ClipChain>,
) -> ClipChain {
    if let Some(&hit) = cache.get(&start) {
        return hit;
    }
    let mut chain = Vec::new();
    let mut at = Some(start);
    let mut current = ClipChain::Box(Some(screen));
    while let Some(a) = at {
        if let Some(&hit) = cache.get(&a) {
            current = hit;
            break;
        }
        chain.push(a);
        at = layout.containing_block(a);
    }
    for &a in chain.iter().rev() {
        current = match current {
            ClipChain::Slow => ClipChain::Slow,
            ClipChain::Box(eff) => {
                if let (Some(ab), Some(astyle)) = (layout.get(a), styles.style(a)) {
                    let axes = crate::scroll::clips(astyle);
                    if axes.0 && axes.1 {
                        ClipChain::Box(eff.and_then(|r| intersect_rects(r, ab.padding_box())))
                    } else if axes.0 || axes.1 {
                        ClipChain::Slow
                    } else {
                        ClipChain::Box(eff)
                    }
                } else {
                    ClipChain::Box(eff)
                }
            }
        };
        cache.insert(a, current);
    }
    current
}

fn reaches_slow(
    node: NodeId,
    mut rect: Rect,
    styles: &StyleResult,
    layout: &LayoutResult,
    screen: Rect,
) -> bool {
    let mut at = layout.containing_block(node);
    while let Some(a) = at {
        if let (Some(ab), Some(astyle)) = (layout.get(a), styles.style(a)) {
            let axes = crate::scroll::clips(astyle);
            if axes.0 || axes.1 {
                let clip = ab.padding_box();
                if !reaches(rect, clip) {
                    return false;
                }
                rect = clipped(rect, clip, axes);
            }
        }
        at = layout.containing_block(a);
    }
    reaches(rect, screen)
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
        for &node in styles.cv_nodes() {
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
        for node in doc.focus_nodes().chain(doc.reveal_nodes()) {
            if doc.element(node).is_some() {
                let mut at = Some(node);
                while let Some(n) = at {
                    if !focused.insert(n) {
                        break;
                    }
                    at = doc.parent(n);
                }
            }
        }
        let mut clip_cache: HashMap<NodeId, ClipChain> = HashMap::new();
        let mut relevant = HashSet::new();
        for &node in styles.cv_nodes() {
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
            if focused.contains(&node) {
                relevant.insert(handle);
                continue;
            }
            let shown = if b.border_box.width < 0.0 || b.border_box.height < 0.0 {
                reaches_slow(node, b.border_box, styles, layout, screen)
            } else if let Some(cb) = layout.containing_block(node) {
                match resolve_clip_chain(cb, styles, layout, screen, &mut clip_cache) {
                    ClipChain::Box(Some(eff)) => reaches(b.border_box, eff),
                    ClipChain::Box(None) => false,
                    ClipChain::Slow => reaches_slow(node, b.border_box, styles, layout, screen),
                }
            } else {
                reaches(b.border_box, screen)
            };
            if shown {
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
