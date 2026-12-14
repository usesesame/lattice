use accesskit_consumer::{NodeRef, Tree, TreeChangeHandler as ChangeHandler};
use latticeui::accesskit::{self as ak, Role};
use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::layout::FixedAdvance;
use latticeui::platform::{
    AccessAction, AccessRequest, App, Event, Key, KeyEvent, MAX_ACCESS_VALUE, Modifiers,
    access_request,
};
use latticeui::raster::Canvas;
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::style::value::Rgba;
use latticeui::ui::{Context, El, Program, Runtime, el};

const CSS: &str = "
body { display: block; margin: 0 }
input { display: block; width: 200px; height: 20px; font-size: 16px }
button, a, label, p, h1, h2, li, span, div { display: block; height: 20px; font-size: 16px }
ul, section, form, nav, main, fieldset { display: block }
.box { display: block; width: 300px; height: 60px; overflow-y: auto }
.tall { display: block; height: 30px }
.ghost { visibility: hidden }
.seen { visibility: visible }
.none, [hidden] { display: none }
.pair { display: flex }
#wrap, #key-heading, #bare-heading { height: auto }
";

#[derive(Default)]
struct Page {
    layout: u8,
    secret: Secret,
    plain: String,
    clicks: Vec<String>,
    only_plain_input: usize,
    items: Vec<u32>,
    replace: bool,
    reveal: bool,
    hide_go: bool,
    ghost_go: bool,
}

#[derive(Clone)]
enum Msg {
    Click(String),
    Secret(Secret),
    Plain(String),
    Refresh,
}

const REFRESH: Key = Key::Other(99);

fn node_of(doc: &latticeui::dom::Document, generation: u64) -> Option<latticeui::dom::NodeId> {
    doc.descendants(doc.root())
        .into_iter()
        .find(|n| doc.handle(*n).is_some_and(|h| h.generation() == generation))
}

fn clicked(name: &str) -> Msg {
    Msg::Click(name.to_string())
}

impl Program for Page {
    type Msg = Msg;

    fn view(&self) -> El<Msg> {
        let body = match self.layout {
            0 => self.login(),
            1 => self.controls(),
            2 => self.hidden(),
            3 => self.list(),
            _ => self.naming(),
        };
        body.on_key(|e| (e.key == REFRESH).then_some(Msg::Refresh))
    }

    fn update(&mut self, msg: Msg, _: &mut Context<Self::Msg>) {
        match msg {
            Msg::Click(name) => self.clicks.push(name),
            Msg::Secret(s) if self.replace => {
                drop(s);
                self.secret = Secret::from("replaced");
            }
            Msg::Secret(s) => self.secret = s,
            Msg::Plain(p) if p.starts_with("only:") => self.only_plain_input += 1,
            Msg::Plain(p) => self.plain = p,
            Msg::Refresh => {}
        }
    }
}

impl Page {
    fn login(&self) -> El<Msg> {
        let kind = if self.reveal { "text" } else { "password" };
        el("body").child(
            el("form")
                .child(el("label").attr("for", "pw").text("Master password"))
                .child(
                    el("input")
                        .id("pw")
                        .attr("type", kind)
                        .attr("placeholder", "Password")
                        .secret_value(&self.secret)
                        .on_secret_input(Msg::Secret),
                )
                .child(
                    el("input")
                        .id("attr-pw")
                        .attr("type", "password")
                        .attr("value", "\u{1D400}\u{1D401}")
                        .attr("aria-label", "Old password"),
                )
                .child(
                    el("input")
                        .id("plain-only")
                        .attr("type", "password")
                        .attr("aria-label", "Plain handler")
                        .on_input(|v| Msg::Plain(format!("only:{v}"))),
                )
                .child(
                    el("button")
                        .id("echo")
                        .attr("aria-labelledby", "pw echo-text")
                        .attr("aria-describedby", "pw")
                        .child(el("span").id("echo-text").text("Unlock")),
                )
                .child(
                    el("label").id("wrap").text("Wrapped").child(
                        el("input")
                            .id("inner-pw")
                            .attr("type", "password")
                            .secret_value(&self.secret),
                    ),
                )
                .child(
                    el("button")
                        .id("wrap-echo")
                        .attr("aria-labelledby", "wrap")
                        .attr("aria-describedby", "wrap"),
                )
                .child(
                    el("h2").id("key-heading").text("Key").child(
                        el("input")
                            .attr("type", "password")
                            .attr("aria-label", "Heading key")
                            .secret_value(&self.secret),
                    ),
                )
                .child(
                    el("h2").id("bare-heading").text("Bare").child(
                        el("input")
                            .attr("type", "password")
                            .secret_value(&self.secret),
                    ),
                )
                .child(
                    el("input")
                        .id("search")
                        .attr("aria-label", "Search")
                        .attr("value", &self.plain)
                        .on_input(Msg::Plain),
                ),
        )
    }

    fn controls(&self) -> El<Msg> {
        el("body")
            .child(el("h1").text("Vault"))
            .child(
                el("button")
                    .id("go")
                    .attr_if("hidden", "", self.hide_go)
                    .class_if("ghost", self.ghost_go)
                    .text("Go")
                    .on_click(clicked("go")),
            )
            .child(
                el("button")
                    .id("muted")
                    .attr("aria-hidden", "true")
                    .text("Muted"),
            )
            .child(
                el("button")
                    .id("off")
                    .attr("disabled", "")
                    .text("Off")
                    .on_click(clicked("off")),
            )
            .child(
                el("fieldset")
                    .attr("disabled", "")
                    .child(
                        el("button")
                            .id("fenced")
                            .text("Fenced")
                            .on_click(clicked("fenced")),
                    )
                    .child(
                        el("input")
                            .id("fenced-input")
                            .attr("aria-label", "Fenced input")
                            .on_input(Msg::Plain),
                    ),
            )
            .child(
                el("input")
                    .id("ro")
                    .attr("readonly", "")
                    .attr("aria-label", "Read only")
                    .attr("value", "fixed")
                    .on_input(Msg::Plain),
            )
            .child(
                el("input")
                    .id("short")
                    .attr("maxlength", "4")
                    .attr("aria-label", "Short")
                    .attr("value", &self.plain)
                    .on_input(Msg::Plain),
            )
            .child(
                el("a")
                    .id("site")
                    .attr("href", "https://example.test")
                    .text("Example site"),
            )
            .child(
                el("input")
                    .id("agree")
                    .attr("type", "checkbox")
                    .attr("checked", "")
                    .attr("aria-label", "Agree"),
            )
            .child(el("div").id("loose").attr("tabindex", "0").text("Loose"))
            .child(el("button").id("blank"))
            .child(
                el("input")
                    .id("nameless")
                    .attr("value", "\u{1D402}nameless"),
            )
            .child(
                el("div")
                    .attr("role", "list")
                    .attr("aria-label", "Items")
                    .child(el("div").attr("role", "listitem").text("One")),
            )
    }

    fn hidden(&self) -> El<Msg> {
        el("body")
            .child(el("p").id("shown").text("Shown text"))
            .child(el("p").class("none").text("Display none"))
            .child(el("p").attr("hidden", "").text("Hidden attribute"))
            .child(el("p").attr("aria-hidden", "true").text("Aria hidden"))
            .child(
                el("input")
                    .attr("type", "hidden")
                    .attr("role", "button")
                    .attr("aria-label", "Hidden token")
                    .attr("value", "token"),
            )
            .child(
                el("div")
                    .class("ghost")
                    .child(el("p").text("Ghost text"))
                    .child(el("p").class("seen").text("Seen inside ghost")),
            )
            .child(el("button").class("none").id("gone-button").text("Gone"))
            .child(
                el("button")
                    .id("mixed")
                    .child(el("span").attr("aria-hidden", "true").text("Icon"))
                    .child(el("span").class("ghost").text("Ghostly"))
                    .child(el("span").class("none").attr("aria-label", "Nothing"))
                    .child(el("span").text("Lock")),
            )
    }

    fn list(&self) -> El<Msg> {
        el("body")
            .child(el("ul").id("items").children(self.items.iter().map(|i| {
                el("li").key(i).child(
                    el("button")
                        .id(&format!("item-{i}"))
                        .text(format!("Item {i}"))
                        .on_click(Msg::Click(format!("item-{i}"))),
                )
            })))
            .child(
                el("div")
                    .class("box")
                    .id("scroller")
                    .children((0..8).map(|i| {
                        el("button")
                            .class("tall")
                            .id(&format!("row-{i}"))
                            .text(format!("Row {i}"))
                    })),
            )
    }

    fn naming(&self) -> El<Msg> {
        el("body")
            .child(
                el("nav").attr("aria-label", "Primary").child(
                    el("button")
                        .id("icon")
                        .attr("aria-label", "Lock vault")
                        .child(el("span").attr("aria-hidden", "true").text("X")),
                ),
            )
            .child(el("h2").id("heading").text("Unlock"))
            .child(
                el("section")
                    .id("titled")
                    .attr("aria-labelledby", "heading")
                    .child(el("p").text("Body")),
            )
            .child(el("button").id("titled-button").attr("title", "From title"))
            .child(el("input").id("hinted").attr("placeholder", "Search items"))
            .child(
                el("button")
                    .id("row")
                    .child(el("div").text("NM"))
                    .child(
                        el("div")
                            .child(el("em").text("North"))
                            .child(el("em").text("wind")),
                    )
                    .child(
                        el("small")
                            .class("pair")
                            .child(el("em").text("site.example"))
                            .child(el("em").text("Work")),
                    ),
            )
    }
}

struct Quiet;

impl ChangeHandler for Quiet {
    fn node_added(&mut self, _: &NodeRef) {}
    fn node_updated(&mut self, _: &NodeRef, _: &NodeRef) {}
    fn focus_moved(&mut self, _: Option<&NodeRef>, _: Option<&NodeRef>) {}
    fn node_removed(&mut self, _: &NodeRef) {}
}

#[derive(Debug, Clone)]
struct Info {
    id: u64,
    role: Role,
    label: Option<String>,
    value: Option<String>,
    text: Option<String>,
    description: Option<String>,
    placeholder: Option<String>,
    bounds: Option<ak::Rect>,
    focused: bool,
    disabled: bool,
    toggled: Option<ak::Toggled>,
    actions: Vec<ak::Action>,
}

struct At {
    rt: Runtime<Page, FixedAdvance>,
    canvas: Canvas,
    tree: Option<Tree>,
    updates: Vec<ak::TreeUpdate>,
}

fn stylist() -> Stylist {
    let mut s = Stylist::new(MediaEnv {
        width: 400.0,
        height: 900.0,
        ..MediaEnv::default()
    });
    s.add_stylesheet(Stylesheet::parse(CSS));
    s
}

impl At {
    fn new(page: Page) -> At {
        let mut at = At {
            rt: Runtime::new(page, stylist(), FixedAdvance),
            canvas: Canvas::new(400, 900, 1.0, Rgba::WHITE),
            tree: None,
            updates: Vec::new(),
        };
        at.sync();
        at
    }

    fn sync(&mut self) -> ak::TreeUpdate {
        self.rt.draw(&mut self.canvas);
        let full = self.tree.is_none();
        let update = self.rt.accessibility("Test window", full);
        self.updates.push(update.clone());
        match &mut self.tree {
            None => self.tree = Some(Tree::new(update.clone(), true)),
            Some(t) => t.update_and_process_changes(update.clone(), &mut Quiet),
        }
        update
    }

    fn event(&mut self, e: Event) {
        self.rt.event(&e);
        self.sync();
    }

    fn key(&mut self, key: Key, text: Option<&str>) {
        self.event(Event::Key(KeyEvent {
            key,
            pressed: true,
            repeat: false,
            text: text.map(Secret::from),
            modifiers: Modifiers::default(),
        }));
    }

    fn act(&mut self, target: u64, action: AccessAction) {
        self.event(Event::Access(AccessRequest { target, action }));
    }

    fn id_of(&self, dom_id: &str) -> u64 {
        let doc = &self.rt.view().doc;
        let n = doc
            .descendants(doc.root())
            .into_iter()
            .find(|n| doc.element(*n).and_then(|e| e.id.as_deref()) == Some(dom_id))
            .unwrap_or_else(|| panic!("no element {dom_id}"));
        doc.handle(n).expect("live").generation()
    }

    fn infos(&self) -> Vec<Info> {
        let state = self.tree.as_ref().expect("tree").state();
        let mut out = Vec::new();
        let mut stack = vec![state.root()];
        while let Some(n) = stack.pop() {
            let data = n.data();
            let actions = [
                ak::Action::Click,
                ak::Action::Focus,
                ak::Action::SetValue,
                ak::Action::SetTextSelection,
            ]
            .into_iter()
            .filter(|a| data.supports_action(*a))
            .collect();
            out.push(Info {
                id: n.locate().0.0,
                role: n.role(),
                label: n.label(),
                value: n.value(),
                text: n.supports_text_ranges().then(|| n.document_range().text()),
                description: n.description(),
                placeholder: data.placeholder().map(str::to_string),
                bounds: n.bounding_box(),
                focused: n.is_focused_in_tree(),
                disabled: data.is_disabled(),
                toggled: data.toggled(),
                actions,
            });
            stack.extend(n.children().rev());
        }
        out
    }

    fn info(&self, dom_id: &str) -> Info {
        let id = self.id_of(dom_id);
        self.infos()
            .into_iter()
            .find(|i| i.id == id)
            .unwrap_or_else(|| panic!("{dom_id} is not in the tree"))
    }

    fn has(&self, id: u64) -> bool {
        self.infos().iter().any(|i| i.id == id)
    }

    fn strings(&self) -> String {
        let mut all = String::new();
        for i in self.infos() {
            for s in [&i.label, &i.value, &i.text, &i.description, &i.placeholder]
                .into_iter()
                .flatten()
            {
                all.push_str(s);
                all.push('\n');
            }
        }
        for u in &self.updates {
            all.push_str(&format!("{u:?}"));
        }
        all
    }
}

fn holds_marker(text: &str) -> bool {
    text.chars()
        .any(|c| ('\u{1D400}'..='\u{1D433}').contains(&c))
}

fn markers(from: u32, n: u32) -> String {
    (from..from + n)
        .map(|i| char::from_u32(0x1D400 + i % 26).expect("letter"))
        .collect()
}

fn set_value(at: &mut At, dom_id: &str, text: &str) {
    let target = at.id_of(dom_id);
    at.act(target, AccessAction::SetValue(Secret::from(text)));
}

#[test]
fn a_password_never_reaches_the_tree() {
    let mut at = At::new(Page::default());
    let pw = at.id_of("pw");
    at.act(pw, AccessAction::Focus);
    for c in markers(0, 6).chars() {
        at.key(Key::Char('x'), Some(&c.to_string()));
    }
    at.key(Key::Backspace, None);
    at.event(Event::Pasted(Secret::from(markers(6, 3).as_str())));
    set_value(&mut at, "pw", &markers(9, 7));
    assert_eq!(at.rt.program.secret.expose(), markers(9, 7));
    at.rt.program.replace = true;
    set_value(&mut at, "pw", &markers(2, 4));
    assert_eq!(at.rt.program.secret.expose(), "replaced");
    at.rt.program.replace = false;
    set_value(&mut at, "pw", &format!("{}e\u{301}", markers(1, 3)));
    let field = at.info("pw");
    assert_eq!(field.role, Role::PasswordInput);
    assert_eq!(field.label.as_deref(), Some("Master password"));
    assert_eq!(
        field.text.as_deref(),
        Some("\u{2022}\u{2022}\u{2022}\u{2022}")
    );
    assert_eq!(
        field.value.as_deref(),
        Some("\u{2022}\u{2022}\u{2022}\u{2022}")
    );
    assert_eq!(field.placeholder.as_deref(), Some("Password"));
    let echo = at.info("echo");
    assert_eq!(echo.label.as_deref(), Some("Unlock"));
    assert_eq!(echo.description, None);
    assert_eq!(at.info("attr-pw").role, Role::PasswordInput);
    assert_eq!(at.info("attr-pw").text.as_deref(), Some("\u{2022}\u{2022}"));
    assert_eq!(at.info("inner-pw").label.as_deref(), Some("Wrapped"));
    let wrap_echo = at.info("wrap-echo");
    assert_eq!(wrap_echo.label.as_deref(), Some("Wrapped"));
    assert_eq!(wrap_echo.description.as_deref(), Some("Wrapped"));
    assert_eq!(
        at.info("key-heading").label.as_deref(),
        Some("Key Heading key")
    );
    assert_eq!(at.info("bare-heading").label.as_deref(), Some("Bare"));
    at.key(Key::Left, None);
    let pw_selection = at
        .updates
        .iter()
        .rev()
        .flat_map(|u| u.nodes.iter())
        .find(|(id, _)| id.0 == pw)
        .and_then(|(_, n)| n.text_selection().copied())
        .expect("selection");
    assert_eq!(pw_selection.focus.character_index, 3);
    assert_eq!(pw_selection.anchor.character_index, 3);
    at.rt.program.reveal = true;
    at.sync();
    let revealed = at.info("pw");
    assert_eq!(revealed.role, Role::PasswordInput);
    assert_eq!(
        revealed.text.as_deref(),
        Some("\u{2022}\u{2022}\u{2022}\u{2022}")
    );
    assert!(!holds_marker(&at.strings()), "a password reached the tree");
    for w in at.rt.view().accessibility_warnings() {
        assert!(!holds_marker(w));
    }
}

#[test]
fn a_set_value_reaches_a_password_app_only_as_a_secret() {
    let mut at = At::new(Page::default());
    set_value(&mut at, "plain-only", "abc");
    assert_eq!(at.rt.program.only_plain_input, 0);
    set_value(&mut at, "pw", "abc");
    assert_eq!(at.rt.program.secret.expose(), "abc");
    set_value(&mut at, "search", "find me");
    assert_eq!(at.rt.program.plain, "find me");
    let search = at.info("search");
    assert_eq!(search.role, Role::TextInput);
    assert_eq!(search.text.as_deref(), Some("find me"));
    set_value(&mut at, "pw", "");
    assert!(at.rt.program.secret.is_empty());
}

#[test]
fn focusable_controls_without_a_role_or_name_are_reported() {
    let mut page = Page {
        layout: 1,
        ..Page::default()
    };
    page.plain = String::new();
    let at = At::new(page);
    let warnings = at.rt.view().accessibility_warnings().to_vec();
    let has = |needle: &str| warnings.iter().any(|w| w.contains(needle));
    assert!(
        has("<div id=\"loose\"> has no accessible role"),
        "{warnings:?}"
    );
    assert!(
        has("<button id=\"blank\"> has no accessible name"),
        "{warnings:?}"
    );
    assert!(
        has("<input id=\"nameless\"> has no accessible name"),
        "{warnings:?}"
    );
    assert_eq!(warnings.len(), 3, "{warnings:?}");
    assert!(
        warnings
            .iter()
            .all(|w| !holds_marker(w) && !w.contains("nameless\u{1D402}"))
    );
    let named = At::new(Page {
        layout: 4,
        ..Page::default()
    });
    assert!(
        named.rt.view().accessibility_warnings().is_empty(),
        "{:?}",
        named.rt.view().accessibility_warnings()
    );
}

#[test]
fn roles_names_and_states_follow_the_markup() {
    let at = At::new(Page {
        layout: 1,
        ..Page::default()
    });
    let infos = at.infos();
    assert_eq!(infos[0].role, Role::Window);
    assert_eq!(infos[0].label.as_deref(), Some("Test window"));
    let heading = infos
        .iter()
        .find(|i| i.role == Role::Heading)
        .expect("heading");
    assert_eq!(heading.label.as_deref(), Some("Vault"));
    let go = at.info("go");
    assert_eq!((go.role, go.label.as_deref()), (Role::Button, Some("Go")));
    assert!(go.actions.contains(&ak::Action::Click) && go.actions.contains(&ak::Action::Focus));
    let off = at.info("off");
    assert!(off.disabled && !off.actions.contains(&ak::Action::Click));
    assert!(at.info("fenced").disabled);
    let link = at.info("site");
    assert_eq!(
        (link.role, link.label.as_deref()),
        (Role::Link, Some("Example site"))
    );
    let agree = at.info("agree");
    assert_eq!(agree.role, Role::CheckBox);
    assert_eq!(agree.toggled, Some(ak::Toggled::True));
    let ro = at.info("ro");
    assert!(ro.actions.contains(&ak::Action::SetTextSelection));
    assert!(!ro.actions.contains(&ak::Action::SetValue));
    let list = infos.iter().find(|i| i.role == Role::List).expect("list");
    assert_eq!(list.label.as_deref(), Some("Items"));
    assert!(infos.iter().any(|i| i.role == Role::ListItem));
    let names = At::new(Page {
        layout: 4,
        ..Page::default()
    });
    assert_eq!(names.info("icon").label.as_deref(), Some("Lock vault"));
    assert_eq!(names.info("titled").role, Role::Region);
    assert_eq!(names.info("titled").label.as_deref(), Some("Unlock"));
    assert_eq!(
        names.info("titled-button").label.as_deref(),
        Some("From title")
    );
    assert_eq!(names.info("titled-button").description, None);
    assert_eq!(names.info("hinted").label.as_deref(), Some("Search items"));
    assert_eq!(
        names.info("row").label.as_deref(),
        Some("NM Northwind site.example Work")
    );
    let nav = names
        .infos()
        .into_iter()
        .find(|i| i.role == Role::Navigation)
        .expect("nav");
    assert_eq!(nav.label.as_deref(), Some("Primary"));
    assert!(!names.strings().contains("\"X\""));
}

#[test]
fn disabled_read_only_stale_and_unknown_requests_change_nothing() {
    let mut at = At::new(Page {
        layout: 1,
        ..Page::default()
    });
    let before = at.rt.view().doc.revision();
    for id in ["off", "fenced"] {
        let t = at.id_of(id);
        at.act(t, AccessAction::Click);
        at.act(t, AccessAction::Focus);
    }
    set_value(&mut at, "fenced-input", "typed");
    set_value(&mut at, "ro", "typed");
    assert!(at.rt.program.clicks.is_empty());
    assert!(at.rt.program.plain.is_empty());
    assert_eq!(at.rt.view().focused(), None);
    assert_eq!(at.rt.view().doc.revision(), before);
    let short = at.id_of("short");
    let run = short | (1 << 63);
    at.act(
        short,
        AccessAction::SetSelection {
            anchor: (run, 0),
            focus: (run, 0),
        },
    );
    set_value(&mut at, "short", "abcdefgh");
    assert_eq!(at.rt.program.plain, "abcd");
    let selection = |at: &At| {
        let v = at.rt.view();
        let n = node_of(&v.doc, short).expect("live");
        v.field(n).map(|f| (f.anchor, f.caret))
    };
    let kept = selection(&at);
    for (anchor, focus) in [
        ((run, 5), (run, 0)),
        ((run, 0), (short, 1)),
        ((run + 1, 0), (run, 1)),
        ((run, usize::MAX), (run, 0)),
    ] {
        at.act(short, AccessAction::SetSelection { anchor, focus });
        assert_eq!(selection(&at), kept);
    }
    at.act(
        short,
        AccessAction::SetSelection {
            anchor: (run, 1),
            focus: (run, 3),
        },
    );
    assert_eq!(selection(&at), Some((1, 3)));
    let oversized = "a".repeat(MAX_ACCESS_VALUE + 1);
    set_value(&mut at, "short", &oversized);
    assert_eq!(at.rt.program.plain, "abcd");
    let go = at.id_of("go");
    for target in [0, 1 << 40, u64::MAX, run] {
        at.act(target, AccessAction::Click);
    }
    assert!(at.rt.program.clicks.is_empty());
    at.act(go, AccessAction::Focus);
    let go_node = node_of(&at.rt.view().doc, go);
    assert_eq!(at.rt.view().focused(), go_node);
    at.act(run, AccessAction::Focus);
    assert_eq!(at.rt.view().focused(), go_node);
    let heading = at
        .infos()
        .into_iter()
        .find(|i| i.role == Role::Heading)
        .expect("heading")
        .id;
    at.act(heading, AccessAction::Focus);
    assert_eq!(at.rt.view().focused(), go_node);
    at.act(go, AccessAction::Click);
    assert_eq!(at.rt.program.clicks, ["go"]);
    for id in at.infos().into_iter().map(|i| i.id) {
        for action in [
            AccessAction::Click,
            AccessAction::Focus,
            AccessAction::ScrollIntoView,
            AccessAction::SetValue(Secret::from("z")),
            AccessAction::SetSelection {
                anchor: (id, 9),
                focus: (id, 0),
            },
        ] {
            at.act(id, action);
        }
    }
}

#[test]
fn a_target_hidden_since_the_last_update_refuses_actions() {
    for ghost in [false, true] {
        hidden_target_refuses_actions(ghost);
    }
}

fn hidden_target_refuses_actions(ghost: bool) {
    let mut at = At::new(Page {
        layout: 1,
        ..Page::default()
    });
    let go = at.id_of("go");
    at.rt.program.hide_go = !ghost;
    at.rt.program.ghost_go = ghost;
    at.rt.event(&Event::Key(KeyEvent {
        key: REFRESH,
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Modifiers::default(),
    }));
    at.rt.draw(&mut at.canvas);
    for action in [AccessAction::Click, AccessAction::Focus] {
        at.rt
            .event(&Event::Access(AccessRequest { target: go, action }));
    }
    assert!(at.rt.program.clicks.is_empty());
    assert_eq!(at.rt.view().focused(), None);
    at.sync();
    assert!(!at.has(go));
}

#[test]
fn removed_and_reused_ids_are_ignored() {
    let mut at = At::new(Page {
        layout: 3,
        items: vec![1, 2, 3],
        ..Page::default()
    });
    let two = at.id_of("item-2");
    let two_label = at
        .infos()
        .into_iter()
        .find(|i| i.label.as_deref() == Some("Item 2"))
        .expect("item 2");
    assert_eq!(two_label.id, two);
    at.rt.program.items = vec![1, 3, 4];
    at.key(REFRESH, None);
    assert!(!at.has(two), "a removed subtree left its nodes");
    assert!(
        at.infos()
            .iter()
            .all(|i| i.label.as_deref() != Some("Item 2"))
    );
    at.act(two, AccessAction::Click);
    assert!(at.rt.program.clicks.is_empty());
    let four = at.id_of("item-4");
    assert_ne!(four, two);
    at.act(four, AccessAction::Click);
    assert_eq!(at.rt.program.clicks, ["item-4"]);
}

#[test]
fn hidden_content_is_left_out() {
    let at = At::new(Page {
        layout: 2,
        ..Page::default()
    });
    let all = at.strings();
    assert!(all.contains("Shown text"));
    assert!(all.contains("Seen inside ghost"));
    for gone in [
        "Display none",
        "Hidden attribute",
        "Aria hidden",
        "token",
        "Ghost text",
        "Gone",
    ] {
        assert!(!all.contains(gone), "{gone} reached the tree");
    }
    let gone_button = at.id_of("gone-button");
    assert!(!at.has(gone_button));
    assert_eq!(at.info("mixed").label.as_deref(), Some("Lock"));
}

#[test]
fn bounds_match_hit_regions_at_each_scale() {
    for (layout, scale) in [0, 1, 3]
        .into_iter()
        .flat_map(|l| [1.0f32, 1.5, 2.0].map(|s| (l, s)))
    {
        let mut at = At::new(Page {
            layout,
            items: vec![1, 2],
            ..Page::default()
        });
        at.event(Event::Resized {
            width: 400.0,
            height: 900.0,
            scale,
        });
        let infos = at.infos();
        let doc = &at.rt.view().doc;
        let mut checked = 0;
        let mut kinds = std::collections::HashSet::new();
        for info in &infos {
            if info.role == Role::Window {
                continue;
            }
            let b = info.bounds.expect("bounds");
            let Some(n) = node_of(doc, info.id) else {
                assert_eq!(info.role, Role::TextRun, "{info:?}");
                continue;
            };
            let n = if doc.text(n).is_some() {
                doc.parent(n).expect("text parent")
            } else {
                n
            };
            let row7 = std::iter::once(n)
                .chain(doc.ancestors(n))
                .any(|a| doc.element(a).and_then(|e| e.id.as_deref()) == Some("row-7"));
            if row7 {
                assert!(
                    b.width() < 0.5 || b.height() < 0.5,
                    "a row scrolled out of view has bounds {b:?}"
                );
                continue;
            }
            if b.width() < 0.5 || b.height() < 0.5 {
                continue;
            }
            let (x, y) = (
                ((b.x0 + b.x1) / 2.0 / scale as f64) as f32,
                ((b.y0 + b.y1) / 2.0 / scale as f64) as f32,
            );
            let hit = at.rt.view().hit_test(x, y).expect("hit");
            let inside = hit == n || doc.ancestors(hit).any(|a| a == n);
            assert!(
                inside,
                "layout {layout} scale {scale}: centre of {:?} hit {hit}",
                info.label
            );
            checked += 1;
            kinds.insert(format!("{:?}", info.role));
        }
        assert!(checked >= 4, "layout {layout} scale {scale}: {checked}");
        assert!(kinds.len() >= 3, "layout {layout} scale {scale}: {kinds:?}");
    }
}

#[test]
fn focus_value_and_selection_changes_are_sent_and_quiet_frames_send_nothing() {
    let mut at = At::new(Page {
        layout: 1,
        ..Page::default()
    });
    let empty = at.sync();
    assert!(empty.nodes.is_empty());
    at.key(Key::Tab, None);
    let go = at.id_of("go");
    assert!(at.info("go").focused);
    assert_eq!(at.updates.last().map(|u| u.focus.0), Some(go));
    let short = at.id_of("short");
    at.act(short, AccessAction::Focus);
    assert!(at.info("short").focused);
    at.key(Key::Char('q'), Some("q"));
    let changed = at.updates.last().expect("update");
    assert!(
        changed
            .nodes
            .iter()
            .any(|(id, _)| id.0 == short | (1 << 63))
    );
    assert_eq!(at.info("short").text.as_deref(), Some("q"));
    at.key(Key::Left, None);
    let moved = at.updates.last().expect("update");
    assert!(moved.nodes.iter().any(|(id, _)| id.0 == short));
    let quiet = at.sync();
    assert!(quiet.nodes.is_empty());
    assert_eq!(quiet.focus.0, short);
    let muted = node_of(&at.rt.view().doc, at.id_of("muted"));
    assert!(at.rt.view_mut().focus(muted, false));
    let hidden_focus = at.sync();
    assert_eq!(hidden_focus.focus.0, 0);
    let renamed = at.rt.accessibility("Renamed window", false);
    let root = renamed
        .nodes
        .iter()
        .find(|(id, _)| id.0 == 0)
        .expect("root");
    assert_eq!(root.1.label(), Some("Renamed window"));
}

#[test]
fn every_update_in_a_changing_session_applies() {
    let mut at = At::new(Page {
        layout: 3,
        items: vec![1, 2, 3, 4],
        ..Page::default()
    });
    for round in 0..40u32 {
        let items: Vec<u32> = (0..(round % 7)).map(|i| (i * 7 + round) % 11).collect();
        let mut seen = std::collections::HashSet::new();
        at.rt.program.items = items.into_iter().filter(|i| seen.insert(*i)).collect();
        at.rt.program.layout = if round % 9 == 8 { 2 } else { 3 };
        at.key(REFRESH, None);
        if let Some(first) = at.infos().into_iter().find(|i| i.role == Role::Button) {
            at.act(first.id, AccessAction::Click);
        }
        at.key(Key::Tab, None);
        let doc = &at.rt.view().doc;
        for info in at.infos() {
            if info.id & (1 << 63) != 0 || info.id == 0 {
                continue;
            }
            assert!(node_of(doc, info.id).is_some(), "stale node {info:?}");
        }
    }
}

#[test]
fn requests_print_no_values_and_large_values_never_convert() {
    let secret = markers(0, 5);
    let request = AccessRequest {
        target: 4,
        action: AccessAction::SetValue(Secret::from(secret.as_str())),
    };
    let printed = format!("{request:?} {:?}", Event::Access(request.clone()));
    assert!(!holds_marker(&printed), "{printed}");
    let make = |text: String| ak::ActionRequest {
        action: ak::Action::SetValue,
        target_tree: ak::TreeId::ROOT,
        target_node: ak::NodeId(4),
        data: Some(ak::ActionData::Value(text.into())),
    };
    assert!(access_request(make("a".repeat(MAX_ACCESS_VALUE + 1))).is_none());
    assert!(access_request(make("a".repeat(MAX_ACCESS_VALUE))).is_some());
    assert!(
        access_request(ak::ActionRequest {
            action: ak::Action::Click,
            target_tree: ak::TreeId(ak::Uuid::from_u128(7)),
            target_node: ak::NodeId(4),
            data: None,
        })
        .is_none()
    );
    assert!(
        access_request(ak::ActionRequest {
            action: ak::Action::Focus,
            target_tree: ak::TreeId::ROOT,
            target_node: ak::NodeId(4),
            data: Some(ak::ActionData::Value("x".into())),
        })
        .is_none()
    );
    let selection = ak::ActionData::SetTextSelection(ak::TextSelection {
        anchor: ak::TextPosition {
            node: ak::NodeId(5),
            character_index: 0,
        },
        focus: ak::TextPosition {
            node: ak::NodeId(5),
            character_index: 1,
        },
    });
    let select = |action, target_tree| ak::ActionRequest {
        action,
        target_tree,
        target_node: ak::NodeId(4),
        data: Some(selection.clone()),
    };
    assert!(access_request(select(ak::Action::SetTextSelection, ak::TreeId::ROOT)).is_some());
    assert!(access_request(select(ak::Action::Click, ak::TreeId::ROOT)).is_none());
    assert!(
        access_request(select(
            ak::Action::SetTextSelection,
            ak::TreeId(ak::Uuid::from_u128(7))
        ))
        .is_none()
    );
}
