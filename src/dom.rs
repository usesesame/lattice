use crate::secret::Secret;
use std::collections::VecDeque;

pub type NodeId = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct State(u16);

impl State {
    pub const HOVER: State = State(1);
    pub const ACTIVE: State = State(1 << 1);
    pub const FOCUS: State = State(1 << 2);
    pub const FOCUS_VISIBLE: State = State(1 << 3);
    pub const DISABLED: State = State(1 << 4);
    pub const INDETERMINATE: State = State(1 << 8);
    pub const CHECKED: State = State(1 << 5);
    pub const CONTEXT_MENU: State = State(1 << 7);
    pub(crate) const EDIT_HISTORY: State = State(1 << 9);
    pub(crate) const REVEAL: State = State(1 << 6);

    pub fn contains(self, other: State) -> bool {
        self.0 & other.0 == other.0
    }

    pub(crate) fn union(self, other: State) -> State {
        State(self.0 | other.0)
    }

    pub(crate) fn difference(self, other: State) -> State {
        State(self.0 ^ other.0)
    }

    pub(crate) fn intersects(self, other: State) -> bool {
        self.0 & other.0 != 0
    }

    fn set(&mut self, other: State, on: bool) {
        if on {
            self.0 |= other.0;
        } else {
            self.0 &= !other.0;
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Element {
    pub tag: String,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<(String, String)>,
    pub inline_style: Option<String>,
    pub secret: Option<Secret>,
    pub graphic: Option<std::sync::Arc<crate::svg::Graphic>>,
}

impl Element {
    pub fn new(tag: &str) -> Self {
        Element {
            tag: tag.to_ascii_lowercase(),
            ..Default::default()
        }
    }

    pub fn id(mut self, id: &str) -> Self {
        self.id = Some(id.to_string());
        self
    }

    pub fn class(mut self, names: &str) -> Self {
        for name in names.split_ascii_whitespace() {
            if !self.classes.iter().any(|c| c == name) {
                self.classes.push(name.to_string());
            }
        }
        self
    }

    pub fn attr(mut self, name: &str, value: &str) -> Self {
        let name = name.to_ascii_lowercase();
        self.attrs.retain(|(n, _)| *n != name);
        self.attrs.push((name, value.to_string()));
        self
    }

    pub fn style(mut self, css: &str) -> Self {
        self.inline_style = Some(css.to_string());
        self
    }

    pub fn secret_value(mut self, value: &Secret) -> Self {
        self.secret = Some(value.clone());
        self
    }

    pub fn graphic(mut self, graphic: crate::svg::Graphic) -> Self {
        self.graphic = Some(std::sync::Arc::new(graphic));
        self
    }

    pub fn get_attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub(crate) fn is_graphic(&self) -> bool {
        matches!(self.tag.as_str(), "svg" | "img")
    }

    pub fn has_class(&self, name: &str) -> bool {
        self.classes.iter().any(|c| c == name)
    }
}

#[derive(Clone, Debug)]
pub enum NodeKind {
    Element(Element),
    Text(String),
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: NodeKind,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub state: State,
    pub(crate) resized_height: Option<f32>,
    generation: u64,
    live: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeRef {
    id: NodeId,
    generation: u64,
}

impl NodeRef {
    pub fn id(self) -> NodeId {
        self.id
    }

    pub fn generation(self) -> u64 {
        self.generation
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeError {
    Removed,
    Root,
    TextParent,
    Cycle,
    NotAChild,
    NotAPermutation,
}

impl std::fmt::Display for TreeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            TreeError::Removed => "the node was removed",
            TreeError::Root => "the root cannot be moved or removed",
            TreeError::TextParent => "text nodes cannot have children",
            TreeError::Cycle => "a node cannot move inside itself",
            TreeError::NotAChild => "the reference node is not a child of the parent",
            TreeError::NotAPermutation => "the new order must list every child exactly once",
        })
    }
}

static CONTENT_VERSIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static DOC_IDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub(crate) const MAX_CHANGE_LOG: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChangeKind {
    State(NodeId),
    InlineStyle(NodeId),
    Props(NodeId),
    Described(NodeId, u64),
    Classes(NodeId),
    Text(NodeId),
    Children(NodeId),
    Inserted(NodeId),
    Removed(NodeId),
    ElementMut(NodeId),
    NoStyle,
}

#[derive(Clone, Copy, Debug)]
struct Change {
    revision: u64,
    kind: ChangeKind,
}

pub(crate) fn description(name: &str) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    (name.starts_with("aria-") || name == "title").then(|| {
        let mut hasher = std::hash::DefaultHasher::new();
        name.hash(&mut hasher);
        hasher.finish()
    })
}

fn changed_descriptions(old: &[(String, String)], new: &[(String, String)]) -> Option<Vec<u64>> {
    let absent = |list: &[(String, String)], attr: &(String, String)| !list.contains(attr);
    let mut names: Vec<u64> = old
        .iter()
        .filter(|attr| absent(new, attr))
        .chain(new.iter().filter(|attr| absent(old, attr)))
        .map(|(name, _)| description(name))
        .collect::<Option<_>>()?;
    names.sort_unstable();
    names.dedup();
    (!names.is_empty()).then_some(names)
}

fn next_content_version() -> u64 {
    CONTENT_VERSIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn next_node_generation() -> u64 {
    static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn next_doc_id() -> u64 {
    DOC_IDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[derive(Clone, Debug, PartialEq)]
pub struct VirtualWindow {
    pub range: std::ops::Range<usize>,
    pub count: usize,
    pub height: f64,
    pub(crate) prefix: f64,
    pub(crate) residual: f64,
    pub(crate) fixed: Option<f32>,
    pub(crate) keys: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Modal {
    pub root: NodeRef,
    pub initial: String,
    pub fallback: String,
}

#[derive(Debug)]
pub struct Document {
    modals: Vec<Modal>,
    overlay: Option<crate::overlay::Overlay>,
    windows: std::collections::HashMap<NodeId, VirtualWindow>,
    doc_id: u64,
    nodes: Vec<Node>,
    free: Vec<NodeId>,

    content_version: u64,
    revision: u64,
    change_log: VecDeque<Change>,
    log_base_rev: u64,
    text_fields: std::collections::HashSet<NodeId>,
    focus_nodes: std::collections::HashSet<NodeId>,
    reveal_nodes: std::collections::HashSet<NodeId>,
}

impl Clone for Document {
    fn clone(&self) -> Self {
        let mut copy = Document {
            modals: Vec::new(),
            overlay: None,
            windows: self.windows.clone(),
            doc_id: next_doc_id(),
            nodes: self.nodes.clone(),
            free: self.free.clone(),

            content_version: self.content_version,
            revision: self.revision,
            change_log: self.change_log.clone(),
            log_base_rev: self.log_base_rev,
            text_fields: self.text_fields.clone(),
            focus_nodes: self.focus_nodes.clone(),
            reveal_nodes: self.reveal_nodes.clone(),
        };
        for node in copy.nodes.iter_mut().skip(1).filter(|n| n.live) {
            node.generation = next_node_generation();
        }
        copy.modals = self
            .modals
            .iter()
            .filter_map(|m| {
                Some(Modal {
                    root: copy.handle(m.root.id())?,
                    ..m.clone()
                })
            })
            .collect();
        copy.overlay = self
            .overlay()
            .and_then(|overlay| overlay.rebind(self, &copy));
        copy
    }
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    pub fn new() -> Self {
        Self::with_root(Element::new("root"))
    }

    pub(crate) fn with_root(root: Element) -> Self {
        Document {
            modals: Vec::new(),
            overlay: None,
            windows: Default::default(),
            doc_id: next_doc_id(),
            nodes: vec![Node {
                kind: NodeKind::Element(root),
                parent: None,
                children: Vec::new(),
                state: State::default(),
                resized_height: None,
                generation: 0,
                live: true,
            }],
            free: Vec::new(),

            content_version: next_content_version(),
            revision: 0,
            change_log: VecDeque::new(),
            log_base_rev: 0,
            text_fields: std::collections::HashSet::new(),
            focus_nodes: std::collections::HashSet::new(),
            reveal_nodes: std::collections::HashSet::new(),
        }
    }

    pub(crate) fn text_fields(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.text_fields
            .iter()
            .copied()
            .filter(|&id| self.element(id).is_some_and(crate::field::is_text_field))
    }

    pub(crate) fn focus_nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.focus_nodes
            .iter()
            .copied()
            .filter(|&id| self.is_live(id) && self.nodes[id].state.contains(State::FOCUS))
    }

    pub(crate) fn reveal_nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.reveal_nodes
            .iter()
            .copied()
            .filter(|&id| self.is_live(id) && self.nodes[id].state.contains(State::REVEAL))
    }

    fn sync_text_field(&mut self, id: NodeId) {
        if self.element(id).is_some_and(crate::field::is_text_field) {
            self.text_fields.insert(id);
        } else {
            self.text_fields.remove(&id);
        }
    }

    fn invalidate_change_log(&mut self) {
        self.revision += 1;
        self.log_base_rev = self.revision;
        self.change_log.clear();
    }

    pub(crate) fn doc_id(&self) -> u64 {
        self.doc_id
    }

    pub(crate) fn log_base_rev(&self) -> u64 {
        self.log_base_rev
    }

    pub(crate) fn changes_since(&self, rev: u64) -> impl Iterator<Item = ChangeKind> + '_ {
        self.change_log
            .iter()
            .filter(move |c| c.revision > rev)
            .map(|c| c.kind)
    }

    pub(crate) fn live_generation(&self, id: NodeId) -> Option<u64> {
        self.nodes.get(id).filter(|n| n.live).map(|n| n.generation)
    }

    fn record_change(&mut self, kind: ChangeKind) {
        self.revision += 1;
        if self.change_log.len() >= MAX_CHANGE_LOG
            && let Some(dropped) = self.change_log.pop_front()
        {
            self.log_base_rev = dropped.revision;
        }
        self.change_log.push_back(Change {
            revision: self.revision,
            kind,
        });
    }

    pub(crate) fn modals(&self) -> &[Modal] {
        &self.modals
    }

    pub(crate) fn modal(&self) -> Option<&Modal> {
        self.modals.last()
    }

    pub(crate) fn in_modal(&self, n: NodeId) -> bool {
        self.modal()
            .is_none_or(|m| crate::overlay::within(self, n, m.root.id()))
    }

    pub(crate) fn set_modal(&mut self, root: NodeRef, targets: Option<(String, String)>) {
        let index = self.modals.iter().position(|m| m.root == root);
        if let Some((initial, fallback)) = targets {
            let next = Modal {
                root,
                initial,
                fallback,
            };
            if let Some(i) = index {
                if self.modals[i] == next {
                    return;
                }
                self.modals[i] = next;
            } else {
                self.modals.push(next);
            }
        } else if let Some(i) = index {
            self.modals.remove(i);
        } else {
            return;
        }
        self.record_change(ChangeKind::NoStyle);
    }

    pub(crate) fn overlay(&self) -> Option<&crate::overlay::Overlay> {
        self.overlay
            .as_ref()
            .filter(|o| self.resolve(o.root).is_some() && self.in_modal(o.root.id()))
    }
    pub(crate) fn set_overlay(&mut self, root: NodeRef, anchor: Option<crate::overlay::Anchor>) {
        if let Some(anchor) = anchor {
            if self
                .overlay
                .as_ref()
                .is_some_and(|o| o.root == root && o.anchor == anchor)
            {
                return;
            }
            self.overlay = Some(crate::overlay::Overlay::new(self, root, anchor));
        } else if self.overlay.as_ref().is_some_and(|o| o.root == root) {
            self.overlay = None;
        } else {
            return;
        }
        self.record_change(ChangeKind::NoStyle);
    }
    pub fn root(&self) -> NodeId {
        0
    }

    pub fn content_version(&self) -> u64 {
        self.content_version
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn append(&mut self, parent: NodeId, element: Element) -> NodeId {
        self.push(parent, NodeKind::Element(element))
    }

    pub fn append_text(&mut self, parent: NodeId, text: &str) -> NodeId {
        self.push(parent, NodeKind::Text(text.to_string()))
    }

    fn push(&mut self, parent: NodeId, kind: NodeKind) -> NodeId {
        match self.insert(parent, kind, None) {
            Ok(id) => id,
            Err(e) => panic!("{e}"),
        }
    }

    pub fn insert_before(
        &mut self,
        parent: NodeId,
        element: Element,
        before: Option<NodeId>,
    ) -> Result<NodeId, TreeError> {
        self.insert(parent, NodeKind::Element(element), before)
    }

    pub fn insert_text_before(
        &mut self,
        parent: NodeId,
        text: &str,
        before: Option<NodeId>,
    ) -> Result<NodeId, TreeError> {
        self.insert(parent, NodeKind::Text(text.to_string()), before)
    }

    fn insert(
        &mut self,
        parent: NodeId,
        kind: NodeKind,
        before: Option<NodeId>,
    ) -> Result<NodeId, TreeError> {
        let at = self.slot_for(parent, before)?;
        let generation = next_node_generation();
        let node = Node {
            kind,
            parent: Some(parent),
            children: Vec::new(),
            state: State::default(),
            resized_height: None,
            generation,
            live: true,
        };
        let id = match self.free.pop() {
            Some(id) => {
                self.nodes[id] = node;
                id
            }
            None => {
                self.nodes.push(node);
                self.nodes.len() - 1
            }
        };
        self.nodes[parent].children.insert(at, id);
        self.sync_text_field(id);
        self.content_version = next_content_version();
        self.record_change(ChangeKind::Inserted(id));
        self.record_change(ChangeKind::Children(parent));
        Ok(id)
    }

    fn slot_for(&self, parent: NodeId, before: Option<NodeId>) -> Result<usize, TreeError> {
        if !self.is_live(parent) {
            return Err(TreeError::Removed);
        }
        if !matches!(self.nodes[parent].kind, NodeKind::Element(_)) {
            return Err(TreeError::TextParent);
        }
        let children = &self.nodes[parent].children;
        match before {
            None => Ok(children.len()),
            Some(b) => children
                .iter()
                .position(|c| *c == b)
                .ok_or(TreeError::NotAChild),
        }
    }

    pub fn is_live(&self, id: NodeId) -> bool {
        self.nodes.get(id).is_some_and(|n| n.live)
    }

    pub fn handle(&self, id: NodeId) -> Option<NodeRef> {
        self.is_live(id).then(|| NodeRef {
            id,
            generation: self.nodes[id].generation,
        })
    }

    pub fn resolve(&self, handle: NodeRef) -> Option<NodeId> {
        self.nodes
            .get(handle.id)
            .filter(|n| n.live && n.generation == handle.generation)
            .map(|_| handle.id)
    }

    pub fn remove(&mut self, id: NodeId) -> Result<(), TreeError> {
        if id == self.root() {
            return Err(TreeError::Root);
        }
        if !self.is_live(id) {
            return Err(TreeError::Removed);
        }
        let parent = self.nodes[id].parent.unwrap_or(self.root());
        self.detach(id);
        self.free_subtree(id);
        self.content_version = next_content_version();
        self.record_change(ChangeKind::Children(parent));
        Ok(())
    }

    pub fn remove_all(&mut self, ids: &[NodeId]) {
        let gone: std::collections::HashSet<NodeId> = ids
            .iter()
            .copied()
            .filter(|n| *n != self.root() && self.is_live(*n))
            .collect();
        if gone.is_empty() {
            return;
        }
        let mut parents: Vec<NodeId> = gone.iter().filter_map(|n| self.nodes[*n].parent).collect();
        parents.sort_unstable();
        parents.dedup();
        for &p in &parents {
            self.nodes[p].children.retain(|c| !gone.contains(c));
        }
        let mut sorted: Vec<NodeId> = gone.into_iter().collect();
        sorted.sort_unstable();
        for n in sorted {
            if self.is_live(n) {
                self.nodes[n].parent = None;
                self.free_subtree(n);
            }
        }
        self.content_version = next_content_version();
        for p in parents {
            self.record_change(ChangeKind::Children(p));
        }
    }

    fn free_subtree(&mut self, id: NodeId) {
        let nodes = self.descendants(id);
        let overflow = nodes.len() > MAX_CHANGE_LOG;
        for &n in nodes.iter().rev() {
            let node = &mut self.nodes[n];
            node.live = false;
            node.parent = None;
            node.children = Vec::new();
            node.state = State::default();
            node.kind = NodeKind::Text(String::new());
            self.windows.remove(&n);
            self.text_fields.remove(&n);
            self.focus_nodes.remove(&n);
            self.reveal_nodes.remove(&n);
            self.free.push(n);
            if !overflow {
                self.record_change(ChangeKind::Removed(n));
            }
        }
        self.modals.retain(|m| self.nodes[m.root.id()].live);
        if overflow {
            self.invalidate_change_log();
        }
    }

    pub fn move_before(
        &mut self,
        id: NodeId,
        parent: NodeId,
        before: Option<NodeId>,
    ) -> Result<(), TreeError> {
        if id == self.root() {
            return Err(TreeError::Root);
        }
        if !self.is_live(id) {
            return Err(TreeError::Removed);
        }
        if before == Some(id) {
            return self.slot_for(parent, before).map(|_| ());
        }
        self.slot_for(parent, before)?;
        if parent == id || self.ancestors(parent).any(|a| a == id) {
            return Err(TreeError::Cycle);
        }
        let old_parent = self.nodes[id].parent;
        self.detach(id);
        let at = self.slot_for(parent, before)?;
        self.nodes[parent].children.insert(at, id);
        self.nodes[id].parent = Some(parent);
        self.content_version = next_content_version();
        self.record_change(ChangeKind::Children(parent));
        if let Some(old) = old_parent
            && old != parent
        {
            self.record_change(ChangeKind::Inserted(id));
            self.record_change(ChangeKind::Children(old));
        }
        Ok(())
    }

    pub fn reorder_children(&mut self, parent: NodeId, order: &[NodeId]) -> Result<(), TreeError> {
        if !self.is_live(parent) {
            return Err(TreeError::Removed);
        }
        let current = &self.nodes[parent].children;
        if current.as_slice() == order {
            return Ok(());
        }
        let mut a = current.clone();
        let mut b = order.to_vec();
        a.sort_unstable();
        b.sort_unstable();
        if a != b {
            return Err(TreeError::NotAPermutation);
        }
        self.nodes[parent].children = order.to_vec();
        self.content_version = next_content_version();
        self.record_change(ChangeKind::Children(parent));
        Ok(())
    }

    fn detach(&mut self, id: NodeId) {
        if let Some(p) = self.nodes[id].parent.take() {
            self.nodes[p].children.retain(|c| *c != id);
        }
    }

    pub fn set_attr(&mut self, id: NodeId, name: &str, value: Option<&str>) {
        let Some(el) = self.live_element_mut(id) else {
            return;
        };
        let name = name.to_ascii_lowercase();
        let at = el.attrs.iter().position(|(n, _)| *n == name);
        let described = description(&name);
        match (at, value) {
            (Some(i), Some(v)) if el.attrs[i].1 == v => return,
            (Some(i), Some(v)) => el.attrs[i].1 = v.to_string(),
            (None, Some(v)) => el.attrs.push((name, v.to_string())),
            (Some(i), None) => {
                el.attrs.remove(i);
            }
            (None, None) => return,
        }
        self.sync_text_field(id);
        self.record_change(match described {
            Some(name) => ChangeKind::Described(id, name),
            None => ChangeKind::Props(id),
        });
    }

    pub fn set_attrs(&mut self, id: NodeId, attrs: &[(String, String)]) {
        let Some(el) = self.live_element_mut(id) else {
            return;
        };
        if el.attrs != attrs {
            let described = changed_descriptions(&el.attrs, attrs);
            el.attrs = attrs.to_vec();
            self.sync_text_field(id);
            match described {
                Some(names) => {
                    for name in names {
                        self.record_change(ChangeKind::Described(id, name));
                    }
                }
                None => self.record_change(ChangeKind::Props(id)),
            }
        }
    }

    pub fn set_secret(&mut self, id: NodeId, value: Option<Secret>) {
        let Some(el) = self.live_element_mut(id) else {
            return;
        };
        if el.secret != value {
            el.secret = value;
            self.record_change(ChangeKind::NoStyle);
        }
    }

    pub fn set_graphic(
        &mut self,
        id: NodeId,
        graphic: Option<std::sync::Arc<crate::svg::Graphic>>,
    ) {
        let Some(el) = self.live_element_mut(id) else {
            return;
        };
        let same = match (&el.graphic, &graphic) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b) || a == b,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        el.graphic = graphic;
        self.content_version = next_content_version();
        self.record_change(ChangeKind::NoStyle);
    }

    pub fn set_classes(&mut self, id: NodeId, classes: &[String]) {
        let Some(el) = self.live_element_mut(id) else {
            return;
        };
        if el.classes == classes {
            return;
        }
        el.classes = classes.to_vec();
        self.record_change(ChangeKind::Classes(id));
    }

    pub fn set_id(&mut self, id: NodeId, value: Option<&str>) {
        let Some(el) = self.live_element_mut(id) else {
            return;
        };
        if el.id.as_deref() == value {
            return;
        }
        el.id = value.map(str::to_string);
        self.record_change(ChangeKind::Props(id));
    }

    pub(crate) fn resize_height(&mut self, id: NodeId, height: f32) {
        if height.is_finite() && self.nodes[id].resized_height != Some(height) {
            self.nodes[id].resized_height = Some(height);
            self.record_change(ChangeKind::InlineStyle(id));
        }
    }

    pub fn set_inline_style(&mut self, id: NodeId, css: Option<&str>) {
        let Some(el) = self.live_element_mut(id) else {
            return;
        };
        if el.inline_style.as_deref() == css {
            return;
        }
        el.inline_style = css.map(str::to_string);
        self.record_change(ChangeKind::InlineStyle(id));
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn live_element_mut(&mut self, id: NodeId) -> Option<&mut Element> {
        if !self.is_live(id) {
            return None;
        }
        match &mut self.nodes[id].kind {
            NodeKind::Element(e) => Some(e),
            NodeKind::Text(_) => None,
        }
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    pub fn element(&self, id: NodeId) -> Option<&Element> {
        match &self.nodes.get(id).filter(|n| n.live)?.kind {
            NodeKind::Element(e) => Some(e),
            NodeKind::Text(_) => None,
        }
    }

    pub fn element_mut(&mut self, id: NodeId) -> Option<&mut Element> {
        if self.is_live(id) {
            self.text_fields.insert(id);
            self.record_change(ChangeKind::ElementMut(id));
        }
        self.live_element_mut(id)
    }

    pub fn text(&self, id: NodeId) -> Option<&str> {
        match &self.nodes.get(id).filter(|n| n.live)?.kind {
            NodeKind::Text(t) => Some(t),
            NodeKind::Element(_) => None,
        }
    }

    pub fn set_text(&mut self, id: NodeId, text: &str) {
        if !self.is_live(id) {
            return;
        }
        if let NodeKind::Text(t) = &mut self.nodes[id].kind
            && t != text
        {
            self.content_version = next_content_version();
            *t = text.to_string();
            let parent = self.nodes[id].parent.unwrap_or(self.root());
            self.record_change(ChangeKind::Text(parent));
        }
    }

    pub(crate) fn has_windows(&self) -> bool {
        !self.windows.is_empty()
    }

    pub fn virtual_window(&self, node: NodeId) -> Option<&VirtualWindow> {
        self.windows.get(&node)
    }

    pub(crate) fn set_window(&mut self, node: NodeId, window: Option<VirtualWindow>) {
        if self.windows.get(&node) == window.as_ref() {
            return;
        }
        if self.windows.get(&node).map(|w| w.fixed) != window.as_ref().map(|w| w.fixed) {
            self.content_version = next_content_version();
        }
        if let Some(window) = window {
            self.windows.insert(node, window);
        } else {
            self.windows.remove(&node);
        }
        self.record_change(ChangeKind::NoStyle);
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id].children
    }

    pub fn state(&self, id: NodeId) -> State {
        self.nodes[id].state
    }

    pub fn set_state(&mut self, id: NodeId, state: State, on: bool) {
        if self.is_live(id) && self.nodes[id].state.contains(state) != on {
            self.nodes[id].state.set(state, on);
            if state.contains(State::FOCUS) {
                if self.nodes[id].state.contains(State::FOCUS) {
                    self.focus_nodes.insert(id);
                } else {
                    self.focus_nodes.remove(&id);
                }
            }
            if state.contains(State::REVEAL) {
                if self.nodes[id].state.contains(State::REVEAL) {
                    self.reveal_nodes.insert(id);
                } else {
                    self.reveal_nodes.remove(&id);
                }
            }
            self.record_change(ChangeKind::State(id));
        }
    }

    pub fn element_children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes[id]
            .children
            .iter()
            .copied()
            .filter(|c| self.element(*c).is_some())
    }

    pub fn element_siblings(&self, id: NodeId) -> Vec<NodeId> {
        match self.parent(id) {
            Some(p) => self.element_children(p).collect(),
            None => vec![id],
        }
    }

    pub(crate) fn is_first_element_child(&self, id: NodeId) -> bool {
        match self.parent(id) {
            Some(p) => self.element_children(p).next() == Some(id),
            None => true,
        }
    }

    pub(crate) fn is_last_element_child(&self, id: NodeId) -> bool {
        match self.parent(id) {
            Some(p) => {
                self.children(p)
                    .iter()
                    .rev()
                    .copied()
                    .find(|c| self.element(*c).is_some())
                    == Some(id)
            }
            None => true,
        }
    }

    pub(crate) fn is_only_element_child(&self, id: NodeId) -> bool {
        match self.parent(id) {
            Some(p) => {
                let mut it = self.element_children(p);
                it.next() == Some(id) && it.next().is_none()
            }
            None => true,
        }
    }

    pub(crate) fn is_first_of_type(&self, id: NodeId) -> bool {
        let Some(tag) = self.element(id).map(|e| e.tag.as_str()) else {
            return false;
        };
        match self.parent(id) {
            Some(p) => {
                self.element_children(p)
                    .find(|c| self.element(*c).is_some_and(|e| e.tag == tag))
                    == Some(id)
            }
            None => true,
        }
    }

    pub(crate) fn is_last_of_type(&self, id: NodeId) -> bool {
        let Some(tag) = self.element(id).map(|e| e.tag.as_str()) else {
            return false;
        };
        match self.parent(id) {
            Some(p) => {
                self.children(p)
                    .iter()
                    .rev()
                    .copied()
                    .find(|c| self.element(*c).is_some_and(|e| e.tag == tag))
                    == Some(id)
            }
            None => true,
        }
    }

    pub(crate) fn prev_element_sibling(&self, id: NodeId) -> Option<NodeId> {
        let parent = self.parent(id)?;
        let mut prev = None;
        for &child in self.children(parent) {
            if child == id {
                return prev;
            }
            if self.element(child).is_some() {
                prev = Some(child);
            }
        }
        None
    }

    pub fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.parent(id), |n| self.parent(*n))
    }

    pub fn contains_focus(&self, id: NodeId) -> bool {
        if self.state(id).contains(State::FOCUS) {
            return true;
        }
        self.children(id).iter().any(|c| self.contains_focus(*c))
    }

    pub fn is_form_control(&self, id: NodeId) -> bool {
        self.element(id).is_some_and(|e| {
            matches!(
                e.tag.as_str(),
                "button" | "input" | "select" | "textarea" | "option" | "optgroup" | "fieldset"
            )
        })
    }

    pub fn is_indeterminate(&self, id: NodeId) -> bool {
        self.state(id).contains(State::INDETERMINATE)
            && self.element(id).is_some_and(|e| {
                e.tag == "input"
                    && e.get_attr("type")
                        .is_some_and(|t| t.trim().eq_ignore_ascii_case("checkbox"))
            })
    }

    pub fn is_disabled(&self, id: NodeId) -> bool {
        if !self.is_live(id) {
            return false;
        }
        if self.state(id).contains(State::DISABLED) {
            return true;
        }
        if !self.is_form_control(id) {
            return false;
        }
        if self
            .element(id)
            .is_some_and(|e| e.get_attr("disabled").is_some())
        {
            return true;
        }
        let mut below = id;
        for a in self.ancestors(id) {
            if self
                .element(a)
                .is_some_and(|e| e.tag == "fieldset" && e.get_attr("disabled").is_some())
            {
                let legend = self
                    .element_children(a)
                    .find(|c| self.element(*c).is_some_and(|e| e.tag == "legend"));
                if legend != Some(below) {
                    return true;
                }
            }
            below = a;
        }
        false
    }

    pub fn descendants(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = vec![id];
        let mut i = 0;
        while i < out.len() {
            let n = out[i];
            out.extend(self.children(n).iter().copied());
            i += 1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn building_a_tree_links_parents_and_children() {
        let mut doc = Document::new();
        let a = doc.append(doc.root(), Element::new("DIV").class("a b a"));
        let t = doc.append_text(a, "hi");
        assert_eq!(doc.parent(t), Some(a));
        assert_eq!(doc.children(a), &[t]);
        assert_eq!(doc.element(a).map(|e| e.tag.as_str()), Some("div"));
        assert_eq!(doc.element(a).map(|e| e.classes.len()), Some(2));
    }

    #[test]
    #[should_panic(expected = "text nodes cannot have children")]
    fn text_nodes_reject_children() {
        let mut doc = Document::new();
        let t = doc.append_text(doc.root(), "x");
        doc.append(t, Element::new("div"));
    }

    #[test]
    fn state_flags_toggle_independently() {
        let mut doc = Document::new();
        let a = doc.append(doc.root(), Element::new("button"));
        doc.set_state(a, State::HOVER, true);
        doc.set_state(a, State::FOCUS, true);
        doc.set_state(a, State::HOVER, false);
        assert!(!doc.state(a).contains(State::HOVER));
        assert!(doc.state(a).contains(State::FOCUS));
        assert!(doc.contains_focus(doc.root()));
    }

    #[test]
    fn setting_an_attribute_twice_keeps_the_last_value() {
        let e = Element::new("input")
            .attr("Type", "text")
            .attr("type", "password");
        assert_eq!(e.get_attr("TYPE"), Some("password"));
        assert_eq!(e.attrs.len(), 1);
    }

    #[test]
    fn cloned_context_anchors_follow_only_the_original_live_trigger() {
        use crate::overlay::Anchor;
        use crate::view::{ContextRequest, ContextSource};
        let mut doc = Document::new();
        let button = doc.append(doc.root(), Element::new("button"));
        let menu = doc.append(doc.root(), Element::new("div"));
        let request = ContextRequest {
            target: doc.handle(button).unwrap(),
            document: doc.doc_id(),
            source: ContextSource::Keyboard,
            x: 20.,
            y: 30.,
        };
        doc.set_overlay(doc.handle(menu).unwrap(), Some(Anchor::Context(request)));
        let copy = doc.clone();
        let overlay = copy.overlay().unwrap();
        assert_eq!(overlay.trigger, copy.handle(button));
        assert_eq!(overlay.root, copy.handle(menu).unwrap());
        assert_eq!(
            overlay.anchor,
            Anchor::Context(ContextRequest {
                target: copy.handle(button).unwrap(),
                document: copy.doc_id(),
                ..request
            })
        );
        assert!(copy.resolve(request.target).is_none());
        doc.remove(button).unwrap();
        let recycled = doc.append(doc.root(), Element::new("button"));
        assert_eq!(recycled, button);
        let copy = doc.clone();
        assert!(copy.overlay().unwrap().trigger.is_none());
    }

    #[test]
    fn removing_a_node_frees_its_subtree_and_its_handles() {
        let mut doc = Document::new();
        let list = doc.append(doc.root(), Element::new("ul"));
        let item = doc.append(list, Element::new("li"));
        let label = doc.append_text(item, "one");
        let handle = doc.handle(item).expect("live");
        doc.set_state(item, State::FOCUS, true);
        doc.remove(item).expect("remove");
        assert!(doc.children(list).is_empty());
        assert!(!doc.is_live(item) && !doc.is_live(label));
        assert_eq!(doc.resolve(handle), None);
        assert_eq!(doc.element(item).map(|e| e.tag.clone()), None);
        assert_eq!(doc.text(label), None);
        assert!(!doc.contains_focus(doc.root()));
        let again = doc.append(list, Element::new("li"));
        assert!(again == item || again == label);
        assert_eq!(doc.resolve(handle), None);
        assert_eq!(doc.state(again), State::default());
        assert_eq!(
            doc.remove(item).err(),
            (again != item).then_some(TreeError::Removed)
        );
    }

    #[test]
    fn the_root_cannot_be_removed_or_moved() {
        let mut doc = Document::new();
        let a = doc.append(doc.root(), Element::new("div"));
        assert_eq!(doc.remove(doc.root()), Err(TreeError::Root));
        assert_eq!(doc.move_before(doc.root(), a, None), Err(TreeError::Root));
    }

    #[test]
    fn a_node_cannot_move_inside_itself() {
        let mut doc = Document::new();
        let a = doc.append(doc.root(), Element::new("div"));
        let b = doc.append(a, Element::new("div"));
        let c = doc.append(b, Element::new("div"));
        assert_eq!(doc.move_before(a, c, None), Err(TreeError::Cycle));
        assert_eq!(doc.move_before(a, a, None), Err(TreeError::Cycle));
        assert_eq!(doc.children(doc.root()), &[a]);
        assert_eq!(doc.parent(a), Some(doc.root()));
        doc.move_before(c, doc.root(), Some(a)).expect("move");
        assert_eq!(doc.children(doc.root()), &[c, a]);
        assert!(doc.children(b).is_empty());
        assert_eq!(doc.parent(c), Some(doc.root()));
    }

    #[test]
    fn moving_refuses_text_parents_and_strangers() {
        let mut doc = Document::new();
        let a = doc.append(doc.root(), Element::new("div"));
        let t = doc.append_text(doc.root(), "x");
        let b = doc.append(a, Element::new("div"));
        assert_eq!(doc.move_before(b, t, None), Err(TreeError::TextParent));
        assert_eq!(
            doc.move_before(b, doc.root(), Some(b)),
            Err(TreeError::NotAChild)
        );
        assert_eq!(doc.children(a), &[b]);
        assert_eq!(doc.move_before(b, a, Some(b)), Ok(()));
        assert_eq!(doc.children(a), &[b]);
    }

    #[test]
    fn a_reorder_must_list_every_child_once() {
        let mut doc = Document::new();
        let r = doc.root();
        let a = doc.append(r, Element::new("i"));
        let b = doc.append(r, Element::new("i"));
        let c = doc.append(r, Element::new("i"));
        assert_eq!(
            doc.reorder_children(r, &[a, a, b]),
            Err(TreeError::NotAPermutation)
        );
        assert_eq!(
            doc.reorder_children(r, &[a, b]),
            Err(TreeError::NotAPermutation)
        );
        assert_eq!(doc.children(r), &[a, b, c]);
        doc.reorder_children(r, &[c, a, b]).expect("reorder");
        assert_eq!(doc.children(r), &[c, a, b]);
    }

    #[test]
    fn changing_a_list_keeps_the_slot_count_bounded() {
        let mut doc = Document::new();
        let list = doc.append(doc.root(), Element::new("ul"));
        for round in 0..1000 {
            let item = doc.append(list, Element::new("li"));
            doc.append_text(item, &format!("{round}"));
            if round % 2 == 1 {
                let first = doc.children(list)[0];
                doc.remove(first).expect("remove");
                let first = doc.children(list)[0];
                doc.remove(first).expect("remove");
            }
        }
        assert!(doc.len() < 16, "{} slots", doc.len());
    }

    #[test]
    fn structural_changes_bump_the_content_version_and_attributes_do_not() {
        let mut doc = Document::new();
        let a = doc.append(doc.root(), Element::new("div"));
        let v = doc.content_version();
        doc.set_attr(a, "title", Some("x"));
        doc.set_classes(a, &["b".to_string()]);
        doc.set_inline_style(a, Some("color: red"));
        assert_eq!(doc.content_version(), v);
        assert_eq!(doc.element(a).and_then(|e| e.get_attr("title")), Some("x"));
        let t = doc.insert_text_before(a, "hi", None).expect("insert");
        assert_ne!(doc.content_version(), v);
        let v = doc.content_version();
        doc.remove(t).expect("remove");
        assert_ne!(doc.content_version(), v);
    }

    #[test]
    fn text_fields_and_reveal_nodes_track_all_mutations() {
        let mut doc = Document::new();
        let text_in = doc.append(doc.root(), Element::new("input"));
        let check_in = doc.append(doc.root(), Element::new("input").attr("type", "checkbox"));
        let search_in = doc.append(doc.root(), Element::new("input").attr("type", "search"));
        let plain = doc.append(doc.root(), Element::new("span"));

        let fields =
            |d: &Document| -> std::collections::BTreeSet<NodeId> { d.text_fields().collect() };
        assert_eq!(
            fields(&doc),
            std::collections::BTreeSet::from([text_in, search_in])
        );

        doc.set_attr(check_in, "type", Some("password"));
        assert!(fields(&doc).contains(&check_in));

        doc.set_attrs(text_in, &[("type".into(), "checkbox".into())]);
        assert!(!fields(&doc).contains(&text_in));

        doc.element_mut(plain).expect("el").tag = "input".into();
        assert!(fields(&doc).contains(&plain));

        doc.set_state(plain, State::REVEAL, true);
        doc.set_state(search_in, State::FOCUS, true);
        assert_eq!(doc.reveal_nodes().collect::<Vec<_>>(), vec![plain]);
        assert_eq!(doc.focus_nodes().collect::<Vec<_>>(), vec![search_in]);

        doc.remove(plain).expect("remove");
        doc.remove(search_in).expect("remove");
        assert!(!fields(&doc).contains(&plain));
        assert!(!fields(&doc).contains(&search_in));
        assert!(doc.reveal_nodes().next().is_none());
        assert!(doc.focus_nodes().next().is_none());
        assert_eq!(fields(&doc), std::collections::BTreeSet::from([check_in]));
    }
}
