use crate::dom::{Document, Element, NodeId, NodeRef};
use crate::layout::TextMeasure;
use crate::platform::{self, ClipboardRequest, KeyEvent, PlatformError, Reply, WindowOptions};
use crate::raster::Canvas;
use crate::secret::Secret;
use crate::style::cascade::Stylist;
use crate::view::{Action, View};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

type ClickHandler<Msg> = Rc<dyn Fn() -> Msg>;
type KeyHandler<Msg> = Rc<dyn Fn(&KeyEvent) -> Option<Msg>>;
type InputHandler<Msg> = Rc<dyn Fn(String) -> Msg>;
type SecretInputHandler<Msg> = Rc<dyn Fn(Secret) -> Msg>;

pub enum Child<Msg> {
    Element(Box<El<Msg>>),
    Text(String),
}

pub struct El<Msg> {
    element: Element,
    key: Option<String>,
    children: Vec<Child<Msg>>,
    on_click: Option<ClickHandler<Msg>>,
    on_key: Option<KeyHandler<Msg>>,
    on_input: Option<InputHandler<Msg>>,
    on_secret_input: Option<SecretInputHandler<Msg>>,
}

pub fn el<Msg>(tag: &str) -> El<Msg> {
    El {
        element: Element::new(tag),
        key: None,
        children: Vec::new(),
        on_click: None,
        on_key: None,
        on_input: None,
        on_secret_input: None,
    }
}

pub fn text<Msg>(content: impl Into<String>) -> Child<Msg> {
    Child::Text(content.into())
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
            element: self.element,
            key: self.key,
            children: self
                .children
                .into_iter()
                .map(|c| match c {
                    Child::Element(e) => Child::Element(Box::new(e.map_rc(f))),
                    Child::Text(t) => Child::Text(t),
                })
                .collect(),
            on_click,
            on_key,
            on_input,
            on_secret_input,
        }
    }
}

struct Handlers<Msg> {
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

#[derive(Debug)]
struct Mounted {
    node: NodeRef,
    tag: Option<String>,
    key: Option<String>,
    children: Vec<Mounted>,
}

pub struct Tree<Msg> {
    container: Option<NodeRef>,
    mounted: Vec<Mounted>,
    handlers: HashMap<NodeRef, Handlers<Msg>>,
    warnings: Vec<String>,
}

impl<Msg: 'static> Tree<Msg> {
    pub fn new(doc: &Document, container: NodeId) -> Self {
        Tree {
            container: doc.handle(container),
            mounted: Vec::new(),
            handlers: HashMap::new(),
            warnings: Vec::new(),
        }
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn root_node(&self, doc: &Document) -> Option<NodeId> {
        self.mounted.first().and_then(|m| doc.resolve(m.node))
    }

    pub fn patch(&mut self, doc: &mut Document, root: El<Msg>) {
        self.handlers.clear();
        self.warnings.clear();
        let Some(container) = self.container.and_then(|h| doc.resolve(h)) else {
            self.warnings
                .push("the app tree's container was removed, so nothing was built".into());
            self.mounted.clear();
            return;
        };
        let old = std::mem::take(&mut self.mounted);
        self.mounted =
            self.patch_children(doc, container, old, vec![Child::Element(Box::new(root))]);
    }

    fn patch_children(
        &mut self,
        doc: &mut Document,
        parent: NodeId,
        old: Vec<Mounted>,
        new: Vec<Child<Msg>>,
    ) -> Vec<Mounted> {
        let owned = |m: &Mounted| {
            doc.resolve(m.node).is_some_and(|n| {
                doc.parent(n) == Some(parent)
                    && match &m.tag {
                        Some(t) => doc.element(n).is_some_and(|e| e.tag == *t),
                        None => doc.text(n).is_some(),
                    }
            })
        };
        let old: Vec<Mounted> = old.into_iter().filter(|m| owned(m)).collect();
        let mut keyed: HashMap<&str, VecDeque<usize>> = HashMap::new();
        let mut unkeyed: Vec<usize> = Vec::new();
        for (i, m) in old.iter().enumerate() {
            match &m.key {
                Some(k) => keyed.entry(k.as_str()).or_default().push_back(i),
                None => unkeyed.push(i),
            }
        }
        let mut unkeyed = unkeyed.into_iter();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut matches: Vec<Option<usize>> = Vec::with_capacity(new.len());
        for child in &new {
            let found = match child {
                Child::Element(e) => match &e.key {
                    Some(k) => {
                        if !seen.insert(k.as_str()) {
                            self.warnings.push(format!(
                                "duplicate key {k:?} under one parent; repeats are matched by position"
                            ));
                        }
                        keyed
                            .get_mut(k.as_str())
                            .and_then(|q| q.pop_front())
                            .filter(|i| old[*i].tag.as_deref() == Some(e.element.tag.as_str()))
                    }
                    None => unkeyed
                        .next()
                        .filter(|i| old[*i].tag.as_deref() == Some(e.element.tag.as_str())),
                },
                Child::Text(_) => unkeyed.next().filter(|i| old[*i].tag.is_none()),
            };
            matches.push(found);
        }
        drop(keyed);
        let mut old: Vec<Option<Mounted>> = old.into_iter().map(Some).collect();
        let mut reused: Vec<Option<Mounted>> = matches
            .iter()
            .map(|m| m.and_then(|i| old[i].take()))
            .collect();
        let gone: Vec<NodeId> = old
            .into_iter()
            .flatten()
            .filter_map(|m| doc.resolve(m.node))
            .collect();
        doc.remove_all(&gone);
        let mut out = Vec::with_capacity(new.len());
        for (child, previous) in new.into_iter().zip(reused.iter_mut()) {
            let mounted = match (child, previous.take()) {
                (Child::Text(t), Some(m)) => {
                    doc.set_text(m.node.id(), &t);
                    m
                }
                (Child::Text(t), None) => {
                    let node = doc.append_text(parent, &t);
                    Mounted {
                        node: doc.handle(node).expect("just added"),
                        tag: None,
                        key: None,
                        children: Vec::new(),
                    }
                }
                (Child::Element(e), Some(m)) => self.update_element(doc, m, *e),
                (Child::Element(e), None) => {
                    let node = doc.append(parent, Element::new(&e.element.tag));
                    let fresh = Mounted {
                        node: doc.handle(node).expect("just added"),
                        tag: Some(e.element.tag.clone()),
                        key: None,
                        children: Vec::new(),
                    };
                    self.update_element(doc, fresh, *e)
                }
            };
            out.push(mounted);
        }
        let order: Vec<NodeId> = out.iter().map(|m| m.node.id()).collect();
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
            doc.remove_all(&foreign);
        }
        if let Err(e) = doc.reorder_children(parent, &order) {
            self.warnings
                .push(format!("the app tree lost track of its children: {e}"));
        }
        out
    }

    fn update_element(&mut self, doc: &mut Document, mut m: Mounted, e: El<Msg>) -> Mounted {
        let El {
            element,
            key,
            children,
            on_click,
            on_key,
            on_input,
            on_secret_input,
        } = e;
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
        doc.set_secret(node, element.secret);
        doc.set_graphic(node, element.graphic);
        doc.set_inline_style(node, element.inline_style.as_deref());
        if on_click.is_some() || on_key.is_some() || on_input.is_some() || on_secret_input.is_some()
        {
            self.handlers.insert(
                m.node,
                Handlers {
                    on_click,
                    on_key,
                    on_input,
                    on_secret_input,
                },
            );
        }
        m.key = key;
        let old = std::mem::take(&mut m.children);
        m.children = self.patch_children(doc, node, old, children);
        m
    }

    pub fn messages(&self, doc: &Document, actions: &[Action]) -> Vec<Msg> {
        let mut out = Vec::new();
        for action in actions {
            match action {
                Action::Click(node) => {
                    if let Some(h) = self.innermost(doc, Some(*node), |h| h.on_click.is_some())
                        && let Some(f) = &h.on_click
                    {
                        out.push(f());
                    }
                }
                Action::Key { target, event } => {
                    let start = target.or(self.root_node(doc));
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
            Some(n) => std::iter::once(n).chain(doc.ancestors(n)).collect(),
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

#[derive(Default)]
pub struct Context {
    focus: Option<Option<String>>,
    close: bool,
    clipboard: Vec<ClipboardRequest>,
}

impl Context {
    pub fn focus(&mut self, id: &str) {
        self.focus = Some(Some(id.to_string()));
    }

    pub fn blur(&mut self) {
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

pub trait Program {
    type Msg: 'static;

    fn view(&self) -> El<Self::Msg>;

    fn update(&mut self, msg: Self::Msg, cx: &mut Context);

    fn resized(&mut self, _width: f32, _height: f32) -> bool {
        false
    }

    fn close_requested(&mut self, cx: &mut Context) {
        cx.close();
    }
}

pub struct Runtime<P: Program, M: TextMeasure> {
    pub program: P,
    view: View<M>,
    tree: Tree<P::Msg>,
    actions: Vec<Action>,
    clipboard: Vec<ClipboardRequest>,
}

impl<P: Program, M: TextMeasure> Runtime<P, M> {
    pub fn new(program: P, stylist: Stylist, measure: M) -> Self {
        let doc = Document::new();
        let mut tree = Tree::new(&doc, doc.root());
        let mut view = View::new(doc, stylist, measure);
        tree.patch(&mut view.doc, program.view());
        Runtime {
            program,
            view,
            tree,
            actions: Vec::new(),
            clipboard: Vec::new(),
        }
    }

    pub fn view(&self) -> &View<M> {
        &self.view
    }

    pub fn view_mut(&mut self) -> &mut View<M> {
        &mut self.view
    }

    pub fn warnings(&self) -> &[String] {
        self.tree.warnings()
    }

    pub fn dispatch(&mut self, event: &platform::Event) -> Reply {
        let reply = self.view.handle(event, &mut self.actions);
        let actions = std::mem::take(&mut self.actions);
        let mut more = self.apply(actions);
        if let platform::Event::Resized { width, height, .. } = *event
            && self.program.resized(width, height)
        {
            self.tree.patch(&mut self.view.doc, self.program.view());
            more.redraw = true;
        }
        more.redraw |= reply.redraw;
        more.cursor = reply.cursor;
        more.close |= reply.close;
        more
    }

    pub fn apply(&mut self, actions: Vec<Action>) -> Reply {
        let mut reply = Reply::default();
        let mut messages = Vec::new();
        for action in &actions {
            let found = self
                .tree
                .messages(&self.view.doc, std::slice::from_ref(action));
            let handled = !found.is_empty();
            messages.extend(found);
            let Action::Key { event, .. } = action else {
                continue;
            };
            if handled {
                continue;
            }
            let mut inputs = Vec::new();
            if self.view.edit_key(event, &mut inputs) || self.view.default_key(event) {
                reply.redraw = true;
            }
            messages.extend(self.tree.messages(&self.view.doc, &inputs));
        }
        let mut cx = Context::default();
        if actions.contains(&Action::CloseRequested) {
            self.program.close_requested(&mut cx);
        }
        let changed = !messages.is_empty();
        for m in messages {
            self.program.update(m, &mut cx);
        }
        if changed {
            self.tree.patch(&mut self.view.doc, self.program.view());
            reply.redraw = true;
        }
        match cx.focus {
            Some(Some(id)) => {
                if let Some(n) = self.find_id(&id) {
                    self.view.focus(Some(n), true);
                    if let Err(e) = self.view.update() {
                        eprintln!("lattice: layout failed: {}", e.0);
                    }
                    self.view.scroll_into_view(n);
                    reply.redraw = true;
                }
            }
            Some(None) => {
                self.view.focus(None, false);
                reply.redraw = true;
            }
            None => {}
        }
        reply.close |= cx.close;
        self.clipboard.extend(self.view.take_clipboard());
        self.clipboard.append(&mut cx.clipboard);
        reply
    }

    pub fn take_clipboard(&mut self) -> Vec<ClipboardRequest> {
        self.clipboard.extend(self.view.take_clipboard());
        std::mem::take(&mut self.clipboard)
    }

    fn find_id(&self, id: &str) -> Option<NodeId> {
        let doc = &self.view.doc;
        doc.descendants(doc.root())
            .into_iter()
            .find(|n| doc.element(*n).and_then(|e| e.id.as_deref()) == Some(id))
    }
}

impl<P: Program, M: TextMeasure> platform::App for Runtime<P, M> {
    fn event(&mut self, event: &platform::Event) -> Reply {
        self.dispatch(event)
    }

    fn draw(&mut self, canvas: &mut Canvas) -> Vec<crate::raster::PixelRect> {
        self.view.draw(canvas)
    }

    fn clipboard(&mut self) -> Vec<ClipboardRequest> {
        self.take_clipboard()
    }

    fn accessibility(&mut self, title: &str, full: bool) -> accesskit::TreeUpdate {
        self.view.accessibility(title, full)
    }

    fn tick(&mut self, now: std::time::Instant) {
        self.view.tick(now);
    }

    fn wake(&mut self) -> Option<std::time::Instant> {
        self.view.wake()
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
