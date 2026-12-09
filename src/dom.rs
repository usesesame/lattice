pub type NodeId = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct State(u8);

impl State {
    pub const HOVER: State = State(1);
    pub const ACTIVE: State = State(1 << 1);
    pub const FOCUS: State = State(1 << 2);
    pub const FOCUS_VISIBLE: State = State(1 << 3);
    pub const DISABLED: State = State(1 << 4);
    pub const CHECKED: State = State(1 << 5);

    pub fn contains(self, other: State) -> bool {
        self.0 & other.0 == other.0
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

    pub fn get_attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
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
}

static CONTENT_VERSIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_content_version() -> u64 {
    CONTENT_VERSIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[derive(Clone, Debug)]
pub struct Document {
    nodes: Vec<Node>,
    content_version: u64,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    pub fn new() -> Self {
        Document {
            nodes: vec![Node {
                kind: NodeKind::Element(Element::new("root")),
                parent: None,
                children: Vec::new(),
                state: State::default(),
            }],
            content_version: next_content_version(),
        }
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
        assert!(
            matches!(self.nodes[parent].kind, NodeKind::Element(_)),
            "text nodes cannot have children"
        );
        let id = self.nodes.len();
        self.content_version = next_content_version();
        self.nodes.push(Node {
            kind,
            parent: Some(parent),
            children: Vec::new(),
            state: State::default(),
        });
        self.nodes[parent].children.push(id);
        id
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    pub fn element(&self, id: NodeId) -> Option<&Element> {
        match &self.nodes[id].kind {
            NodeKind::Element(e) => Some(e),
            NodeKind::Text(_) => None,
        }
    }

    pub fn element_mut(&mut self, id: NodeId) -> Option<&mut Element> {
        match &mut self.nodes[id].kind {
            NodeKind::Element(e) => Some(e),
            NodeKind::Text(_) => None,
        }
    }

    pub fn text(&self, id: NodeId) -> Option<&str> {
        match &self.nodes[id].kind {
            NodeKind::Text(t) => Some(t),
            NodeKind::Element(_) => None,
        }
    }

    pub fn set_text(&mut self, id: NodeId, text: &str) {
        if let NodeKind::Text(t) = &mut self.nodes[id].kind
            && t != text
        {
            self.content_version = next_content_version();
            *t = text.to_string();
        }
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
        self.nodes[id].state.set(state, on);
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

    pub fn is_disabled(&self, id: NodeId) -> bool {
        if id >= self.nodes.len() {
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
}
