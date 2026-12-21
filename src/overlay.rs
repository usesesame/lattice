use crate::{
    dom::{Document, NodeId, NodeRef},
    layout::{LayoutResult, Rect},
    style::cascade::StyleResult,
    transform::Matrix,
    view::ContextRequest,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Anchor {
    Point(f32, f32),
    Element(String),
    Context(ContextRequest),
}

impl Anchor {
    pub(crate) fn style_popup(&self, element: &mut crate::dom::Element) {
        let list = matches!(self, Self::Element(_)) && element.get_attr("role") == Some("listbox");
        let style = element.inline_style.get_or_insert_default();
        style.push_str(";position:fixed;left:0;top:0;right:auto;bottom:auto;box-sizing:border-box;min-width:0;min-height:0;max-width:calc(100vw - 16px);overflow:hidden auto;overscroll-behavior:contain");
        style.push_str(if list {
            ";max-height:min(calc(100vh - 16px),clamp(72px,calc(50vh - 40px),360px))"
        } else {
            ";max-height:calc(100vh - 16px)"
        });
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Overlay {
    pub root: NodeRef,
    pub anchor: Anchor,
    pub trigger: Option<NodeRef>,
}

impl Overlay {
    pub fn new(doc: &Document, root: NodeRef, anchor: Anchor) -> Self {
        let trigger = match &anchor {
            Anchor::Context(req) => Some(req.target),
            Anchor::Element(id) => doc
                .descendants(doc.root())
                .into_iter()
                .find(|&n| doc.element(n).is_some_and(|e| e.id.as_ref() == Some(id)))
                .and_then(|n| doc.handle(n)),
            Anchor::Point(..) => None,
        };
        Self {
            root,
            anchor,
            trigger,
        }
    }
    pub(crate) fn sibling_trigger(&self, doc: &Document, hit: NodeId) -> bool {
        if !matches!(self.anchor, Anchor::Element(_)) {
            return false;
        }
        let group = |n| {
            doc.element(n)
                .and_then(|el| el.get_attr("data-overlay-group"))
                .filter(|g| !g.is_empty())
        };
        let Some(trigger) = self.trigger.and_then(|h| doc.resolve(h)) else {
            return false;
        };
        let Some(name) = group(trigger) else {
            return false;
        };
        std::iter::once(hit).chain(doc.ancestors(hit)).any(|n| {
            n != trigger && group(n) == Some(name) && !doc.is_disabled(n) && available(doc, n)
        })
    }

    pub(crate) fn rebind(&self, source: &Document, copy: &Document) -> Option<Self> {
        let handle = |h| copy.handle(source.resolve(h)?);
        let root = handle(self.root)?;
        let trigger = self.trigger.and_then(handle);
        let mut anchor = self.anchor.clone();
        if let Anchor::Context(request) = &mut anchor
            && request.document == source.doc_id()
            && let Some(target) = trigger
        {
            request.document = copy.doc_id();
            request.target = target;
        }
        Some(Self {
            root,
            anchor,
            trigger,
        })
    }

    fn place(
        &self,
        doc: &Document,
        styles: &StyleResult,
        layout: &LayoutResult,
        viewport: (f32, f32),
    ) -> Option<Matrix> {
        let root = doc.resolve(self.root)?;
        let b = layout.get(root)?.border_box;
        let (w, h) = viewport;
        let target = || {
            let n = doc.resolve(self.trigger?)?;
            if !styles.style(n)?.visible || doc.is_disabled(n) || !available(doc, n) {
                return None;
            }
            let mut r = layout.matrix(n).bounds(layout.get(n)?.border_box);
            for sc in &layout.scrollers {
                if doc.ancestors(n).any(|a| a == sc.node) {
                    r = crate::damage::intersect(r, layout.matrix(sc.node).bounds(sc.port))?;
                }
            }
            crate::damage::intersect(
                r,
                Rect {
                    x: 0.,
                    y: 0.,
                    width: w,
                    height: h,
                },
            )
        };
        let (x, y) = match &self.anchor {
            Anchor::Point(x, y) => (*x, *y),
            Anchor::Context(req) => {
                target()?;
                if req.document != doc.doc_id()
                    || !doc
                        .state(req.target.id())
                        .contains(crate::dom::State::CONTEXT_MENU)
                {
                    return None;
                }
                (req.x, req.y)
            }
            Anchor::Element(_) => {
                let r = target()?;
                let below = r.y + r.height + 6.;
                (
                    r.x + r.width - b.width,
                    if below + b.height > h - 8. && r.y > h - below {
                        r.y - 6. - b.height
                    } else {
                        below
                    },
                )
            }
        };
        if !x.is_finite() || !y.is_finite() || w <= 16. || h <= 16. {
            return None;
        }
        let left = x.clamp(8., (w - b.width - 8.).max(8.));
        let top = y.clamp(8., (h - b.height - 8.).max(8.));
        Some(Matrix::translate((left - b.x) as f64, (top - b.y) as f64))
    }
}

pub(crate) fn position(
    doc: &Document,
    styles: &StyleResult,
    layout: &mut LayoutResult,
    viewport: (f32, f32),
) {
    layout.overlay = None;
    let Some(overlay) = doc.overlay() else { return };
    let root = overlay.root.id();
    let offset = overlay.place(doc, styles, layout, viewport);
    layout.overlay = Some((root, offset));
    let Some(offset) = offset else { return };
    let mut stack = vec![(root, offset)];
    while let Some((n, parent)) = stack.pop() {
        let Some(b) = layout.get(n) else { continue };
        let m = if layout.transformed[n]
            && let Some(s) = styles.style(n)
        {
            parent.compose(s.transform.at(b.border_box, s.transform_origin))
        } else {
            parent
        };
        stack.extend(b.children.iter().map(|&child| (child, m)));
        layout.world[n] = m;
    }
}

pub(crate) fn available(doc: &Document, n: NodeId) -> bool {
    !std::iter::once(n).chain(doc.ancestors(n)).any(|a| {
        doc.element(a).is_some_and(|e| {
            ["aria-hidden", "aria-disabled"].iter().any(|k| {
                e.get_attr(k)
                    .is_some_and(|s| s.eq_ignore_ascii_case("true"))
            })
        })
    })
}

pub(crate) fn within(doc: &Document, node: NodeId, root: NodeId) -> bool {
    root == node || doc.ancestors(node).any(|n| n == root)
}
