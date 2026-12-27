use crate::dom::{Document, Element, NodeId, NodeRef};
use crate::layout::TextMeasure;
pub use crate::overlay::Anchor;
use crate::platform::{self, ClipboardRequest, KeyEvent, PlatformError, Reply, WindowOptions};
use crate::raster::Canvas;
use crate::secret::Secret;
use crate::style::cascade::Stylist;
use crate::view::{Action, ContextRequest, View};
type ContextHandler<Msg> = Rc<dyn Fn(ContextRequest) -> Msg>;
use std::any::Any;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

type ClickHandler<Msg> = Rc<dyn Fn() -> Msg>;
type KeyHandler<Msg> = Rc<dyn Fn(&KeyEvent) -> Option<Msg>>;
type InputHandler<Msg> = Rc<dyn Fn(String) -> Msg>;
type SecretInputHandler<Msg> = Rc<dyn Fn(Secret) -> Msg>;

trait MemoDep: Any {
    fn as_any(&self) -> &dyn Any;
    fn eq_dep(&self, other: &dyn MemoDep) -> bool;
}

impl<T: PartialEq + 'static> MemoDep for T {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn eq_dep(&self, other: &dyn MemoDep) -> bool {
        other
            .as_any()
            .downcast_ref::<T>()
            .is_some_and(|rhs| self == rhs)
    }
}

pub struct Memo<Msg> {
    key: String,
    dep: Option<Box<dyn MemoDep>>,
    build: Box<dyn FnOnce() -> El<Msg>>,
}

pub enum Child<Msg> {
    Element(Box<El<Msg>>),
    Text(String),
    Memo(Memo<Msg>),
}

mod lists;
mod picker;
pub use picker::{Choice, Picker, PickerEvent, PickerView};
mod selection;
pub use selection::{CollectionOrder, Selection, SelectionChange};
mod navigation;
pub(crate) use lists::ListDriver;
pub use lists::{RowHeight, virtual_list};
pub(crate) use navigation::Environment;
use std::cell::RefCell;

impl<Msg: 'static> Child<Msg> {
    fn map_rc<B: 'static>(self, f: &Rc<dyn Fn(Msg) -> B>) -> Child<B> {
        match self {
            Child::Element(e) => Child::Element(Box::new(e.map_rc(f))),
            Child::Text(t) => Child::Text(t),
            Child::Memo(memo) => {
                let f = f.clone();
                let build = memo.build;
                Child::Memo(Memo {
                    key: memo.key,
                    dep: None,
                    build: Box::new(move || build().map_rc(&f)),
                })
            }
        }
    }
}

pub struct El<Msg> {
    history: bool,
    checkbox: Option<(bool, bool)>,
    anchor: Option<Anchor>,
    modal: Option<(String, String)>,
    list: Option<Box<lists::Spec<Msg>>>,
    element: Element,
    key: Option<String>,
    children: Vec<Child<Msg>>,
    dismiss: Option<ClickHandler<Msg>>,
    on_context: Option<ContextHandler<Msg>>,
    on_click: Option<ClickHandler<Msg>>,
    on_key: Option<KeyHandler<Msg>>,
    on_input: Option<InputHandler<Msg>>,
    on_secret_input: Option<SecretInputHandler<Msg>>,
}

pub fn el<Msg>(tag: &str) -> El<Msg> {
    El {
        history: false,
        element: Element::new(tag),
        checkbox: None,
        list: None,
        key: None,
        children: Vec::new(),
        anchor: None,
        modal: None,
        dismiss: None,
        on_context: None,
        on_click: None,
        on_key: None,
        on_input: None,
        on_secret_input: None,
    }
}

pub fn text<Msg>(content: impl Into<String>) -> Child<Msg> {
    Child::Text(content.into())
}

pub fn memo<D, F, Msg>(key: impl ToString, dep: D, build: F) -> Child<Msg>
where
    D: PartialEq + 'static,
    F: FnOnce() -> El<Msg> + 'static,
    Msg: 'static,
{
    Child::Memo(Memo {
        key: key.to_string(),
        dep: Some(Box::new(dep)),
        build: Box::new(build),
    })
}

impl<Msg> From<El<Msg>> for Child<Msg> {
    fn from(el: El<Msg>) -> Self {
        Child::Element(Box::new(el))
    }
}

impl<Msg> From<&str> for Child<Msg> {
    fn from(s: &str) -> Self {
        Child::Text(s.to_string())
    }
}

impl<Msg> From<String> for Child<Msg> {
    fn from(s: String) -> Self {
        Child::Text(s)
    }
}

impl<Msg: 'static> El<Msg> {
    pub fn key(mut self, key: impl ToString) -> Self {
        self.key = Some(key.to_string());
        self
    }

    pub fn id(mut self, id: &str) -> Self {
        self.element = self.element.id(id);
        self
    }

    pub fn class(mut self, names: &str) -> Self {
        self.element = self.element.class(names);
        self
    }

    pub fn class_if(self, names: &str, on: bool) -> Self {
        if on { self.class(names) } else { self }
    }

    pub fn range(self, min: f64, max: f64, step: f64, value: f64) -> Self {
        self.attr("type", "range")
            .attr("min", &min.to_string())
            .attr("max", &max.to_string())
            .attr("step", &step.to_string())
            .attr("value", &value.to_string())
    }

    pub fn radio(self, name: &str, checked: bool) -> Self {
        self.attr("type", "radio")
            .attr("name", name)
            .attr_if("checked", "", checked)
    }

    pub fn switch(self, checked: bool) -> Self {
        self.checkbox(checked, false).attr("role", "switch")
    }

    pub fn checkbox(mut self, checked: bool, indeterminate: bool) -> Self {
        self.checkbox = Some((checked, indeterminate));
        self.attr("type", "checkbox")
    }

    pub fn attr(mut self, name: &str, value: &str) -> Self {
        self.element = self.element.attr(name, value);
        self
    }

    pub fn attr_if(self, name: &str, value: &str, on: bool) -> Self {
        if on { self.attr(name, value) } else { self }
    }

    pub fn style(mut self, css: &str) -> Self {
        self.element = self.element.style(css);
        self
    }

    pub fn edit_history(mut self) -> Self {
        self.history = true;
        self
    }

    pub fn secret_value(mut self, value: &Secret) -> Self {
        self.element = self.element.secret_value(value);
        self
    }

    pub fn graphic(mut self, graphic: std::sync::Arc<crate::svg::Graphic>) -> Self {
        self.element.graphic = Some(graphic);
        self
    }

    pub fn child(mut self, child: impl Into<Child<Msg>>) -> Self {
        self.children.push(child.into());
        self
    }

    pub fn children<C: Into<Child<Msg>>>(mut self, children: impl IntoIterator<Item = C>) -> Self {
        self.children.extend(children.into_iter().map(Into::into));
        self
    }

    pub fn text(self, content: impl Into<String>) -> Self {
        self.child(Child::Text(content.into()))
    }

    pub fn modal(mut self, title_id: &str, initial: &str, fallback: &str, dismiss: Msg) -> Self
    where
        Msg: Clone + 'static,
    {
        self.modal = Some((initial.into(), fallback.into()));
        self.dismiss = Some(Rc::new(move || dismiss.clone()));
        self.attr("role", "dialog")
            .attr("aria-modal", "true")
            .attr("aria-labelledby", title_id)
            .attr("tabindex", "-1")
    }

    pub fn overlay(mut self, anchor: Anchor, dismiss: Msg) -> Self
    where
        Msg: Clone + 'static,
    {
        self.anchor = Some(anchor);
        self.dismiss = Some(Rc::new(move || dismiss.clone()));
        self
    }

    pub fn on_context(mut self, f: impl Fn(ContextRequest) -> Msg + 'static) -> Self {
        self.on_context = Some(Rc::new(f));
        self
    }
    pub fn on_click(mut self, msg: Msg) -> Self
    where
        Msg: Clone,
    {
        self.on_click = Some(Rc::new(move || msg.clone()));
        self
    }

    pub fn on_click_with(mut self, f: impl Fn() -> Msg + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }

    pub fn on_key(mut self, f: impl Fn(&KeyEvent) -> Option<Msg> + 'static) -> Self {
        self.on_key = Some(Rc::new(f));
        self
    }

    pub fn on_input(mut self, f: impl Fn(String) -> Msg + 'static) -> Self {
        self.on_input = Some(Rc::new(f));
        self
    }

    pub fn on_secret_input(mut self, f: impl Fn(Secret) -> Msg + 'static) -> Self {
        self.on_secret_input = Some(Rc::new(f));
        self
    }

    pub fn map<B: 'static>(self, f: impl Fn(Msg) -> B + 'static) -> El<B> {
        self.map_rc(&(Rc::new(f) as Rc<dyn Fn(Msg) -> B>))
    }

    fn map_rc<B: 'static>(self, f: &Rc<dyn Fn(Msg) -> B>) -> El<B> {
        let dismiss = self.dismiss.map(|h| {
            let f = f.clone();
            Rc::new(move || f(h())) as ClickHandler<B>
        });
        let on_context = self.on_context.map(|h| {
            let f = f.clone();
            Rc::new(move |r| f(h(r))) as ContextHandler<B>
        });
        let on_click = self.on_click.map(|h| {
            let f = f.clone();
            Rc::new(move || f(h())) as ClickHandler<B>
        });
        let on_key = self.on_key.map(|h| {
            let f = f.clone();
            Rc::new(move |e: &KeyEvent| h(e).map(|m| f(m))) as KeyHandler<B>
        });
        let on_input = self.on_input.map(|h| {
            let f = f.clone();
            Rc::new(move |v: String| f(h(v))) as InputHandler<B>
        });
        let on_secret_input = self.on_secret_input.map(|h| {
            let f = f.clone();
            Rc::new(move |v: Secret| f(h(v))) as SecretInputHandler<B>
        });
        El {
            history: self.history,
            checkbox: self.checkbox,
            anchor: self.anchor,
            modal: self.modal,
            dismiss,
            element: self.element,
            list: self.list.map(|list| Box::new(list.map(f.clone()))),
            key: self.key,
            children: self.children.into_iter().map(|c| c.map_rc(f)).collect(),
            on_context,
            on_click,
            on_key,
            on_input,
            on_secret_input,
        }
    }
}

struct Handlers<Msg> {
    dismiss: Option<ClickHandler<Msg>>,
    on_context: Option<ContextHandler<Msg>>,
    on_click: Option<ClickHandler<Msg>>,
    on_key: Option<KeyHandler<Msg>>,
    on_input: Option<InputHandler<Msg>>,
    on_secret_input: Option<SecretInputHandler<Msg>>,
}

impl<Msg> Handlers<Msg> {
    fn takes_input(&self) -> bool {
        self.on_input.is_some() || self.on_secret_input.is_some()
    }
}

struct Mounted {
    node: NodeRef,
    tag: Option<String>,
    key: Option<String>,
    memo: Option<Box<dyn MemoDep>>,
    unique_keys: bool,
    children: Vec<Mounted>,
    #[cfg(feature = "bench-metrics")]
    subtree_nodes: usize,
    #[cfg(feature = "bench-metrics")]
    tracked_in_subtree: usize,
    #[cfg(feature = "bench-metrics")]
    tracked_gen: u64,
}

enum KeyBucket {
    One(usize),
    Many(VecDeque<usize>),
}

impl KeyBucket {
    fn push(&mut self, index: usize) {
        match self {
            KeyBucket::One(first) => {
                let mut q = VecDeque::with_capacity(2);
                q.push_back(*first);
                q.push_back(index);
                *self = KeyBucket::Many(q);
            }
            KeyBucket::Many(q) => q.push_back(index),
        }
    }

    fn pop(&mut self) -> Option<usize> {
        match self {
            KeyBucket::One(first) => {
                let out = *first;
                *self = KeyBucket::Many(VecDeque::new());
                Some(out)
            }
            KeyBucket::Many(q) => q.pop_front(),
        }
    }
}

pub struct Tree<Msg> {
    lists: HashMap<NodeRef, lists::List<Msg>>,
    navigation: navigation::Navigation,
    container: Option<NodeRef>,
    mounted: Vec<Mounted>,
    root_unique_keys: bool,
    handlers: HashMap<NodeRef, Handlers<Msg>>,
    warnings: Vec<String>,
    #[cfg(feature = "bench-metrics")]
    tracked_class: Option<String>,
    #[cfg(feature = "bench-metrics")]
    tracked_gen: u64,
    #[cfg(feature = "bench-metrics")]
    last_patch: crate::metrics::PatchMetrics,
}

impl<Msg: 'static> Tree<Msg> {
    pub fn new(doc: &Document, container: NodeId) -> Self {
        Tree {
            navigation: Default::default(),
            container: doc.handle(container),
            mounted: Vec::new(),
            lists: HashMap::new(),
            root_unique_keys: true,
            handlers: HashMap::new(),
            warnings: Vec::new(),
            #[cfg(feature = "bench-metrics")]
            tracked_class: None,
            #[cfg(feature = "bench-metrics")]
            tracked_gen: 0,
            #[cfg(feature = "bench-metrics")]
            last_patch: crate::metrics::PatchMetrics::default(),
        }
    }

    #[cfg(feature = "bench-metrics")]
    pub fn track_class(&mut self, class: &str) {
        self.tracked_class = Some(class.to_string());
        self.tracked_gen += 1;
    }

    #[cfg(feature = "bench-metrics")]
    fn count_tracked_in_mounted(&self, doc: &Document, m: &Mounted) -> usize {
        let own = usize::from(
            doc.resolve(m.node)
                .and_then(|id| doc.element(id))
                .is_some_and(|el| self.is_tracked(el)),
        );
        own + m
            .children
            .iter()
            .map(|c| self.count_tracked_in_mounted(doc, c))
            .sum::<usize>()
    }

    #[cfg(feature = "bench-metrics")]
    pub fn last_patch_metrics(&self) -> &crate::metrics::PatchMetrics {
        &self.last_patch
    }

    #[cfg(feature = "bench-metrics")]
    fn is_tracked(&self, element: &Element) -> bool {
        self.tracked_class
            .as_deref()
            .is_some_and(|class| element.has_class(class))
    }

    #[cfg(feature = "bench-metrics")]
    fn record_removed(&mut self, doc: &Document, roots: &[NodeId]) {
        for &root in roots {
            if root == doc.root() || !doc.is_live(root) {
                continue;
            }
            for node in doc.descendants(root) {
                self.last_patch.dom_nodes_removed += 1;
                if doc.element(node).is_some_and(|el| self.is_tracked(el)) {
                    self.last_patch.tracked_elements_removed += 1;
                }
            }
        }
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn root_node(&self, doc: &Document) -> Option<NodeId> {
        self.mounted.first().and_then(|m| doc.resolve(m.node))
    }

    fn remove_handlers(&mut self, m: &Mounted) {
        self.lists.remove(&m.node);
        self.handlers.remove(&m.node);
        for child in &m.children {
            self.remove_handlers(child);
        }
    }

    pub fn patch(&mut self, doc: &mut Document, root: El<Msg>) {
        self.warnings.clear();
        #[cfg(feature = "bench-metrics")]
        {
            self.last_patch = crate::metrics::PatchMetrics::default();
        }
        let Some(container) = self.container.and_then(|h| doc.resolve(h)) else {
            self.warnings
                .push("the app tree's container was removed, so nothing was built".into());
            self.mounted.clear();
            self.lists.clear();
            self.handlers.clear();
            return;
        };
        let old = std::mem::take(&mut self.mounted);
        let (mounted, unique_keys) = self.patch_children(
            doc,
            container,
            self.root_unique_keys,
            old,
            vec![Child::Element(Box::new(root))],
        );
        self.mounted = mounted;
        self.root_unique_keys = unique_keys;
    }

    fn mount_fresh(&mut self, doc: &mut Document, parent: NodeId, e: El<Msg>) -> Mounted {
        #[cfg(feature = "bench-metrics")]
        {
            self.last_patch.view_nodes_built += 1;
            self.last_patch.dom_nodes_created += 1;
            if self.is_tracked(&e.element) {
                self.last_patch.tracked_elements_built += 1;
                self.last_patch.tracked_elements_created += 1;
            }
        }
        let node = doc.append(parent, Element::new(&e.element.tag));
        let fresh = Mounted {
            node: doc.handle(node).expect("just added"),
            tag: Some(e.element.tag.clone()),
            key: None,
            memo: None,
            unique_keys: true,
            children: Vec::new(),
            #[cfg(feature = "bench-metrics")]
            subtree_nodes: 1,
            #[cfg(feature = "bench-metrics")]
            tracked_in_subtree: 0,
            #[cfg(feature = "bench-metrics")]
            tracked_gen: self.tracked_gen,
        };
        self.update_element(
            doc,
            fresh,
            e,
            #[cfg(feature = "bench-metrics")]
            false,
        )
    }

    fn patch_children(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        parent_unique_keys: bool,
        old: Vec<Mounted>,
        new: Vec<Child<Msg>>,
    ) -> (Vec<Mounted>, bool) {
        let owned = |m: &Mounted| {
            doc.resolve(m.node).is_some_and(|n| {
                doc.parent(n) == Some(parent)
                    && match &m.tag {
                        Some(t) => doc.element(n).is_some_and(|e| e.tag == *t),
                        None => doc.text(n).is_some(),
                    }
            })
        };
        let fast_positional = parent_unique_keys
            && !old.is_empty()
            && old.len() == new.len()
            && old.iter().zip(&new).all(|(o, n)| {
                owned(o)
                    && match (&o.key, n) {
                        (Some(ok), Child::Memo(m)) => ok == &m.key,
                        (Some(ok), Child::Element(e)) => {
                            e.key.as_deref() == Some(ok.as_str())
                                && o.tag.as_deref() == Some(e.element.tag.as_str())
                        }
                        _ => false,
                    }
            });
        let (mut reused, all_unique) = if fast_positional {
            (old.into_iter().map(Some).collect::<Vec<_>>(), true)
        } else {
            let mut live_old = Vec::with_capacity(old.len());
            for m in old {
                if owned(&m) {
                    live_old.push(m);
                } else {
                    self.remove_handlers(&m);
                }
            }
            let old = live_old;
            let mut keyed: HashMap<&str, KeyBucket> = HashMap::new();
            let mut unkeyed: Vec<usize> = Vec::new();
            for (i, m) in old.iter().enumerate() {
                match &m.key {
                    Some(k) => {
                        keyed
                            .entry(k.as_str())
                            .and_modify(|b| b.push(i))
                            .or_insert(KeyBucket::One(i));
                    }
                    None => unkeyed.push(i),
                }
            }
            let mut unkeyed = unkeyed.into_iter();
            let mut seen: HashSet<&str> = HashSet::new();
            let mut all_unique = true;
            let mut matches: Vec<Option<usize>> = Vec::with_capacity(new.len());
            for child in &new {
                let found = match child {
                    Child::Element(e) => match &e.key {
                        Some(k) => {
                            if !seen.insert(k.as_str()) {
                                all_unique = false;
                                self.warnings.push(format!(
                                    "duplicate key {k:?} under one parent; repeats are matched by position"
                                ));
                            }
                            keyed
                                .get_mut(k.as_str())
                                .and_then(KeyBucket::pop)
                                .filter(|i| old[*i].tag.as_deref() == Some(e.element.tag.as_str()))
                        }
                        None => unkeyed
                            .next()
                            .filter(|i| old[*i].tag.as_deref() == Some(e.element.tag.as_str())),
                    },
                    Child::Memo(memo) => {
                        if !seen.insert(memo.key.as_str()) {
                            all_unique = false;
                            self.warnings.push(format!(
                                "duplicate key {:?} under one parent; repeats are matched by position",
                                memo.key
                            ));
                        }
                        keyed.get_mut(memo.key.as_str()).and_then(KeyBucket::pop)
                    }
                    Child::Text(_) => unkeyed.next().filter(|i| old[*i].tag.is_none()),
                };
                matches.push(found);
            }
            drop(keyed);
            let mut old: Vec<Option<Mounted>> = old.into_iter().map(Some).collect();
            let reused: Vec<Option<Mounted>> = matches
                .iter()
                .map(|m| m.and_then(|i| old[i].take()))
                .collect();
            let mut gone: Vec<NodeId> = Vec::new();
            for m in old.into_iter().flatten() {
                self.remove_handlers(&m);
                if let Some(id) = doc.resolve(m.node) {
                    gone.push(id);
                }
            }
            #[cfg(feature = "bench-metrics")]
            self.record_removed(doc, &gone);
            doc.remove_all(&gone);
            (reused, all_unique)
        };
        let mut out = Vec::with_capacity(new.len());
        for (child, previous) in new.into_iter().zip(reused.iter_mut()) {
            let mounted = match (child, previous.take()) {
                (Child::Text(t), Some(m)) => {
                    #[cfg(feature = "bench-metrics")]
                    let rev_before = doc.revision();
                    doc.set_text(m.node.id(), &t);
                    #[cfg(feature = "bench-metrics")]
                    {
                        self.last_patch.view_nodes_built += 1;
                        self.last_patch.dom_nodes_reused += 1;
                        if doc.revision() != rev_before {
                            self.last_patch.dom_nodes_mutated += 1;
                        }
                    }
                    m
                }
                (Child::Text(t), None) => {
                    #[cfg(feature = "bench-metrics")]
                    {
                        self.last_patch.view_nodes_built += 1;
                        self.last_patch.dom_nodes_created += 1;
                    }
                    let node = doc.append_text(parent, &t);
                    Mounted {
                        node: doc.handle(node).expect("just added"),
                        tag: None,
                        key: None,
                        memo: None,
                        unique_keys: true,
                        children: Vec::new(),
                        #[cfg(feature = "bench-metrics")]
                        subtree_nodes: 1,
                        #[cfg(feature = "bench-metrics")]
                        tracked_in_subtree: 0,
                        #[cfg(feature = "bench-metrics")]
                        tracked_gen: self.tracked_gen,
                    }
                }
                (Child::Element(e), Some(m)) => {
                    #[cfg(feature = "bench-metrics")]
                    {
                        self.last_patch.view_nodes_built += 1;
                        self.last_patch.dom_nodes_reused += 1;
                        if self.is_tracked(&e.element) {
                            self.last_patch.tracked_elements_built += 1;
                            self.last_patch.tracked_elements_reused += 1;
                        }
                    }
                    self.update_element(
                        doc,
                        m,
                        *e,
                        #[cfg(feature = "bench-metrics")]
                        true,
                    )
                }
                (Child::Element(e), None) => self.mount_fresh(doc, parent, *e),
                (Child::Memo(memo), Some(m)) => {
                    let hit = memo
                        .dep
                        .as_deref()
                        .zip(m.memo.as_deref())
                        .is_some_and(|(new_d, old_d)| old_d.eq_dep(new_d));
                    if hit {
                        #[cfg(feature = "bench-metrics")]
                        let mut m = m;
                        #[cfg(feature = "bench-metrics")]
                        {
                            if m.tracked_gen != self.tracked_gen {
                                m.tracked_in_subtree = self.count_tracked_in_mounted(doc, &m);
                                m.tracked_gen = self.tracked_gen;
                            }
                            self.last_patch.dom_nodes_reused += m.subtree_nodes;
                            self.last_patch.tracked_elements_reused += m.tracked_in_subtree;
                        }
                        m
                    } else {
                        let Memo { key, dep, build } = memo;
                        let mut e = build();
                        e.key = Some(key);
                        if m.tag.as_deref() == Some(e.element.tag.as_str()) {
                            #[cfg(feature = "bench-metrics")]
                            {
                                self.last_patch.view_nodes_built += 1;
                                self.last_patch.dom_nodes_reused += 1;
                                if self.is_tracked(&e.element) {
                                    self.last_patch.tracked_elements_built += 1;
                                    self.last_patch.tracked_elements_reused += 1;
                                }
                            }
                            let mut updated = self.update_element(
                                doc,
                                m,
                                e,
                                #[cfg(feature = "bench-metrics")]
                                true,
                            );
                            updated.memo = dep;
                            updated
                        } else {
                            self.remove_handlers(&m);
                            if let Some(old_id) = doc.resolve(m.node) {
                                #[cfg(feature = "bench-metrics")]
                                self.record_removed(doc, &[old_id]);
                                doc.remove_all(&[old_id]);
                            }
                            let mut created = self.mount_fresh(doc, parent, e);
                            created.memo = dep;
                            created
                        }
                    }
                }
                (Child::Memo(memo), None) => {
                    let Memo { key, dep, build } = memo;
                    let mut e = build();
                    e.key = Some(key);
                    let mut created = self.mount_fresh(doc, parent, e);
                    created.memo = dep;
                    created
                }
            };
            out.push(mounted);
        }
        let order: Vec<NodeId> = out.iter().map(|m| m.node.id()).collect();
        if doc.children(parent) != order.as_slice() {
            let keep: HashSet<NodeId> = order.iter().copied().collect();
            let foreign: Vec<NodeId> = doc
                .children(parent)
                .iter()
                .copied()
                .filter(|c| !keep.contains(c))
                .collect();
            if !foreign.is_empty() {
                self.warnings.push(format!(
                    "removed {} nodes added under the app tree from outside it",
                    foreign.len()
                ));
                #[cfg(feature = "bench-metrics")]
                self.record_removed(doc, &foreign);
                doc.remove_all(&foreign);
            }
            if let Err(e) = doc.reorder_children(parent, &order) {
                self.warnings
                    .push(format!("the app tree lost track of its children: {e}"));
            }
        }
        (out, all_unique)
    }

    fn update_element(
        &mut self,
        doc: &mut Document,
        mut m: Mounted,
        e: El<Msg>,
        #[cfg(feature = "bench-metrics")] reused: bool,
    ) -> Mounted {
        let El {
            history,
            checkbox,
            anchor,
            modal,
            dismiss,
            list,
            mut element,
            key,
            children,
            on_context,
            on_click,
            on_key,
            on_input,
            on_secret_input,
        } = e;
        #[cfg(feature = "bench-metrics")]
        let tracked = self.is_tracked(&element);
        #[cfg(feature = "bench-metrics")]
        let subtree_rev_before = doc.revision();
        let node = m.node.id();
        if crate::field::is_text_field(&element) && crate::field::is_masked(&element) {
            let name = element.id.as_deref().unwrap_or("without an id");
            if element.get_attr("value").is_some() {
                self.warnings.push(format!(
                    "password field {name} has its value as an attribute; use secret_value"
                ));
            }
            if on_input.is_some() && on_secret_input.is_none() {
                self.warnings.push(format!(
                    "password field {name} has on_input but no on_secret_input, so it takes no edits"
                ));
            }
        }
        doc.set_id(node, element.id.as_deref());
        doc.set_classes(node, &element.classes);
        doc.set_attrs(node, &element.attrs);
        if element.tag == "input" {
            let (checked, mixed) =
                checkbox.unwrap_or((element.get_attr("checked").is_some(), false));
            doc.set_state(node, crate::dom::State::CHECKED, checked);
            doc.set_state(node, crate::dom::State::INDETERMINATE, mixed);
        }
        doc.set_state(
            node,
            crate::dom::State::EDIT_HISTORY,
            history && on_secret_input.is_none() && on_input.is_some(),
        );
        if let Some(anchor) = &anchor {
            anchor.style_popup(&mut element);
        }
        doc.set_secret(node, element.secret);
        doc.set_graphic(node, element.graphic);
        doc.set_inline_style(node, element.inline_style.as_deref());
        #[cfg(feature = "bench-metrics")]
        if reused && doc.revision() != subtree_rev_before {
            self.last_patch.dom_nodes_mutated += 1;
        }
        doc.set_modal(m.node, modal);
        doc.set_overlay(m.node, anchor);
        doc.set_state(node, crate::dom::State::CONTEXT_MENU, on_context.is_some());
        if dismiss.is_some()
            || on_context.is_some()
            || on_click.is_some()
            || on_key.is_some()
            || on_input.is_some()
            || on_secret_input.is_some()
        {
            self.handlers.insert(
                m.node,
                Handlers {
                    dismiss,
                    on_context,
                    on_click,
                    on_key,
                    on_input,
                    on_secret_input,
                },
            );
        } else {
            self.handlers.remove(&m.node);
        }
        let children = if let Some(spec) = list {
            let state = match self.lists.entry(m.node) {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(lists::List::new(*spec))
                }
                std::collections::hash_map::Entry::Occupied(slot) => {
                    let state = slot.into_mut();
                    state.replace(*spec);
                    state
                }
            };
            self.navigation.mount(state, m.node, element.id.as_deref());
            let window = state.window();
            let children = state.children(&window);
            doc.set_window(node, Some(window));
            children
        } else {
            if self.lists.remove(&m.node).is_some() {
                doc.set_window(node, None);
            }
            children
        };
        m.key = key;
        m.memo = None;
        let old = std::mem::take(&mut m.children);
        let (next_children, unique_keys) =
            self.patch_children(doc, node, m.unique_keys, old, children);
        m.children = next_children;
        m.unique_keys = unique_keys;
        #[cfg(feature = "bench-metrics")]
        {
            m.subtree_nodes = 1 + m.children.iter().map(|c| c.subtree_nodes).sum::<usize>();
            m.tracked_in_subtree = usize::from(tracked)
                + m.children
                    .iter()
                    .map(|c| c.tracked_in_subtree)
                    .sum::<usize>();
            m.tracked_gen = self.tracked_gen;
            if reused && tracked && doc.revision() != subtree_rev_before {
                self.last_patch.tracked_elements_mutated += 1;
            }
        }
        m
    }

    pub fn messages(&self, doc: &Document, actions: &[Action]) -> Vec<Msg> {
        let mut out = Vec::new();
        for action in actions {
            match action {
                Action::Dismiss(root) => {
                    if doc
                        .overlay()
                        .map(|o| o.root)
                        .or_else(|| doc.modal().map(|m| m.root))
                        == Some(*root)
                        && let Some(f) = self.handlers.get(root).and_then(|h| h.dismiss.as_ref())
                    {
                        out.push(f());
                    }
                }
                Action::Context(req) => {
                    if req.document == doc.doc_id()
                        && doc.in_modal(req.target.id())
                        && doc.resolve(req.target).is_some()
                        && let Some(h) = self
                            .handlers
                            .get(&req.target)
                            .and_then(|h| h.on_context.as_ref())
                    {
                        out.push(h(*req));
                    }
                }
                Action::Click(node) => {
                    if let Some(h) = self.innermost(doc, Some(*node), |h| h.on_click.is_some())
                        && let Some(f) = &h.on_click
                    {
                        out.push(f());
                    }
                }
                Action::Key { target, event } => {
                    let start = target
                        .or_else(|| doc.modal().map(|m| m.root.id()))
                        .or(self.root_node(doc));
                    for n in self.path(doc, start) {
                        if let Some(f) = doc
                            .handle(n)
                            .and_then(|h| self.handlers.get(&h))
                            .and_then(|h| h.on_key.as_ref())
                            && let Some(m) = f(event)
                        {
                            out.push(m);
                            break;
                        }
                    }
                }
                Action::Input { target, value } => {
                    let masked = doc.element(*target).is_some_and(crate::field::is_masked);
                    if let Some(h) = self.innermost(doc, Some(*target), Handlers::takes_input) {
                        if let Some(f) = &h.on_secret_input {
                            out.push(f(value.clone()));
                        } else if let Some(f) = h.on_input.as_ref().filter(|_| !masked) {
                            out.push(f(value.expose().to_string()));
                        }
                    }
                }
                Action::FocusChanged(_) | Action::CloseRequested => {}
            }
        }
        out
    }

    fn path(&self, doc: &Document, start: Option<NodeId>) -> Vec<NodeId> {
        match start.filter(|n| doc.is_live(*n)) {
            Some(n) => std::iter::once(n)
                .chain(doc.ancestors(n))
                .take_while(|&a| doc.in_modal(a))
                .collect(),
            None => Vec::new(),
        }
    }

    fn innermost(
        &self,
        doc: &Document,
        start: Option<NodeId>,
        pick: impl Fn(&Handlers<Msg>) -> bool,
    ) -> Option<&Handlers<Msg>> {
        self.path(doc, start).into_iter().find_map(|n| {
            doc.handle(n)
                .and_then(|h| self.handlers.get(&h))
                .filter(|h| pick(h))
        })
    }
}

mod schedule;
pub use schedule::{
    BATCH_SIZE, MESSAGE_CAPACITY, ResetSender, ScheduleError, Sender, TIMER_CAPACITY, TimerId,
};
use std::time::{Duration, Instant};

pub struct Context<Msg = ()> {
    navigation: navigation::Commands,
    schedule: schedule::Schedule<Msg>,
    focus: Option<Option<String>>,
    from_input: bool,
    cancel_press: bool,
    session_reset: bool,
    forget_text: bool,
    close: bool,
    used_at: Option<Instant>,
    clipboard: Vec<ClipboardRequest>,
}

impl<Msg> Default for Context<Msg> {
    fn default() -> Self {
        Self::new(Instant::now())
    }
}

impl<Msg> Context<Msg> {
    fn new(now: Instant) -> Self {
        Self {
            navigation: Default::default(),
            schedule: schedule::Schedule::new(now),
            focus: None,
            from_input: false,
            cancel_press: false,
            session_reset: false,
            forget_text: false,
            close: false,
            used_at: None,
            clipboard: Vec::new(),
        }
    }

    pub fn focus(&mut self, id: &str) {
        self.navigation.focus = None;
        self.focus = Some(Some(id.to_string()));
    }

    pub fn from_input(&self) -> bool {
        self.from_input
    }

    pub fn reset_session(&mut self) {
        if self.session_reset {
            return;
        }
        self.schedule.restart();
        self.session_reset = true;
        self.navigation = Default::default();
        self.focus = None;
        self.clipboard.clear();
        self.from_input = false;
    }

    pub fn used_elsewhere(&mut self, at: Instant) {
        self.used_at = self.used_at.max(Some(at));
    }

    pub fn forget_text(&mut self) {
        self.forget_text = true;
    }

    pub fn cancel_press(&mut self) {
        self.cancel_press = true;
    }

    pub fn blur(&mut self) {
        self.navigation.focus = None;
        self.focus = Some(None);
    }

    pub fn close(&mut self) {
        self.close = true;
    }

    pub fn copy_text(&mut self, text: &str) {
        self.clipboard.push(ClipboardRequest::Copy {
            text: Secret::from(text),
            sensitive: false,
            clear_after: None,
        });
    }

    pub fn copy_secret(&mut self, text: &Secret, clear_after: Option<std::time::Duration>) {
        self.clipboard.push(ClipboardRequest::Copy {
            text: text.clone(),
            sensitive: true,
            clear_after,
        });
    }
}

fn user_activity(event: &platform::Event, redraw: bool, actions: &[Action]) -> bool {
    use platform::Event;
    match event {
        Event::Key(key) => key.pressed && !key.repeat,
        Event::PointerButton { pressed, .. } => *pressed,
        Event::TouchDown { x, y, .. } => x.is_finite() && y.is_finite(),
        Event::Scroll { dx, dy } | Event::Wheel { dx, dy } => {
            dx.is_finite() && dy.is_finite() && (*dx != 0. || *dy != 0.)
        }
        Event::Access(_) => redraw,
        Event::Ime(platform::ime::ImeEvent::Done { .. }) => {
            actions.iter().any(|a| matches!(a, Action::Input { .. }))
        }
        _ => false,
    }
}

pub trait Program {
    type Msg: 'static;

    fn view(&self) -> El<Self::Msg>;

    fn update(&mut self, msg: Self::Msg, cx: &mut Context<Self::Msg>);

    fn resized(&mut self, _width: f32, _height: f32) -> bool {
        false
    }

    fn document_root(&self) -> Element {
        Element::new("root")
    }

    fn idle_reset(&self) -> Option<(Duration, Self::Msg)> {
        None
    }

    fn allow_clipboard_export(&self) -> bool {
        true
    }

    fn allow_view_clipboard_export(&self) -> bool {
        self.allow_clipboard_export()
    }

    fn clipboard_drained(&mut self) {}

    fn document_retired(&mut self) {}

    fn close_requested(&mut self, cx: &mut Context<Self::Msg>) {
        cx.close();
    }
}

struct SessionWatch<Msg> {
    monitor: platform::session::Monitor,
    reset: fn() -> Msg,
}

pub struct Runtime<P: Program, M: TextMeasure> {
    pub program: P,
    document: u64,
    context: Context<P::Msg>,
    idle: Option<(Duration, P::Msg)>,
    active_at: Option<Instant>,
    session: Option<SessionWatch<P::Msg>>,
    view: View<M>,
    tree: Rc<RefCell<Tree<P::Msg>>>,
    actions: Vec<Action>,
    clipboard: Vec<ClipboardRequest>,
    #[cfg(feature = "bench-metrics")]
    last_dispatch: crate::metrics::DispatchMetrics,
}

impl<P: Program, M: TextMeasure> Runtime<P, M> {
    pub fn new(program: P, stylist: Stylist, measure: M) -> Self {
        let doc = Document::with_root(program.document_root());
        let mut tree = Tree::new(&doc, doc.root());
        let mut view = View::new(doc, stylist, measure);
        tree.patch(&mut view.doc, program.view());
        let tree = Rc::new(RefCell::new(tree));
        view.lists = Some(tree.clone());
        Runtime {
            document: view.doc.doc_id(),
            context: Context::new(view.origin()),
            idle: program.idle_reset(),
            active_at: Some(view.origin()),
            session: None,
            program,
            view,
            tree,
            actions: Vec::new(),
            clipboard: Vec::new(),
            #[cfg(feature = "bench-metrics")]
            last_dispatch: crate::metrics::DispatchMetrics::default(),
        }
    }

    #[cfg(feature = "bench-metrics")]
    pub fn track_element_class(&mut self, class: &str) {
        self.tree.borrow_mut().track_class(class);
    }

    #[cfg(feature = "bench-metrics")]
    pub fn pending_work(&self) -> usize {
        self.context.schedule.pending()
    }

    #[cfg(feature = "bench-metrics")]
    pub fn mounted_handlers(&self) -> usize {
        self.tree.borrow().handlers.len()
    }

    #[cfg(feature = "bench-metrics")]
    pub fn last_dispatch_metrics(&self) -> &crate::metrics::DispatchMetrics {
        &self.last_dispatch
    }

    #[cfg(feature = "bench-metrics")]
    pub fn last_draw_metrics(&self) -> &crate::metrics::DrawMetrics {
        self.view.last_draw_metrics()
    }

    pub fn view(&self) -> &View<M> {
        &self.view
    }

    pub fn view_mut(&mut self) -> &mut View<M> {
        &mut self.view
    }

    pub fn warnings(&self) -> std::cell::Ref<'_, [String]> {
        std::cell::Ref::map(self.tree.borrow(), |tree| tree.warnings())
    }

    fn sync_document(&mut self) {
        if self.document != self.view.doc.doc_id() {
            self.program.document_retired();
            self.refresh_idle(true);
            self.document = self.view.doc.doc_id();
        }
    }

    fn refresh_idle(&mut self, retired: bool) {
        let policy = self.program.idle_reset();
        let now = self.context.schedule.now;
        let used = self.context.used_at.take().map(|at| at.min(now));
        if retired {
            self.active_at = None;
        } else if self.idle.is_none() && policy.is_some() {
            self.active_at = Some(now);
        } else {
            self.active_at = self
                .active_at
                .map(|at| used.map_or(at, |used| at.max(used)));
        }
        self.idle = policy;
    }

    fn idle_deadline(&self) -> Option<Instant> {
        let since = self.active_at?;
        let (limit, _) = self.idle.as_ref()?;
        Some(since.checked_add(*limit).unwrap_or(since))
    }

    pub fn reset_sender(&self) -> ResetSender<P::Msg> {
        self.context.reset_sender()
    }

    pub fn watch_session(&mut self, monitor: platform::session::Monitor, reset: fn() -> P::Msg) {
        assert!(self.session.is_none());
        self.session = Some(SessionWatch { monitor, reset });
        if self.reset_requested() {
            self.finish_updates(Reply::default(), true);
        }
    }

    fn session_blocked(&self) -> bool {
        if let Some(watch) = &self.session {
            return watch.monitor.blocked();
        }
        false
    }

    fn reset_requested(&mut self) -> bool {
        if !self.context.session_reset
            && let Some(SessionWatch { monitor, reset }) = &self.session
            && monitor.take()
        {
            self.context.reset_session();
            self.program.update(reset(), &mut self.context);
        }
        if !self.context.session_reset
            && let Some(message) = self.context.schedule.take_reset()
        {
            self.context.reset_session();
            self.program.update(message, &mut self.context);
        }
        self.context.session_reset
    }

    pub fn dispatch(&mut self, event: &platform::Event) -> Reply {
        self.dispatch_with_cut(event, None)
    }

    fn dispatch_with_cut(
        &mut self,
        event: &platform::Event,
        write: Option<&mut dyn FnMut(&Secret) -> bool>,
    ) -> Reply {
        self.sync_document();
        let reset = self.reset_requested();
        if reset {
            let reply = self.finish_updates(Reply::default(), true);
            if event.is_session_input() || reply.close {
                return reply;
            }
        }
        if event.is_session_input() && self.session_blocked() {
            return Reply::default();
        }
        #[cfg(feature = "bench-metrics")]
        let started = std::time::Instant::now();
        #[cfg(feature = "bench-metrics")]
        {
            self.last_dispatch = crate::metrics::DispatchMetrics::default();
            let _ = self.view.take_render_metrics();
        }
        #[cfg(feature = "bench-metrics")]
        let handle_started = std::time::Instant::now();
        let reply = self.view.handle(event, &mut self.actions);
        #[cfg(feature = "bench-metrics")]
        let handle_time = handle_started.elapsed();
        #[cfg(feature = "bench-metrics")]
        let handle_render = self.view.take_render_metrics();
        if self.idle.is_some() && user_activity(event, reply.redraw, &self.actions) {
            self.active_at = Some(self.context.schedule.now);
        }
        let actions = std::mem::take(&mut self.actions);
        let tab = matches!(event,platform::Event::Key(k) if k.pressed && k.key==platform::Key::Tab)
            && self.view.doc.overlay().is_some();
        let mut more = self.apply_with_cut(actions, write);
        if tab
            && !more.session_reset
            && self.view.doc.overlay().is_none()
            && let platform::Event::Key(k) = event
        {
            self.view.move_focus(k.modifiers.shift);
        }
        if let platform::Event::Resized { width, height, .. } = *event
            && self.program.resized(width, height)
        {
            self.refresh_idle(false);
            #[cfg(feature = "bench-metrics")]
            let view_started = std::time::Instant::now();
            let root = self.program.view();
            #[cfg(feature = "bench-metrics")]
            let view_time = view_started.elapsed();
            #[cfg(feature = "bench-metrics")]
            let patch_started = std::time::Instant::now();
            self.tree.borrow_mut().patch(&mut self.view.doc, root);
            #[cfg(feature = "bench-metrics")]
            {
                self.last_dispatch.view_build += view_time;
                self.last_dispatch.patch += patch_started.elapsed();
                self.last_dispatch
                    .patch_counts
                    .accumulate(self.tree.borrow().last_patch_metrics());
                self.last_dispatch.view_rebuilt = true;
            }
            more.redraw = true;
        }
        #[cfg(feature = "bench-metrics")]
        {
            self.last_dispatch.handle = handle_time;
            self.last_dispatch.handle_render = handle_render;
            self.last_dispatch.total = started.elapsed();
        }
        more.session_reset |= reset;
        more.redraw |= reply.redraw || reset;
        more.cursor = reply.cursor;
        more.close |= reply.close;
        more
    }

    pub fn apply(&mut self, actions: Vec<Action>) -> Reply {
        self.apply_with_cut(actions, None)
    }

    fn apply_with_cut(
        &mut self,
        actions: Vec<Action>,
        mut write: Option<&mut dyn FnMut(&Secret) -> bool>,
    ) -> Reply {
        self.sync_document();
        if self.reset_requested() {
            return self.finish_updates(Reply::default(), true);
        }
        #[cfg(feature = "bench-metrics")]
        let update_started = std::time::Instant::now();
        let mut reply = Reply::default();
        if self.session_blocked() && !actions.iter().all(|a| matches!(a, Action::CloseRequested)) {
            return reply;
        }
        let mut messages = Vec::new();
        let targets: Vec<_> = actions
            .iter()
            .map(|action| {
                let target = match action {
                    Action::Click(n) | Action::Input { target: n, .. } => Some(*n),
                    Action::Key { target, .. } | Action::FocusChanged(target) => *target,
                    Action::Dismiss(h) => self.view.doc.resolve(*h),
                    Action::Context(r) => self.view.doc.resolve(r.target),
                    Action::CloseRequested => None,
                };
                target.map(|n| self.view.doc.handle(n))
            })
            .collect();
        for (action, target) in actions.iter().zip(targets) {
            if target
                .flatten()
                .is_some_and(|h| !self.view.doc.in_modal(h.id()))
            {
                continue;
            }
            if let Some(handle) = target
                && handle.and_then(|h| self.view.doc.resolve(h)).is_none()
            {
                continue;
            }
            if let Action::Context(r) = action
                && (r.document != self.view.doc.doc_id() || !self.view.eligible(r.target.id()))
            {
                continue;
            }
            if self.view.doc.modal().is_some()
                && let Some(root) = self
                    .view
                    .doc
                    .overlay()
                    .map(|o| o.root)
                    .or_else(|| self.view.doc.modal().map(|m| m.root))
                && (matches!(action, Action::CloseRequested)
                    || matches!(action, Action::Key{event,..} if event.key==platform::Key::Escape))
            {
                if !matches!(action, Action::Key{event,..} if event.repeat) {
                    messages.extend(
                        self.tree
                            .borrow()
                            .messages(&self.view.doc, &[Action::Dismiss(root)]),
                    );
                }
                continue;
            }
            let found = self
                .tree
                .borrow()
                .messages(&self.view.doc, std::slice::from_ref(action));
            let handled = !found.is_empty();
            messages.extend(found);
            let Action::Key { event, .. } = action else {
                continue;
            };
            if handled {
                continue;
            }
            if let Some(o) = self.view.doc.overlay() {
                if event.key == platform::Key::Escape {
                    messages.extend(
                        self.tree
                            .borrow()
                            .messages(&self.view.doc, &[Action::Dismiss(o.root)]),
                    );
                    continue;
                }
                if self.view.menu_key(event) {
                    reply.redraw = true;
                    continue;
                }
            }
            if matches!(
                crate::view::clipboard_key(event),
                Some(crate::view::Clip::Copy | crate::view::Clip::Cut)
            ) && !self.program.allow_view_clipboard_export()
            {
                continue;
            }
            let mut inputs = Vec::new();
            if let Some(writer) = write.take() {
                self.view.cut_selection(writer, &mut inputs);
                reply.redraw |= !inputs.is_empty();
            } else if self.view.edit_key(event, &mut inputs) || self.view.default_key(event) {
                reply.redraw = true;
            }
            messages.extend(self.tree.borrow().messages(&self.view.doc, &inputs));
        }
        let cx = &mut self.context;
        if actions.contains(&Action::CloseRequested) && self.view.doc.modal().is_none() {
            self.program.close_requested(cx);
        }
        let changed = !messages.is_empty();
        #[cfg(feature = "bench-metrics")]
        let message_count = messages.len();
        cx.from_input = true;
        for m in messages {
            if self.reset_requested() {
                break;
            }
            self.program.update(m, &mut self.context);
        }
        self.context.from_input = false;
        #[cfg(feature = "bench-metrics")]
        {
            self.last_dispatch.update_messages += update_started.elapsed();
            self.last_dispatch.messages_dispatched += message_count;
        }
        self.finish_updates(reply, changed)
    }

    pub fn context(&mut self) -> &mut Context<P::Msg> {
        &mut self.context
    }

    pub fn sender(&self) -> Sender<P::Msg> {
        self.context.sender()
    }

    pub fn advance(&mut self, duration: Duration) -> Reply {
        let now = self.context.schedule.now;
        self.pump(now.checked_add(duration).unwrap_or(now))
    }

    pub fn pump(&mut self, now: Instant) -> Reply {
        self.sync_document();
        self.view.tick(now);
        self.context.schedule.now = self.context.schedule.now.max(now);
        if self
            .idle_deadline()
            .is_some_and(|at| at <= self.context.schedule.now)
        {
            if !self.reset_requested()
                && let Some((_, message)) = self.idle.take()
            {
                self.context.reset_session();
                self.program.update(message, &mut self.context);
            }
            return self.finish_updates(Reply::default(), true);
        }
        let due = self.context.schedule.due();
        let mut changed = false;
        for message in self.context.schedule.drain() {
            if self.context.close || self.reset_requested() {
                break;
            }
            self.program.update(message, &mut self.context);
            changed = true;
        }
        for key in due {
            if self.context.close || self.reset_requested() {
                break;
            }
            if let Some(message) = self.context.schedule.fire(key) {
                if self.reset_requested() {
                    break;
                }
                self.program.update(message, &mut self.context);
                changed = true;
            }
        }
        let mut reply = self.finish_updates(Reply::default(), changed);
        if !reply.close
            && let Some(action) = self.view.fire_hold(now)
        {
            let next = self.apply(vec![action]);
            reply.close |= next.close;
            reply.session_reset |= next.session_reset;
            reply.redraw = true;
        }
        reply
    }

    fn finish_updates(&mut self, mut reply: Reply, changed: bool) -> Reply {
        let reset = self.reset_requested();
        if reset {
            self.context.session_reset = false;
            self.program.document_retired();
            self.view
                .reset_session(Document::with_root(self.program.document_root()));
            self.document = self.view.doc.doc_id();
            self.actions.clear();
            self.clipboard.clear();
            reply.session_reset = true;
            reply.redraw = true;
        }
        let changed = changed || reset;
        if changed {
            self.refresh_idle(reset);
        }
        if std::mem::take(&mut self.context.cancel_press) {
            self.view.cancel_press();
            reply.redraw = true;
        }
        self.begin_navigation();
        let previous = self.view.doc.overlay().and_then(|o| o.trigger);
        if changed && !self.context.close {
            let revision = self.view.doc.revision();
            #[cfg(feature = "bench-metrics")]
            let view_started = std::time::Instant::now();
            let root = self.program.view();
            #[cfg(feature = "bench-metrics")]
            let view_time = view_started.elapsed();
            #[cfg(feature = "bench-metrics")]
            let patch_started = std::time::Instant::now();
            self.tree.borrow_mut().patch(&mut self.view.doc, root);
            #[cfg(feature = "bench-metrics")]
            {
                self.last_dispatch.view_build += view_time;
                self.last_dispatch.patch += patch_started.elapsed();
                self.last_dispatch
                    .patch_counts
                    .accumulate(self.tree.borrow().last_patch_metrics());
                self.last_dispatch.view_rebuilt = true;
            }
            reply.redraw |= revision != self.view.doc.revision();
        }
        if std::mem::take(&mut self.context.forget_text) {
            self.view.forget_text();
        }
        let restore = previous
            .filter(|_| self.view.doc.overlay().is_none() && self.context.focus.is_none())
            .and_then(|h| self.view.doc.resolve(h))
            .filter(|&n| self.view.focusable(n));
        if self.view.doc.modal().is_some()
            && changed
            && restore.is_none()
            && self
                .view
                .focused()
                .is_none_or(|n| !self.view.doc.in_modal(n))
        {
            let _ = self.view.update();
        }
        if self.finish_navigation(self.view.focus_visible()) {
            reply.redraw = true;
        } else {
            match self.context.focus.take() {
                Some(Some(id)) => {
                    if let Some(n) = self.find_id(&id).filter(|&n| self.view.doc.in_modal(n)) {
                        self.view.focus(
                            Some(n),
                            self.view.focus_visible()
                                || self
                                    .view
                                    .doc
                                    .element(n)
                                    .is_some_and(crate::field::is_text_field),
                        );
                        #[cfg(feature = "bench-metrics")]
                        let _ = self.view.take_render_metrics();
                        if let Err(e) = self.view.update() {
                            eprintln!("lattice: layout failed: {}", e.0);
                        }
                        #[cfg(feature = "bench-metrics")]
                        self.last_dispatch
                            .post_focus_render
                            .accumulate(&self.view.take_render_metrics());
                        self.view.scroll_into_view(n);
                        reply.redraw = true;
                    }
                }
                Some(None) => {
                    self.view.focus(None, false);
                    reply.redraw = true;
                }
                None => {
                    if let Some(n) = restore {
                        self.view.focus(Some(n), self.view.focus_visible());
                        reply.redraw = true;
                    }
                }
            }
        }
        reply.close |= std::mem::take(&mut self.context.close);
        if reply.close {
            self.idle = None;
            self.context.schedule.shutdown();
        }
        self.clipboard.extend(self.view.take_clipboard());
        self.clipboard.append(&mut self.context.clipboard);
        reply
    }

    pub fn take_clipboard(&mut self) -> Vec<ClipboardRequest> {
        self.clipboard.extend(self.view.take_clipboard());
        if !self.program.allow_clipboard_export() {
            self.clipboard
                .retain(|request| matches!(request, ClipboardRequest::Paste));
        }
        let drained = std::mem::take(&mut self.clipboard);
        self.program.clipboard_drained();
        drained
    }

    fn find_id(&self, id: &str) -> Option<NodeId> {
        let doc = &self.view.doc;
        doc.descendants(doc.root())
            .into_iter()
            .find(|n| doc.element(*n).and_then(|e| e.id.as_deref()) == Some(id))
    }
}

impl<P: Program, M: TextMeasure> platform::App for Runtime<P, M> {
    fn system_theme_changed(&mut self, dark: bool) -> Reply {
        let redraw = self.view.stylist.env.dark != dark;
        self.view.stylist.env.dark = dark;
        Reply {
            redraw,
            ..Reply::default()
        }
    }

    fn event(&mut self, event: &platform::Event) -> Reply {
        self.dispatch(event)
    }

    fn draw(&mut self, canvas: &mut Canvas) -> Vec<crate::raster::PixelRect> {
        self.view.draw(canvas)
    }

    fn prepare(
        &mut self,
        surface: crate::raster::SurfaceInfo,
    ) -> Option<crate::view::PreparedFrame<'_>> {
        Some(self.view.prepare(surface))
    }

    fn cut_selection(&mut self, key: &KeyEvent, write: &mut dyn FnMut(&Secret) -> bool) -> Reply {
        if !key.pressed
            || key.repeat
            || crate::view::clipboard_key(key) != Some(crate::view::Clip::Cut)
        {
            return Reply::default();
        }
        self.dispatch_with_cut(&platform::Event::Key(key.clone()), Some(write))
    }

    fn clipboard(&mut self) -> Vec<ClipboardRequest> {
        self.take_clipboard()
    }

    fn accessibility(&mut self, title: &str, full: bool) -> accesskit::TreeUpdate {
        self.view.accessibility(title, full)
    }

    fn session_monitor(&self) -> Option<&platform::session::Monitor> {
        self.session.as_ref().map(|watch| &watch.monitor)
    }

    fn connect(&mut self, waker: platform::Waker) {
        if let Some(watch) = &self.session {
            watch.monitor.attach(waker.clone());
        }
        self.context.schedule.connect(waker);
    }

    fn shutdown(&mut self) {
        self.session.take();
        self.idle = None;
        self.program.document_retired();
        self.context.schedule.shutdown();
    }

    fn frame_deadline(&mut self) -> Option<std::time::Instant> {
        self.view.wake()
    }
    fn task_deadline(&self) -> Option<Instant> {
        if self.session_monitor().is_some_and(|m| m.pending()) {
            return Some(self.context.schedule.now);
        }
        self.context
            .schedule
            .deadline()
            .into_iter()
            .chain(self.view.hold_deadline())
            .chain(self.idle_deadline())
            .min()
    }

    fn tick(&mut self, now: Instant) -> Reply {
        self.pump(now)
    }

    fn wake(&mut self) -> Option<std::time::Instant> {
        self.view
            .wake()
            .into_iter()
            .chain(self.task_deadline())
            .min()
    }

    fn text_input(&mut self) -> Option<platform::ime::TextInput> {
        self.view.text_input()
    }
}

pub fn run<P: Program, M: TextMeasure>(
    program: P,
    stylist: Stylist,
    measure: M,
    options: WindowOptions,
) -> Result<P, PlatformError> {
    let mut runtime = Runtime::new(program, stylist, measure);
    platform::run(options, &mut runtime)?;
    Ok(runtime.program)
}
