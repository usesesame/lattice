use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    layout::FixedAdvance,
    platform::*,
    style::cascade::Stylist,
    ui::*,
    view::Action,
};
#[derive(Clone)]
enum Msg {
    Open,
    Close,
    Behind,
    Notes(String),
    Remove,
    Steal,
    Menu,
    Hide,
}
#[derive(Default)]
struct Model {
    open: bool,
    removed: bool,
    behind: usize,
    notes: String,
    menu: bool,
}
impl Program for Model {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        let mut root = el("main").on_key(|_| Some(Msg::Behind)).child(
            el("button")
                .id("fallback")
                .on_click(Msg::Behind)
                .text("Outside"),
        );
        if !self.removed {
            root = root.child(el("button").id("open").on_click(Msg::Open).text("Open"));
        }
        if self.open {
            root = root.child(
                el("section")
                    .key("dialog")
                    .modal("title", "notes", "fallback", Msg::Close)
                    .child(el("h2").id("title").text("Long translated name مثال"))
                    .child(el("button").id("folder").on_click(Msg::Menu).text("Folder"))
                    .child(
                        el("textarea")
                            .id("notes")
                            .attr("aria-label", "Notes")
                            .attr("aria-invalid", "true")
                            .attr("aria-describedby", "error")
                            .attr("value", &self.notes)
                            .on_input(Msg::Notes),
                    )
                    .child(el("p").id("error").text("Enter a note"))
                    .children(self.menu.then(|| {
                        el("div")
                            .overlay(Anchor::Element("folder".into()), Msg::Hide)
                            .child(el("button").id("one").text("One"))
                    })),
            );
        }
        root
    }
    fn update(&mut self, msg: Msg, cx: &mut Context<Msg>) {
        match msg {
            Msg::Open => self.open = true,
            Msg::Close => self.open = false,
            Msg::Behind => self.behind += 1,
            Msg::Notes(s) => self.notes = s,
            Msg::Remove => self.removed = true,
            Msg::Steal => cx.focus("fallback"),
            Msg::Menu => {
                self.menu = true;
                cx.focus("one")
            }
            Msg::Hide => self.menu = false,
        }
    }
}
type Rt = Runtime<Model, FixedAdvance>;
fn id(rt: &Rt, name: &str) -> usize {
    let d = &rt.view().doc;
    d.descendants(d.root())
        .into_iter()
        .find(|&n| d.element(n).is_some_and(|e| e.id.as_deref() == Some(name)))
        .unwrap()
}
fn key(rt: &mut Rt, key: Key, shift: bool) {
    rt.dispatch(&Event::Key(KeyEvent {
        key,
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Modifiers {
            shift,
            ..Default::default()
        },
    }));
    rt.view_mut().update().unwrap();
}
fn setup() -> Rt {
    let mut css = Stylist::new(MediaEnv {
        width: 320.,
        height: 220.,
        ..Default::default()
    });
    css.add_stylesheet(Stylesheet::parse("main{height:220px;overflow:auto}button,textarea{display:block;width:120px;height:40px} section{position:fixed;top:2px;left:150px;height:160px;width:160px;overflow:auto}h2,p{height:36px;margin:0}div{width:120px}"));
    let mut rt = Runtime::new(Model::default(), css, FixedAdvance);
    rt.view_mut().update().unwrap();
    let open = id(&rt, "open");
    rt.view_mut().focus(Some(open), true);
    rt.accessibility("Journal", true);
    key(&mut rt, Key::Enter, false);
    rt
}
#[test]
fn trap_access_and_restore() {
    let mut rt = setup();
    let notes = id(&rt, "notes");
    let behind = id(&rt, "fallback");
    assert_eq!(rt.view().focused(), Some(notes));
    let token = rt.view().doc.handle(behind).unwrap().generation();
    for action in [
        AccessAction::Click,
        AccessAction::Focus,
        AccessAction::ScrollIntoView,
    ] {
        rt.dispatch(&Event::Access(AccessRequest {
            target: token,
            action,
        }));
    }
    rt.apply(vec![Action::Click(behind)]);
    rt.sender().send(Msg::Steal).unwrap();
    rt.advance(std::time::Duration::ZERO);
    assert!(!rt.view_mut().focus(Some(behind), true));
    assert_eq!(rt.view().focused(), Some(notes));
    let tree = rt.accessibility("Journal", true);
    assert!(!tree.nodes.iter().any(|(k, _)| k.0 == token));
    assert!(
        tree.nodes
            .iter()
            .any(|(_, n)| n.is_modal() && n.label().is_some())
    );
    assert!(
        tree.nodes
            .iter()
            .any(|(_, n)| n.invalid().is_some() && n.description() == Some("Enter a note"))
    );
    key(&mut rt, Key::Enter, false);
    assert_eq!(rt.program.notes, "\n");
    key(&mut rt, Key::Tab, false);
    assert_eq!(rt.view().focused(), Some(id(&rt, "folder")));
    key(&mut rt, Key::Tab, true);
    assert_eq!(rt.view().focused(), Some(notes));
    key(&mut rt, Key::Escape, false);
    assert_eq!(rt.view().focused(), Some(id(&rt, "open")));
    assert_eq!(rt.program.behind, 0);
}
#[test]
fn menu_before_dialog_and_removed_invoker() {
    let mut rt = setup();
    key(&mut rt, Key::Tab, true);
    key(&mut rt, Key::Enter, false);
    assert!(rt.program.menu);
    key(&mut rt, Key::Escape, false);
    assert!(!rt.program.menu && rt.program.open);
    rt.sender().send(Msg::Remove).unwrap();
    rt.advance(std::time::Duration::ZERO);
    for event in [
        Event::Focus(false),
        Event::Focus(true),
        Event::Resized {
            width: 320.,
            height: 200.,
            scale: 1.25,
        },
        Event::PointerMoved { x: 20., y: 10. },
        Event::Scroll { dx: 0., dy: 120. },
        Event::PointerButton {
            button: Button::Left,
            pressed: true,
        },
        Event::PointerButton {
            button: Button::Left,
            pressed: false,
        },
        Event::TouchDown {
            id: 1,
            x: 20.,
            y: 10.,
        },
        Event::TouchUp { id: 1 },
    ] {
        rt.dispatch(&event);
    }
    assert_eq!(rt.program.behind, 0);
    assert!(rt.program.open);
    rt.dispatch(&Event::CloseRequested);
    rt.view_mut().update().unwrap();
    assert!(!rt.program.open);
    assert_eq!(rt.view().focused(), Some(id(&rt, "fallback")));
}

#[test]
fn multiline_preserves_newlines_selection_and_caret_at_fractional_scale() {
    let mut rt = setup();
    let notes = id(&rt, "notes");
    let target = rt.view().doc.handle(notes).unwrap().generation();
    rt.accessibility("Journal", true);
    rt.dispatch(&Event::Access(AccessRequest {
        target,
        action: AccessAction::SetValue("ab\r\nאב\ncd".into()),
    }));
    rt.view_mut().update().unwrap();
    assert_eq!(rt.program.notes, "ab\nאב\ncd");
    key(&mut rt, Key::Up, false);
    key(&mut rt, Key::Home, false);
    key(&mut rt, Key::End, true);
    let (a, b) = rt.view().field(notes).unwrap().selection();
    assert_eq!(&rt.program.notes[a..b], "אב");
    key(&mut rt, Key::Enter, false);
    assert_eq!(rt.program.notes, "ab\n\n\ncd");
    rt.text_input().unwrap();
    rt.dispatch(&Event::Ime(ime::ImeEvent::Done {
        preedit: Some(ime::Preedit {
            text: "é".into(),
            cursor: Some((1, usize::MAX)),
        }),
        commit: None,
        delete: (0, 0),
    }));
    rt.view_mut().update().unwrap();
    assert!(rt.text_input().unwrap().text.contains('\n'));
}
