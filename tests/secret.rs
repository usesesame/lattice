use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId};
use latticeui::field::{Edit, Field, Rules};
use latticeui::layout::FixedAdvance;
use latticeui::platform::{Event, Key, KeyEvent, Modifiers};
use latticeui::render_live;
use latticeui::scroll::Offsets;
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::ui::{Context, El, Program, Runtime, el};
use latticeui::view::Action;
use std::collections::HashMap;

const WORD: &str = "hunter2";

fn stylist(css: &str) -> Stylist {
    let mut s = Stylist::new(MediaEnv {
        width: 400.0,
        height: 200.0,
        ..MediaEnv::default()
    });
    s.add_stylesheet(Stylesheet::parse(css));
    s
}

fn password(doc: &mut Document, secret: Option<&str>, attr: Option<&str>) -> NodeId {
    let mut e = Element::new("input").id("p").attr("type", "password");
    if let Some(v) = secret {
        e = e.secret_value(&Secret::from(v));
    }
    if let Some(v) = attr {
        e = e.attr("value", v);
    }
    doc.append(doc.root(), e)
}

#[test]
fn debug_output_never_shows_a_secret() {
    let mut doc = Document::new();
    let node = password(&mut doc, Some(WORD), None);
    let element = doc.element(node).expect("element").clone();
    let key = KeyEvent {
        key: Key::Char('h'),
        pressed: true,
        repeat: false,
        text: Some(Secret::from(WORD)),
        modifiers: Modifiers::default(),
    };
    let mut field = Field::new(WORD);
    let edit = Edit::Insert(Secret::from(WORD));
    let changed = field.apply(&edit, Rules::default()).expect("edit");
    let action = Action::Input {
        target: node,
        value: changed.clone(),
    };
    let shown = [
        format!("{:?}", Secret::from(WORD)),
        format!("{element:?}"),
        format!("{doc:?}"),
        format!("{key:?}"),
        format!("{:?}", Event::Key(key.clone())),
        format!("{field:?}"),
        format!("{edit:?}"),
        format!("{action:?}"),
        format!("{changed:?}"),
    ];
    for s in &shown {
        assert!(!s.contains("hunter"), "{s}");
    }
}

#[test]
fn attribute_selectors_never_see_a_secret() {
    let css =
        "input { opacity: 0.1 } input[value] { opacity: 0.2 } input[value^=\"h\"] { opacity: 0.3 }";
    let s = stylist(css);
    let mut doc = Document::new();
    let secret = password(&mut doc, Some(WORD), None);
    let attr = doc.append(
        doc.root(),
        Element::new("input")
            .attr("type", "password")
            .attr("value", WORD),
    );
    let styles = s.compute(&doc);
    let opacity = |n: NodeId| styles.style(n).expect("style").opacity;
    assert_eq!(opacity(secret), 0.1);
    assert_eq!(opacity(attr), 0.3);
    let el = doc.element(secret).expect("element");
    assert_eq!(el.get_attr("value"), None);
    assert!(el.attrs.iter().all(|(_, v)| !v.contains("hunter")));
}

#[test]
fn the_same_secret_keeps_the_revision_and_a_new_one_moves_it() {
    let mut doc = Document::new();
    let node = password(&mut doc, Some(WORD), None);
    let before = doc.revision();
    doc.set_secret(node, Some(Secret::from(WORD)));
    assert_eq!(doc.revision(), before);
    doc.set_secret(node, Some(Secret::from("hunter3")));
    assert!(doc.revision() > before);
    let after = doc.revision();
    doc.set_secret(node, None);
    assert!(doc.revision() > after);
}

fn frame_of(doc: &Document, node: NodeId, caret: usize, anchor: usize) -> String {
    let s = stylist("input { display: block; width: 200px; height: 20px; font-size: 16px }");
    let mut live = HashMap::new();
    live.insert(
        node,
        latticeui::field::Live {
            anchor,
            caret,
            focused: true,
            scroll: 0.0,
            preedit: None,
            caret_dim: 0.0,
        },
    );
    let frame = render_live(
        None,
        doc,
        &s,
        (400.0, 200.0),
        &mut FixedAdvance,
        &mut Offsets::default(),
        &mut live,
    )
    .expect("render");
    let hit = frame.display_list.hit_test(20.0, 10.0);
    format!(
        "{:?} {:?} {hit:?}",
        frame.display_list.items, frame.display_list.hits
    )
}

#[test]
fn a_secret_value_paints_like_an_attribute_value() {
    let mut a = Document::new();
    let na = password(&mut a, Some(WORD), None);
    let mut b = Document::new();
    let nb = password(&mut b, None, Some(WORD));
    assert_eq!(frame_of(&a, na, 3, 1), frame_of(&b, nb, 3, 1));
    assert_eq!(frame_of(&a, na, 7, 7), frame_of(&b, nb, 7, 7));
    assert!(!frame_of(&a, na, 3, 1).contains("hunter"));
    let mut c = Document::new();
    let nc = password(&mut c, Some(WORD), Some("other"));
    assert_eq!(frame_of(&c, nc, 3, 1), frame_of(&a, na, 3, 1));
}

#[derive(Default)]
struct Form {
    secret: Secret,
    plain: String,
    secret_plain: Option<Secret>,
    ancestor: Vec<String>,
}

enum Msg {
    Secret(Secret),
    Plain(String),
    SecretPlain(Secret),
    Ancestor(String),
}

impl Program for Form {
    type Msg = Msg;

    fn view(&self) -> El<Msg> {
        el("form")
            .on_input(Msg::Ancestor)
            .child(
                el("input")
                    .id("only-string")
                    .attr("type", "password")
                    .secret_value(&self.secret)
                    .on_input(Msg::Plain),
            )
            .child(
                el("input")
                    .id("bare")
                    .attr("type", "password")
                    .secret_value(&self.secret),
            )
            .child(
                el("input")
                    .id("secret")
                    .attr("type", "password")
                    .secret_value(&self.secret)
                    .on_secret_input(Msg::Secret),
            )
            .child(
                el("input")
                    .id("plain")
                    .attr("value", &self.plain)
                    .on_input(Msg::Plain),
            )
            .child(
                el("input")
                    .id("plain-secret")
                    .attr(
                        "value",
                        self.secret_plain.as_ref().map_or("", Secret::expose),
                    )
                    .on_secret_input(Msg::SecretPlain),
            )
            .child(
                el("input")
                    .id("attr")
                    .attr("type", "password")
                    .attr("value", "x"),
            )
    }

    fn update(&mut self, msg: Msg, _: &mut Context<Self::Msg>) {
        match msg {
            Msg::Secret(s) => self.secret = s,
            Msg::Plain(s) => self.plain = s,
            Msg::SecretPlain(s) => self.secret_plain = Some(s),
            Msg::Ancestor(s) => self.ancestor.push(s),
        }
    }
}

fn type_into(rt: &mut Runtime<Form, FixedAdvance>, id: &str, text: &str) {
    let doc = &rt.view().doc;
    let node = doc
        .descendants(doc.root())
        .into_iter()
        .find(|n| doc.element(*n).and_then(|e| e.id.as_deref()) == Some(id))
        .expect("node");
    rt.view_mut().focus(Some(node), true);
    rt.view_mut().update().expect("layout");
    for c in text.chars() {
        rt.dispatch(&Event::Key(KeyEvent {
            key: Key::Char(c),
            pressed: true,
            repeat: false,
            text: Some(Secret::from(c.to_string())),
            modifiers: Modifiers::default(),
        }));
        rt.view_mut().update().expect("layout");
    }
}

#[test]
fn a_password_field_sends_edits_only_as_secrets() {
    let mut rt = Runtime::new(
        Form::default(),
        stylist("input { display: block }"),
        FixedAdvance,
    );
    rt.view_mut().update().expect("layout");
    let warnings: Vec<String> = rt.warnings().to_vec();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("only-string") && w.contains("on_secret_input"))
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("attr") && w.contains("secret_value"))
    );

    type_into(&mut rt, "only-string", "ab");
    assert_eq!(rt.program.plain, "");
    assert!(rt.program.secret.is_empty());
    assert!(rt.program.ancestor.is_empty());
    assert_eq!(rt.warnings().len(), 2);

    type_into(&mut rt, "bare", "ab");
    assert!(
        rt.program.ancestor.is_empty(),
        "an ancestor's on_input never gets a password"
    );

    type_into(&mut rt, "secret", "ab");
    assert_eq!(rt.program.secret.expose(), "ab");
    assert!(rt.program.ancestor.is_empty());
    let doc = &rt.view().doc;
    for n in doc.descendants(doc.root()) {
        if let Some(e) = doc.element(n) {
            assert!(
                e.attrs
                    .iter()
                    .all(|(name, v)| name != "value" || !v.contains("ab")),
                "{:?}",
                e.attrs
            );
        }
    }
    let styles = stylist("input[value=\"ab\"] { opacity: 0.5 }").compute(doc);
    for n in doc.descendants(doc.root()) {
        if doc.element(n).is_some() {
            assert_ne!(styles.style(n).map(|s| s.opacity), Some(0.5));
        }
    }

    type_into(&mut rt, "plain", "cd");
    assert_eq!(rt.program.plain, "cd");

    type_into(&mut rt, "plain-secret", "ef");
    assert_eq!(
        rt.program.secret_plain.as_ref().map(Secret::expose),
        Some("ef")
    );
    assert_eq!(rt.warnings().len(), 2);
}
