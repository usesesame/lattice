use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    layout::FixedAdvance,
    platform::*,
    style::cascade::Stylist,
    ui::*,
    view::Action,
};
#[derive(Clone, Copy)]
enum Msg {
    Open,
    Ask,
    Back,
    Close,
    Remove,
    Steal,
    Hide,
}
#[derive(Default)]
struct Layers {
    open: bool,
    ask: bool,
    removed: bool,
    attempts: usize,
}
impl Program for Layers {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        let mut root = el("main").child(el("button").id("open").on_click(Msg::Open).text("Open"));
        if self.open {
            root = root.child(
                el("section")
                    .key("parent")
                    .modal("parent", "name", "open", Msg::Close)
                    .child(el("h2").id("parent").text("Edit journal"))
                    .child(el("input").id("name").attr("value", "Journal"))
                    .children((!self.removed).then(|| {
                        el("button")
                            .key("ask")
                            .id("ask")
                            .on_click(Msg::Ask)
                            .text("Continue")
                    }))
                    .child(
                        el("button")
                            .key("fallback")
                            .id("fallback")
                            .on_click(Msg::Hide)
                            .text("Cancel"),
                    ),
            );
        }
        if self.ask {
            root = root.child(
                el("section")
                    .key("child")
                    .modal("child", "keep", "fallback", Msg::Back)
                    .child(el("h2").id("child").text("Confirm"))
                    .child(el("button").id("keep").on_click(Msg::Back).text("Keep"))
                    .child(
                        el("button")
                            .id("close")
                            .on_click(Msg::Close)
                            .text("Discard"),
                    ),
            );
        }
        root
    }
    fn update(&mut self, m: Msg, cx: &mut Context<Msg>) {
        match m {
            Msg::Open => self.open = true,
            Msg::Ask => self.ask = true,
            Msg::Back => self.ask = false,
            Msg::Close => {
                self.ask = false;
                self.open = false
            }
            Msg::Remove => self.removed = true,
            Msg::Steal => cx.focus("name"),
            Msg::Hide => self.attempts += 1,
        }
    }
}
type Rt = Runtime<Layers, FixedAdvance>;
fn id(rt: &Rt, name: &str) -> usize {
    let d = &rt.view().doc;
    d.descendants(d.root())
        .into_iter()
        .find(|&n| d.element(n).is_some_and(|e| e.id.as_deref() == Some(name)))
        .unwrap()
}
fn key(rt: &mut Rt, key: Key) {
    rt.dispatch(&Event::Key(KeyEvent {
        key,
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Default::default(),
    }));
    rt.view_mut().update().unwrap();
}
fn setup() -> Rt {
    let mut css = Stylist::new(MediaEnv {
        width: 390.,
        height: 600.,
        ..Default::default()
    });
    css.add_stylesheet(Stylesheet::parse(
        "section{position:fixed;inset:12px}button,input{display:block;width:120px;height:40px}",
    ));
    let mut rt = Runtime::new(Layers::default(), css, FixedAdvance);
    rt.view_mut().update().unwrap();
    let n = id(&rt, "open");
    rt.view_mut().focus(Some(n), true);
    key(&mut rt, Key::Enter);
    key(&mut rt, Key::Tab);
    assert_eq!(rt.view().focused(), Some(id(&rt, "ask")));
    key(&mut rt, Key::Enter);
    assert_eq!(rt.view().focused(), Some(id(&rt, "keep")));
    rt
}
#[test]
fn closing_the_top_dialog_returns_to_its_invoker() {
    let mut rt = setup();
    let parent = id(&rt, "fallback");
    let target = rt.view().doc.handle(parent).unwrap().generation();
    rt.accessibility("Journal", true);
    rt.dispatch(&Event::Access(AccessRequest {
        target,
        action: AccessAction::Click,
    }));
    rt.apply(vec![Action::Click(parent)]);
    rt.sender().send(Msg::Steal).unwrap();
    rt.advance(std::time::Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert_eq!(rt.program.attempts, 0);
    assert_eq!(rt.view().focused(), Some(id(&rt, "keep")));
    let tree = rt.accessibility("Journal", true);
    assert!(!tree.nodes.iter().any(|(i, _)| i.0 == target));
    key(&mut rt, Key::Escape);
    assert_eq!(rt.view().focused(), Some(id(&rt, "ask")));
    key(&mut rt, Key::Escape);
    assert_eq!(rt.view().focused(), Some(id(&rt, "open")));
}
#[test]
fn removed_parent_control_uses_the_child_fallback() {
    let mut rt = setup();
    rt.sender().send(Msg::Remove).unwrap();
    rt.advance(std::time::Duration::ZERO);
    rt.view_mut().update().unwrap();
    key(&mut rt, Key::Escape);
    assert_eq!(rt.view().focused(), Some(id(&rt, "fallback")));
}
#[test]
fn close_all_restores_outer_trigger() {
    let mut rt = setup();
    key(&mut rt, Key::Tab);
    key(&mut rt, Key::Enter);
    assert_eq!(rt.view().focused(), Some(id(&rt, "open")));
}
