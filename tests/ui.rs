use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, NodeId};
use latticeui::layout::FixedAdvance;
use latticeui::platform::{Button, Event, Key, KeyEvent, Modifiers};
use latticeui::style::cascade::Stylist;
use latticeui::ui::{Child, Context, El, Program, Runtime, Tree, el, text};
use latticeui::view::Action;

const CSS: &str = "
.list { display: flex; flex-direction: column; gap: 4px; padding: 4px }
button { height: 20px; width: 100px }
.hidden { display: none }
";

fn stylist() -> Stylist {
    let mut s = Stylist::new(MediaEnv {
        width: 400.0,
        height: 300.0,
        ..MediaEnv::default()
    });
    s.add_stylesheet(Stylesheet::parse(CSS));
    s
}

fn dump(doc: &Document, node: NodeId, out: &mut String) {
    if let Some(t) = doc.text(node) {
        out.push_str(&format!("{t:?}"));
        return;
    }
    let el = doc.element(node).expect("element");
    out.push('<');
    out.push_str(&el.tag);
    if let Some(id) = &el.id {
        out.push_str(&format!("#{id}"));
    }
    for c in &el.classes {
        out.push_str(&format!(".{c}"));
    }
    for (k, v) in &el.attrs {
        out.push_str(&format!("[{k}={v:?}]"));
    }
    if let Some(s) = &el.inline_style {
        out.push_str(&format!("{{{s}}}"));
    }
    out.push('>');
    for &c in doc.children(node) {
        dump(doc, c, out);
    }
    out.push_str("</>");
}

fn shape(doc: &Document) -> String {
    let mut out = String::new();
    for &c in doc.children(doc.root()) {
        dump(doc, c, &mut out);
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
enum Msg {
    Open(u32),
    Typed(String),
    Outer,
    Inner,
    Child(ChildMsg),
}

#[derive(Clone, Debug, PartialEq)]
enum ChildMsg {
    Pressed,
}

struct List {
    items: Vec<u32>,
    log: Vec<Msg>,
    focus_after: Option<String>,
    veto_close: bool,
    open_removes: Option<(u32, u32)>,
}

impl List {
    fn new(n: u32) -> Self {
        List {
            items: (1..=n).collect(),
            log: Vec::new(),
            focus_after: None,
            veto_close: false,
            open_removes: None,
        }
    }
}

fn counter() -> El<ChildMsg> {
    el("button")
        .id("child")
        .on_click(ChildMsg::Pressed)
        .text("+")
}

impl Program for List {
    type Msg = Msg;

    fn view(&self) -> El<Msg> {
        el("div")
            .class("list")
            .on_key(|e: &KeyEvent| e.text.clone().map(Msg::Typed))
            .children(self.items.iter().map(|i| {
                el("button")
                    .key(i)
                    .id(&format!("item{i}"))
                    .on_click(Msg::Open(*i))
                    .on_key(|e: &KeyEvent| (e.key == Key::Delete).then_some(Msg::Outer))
                    .text(format!("Item {i}"))
            }))
            .child(
                el("div")
                    .id("outer")
                    .on_click(Msg::Outer)
                    .child(el("button").id("inner").on_click(Msg::Inner).text("x"))
                    .child(el("span").id("plain").text("plain")),
            )
            .child(counter().map(Msg::Child))
    }

    fn update(&mut self, msg: Msg, cx: &mut Context) {
        if let Msg::Open(i) = &msg
            && let Some((when, gone)) = self.open_removes
            && when == *i
        {
            self.items.retain(|x| *x != gone);
        }
        if let Some(id) = self.focus_after.take() {
            if id.is_empty() {
                cx.blur();
            } else {
                cx.focus(&id);
            }
        }
        self.log.push(msg);
    }

    fn close_requested(&mut self, cx: &mut Context) {
        if !self.veto_close {
            cx.close();
        }
    }
}

fn runtime(program: List) -> Runtime<List, FixedAdvance> {
    let mut rt = Runtime::new(program, stylist(), FixedAdvance);
    rt.view_mut().update().expect("layout");
    rt
}

fn node_by_id(rt: &Runtime<List, FixedAdvance>, id: &str) -> NodeId {
    let doc = &rt.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .find(|n| doc.element(*n).and_then(|e| e.id.as_deref()) == Some(id))
        .unwrap_or_else(|| panic!("no #{id}"))
}

fn click(rt: &mut Runtime<List, FixedAdvance>, id: &str) {
    let node = node_by_id(rt, id);
    let b = rt
        .view()
        .frame()
        .and_then(|f| f.layout.get(node))
        .expect("box")
        .border_box;
    let (x, y) = (b.x + b.width / 2.0, b.y + b.height / 2.0);
    for e in [
        Event::PointerMoved { x, y },
        Event::PointerButton {
            button: Button::Left,
            pressed: true,
        },
        Event::PointerButton {
            button: Button::Left,
            pressed: false,
        },
    ] {
        rt.dispatch(&e);
        rt.view_mut().update().expect("layout");
    }
}

fn type_char(rt: &mut Runtime<List, FixedAdvance>, c: char) {
    rt.dispatch(&Event::Key(KeyEvent {
        key: Key::Char(c),
        pressed: true,
        repeat: false,
        text: Some(c.to_string()),
        modifiers: Modifiers::default(),
    }));
    rt.view_mut().update().expect("layout");
}

#[test]
fn a_keyed_reorder_keeps_each_node_and_its_focus() {
    let mut rt = runtime(List::new(4));
    let ids: Vec<NodeId> = (1..=4)
        .map(|i| node_by_id(&rt, &format!("item{i}")))
        .collect();
    click(&mut rt, "item2");
    assert_eq!(rt.view().focused(), Some(ids[1]));
    let list = rt.view().doc.children(rt.view().doc.root())[0];
    rt.program.items.reverse();
    rt.apply(vec![Action::Click(node_by_id(&rt, "plain"))]);
    let after: Vec<NodeId> = (1..=4)
        .map(|i| node_by_id(&rt, &format!("item{i}")))
        .collect();
    assert_eq!(ids, after);
    assert_eq!(
        &rt.view().doc.children(list)[..4],
        &[ids[3], ids[2], ids[1], ids[0]]
    );
    rt.view_mut().update().expect("layout");
    assert_eq!(rt.view().focused(), Some(ids[1]));
}

#[test]
fn a_click_goes_to_the_innermost_handler_and_bubbles_from_plain_elements() {
    let mut rt = runtime(List::new(2));
    click(&mut rt, "inner");
    click(&mut rt, "plain");
    click(&mut rt, "item2");
    click(&mut rt, "child");
    assert_eq!(
        rt.program.log,
        vec![
            Msg::Inner,
            Msg::Outer,
            Msg::Open(2),
            Msg::Child(ChildMsg::Pressed)
        ]
    );
}

#[test]
fn keys_bubble_to_the_innermost_handler_that_returns_a_message() {
    let mut rt = runtime(List::new(2));
    type_char(&mut rt, 'a');
    click(&mut rt, "item1");
    rt.program.log.clear();
    type_char(&mut rt, 'b');
    assert_eq!(rt.program.log, vec![Msg::Typed("b".into())]);
}

#[test]
fn every_handler_for_one_event_is_found_before_any_update_runs() {
    let mut rt = runtime(List::new(3));
    let one = node_by_id(&rt, "item1");
    let three = node_by_id(&rt, "item3");
    let handle = rt.view().doc.handle(three).expect("live");
    rt.program.open_removes = Some((1, 3));
    rt.apply(vec![Action::Click(one), Action::Click(three)]);
    assert_eq!(rt.program.log, vec![Msg::Open(1), Msg::Open(3)]);
    assert_eq!(rt.view().doc.resolve(handle), None);
}

#[test]
fn removing_an_item_frees_its_node_and_the_rest_keep_theirs() {
    let mut rt = runtime(List::new(3));
    let two = node_by_id(&rt, "item2");
    let three = node_by_id(&rt, "item3");
    let handle = rt.view().doc.handle(two).expect("live");
    rt.program.items.retain(|i| *i != 2);
    rt.apply(vec![Action::Click(node_by_id(&rt, "plain"))]);
    assert_eq!(rt.view().doc.resolve(handle), None);
    assert_eq!(node_by_id(&rt, "item3"), three);
    assert!(rt.warnings().is_empty(), "{:?}", rt.warnings());
}

#[test]
fn focus_and_blur_requests_apply_after_the_patch() {
    let mut rt = runtime(List::new(3));
    rt.program.focus_after = Some("item3".into());
    click(&mut rt, "plain");
    assert_eq!(rt.view().focused(), Some(node_by_id(&rt, "item3")));
    rt.program.focus_after = Some(String::new());
    click(&mut rt, "plain");
    assert_eq!(rt.view().focused(), None);
}

#[test]
fn a_program_can_refuse_to_close() {
    let mut rt = runtime(List::new(1));
    assert!(rt.dispatch(&Event::CloseRequested).close);
    rt.program.veto_close = true;
    assert!(!rt.dispatch(&Event::CloseRequested).close);
}

fn patched(a: El<()>, b: El<()>) -> (Document, Tree<()>) {
    let mut doc = Document::new();
    let mut tree = Tree::new(doc.root());
    tree.patch(&mut doc, a);
    tree.patch(&mut doc, b);
    (doc, tree)
}

fn fresh(b: El<()>) -> Document {
    let mut doc = Document::new();
    Tree::new(doc.root()).patch(&mut doc, b);
    doc
}

#[test]
fn a_duplicate_key_gets_its_own_node_and_a_warning() {
    let build = || {
        el("ul")
            .child(el("li").key("a").text("first"))
            .child(el("li").key("a").text("second"))
    };
    let (doc, tree) = patched(build(), build());
    let ul = doc.children(doc.root())[0];
    let items = doc.children(ul);
    assert_eq!(items.len(), 2);
    assert_ne!(items[0], items[1]);
    assert_eq!(tree.warnings().len(), 1, "{:?}", tree.warnings());
    assert_eq!(shape(&doc), shape(&fresh(build())));
}

#[test]
fn a_changed_tag_or_kind_replaces_the_node() {
    let mut doc = Document::new();
    let mut tree: Tree<()> = Tree::new(doc.root());
    tree.patch(
        &mut doc,
        el("div")
            .child(el("p").key("k"))
            .child(text("words"))
            .child(el("i")),
    );
    let div = doc.children(doc.root())[0];
    let before = doc.children(div).to_vec();
    let handles: Vec<_> = before
        .iter()
        .map(|n| doc.handle(*n).expect("live"))
        .collect();
    tree.patch(
        &mut doc,
        el("div")
            .child(el("h2").key("k"))
            .child(el("b"))
            .child(text("now text")),
    );
    for h in handles {
        assert_eq!(doc.resolve(h), None);
    }
    let mut out = String::new();
    dump(&doc, div, &mut out);
    assert_eq!(out, "<div><h2></><b></>\"now text\"</>");
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn random_el(rng: &mut Rng, depth: u32) -> El<()> {
    let tags = ["div", "span", "li", "p"];
    let mut e: El<()> = el(tags[rng.below(4) as usize]);
    if rng.below(2) == 0 {
        e = e.key(rng.below(6));
    }
    if rng.below(3) == 0 {
        e = e.class(["a", "b", "a b", "c"][rng.below(4) as usize]);
    }
    if rng.below(3) == 0 {
        e = e.attr("title", ["x", "y"][rng.below(2) as usize]);
    }
    if rng.below(4) == 0 {
        e = e.id(["one", "two"][rng.below(2) as usize]);
    }
    if rng.below(5) == 0 {
        e = e.style("color: red");
    }
    if depth < 3 {
        for _ in 0..rng.below(5) {
            let c: Child<()> = if rng.below(3) == 0 {
                text(["t", "u", ""][rng.below(3) as usize])
            } else {
                random_el(rng, depth + 1).into()
            };
            e = e.child(c);
        }
    }
    e
}

#[test]
fn any_patch_gives_the_same_document_as_a_fresh_build() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut doc = Document::new();
    let mut tree = Tree::new(doc.root());
    let mut slots_seen = 0;
    for round in 0..400 {
        let seed = rng.next();
        let next = random_el(&mut Rng(seed), 0);
        tree.patch(&mut doc, next);
        let want = shape(&fresh(random_el(&mut Rng(seed), 0)));
        assert_eq!(shape(&doc), want, "round {round}");
        let live = doc
            .descendants(doc.root())
            .into_iter()
            .filter(|n| doc.is_live(*n))
            .count();
        slots_seen = slots_seen.max(doc.len());
        assert!(live <= doc.len());
    }
    assert!(slots_seen < 2000, "{slots_seen} slots for small trees");
}

#[test]
fn a_keyed_child_survives_a_patch_that_moves_it_and_changes_its_attributes() {
    let mut doc = Document::new();
    let mut tree: Tree<()> = Tree::new(doc.root());
    tree.patch(
        &mut doc,
        el("ul")
            .child(el("li").key(1).text("one"))
            .child(el("li").key(2).class("x").text("two"))
            .child(el("li").key(3).text("three")),
    );
    let ul = doc.children(doc.root())[0];
    let two = doc.children(ul)[1];
    tree.patch(
        &mut doc,
        el("ul")
            .child(el("li").key(2).attr("title", "t").text("two!"))
            .child(el("li").text("new"))
            .child(el("li").key(1).text("one")),
    );
    assert_eq!(doc.children(ul)[0], two);
    let el2 = doc.element(two).expect("element");
    assert!(el2.classes.is_empty());
    assert_eq!(el2.get_attr("title"), Some("t"));
    assert_eq!(doc.text(doc.children(two)[0]), Some("two!"));
    assert_eq!(doc.children(ul).len(), 3);
}
