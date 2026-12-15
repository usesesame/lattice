use accesskit_consumer::Tree;
use latticeui::accesskit as ak;
use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::NodeId;
use latticeui::field::{Edit, value_of};
use latticeui::layout::FixedAdvance;
use latticeui::paint::Item;
use latticeui::platform::ime::{
    CursorRect, ImeEvent, MAX_IME_TEXT, MAX_SURROUNDING, Preedit, Purpose, Request, Session,
};
use latticeui::platform::{
    AccessAction, AccessRequest, App, Button, Event, Key, KeyEvent, Modifiers,
};
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::ui::{Context, El, Program, Runtime, el};

const CSS: &str = "
body, html { margin: 0 }
input, button { display: block; width: 100px; height: 20px; padding: 0 4px; border: 0;
  margin: 0; font-size: 16px; line-height: 20px; color: rgb(0, 0, 0) }
";

const REFRESH: Key = Key::Other(7);
const ADVANCE: f32 = 8.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Text,
    Password,
    Revealed,
    PasswordOnlyInput,
    AttrPassword,
    Button,
}

#[derive(Clone)]
struct F {
    key: &'static str,
    kind: Kind,
    value: String,
    secret: Secret,
    attrs: Vec<(&'static str, String)>,
}

fn f(key: &'static str, kind: Kind, value: &str) -> F {
    F {
        key,
        kind,
        value: value.into(),
        secret: Secret::from(value),
        attrs: Vec::new(),
    }
}

struct Form {
    fields: Vec<F>,
    plain: Vec<(String, String)>,
    secrets: Vec<(String, Secret)>,
    focus_next: Option<&'static str>,
    accept: bool,
}

enum Msg {
    Plain(String, String),
    Secret(String, Secret),
    Refresh,
}

impl Program for Form {
    type Msg = Msg;

    fn view(&self) -> El<Msg> {
        el("form")
            .on_key(|e| (e.key == REFRESH).then_some(Msg::Refresh))
            .children(self.fields.iter().map(|f| {
                let k = f.key.to_string();
                let tag = if f.kind == Kind::Button {
                    "button"
                } else {
                    "input"
                };
                let e: El<Msg> = el(tag).key(f.key).id(f.key);
                let plain = move |v: String| Msg::Plain(k.clone(), v);
                let k = f.key.to_string();
                let secret = move |v: Secret| Msg::Secret(k.clone(), v);
                let mut e = match f.kind {
                    Kind::Text => e.attr("value", &f.value).on_input(plain),
                    Kind::Password => e
                        .attr("type", "password")
                        .secret_value(&f.secret)
                        .on_secret_input(secret),
                    Kind::Revealed => e
                        .attr("type", "text")
                        .secret_value(&f.secret)
                        .on_secret_input(secret),
                    Kind::PasswordOnlyInput => e
                        .attr("type", "password")
                        .secret_value(&f.secret)
                        .on_input(plain),
                    Kind::AttrPassword => e
                        .attr("type", "password")
                        .attr("value", &f.value)
                        .on_secret_input(secret),
                    Kind::Button => e.text("Go"),
                };
                for (n, v) in &f.attrs {
                    e = if *n == "style" {
                        e.style(v)
                    } else {
                        e.attr(n, v)
                    };
                }
                e
            }))
    }

    fn update(&mut self, msg: Msg, cx: &mut Context<Self::Msg>) {
        match msg {
            Msg::Plain(k, v) => {
                self.plain.push((k.clone(), v.clone()));
                if self.accept
                    && let Some(f) = self.fields.iter_mut().find(|f| f.key == k)
                {
                    f.value = v;
                }
            }
            Msg::Secret(k, s) => {
                self.secrets.push((k.clone(), s.clone()));
                if self.accept
                    && let Some(f) = self.fields.iter_mut().find(|f| f.key == k)
                {
                    f.secret = s;
                }
            }
            Msg::Refresh => {
                if let Some(id) = self.focus_next.take() {
                    cx.focus(id);
                }
            }
        }
    }
}

struct D {
    rt: Runtime<Form, FixedAdvance>,
    ime: Session,
    log: Vec<Request>,
}

fn stylist(width: f32, height: f32) -> Stylist {
    let mut s = Stylist::new(MediaEnv {
        width,
        height,
        ..MediaEnv::default()
    });
    s.add_stylesheet(Stylesheet::parse(CSS));
    s
}

impl D {
    fn new(fields: Vec<F>) -> D {
        let form = Form {
            fields,
            plain: Vec::new(),
            secrets: Vec::new(),
            focus_next: None,
            accept: true,
        };
        let mut rt = Runtime::new(form, stylist(400.0, 300.0), FixedAdvance);
        rt.view_mut().update().expect("layout");
        let mut ime = Session::new();
        ime.enter();
        D {
            rt,
            ime,
            log: Vec::new(),
        }
    }

    fn sync(&mut self) {
        let want = self.rt.text_input();
        self.log.extend(self.ime.sync(want));
    }

    fn deliver(&mut self, e: Event) {
        self.rt.event(&e);
        self.rt.view_mut().update().expect("layout");
        drop(self.rt.accessibility("Form", true));
    }

    fn send(&mut self, e: Event) {
        self.deliver(e);
        self.sync();
    }

    fn key(&mut self, key: Key, shift: bool, text: Option<&str>) {
        self.send(Event::Key(KeyEvent {
            key,
            pressed: true,
            repeat: false,
            text: text.map(Secret::from),
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
        }));
    }

    fn tab(&mut self) {
        self.key(Key::Tab, false, None);
    }

    fn change(&mut self, edit: impl FnOnce(&mut Form)) {
        edit(&mut self.rt.program);
        self.deliver(Event::Key(KeyEvent {
            key: REFRESH,
            pressed: true,
            repeat: false,
            text: None,
            modifiers: Modifiers::default(),
        }));
    }

    fn node(&self, id: &str) -> NodeId {
        let doc = &self.rt.view().doc;
        doc.descendants(doc.root())
            .into_iter()
            .find(|n| doc.element(*n).and_then(|e| e.id.as_deref()) == Some(id))
            .expect("node")
    }

    fn id(&self, id: &str) -> u64 {
        let n = self.node(id);
        self.rt.view().doc.handle(n).expect("live").generation()
    }

    fn click(&mut self, id: &str) {
        let n = self.node(id);
        let b = self.rt.view().frame().unwrap().layout.get(n).unwrap();
        let (x, y) = (
            b.border_box.x + b.border_box.width - 2.0,
            b.border_box.y + 10.0,
        );
        self.send(Event::PointerMoved { x, y });
        for pressed in [true, false] {
            self.send(Event::PointerButton {
                button: Button::Left,
                pressed,
            });
        }
    }

    fn access_focus(&mut self, id: &str) {
        let target = self.id(id);
        self.send(Event::Access(AccessRequest {
            target,
            action: AccessAction::Focus,
        }));
    }

    fn app_focus(&mut self, id: &'static str) {
        self.change(|f| f.focus_next = Some(id));
        self.sync();
    }

    fn compose(&mut self, preedit: Option<(&str, i32, i32)>, commit: Option<&str>) -> bool {
        self.compose_delete(preedit, commit, (0, 0))
    }

    fn compose_delete(
        &mut self,
        preedit: Option<(&str, i32, i32)>,
        commit: Option<&str>,
        delete: (u32, u32),
    ) -> bool {
        if let Some((t, b, e)) = preedit {
            self.ime.preedit_string(Some(t.into()), b, e);
        }
        if let Some(c) = commit {
            self.ime.commit_string(Some(c.into()));
        }
        if delete != (0, 0) {
            self.ime.delete_surrounding_text(delete.0, delete.1);
        }
        match self.ime.done(self.ime.commits()) {
            Some(e) => {
                self.send(Event::Ime(e));
                true
            }
            None => false,
        }
    }

    fn value(&self, id: &str) -> String {
        let doc = &self.rt.view().doc;
        value_of(doc.element(self.node(id)).unwrap()).to_string()
    }

    fn caret(&self, id: &str) -> (usize, usize) {
        let f = self.rt.view().field(self.node(id)).expect("field");
        (f.anchor, f.caret)
    }

    fn texts(&self) -> Vec<String> {
        self.rt
            .view()
            .frame()
            .unwrap()
            .display_list
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn fills(&self, id: &str) -> Vec<(f32, f32, f32, f32)> {
        let n = self.node(id);
        let b = self.rt.view().frame().unwrap().layout.get(n).unwrap();
        let c = b.content_box();
        self.rt
            .view()
            .frame()
            .unwrap()
            .display_list
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Fill { rect, .. }
                    if rect.y >= c.y && rect.y < c.y + c.height && rect.x >= c.x - 1.0 =>
                {
                    Some((rect.x - c.x, rect.y - c.y, rect.width, rect.height))
                }
                _ => None,
            })
            .collect()
    }

    fn tree_value(&mut self, id: &str) -> Option<String> {
        let target = ak::NodeId(self.id(id));
        let update = self.rt.accessibility("Form", true);
        let tree = Tree::new(update, true);
        let state = tree.state();
        let mut stack = vec![state.root()];
        while let Some(n) = stack.pop() {
            if n.locate().0 == target {
                return n.value();
            }
            stack.extend(n.children());
        }
        None
    }

    fn enabled(&self) -> bool {
        self.ime.enabled()
    }
}

fn enable_pairs_hold(log: &[Request]) {
    let mut on = false;
    for r in log {
        match r {
            Request::Enable => {
                assert!(!on, "a second enable without a disable: {log:?}");
                on = true;
            }
            Request::Disable => {
                assert!(on, "a disable without an enable: {log:?}");
                on = false;
            }
            _ => {}
        }
    }
}

fn surroundings(log: &[Request]) -> Vec<&str> {
    log.iter()
        .filter_map(|r| match r {
            Request::SurroundingText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

const PW: &str = "Fx7\u{0161}q\u{00e9}9";

#[test]
fn a_password_field_never_enables_text_input() {
    let mut d = D::new(vec![
        f("t", Kind::Text, "visible"),
        f("p", Kind::Password, PW),
        f("r", Kind::Revealed, PW),
        f("a", Kind::AttrPassword, PW),
        f("o", Kind::PasswordOnlyInput, PW),
        f("b", Kind::Button, ""),
    ]);
    d.tab();
    assert!(d.enabled());
    for id in ["p", "r", "a", "o"] {
        d.app_focus("t");
        assert!(d.enabled());
        d.tab();
        if id != "p" {
            d.app_focus(id);
        }
        assert_eq!(d.rt.view().focused(), Some(d.node(id)));
        assert!(d.rt.text_input().is_none(), "{id} by keyboard or app");
        assert!(!d.enabled(), "{id}");
        d.click("b");
        d.click(id);
        assert_eq!(d.rt.view().focused(), Some(d.node(id)));
        assert!(!d.enabled(), "{id} by pointer");
        d.access_focus("t");
        assert!(d.enabled());
        d.access_focus(id);
        assert!(!d.enabled(), "{id} by assistive technology");
        d.key(Key::Char('z'), false, Some("z"));
        assert!(!d.enabled(), "{id} after typing");
    }
    d.access_focus("t");
    assert!(d.enabled());
    d.change(|f| f.fields[0].kind = Kind::Password);
    d.sync();
    assert_eq!(
        d.log[d.log.len() - 2..],
        [Request::Disable, Request::Commit]
    );
    assert!(!d.enabled(), "a text field that turned into a password");
    let before = (d.rt.program.plain.len(), d.rt.program.secrets.len());
    d.deliver(Event::Ime(ImeEvent::Done {
        preedit: None,
        commit: Some(Secret::from("zz")),
        delete: (0, 0),
    }));
    assert_eq!(
        (d.rt.program.plain.len(), d.rt.program.secrets.len()),
        before,
        "an event after the disable changes nothing"
    );
    enable_pairs_hold(&d.log);
    let secret_chars: Vec<char> = PW.chars().filter(|c| !c.is_ascii_digit()).collect();
    for r in &d.log {
        let debug = format!("{r:?}");
        assert!(!debug.contains(PW), "{debug}");
        if let Request::SurroundingText { text, .. } = r {
            assert!(
                !text.chars().any(|c| secret_chars.contains(&c)) && !text.contains('z'),
                "surrounding text holds password text"
            );
        }
        assert!(!matches!(r, Request::ContentType(p) if *p != Purpose::Normal));
    }
}

#[test]
fn a_commit_into_a_field_that_became_a_password_reaches_the_app_only_as_a_secret() {
    let mut d = D::new(vec![
        f("t", Kind::Text, ""),
        f("u", Kind::Text, ""),
        f("b", Kind::Button, ""),
    ]);
    d.tab();
    assert!(d.enabled());
    d.change(|f| {
        f.fields[0].kind = Kind::Password;
        f.fields[0].secret = Secret::new();
    });
    assert!(d.compose(None, Some("s\u{0117}kla")));
    assert!(d.rt.program.plain.is_empty(), "no String reaches the app");
    assert_eq!(d.rt.program.secrets.len(), 1);
    assert_eq!(d.rt.program.secrets[0].1.expose(), "s\u{0117}kla");
    assert!(!d.enabled());
    d.app_focus("u");
    assert!(d.enabled());
    d.change(|f| f.fields[1].kind = Kind::PasswordOnlyInput);
    assert!(d.compose(None, Some("x")));
    assert!(
        d.rt.program.plain.is_empty(),
        "on_input never gets a password"
    );
    assert_eq!(d.rt.program.secrets.len(), 1);
}

#[test]
fn preedit_never_reaches_the_value_the_app_or_the_tree() {
    let mut d = D::new(vec![f("t", Kind::Text, "ab"), f("u", Kind::Text, "")]);
    d.tab();
    d.key(Key::End, false, None);
    assert!(d.compose(Some(("xy", 1, 1)), None));
    assert!(d.rt.program.plain.is_empty());
    assert_eq!(d.value("t"), "ab");
    assert_eq!(d.rt.view().field(d.node("t")).unwrap().value(), "ab");
    assert_eq!(d.tree_value("t").as_deref(), Some("ab"));
    assert!(d.texts().contains(&"abxy".to_string()), "{:?}", d.texts());
    let fills = d.fills("t");
    assert!(
        fills.contains(&(2.0 * ADVANCE, 17.0, 2.0 * ADVANCE, 1.0)),
        "underline under the preedit: {fills:?}"
    );
    assert!(
        fills.contains(&(3.0 * ADVANCE, 0.0, 1.0, 20.0)),
        "caret inside the preedit: {fills:?}"
    );
    assert!(d.compose(Some(("xyz", 0, 2)), None));
    assert!(
        d.fills("t")
            .iter()
            .any(|f| f.0 == 2.0 * ADVANCE && f.2 == 2.0 * ADVANCE && f.1 == 0.0)
    );
    assert!(d.compose(None, None));
    assert_eq!(d.texts(), vec!["ab".to_string()]);
    assert_eq!(d.caret("t"), (2, 2));
    assert!(d.rt.program.plain.is_empty());

    d.key(Key::Left, true, None);
    assert_eq!(d.caret("t"), (2, 1));
    assert!(d.compose(Some(("Z", 1, 1)), None));
    assert!(d.texts().contains(&"aZ".to_string()), "{:?}", d.texts());
    assert_eq!(d.value("t"), "ab");
    assert!(d.compose(Some(("", 0, 0)), None));
    assert_eq!(d.caret("t"), (2, 1), "the selection is still there");
    assert_eq!(d.texts(), vec!["ab".to_string()]);

    for end in 0..3 {
        assert!(d.compose(Some(("q", 1, 1)), None));
        assert!(d.texts().contains(&"aq".to_string()));
        match end {
            0 => d.send(Event::Focus(false)),
            1 => d.send(Event::Ime(ImeEvent::Reset)),
            _ => d.tab(),
        }
        assert!(!d.texts().iter().any(|t| t.contains('q')), "end {end}");
        assert_eq!(d.value("t"), "ab");
        if end == 0 {
            d.send(Event::Focus(true));
        }
    }
    assert!(d.rt.program.plain.is_empty());

    d.app_focus("u");
    d.change(|f| {
        f.fields[1].kind = Kind::Password;
        f.fields[1].secret = Secret::from("kv");
    });
    let bullets = d.texts();
    assert!(
        bullets.contains(&"\u{2022}\u{2022}".to_string()),
        "{bullets:?}"
    );
    d.send(Event::Ime(ImeEvent::Done {
        preedit: Some(Preedit {
            text: Secret::from("zz"),
            cursor: Some((1, 1)),
        }),
        commit: None,
        delete: (0, 0),
    }));
    assert_eq!(
        d.texts(),
        bullets,
        "a password's bullets never show preedit"
    );
    assert!(!d.texts().iter().any(|t| t.contains('z')));
    assert!(d.rt.program.secrets.is_empty());
}

#[test]
fn commits_and_deletes_follow_the_field_rules() {
    let mut fields = vec![f("t", Kind::Text, "ab"), f("u", Kind::Text, "")];
    fields[0].attrs.push(("maxlength", "4".into()));
    let mut d = D::new(fields);
    d.tab();
    d.key(Key::End, false, None);
    assert!(d.compose(None, Some("c\u{1F600}d")));
    assert_eq!(d.value("t"), "abc", "maxlength counts UTF-16 units");
    assert!(d.compose(None, Some("\u{7}\nde")));
    assert_eq!(
        d.value("t"),
        "abcd",
        "control characters go and the rest is cut"
    );
    d.change(|f| f.fields[0].attrs.clear());

    let set = |d: &mut D, value: &str, a: usize, c: usize| {
        let v = value.to_string();
        d.change(move |f| f.fields[0].value = v);
        d.sync();
        d.key(Key::Home, false, None);
        for _ in 0..value[..a].chars().count() {
            d.key(Key::Right, false, None);
        }
        for _ in 0..value[a..c].chars().count() {
            d.key(Key::Right, true, None);
        }
        assert_eq!(d.caret("t"), (a, c));
    };

    set(&mut d, "hello", 1, 4);
    assert!(d.compose_delete(None, Some("X"), (1, 1)));
    assert_eq!(d.value("t"), "X", "deletes count from the selection's ends");
    assert_eq!(d.caret("t"), (1, 1));

    set(&mut d, "ab", 1, 1);
    assert!(d.compose_delete(None, None, (u32::MAX, u32::MAX)));
    assert_eq!(d.value("t"), "", "lengths past the text are clamped");

    set(&mut d, "a\u{e9}", 3, 3);
    let before = d.rt.program.plain.len();
    assert!(d.compose_delete(None, Some("Q"), (1, 0)));
    assert_eq!(
        d.value("t"),
        "a\u{e9}",
        "a cut inside a character is refused"
    );
    assert_eq!(d.rt.program.plain.len(), before);

    set(&mut d, "ae\u{301}", 4, 4);
    assert!(d.compose_delete(None, Some("\u{300}"), (2, 0)));
    assert_eq!(d.value("t"), "ae\u{300}", "a combining mark is replaced");
    assert_eq!(d.caret("t"), (4, 4));

    set(&mut d, "\u{1161}", 0, 0);
    assert!(d.compose(None, Some("\u{1100}")));
    assert_eq!(d.value("t"), "\u{1100}\u{1161}");
    assert_eq!(
        d.caret("t"),
        (6, 6),
        "the caret moves to the end of the grapheme it joined"
    );

    d.change(|f| f.fields[0].attrs.push(("readonly", String::new())));
    let before = d.rt.program.plain.len();
    d.deliver(Event::Ime(ImeEvent::Done {
        preedit: None,
        commit: Some(Secret::from("r")),
        delete: (1, 0),
    }));
    assert_eq!(
        d.rt.program.plain.len(),
        before,
        "read-only refuses commits"
    );
    d.sync();
    assert!(!d.compose(None, Some("r")), "a read-only field is disabled");
    d.change(|f| f.fields[0].attrs.clear());
    d.sync();
    assert!(d.enabled());
    d.change(|f| f.fields[0].attrs.push(("disabled", String::new())));
    d.deliver(Event::Ime(ImeEvent::Done {
        preedit: None,
        commit: Some(Secret::from("r")),
        delete: (0, 0),
    }));
    assert_eq!(d.rt.program.plain.len(), before, "disabled refuses commits");
    assert_eq!(
        format!(
            "{:?}",
            Edit::Compose {
                before: 1,
                after: 2,
                text: Secret::from("hunter2")
            }
        ),
        "Compose { before: 1, after: 2, .. }"
    );
}

#[test]
fn stale_and_misdirected_events_are_ignored() {
    let mut d = D::new(vec![
        f("t", Kind::Text, ""),
        f("u", Kind::Text, ""),
        f("b", Kind::Button, ""),
    ]);
    d.tab();
    let serial = d.ime.commits();
    d.key(Key::Char('a'), false, Some("a"));
    assert_ne!(d.ime.commits(), serial);
    d.ime.commit_string(Some("stale".into()));
    assert_eq!(d.ime.done(serial), None);
    assert_eq!(d.value("t"), "a");

    d.ime.commit_string(Some("late".into()));
    let pending = d.ime.done(d.ime.commits()).expect("current");
    d.deliver(Event::Key(KeyEvent {
        key: Key::Tab,
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Modifiers::default(),
    }));
    d.deliver(Event::Ime(pending.clone()));
    assert_eq!((d.value("t"), d.value("u")), ("a".into(), "".into()));

    d.app_focus("t");
    d.deliver(Event::Focus(false));
    d.deliver(Event::Ime(pending.clone()));
    d.send(Event::Focus(true));
    assert_eq!(d.value("t"), "a", "an unfocused window ignores events");

    d.sync();
    assert!(d.enabled());
    d.change(|f| {
        f.fields.remove(0);
    });
    d.deliver(Event::Ime(pending.clone()));
    assert_eq!(d.value("u"), "");
    d.change(|f| {
        f.fields.insert(
            0,
            F {
                key: "t2",
                ..f_text()
            },
        )
    });
    d.app_focus("t2");
    assert!(d.enabled());
    d.change(|f| {
        f.fields.remove(0);
        f.fields.insert(
            0,
            F {
                key: "t3",
                ..f_text()
            },
        );
        f.focus_next = Some("t3");
    });
    d.deliver(Event::Ime(pending));
    assert_eq!(d.value("t3"), "", "a new node in the old slot gets nothing");
    d.sync();

    let big = "y".repeat(MAX_IME_TEXT + 1);
    d.send(Event::Ime(ImeEvent::Done {
        preedit: Some(Preedit {
            text: Secret::from(big.as_str()),
            cursor: None,
        }),
        commit: Some(Secret::from(big.as_str())),
        delete: (0, 0),
    }));
    assert_eq!(d.value("t3"), "");
    assert!(!d.texts().iter().any(|t| t.contains('y')));
    assert!(d.rt.program.plain.iter().all(|(_, v)| !v.contains('y')));
}

type Change = fn(&mut Form);

fn f_text() -> F {
    f("x", Kind::Text, "")
}

#[test]
fn preedit_that_arrives_while_a_field_is_secret_or_read_only_is_dropped() {
    let mut d = D::new(vec![f("t", Kind::Text, "")]);
    d.tab();
    let unlock = |f: &mut Form| {
        f.fields[0].kind = Kind::Text;
        f.fields[0].attrs.clear();
    };
    let locks: [(&str, Change); 3] = [
        ("open", |_| {}),
        ("password", |f| f.fields[0].kind = Kind::Password),
        ("read-only", |f| {
            f.fields[0].attrs.push(("readonly", String::new()));
        }),
    ];
    for (name, lock) in locks {
        d.sync();
        assert!(d.enabled(), "{name}");
        d.ime.preedit_string(Some("Mq".into()), 2, 2);
        let event = d.ime.done(d.ime.commits()).expect("current");
        d.change(lock);
        d.deliver(Event::Ime(event));
        d.change(unlock);
        let shown = d.texts().iter().any(|t| t.contains("Mq"));
        assert_eq!(shown, name == "open", "{name}");
        d.deliver(Event::Ime(ImeEvent::Reset));
        assert!(!d.texts().iter().any(|t| t.contains("Mq")), "{name}");
    }
    d.sync();
    assert!(d.compose(Some(("Mq", 2, 2)), None));
    assert!(d.texts().iter().any(|t| t.contains("Mq")));
    d.change(|f| f.fields[0].attrs.push(("readonly", String::new())));
    assert!(
        !d.texts().iter().any(|t| t.contains("Mq")),
        "a field that turns read-only stops showing preedit"
    );
    d.sync();
    d.change(unlock);
    assert!(
        !d.texts().iter().any(|t| t.contains("Mq")),
        "preedit dropped by a disable does not come back"
    );
}

#[test]
fn focus_that_leaves_and_returns_before_a_frame_drops_the_preedit() {
    let mut d = D::new(vec![f("t", Kind::Text, ""), f("u", Kind::Text, "")]);
    d.tab();
    assert!(d.compose(Some(("Mq", 2, 2)), None));
    assert!(d.texts().iter().any(|t| t.contains("Mq")));
    let tab = |shift: bool| {
        Event::Key(KeyEvent {
            key: Key::Tab,
            pressed: true,
            repeat: false,
            text: None,
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
        })
    };
    d.deliver(tab(false));
    d.deliver(tab(true));
    assert_eq!(d.rt.view().focused(), Some(d.node("t")));
    assert!(!d.texts().iter().any(|t| t.contains("Mq")), "focus move");
    assert!(d.compose(Some(("Mq", 2, 2)), None));
    d.deliver(Event::Focus(false));
    d.deliver(Event::Focus(true));
    assert!(!d.texts().iter().any(|t| t.contains("Mq")), "window blur");
}

#[test]
fn enable_and_disable_follow_focus() {
    let mut d = D::new(vec![
        f("t", Kind::Text, "one"),
        f("b", Kind::Button, ""),
        f("u", Kind::Text, "two"),
        f("p", Kind::Password, PW),
    ]);
    let enables = |d: &D| d.log.iter().filter(|r| **r == Request::Enable).count();
    d.tab();
    assert!(d.enabled() && enables(&d) == 1, "Tab into a field");
    d.tab();
    assert!(!d.enabled(), "Tab to a button");
    d.click("t");
    assert!(d.enabled(), "pointer");
    let at = d.log.len();
    d.app_focus("u");
    assert_eq!(
        &d.log[at..at + 3],
        &[Request::Disable, Request::Commit, Request::Enable],
        "a new field is disabled first"
    );
    d.access_focus("b");
    assert!(!d.enabled(), "assistive technology to a button");
    d.access_focus("t");
    assert!(d.enabled(), "assistive technology to a field");
    d.send(Event::Focus(false));
    assert!(!d.enabled(), "window focus lost");
    d.send(Event::Focus(true));
    assert!(d.enabled(), "window focus back");
    d.change(|f| f.fields[0].attrs.push(("readonly", String::new())));
    d.sync();
    assert!(!d.enabled(), "read-only");
    d.change(|f| f.fields[0].attrs.clear());
    d.sync();
    assert!(d.enabled());
    d.change(|f| f.fields[0].attrs.push(("disabled", String::new())));
    d.sync();
    assert!(!d.enabled(), "disabled");
    d.change(|f| f.fields[0].attrs.clear());
    d.app_focus("t");
    assert!(d.enabled());
    d.change(|f| f.fields[0].attrs.push(("style", "display: none".into())));
    d.sync();
    assert!(!d.enabled(), "hidden");
    d.change(|f| f.fields[0].attrs.clear());
    d.app_focus("t");
    assert!(d.enabled());
    d.change(|f| {
        f.fields.remove(0);
    });
    d.sync();
    assert!(!d.enabled(), "removed");
    d.app_focus("u");
    assert!(d.enabled());
    d.app_focus("p");
    assert!(!d.enabled(), "password");
    enable_pairs_hold(&d.log);
}

#[test]
fn surrounding_text_and_cursor_rectangle_match_the_field() {
    let mut rects = Vec::new();
    for scale in [1.0, 1.5, 2.0] {
        let mut d = D::new(vec![
            f("b", Kind::Button, ""),
            f("t", Kind::Text, "hello world"),
        ]);
        d.send(Event::Resized {
            width: 400.0,
            height: 300.0,
            scale,
        });
        d.app_focus("t");
        d.key(Key::Home, false, None);
        for _ in 0..5 {
            d.key(Key::Right, false, None);
        }
        let ti = d.rt.text_input().expect("enabled");
        assert_eq!(
            (ti.text.as_str(), ti.cursor, ti.anchor),
            ("hello world", 5, 5)
        );
        assert_eq!(ti.purpose, Purpose::Normal);
        let rect = ti.rect;
        assert_eq!(
            rect,
            CursorRect {
                x: (4.0 + 5.0 * ADVANCE) as i32,
                y: 20,
                width: 1,
                height: 20
            },
            "scale {scale}"
        );
        let hit = d.rt.view().hit_test(
            rect.x as f32 + 0.5,
            rect.y as f32 + rect.height as f32 / 2.0,
        );
        assert_eq!(hit, Some(d.node("t")));
        d.key(Key::Right, true, None);
        d.key(Key::Right, true, None);
        let ti = d.rt.text_input().expect("enabled");
        assert_eq!((ti.cursor, ti.anchor), (7, 5));
        assert_eq!(ti.rect.x, (4.0 + 7.0 * ADVANCE) as i32);
        let sent = surroundings(&d.log);
        assert_eq!(sent.last(), Some(&"hello world"));
        assert!(d.compose(Some(("ab", 2, 2)), None));
        let ti = d.rt.text_input().expect("enabled");
        assert_eq!(
            ti.rect.x,
            (4.0 + 5.0 * ADVANCE) as i32,
            "preedit replaces the selection and the rectangle marks its start"
        );
        assert_eq!(
            (ti.text.as_str(), ti.cursor, ti.anchor),
            ("hello world", 7, 5)
        );
        d.compose(None, None);
        d.key(Key::End, false, None);
        d.key(Key::Char('x'), false, Some("x"));
        d.key(Key::Char('y'), false, Some("y"));
        let ti = d.rt.text_input().expect("enabled");
        assert_eq!(ti.text, "hello worldxy");
        assert_eq!(
            ti.rect.x,
            4 + 100 - 1,
            "the rectangle follows the field's scroll to its right edge"
        );
        d.key(Key::Home, false, None);
        assert_eq!(d.rt.text_input().unwrap().rect.x, 4);
        rects.push(rect);
    }
    assert!(rects.windows(2).all(|w| w[0] == w[1]));

    let mut d = D::new(vec![f("t", Kind::Text, &"a".repeat(60))]);
    d.tab();
    d.key(Key::Home, false, None);
    for _ in 0..2 {
        d.key(Key::Right, false, None);
    }
    for _ in 0..38 {
        d.key(Key::Right, true, None);
    }
    assert!(d.compose(Some(("Mq", -1, -1)), None));
    let underline =
        d.rt.view()
            .frame()
            .unwrap()
            .display_list
            .items
            .iter()
            .find_map(|i| match i {
                Item::Fill { rect, .. } if rect.height == 1.0 && rect.width == 2.0 * ADVANCE => {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("underline");
    assert_eq!(
        d.rt.text_input().unwrap().rect.x,
        underline.x.floor() as i32,
        "with a hidden preedit cursor the rectangle stays where paint drew the preedit"
    );

    let mut fields = vec![f("t", Kind::Text, "")];
    fields[0].value = format!("a\0b{}", "\u{1F600}".repeat(2000));
    let mut d = D::new(fields);
    d.tab();
    let ti = d.rt.text_input().unwrap();
    assert!(ti.text.len() <= MAX_SURROUNDING);
    assert_eq!(ti.anchor, 0, "the anchor sits at the window's edge");
    assert!(ti.text.is_char_boundary(ti.cursor));
    d.key(Key::Home, false, None);
    let ti = d.rt.text_input().unwrap();
    assert_eq!(ti.cursor, 0);
    assert!(
        ti.text.starts_with("a b\u{1F600}"),
        "NUL is sent as a space"
    );
    assert!(ti.text.len() <= MAX_SURROUNDING && ti.text.len() > MAX_SURROUNDING - 4);
    for _ in 0..1000 {
        d.key(Key::Right, false, None);
    }
    let ti = d.rt.text_input().unwrap();
    assert!(ti.text.len() <= MAX_SURROUNDING);
    assert_eq!(&ti.text[ti.cursor - 4..ti.cursor], "\u{1F600}");
    for r in &d.log {
        if let Request::SurroundingText { text, .. } = r {
            assert!(text.len() <= MAX_SURROUNDING && !text.contains('\0'));
        }
    }
    for (kind, purpose) in [
        ("email", Purpose::Email),
        ("url", Purpose::Url),
        ("tel", Purpose::Phone),
        ("number", Purpose::Number),
        ("search", Purpose::Normal),
    ] {
        let mut fields = vec![f("t", Kind::Text, "")];
        fields[0].attrs.push(("type", kind.into()));
        let mut d = D::new(fields);
        d.tab();
        assert_eq!(d.rt.text_input().map(|t| t.purpose), Some(purpose));
    }
}

#[test]
fn typing_works_with_text_input_enabled_and_no_input_method() {
    let mut d = D::new(vec![f("t", Kind::Text, "")]);
    d.tab();
    assert!(d.enabled());
    for c in ["l", "a", "b"] {
        d.key(Key::Char('l'), false, Some(c));
    }
    d.key(Key::Backspace, false, None);
    assert_eq!(d.value("t"), "la");
    assert_eq!(surroundings(&d.log).last(), Some(&"la"));
    let mut idle = Session::new();
    assert!(
        idle.sync(d.rt.text_input()).is_empty(),
        "nothing before enter"
    );
}

#[test]
fn only_changes_from_outside_the_input_method_send_a_change_cause() {
    let mut d = D::new(vec![f("t", Kind::Text, "")]);
    d.tab();
    let at = d.log.len();
    assert!(d.compose(None, Some("ab")));
    let after_commit = d.log[at..].to_vec();
    assert!(
        after_commit.contains(&Request::SurroundingText {
            text: "ab".into(),
            cursor: 2,
            anchor: 2
        }),
        "{after_commit:?}"
    );
    assert!(!after_commit.contains(&Request::ChangeCauseOther));
    let at = d.log.len();
    d.key(Key::Left, false, None);
    assert!(d.log[at..].contains(&Request::ChangeCauseOther));
    let at = d.log.len();
    d.key(Key::Right, false, None);
    assert!(
        d.log[at..].contains(&Request::ChangeCauseOther),
        "returning to the state an earlier commit left is still an outside change"
    );
    d.change(|f| f.accept = false);
    let at = d.log.len();
    assert!(d.compose(None, Some("c")));
    assert_eq!(d.value("t"), "ab");
    assert!(
        d.log[at..].is_empty(),
        "a refused commit changes nothing to send"
    );
    d.change(|f| f.fields[0].value = "xyz".into());
    d.sync();
    assert!(
        d.log[at..].contains(&Request::ChangeCauseOther),
        "the app changed it"
    );
    d.change(|f| f.accept = true);
    d.sync();
    let at = d.log.len();
    d.ime.commit_string(Some("q".into()));
    let event = d.ime.done(d.ime.commits()).expect("current");
    d.deliver(Event::Ime(event));
    d.deliver(Event::Key(KeyEvent {
        key: Key::Char('w'),
        pressed: true,
        repeat: false,
        text: Some(Secret::from("w")),
        modifiers: Modifiers::default(),
    }));
    d.sync();
    let v = d.value("t");
    assert!(v.contains('q') && v.contains('w'), "{v}");
    assert!(
        d.log[at..].contains(&Request::ChangeCauseOther),
        "a key typed after a commit in the same batch is an outside change"
    );
}
