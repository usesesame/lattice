use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::NodeId;
use latticeui::layout::FixedAdvance;
use latticeui::platform::{App, ClipboardRequest, Event, Key, KeyEvent, Modifiers};
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::ui::{Context, El, Program, Runtime, el};
use std::time::Duration;

#[derive(Default)]
struct Form {
    plain: String,
    secret: Secret,
    readonly: bool,
    disabled: bool,
    swap_key: u32,
    keyed_copy: bool,
    taken: usize,
}

enum Msg {
    Plain(String),
    Secret(Secret),
    CopySecret,
    Taken,
    Refresh,
}

const REFRESH: Key = Key::Other(5);

impl Program for Form {
    type Msg = Msg;

    fn view(&self) -> El<Msg> {
        let keyed = self.keyed_copy;
        el("form")
            .on_key(move |e| {
                if e.key == REFRESH {
                    return Some(Msg::Refresh);
                }
                (keyed && e.modifiers.ctrl && matches!(e.key, Key::Char('c' | 'x' | 'v')))
                    .then_some(Msg::Taken)
            })
            .child(
                el("input")
                    .id("plain")
                    .key(self.swap_key)
                    .attr("value", &self.plain)
                    .attr("maxlength", "8")
                    .attr_if("readonly", "", self.readonly)
                    .attr_if("disabled", "", self.disabled)
                    .on_input(Msg::Plain),
            )
            .child(
                el("input")
                    .id("pw")
                    .attr("type", "password")
                    .secret_value(&self.secret)
                    .on_secret_input(Msg::Secret),
            )
            .child(
                el("input")
                    .id("revealed")
                    .secret_value(&self.secret)
                    .on_secret_input(Msg::Secret),
            )
            .child(
                el("button")
                    .id("copy")
                    .text("Copy")
                    .on_click_with(|| Msg::CopySecret),
            )
    }

    fn update(&mut self, msg: Msg, cx: &mut Context<Self::Msg>) {
        match msg {
            Msg::Plain(v) => self.plain = v,
            Msg::Secret(s) => self.secret = s,
            Msg::CopySecret => cx.copy_secret(&self.secret, Some(Duration::from_secs(30))),
            Msg::Taken => self.taken += 1,
            Msg::Refresh => {}
        }
    }
}

type Rt = Runtime<Form, FixedAdvance>;

fn runtime(form: Form) -> Rt {
    let mut s = Stylist::new(MediaEnv {
        width: 400.0,
        height: 200.0,
        ..MediaEnv::default()
    });
    s.add_stylesheet(Stylesheet::parse(
        "input, button { display: block; width: 200px; height: 20px; font-size: 16px }",
    ));
    let mut rt = Runtime::new(form, s, FixedAdvance);
    rt.view_mut().update().expect("layout");
    rt
}

fn node(rt: &Rt, id: &str) -> NodeId {
    let doc = &rt.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .find(|n| doc.element(*n).and_then(|e| e.id.as_deref()) == Some(id))
        .expect("node")
}

fn focus(rt: &mut Rt, id: &str) {
    let n = node(rt, id);
    rt.view_mut().focus(Some(n), true);
    rt.view_mut().update().expect("layout");
}

fn send(rt: &mut Rt, e: Event) {
    rt.event(&e);
    rt.view_mut().update().expect("layout");
}

fn key(rt: &mut Rt, key: Key, ctrl: bool, shift: bool) {
    let text = match &key {
        Key::Char(c) if !ctrl => Some(Secret::from(c.to_string())),
        _ => None,
    };
    send(
        rt,
        Event::Key(KeyEvent {
            key,
            pressed: true,
            repeat: false,
            text,
            modifiers: Modifiers {
                ctrl,
                shift,
                ..Modifiers::default()
            },
        }),
    );
}

fn typed(rt: &mut Rt, s: &str) {
    for c in s.chars() {
        key(rt, Key::Char(c), false, false);
    }
}

fn select_all(rt: &mut Rt) {
    key(rt, Key::Char('a'), true, false);
}

fn copies(requests: &[ClipboardRequest]) -> Vec<(String, bool, Option<Duration>)> {
    requests
        .iter()
        .filter_map(|r| match r {
            ClipboardRequest::Copy {
                text,
                sensitive,
                clear_after,
            } => Some((text.expose().to_string(), *sensitive, *clear_after)),
            ClipboardRequest::Paste => None,
        })
        .collect()
}

#[test]
fn a_password_field_never_copies_or_cuts() {
    let mut rt = runtime(Form::default());
    focus(&mut rt, "pw");
    typed(&mut rt, "hunter2");
    select_all(&mut rt);
    for (k, ctrl, shift) in [
        (Key::Char('c'), true, false),
        (Key::Char('x'), true, false),
        (Key::Insert, true, false),
        (Key::Delete, false, true),
    ] {
        key(&mut rt, k, ctrl, shift);
    }
    assert!(rt.clipboard().is_empty());
    assert_eq!(rt.program.secret.expose(), "hunter2");
    let f = rt.view().field(node(&rt, "pw")).expect("field");
    assert_eq!((f.anchor, f.caret), (0, 7));
}

#[test]
fn copy_and_cut_send_exactly_the_selection() {
    let mut rt = runtime(Form::default());
    focus(&mut rt, "plain");
    typed(&mut rt, "abcdef");
    key(&mut rt, Key::Char('c'), true, false);
    assert!(rt.clipboard().is_empty(), "no selection copies nothing");
    key(&mut rt, Key::Left, false, true);
    key(&mut rt, Key::Left, false, true);
    key(&mut rt, Key::Char('c'), true, false);
    assert_eq!(copies(&rt.clipboard()), vec![("ef".into(), false, None)]);
    key(&mut rt, Key::Insert, true, false);
    assert_eq!(copies(&rt.clipboard()), vec![("ef".into(), false, None)]);
    assert_eq!(rt.program.plain, "abcdef");
    key(&mut rt, Key::Char('x'), true, false);
    assert_eq!(copies(&rt.clipboard()), vec![("ef".into(), false, None)]);
    assert_eq!(rt.program.plain, "abcd");
    key(&mut rt, Key::Home, false, false);
    key(&mut rt, Key::Right, false, true);
    key(&mut rt, Key::Delete, false, true);
    assert_eq!(copies(&rt.clipboard()), vec![("a".into(), false, None)]);
    assert_eq!(rt.program.plain, "bcd");

    rt.program.readonly = true;
    rt.program.plain = "keep".into();
    key(&mut rt, REFRESH, false, false);
    select_all(&mut rt);
    key(&mut rt, Key::Char('x'), true, false);
    assert_eq!(copies(&rt.clipboard()), vec![("keep".into(), false, None)]);
    assert_eq!(rt.program.plain, "keep");
    key(&mut rt, Key::Char('v'), true, false);
    assert!(
        rt.clipboard().is_empty(),
        "a read-only field asks for no paste"
    );
}

#[test]
fn paste_inserts_cleaned_text_and_reaches_a_password_field_as_a_secret() {
    let mut rt = runtime(Form::default());
    focus(&mut rt, "plain");
    typed(&mut rt, "ad");
    key(&mut rt, Key::Left, false, false);
    key(&mut rt, Key::Char('v'), true, false);
    assert_eq!(rt.clipboard(), vec![ClipboardRequest::Paste]);
    send(&mut rt, Event::Pasted(Secret::from("b\nc\u{7}")));
    assert_eq!(rt.program.plain, "abcd");
    key(&mut rt, Key::Char('v'), true, false);
    rt.clipboard();
    let reply = rt.event(&Event::Pasted(Secret::from("\u{7}\n")));
    assert!(
        !reply.redraw,
        "a paste that changes nothing asks for no redraw"
    );
    assert_eq!(rt.program.plain, "abcd");
    select_all(&mut rt);
    key(&mut rt, Key::Insert, false, true);
    assert_eq!(rt.clipboard(), vec![ClipboardRequest::Paste]);
    send(&mut rt, Event::Pasted(Secret::from("0123456789")));
    assert_eq!(rt.program.plain, "01234567", "maxlength still applies");

    focus(&mut rt, "pw");
    key(&mut rt, Key::Char('v'), true, false);
    assert_eq!(rt.clipboard(), vec![ClipboardRequest::Paste]);
    send(&mut rt, Event::Pasted(Secret::from("pw\tword")));
    assert_eq!(rt.program.secret.expose(), "pwword");
}

#[test]
fn a_paste_for_a_field_that_moved_on_is_dropped() {
    let mut rt = runtime(Form::default());
    focus(&mut rt, "plain");
    key(&mut rt, Key::Char('v'), true, false);
    focus(&mut rt, "pw");
    send(&mut rt, Event::Pasted(Secret::from("late")));
    assert!(rt.program.secret.is_empty());
    assert_eq!(rt.program.plain, "");

    focus(&mut rt, "plain");
    key(&mut rt, Key::Char('v'), true, false);
    rt.program.swap_key = 1;
    key(&mut rt, REFRESH, false, false);
    focus(&mut rt, "plain");
    send(&mut rt, Event::Pasted(Secret::from("late")));
    assert_eq!(
        rt.program.plain, "",
        "a new node in the same place gets no old paste"
    );

    key(&mut rt, Key::Char('v'), true, false);
    rt.program.readonly = true;
    key(&mut rt, REFRESH, false, false);
    send(&mut rt, Event::Pasted(Secret::from("late")));
    assert_eq!(
        rt.program.plain, "",
        "a field that became read-only takes no paste"
    );

    rt.program.readonly = false;
    key(&mut rt, REFRESH, false, false);
    key(&mut rt, Key::Char('v'), true, false);
    rt.program.disabled = true;
    key(&mut rt, REFRESH, false, false);
    rt.program.disabled = false;
    key(&mut rt, REFRESH, false, false);
    focus(&mut rt, "plain");
    send(&mut rt, Event::Pasted(Secret::from("late")));
    assert_eq!(
        rt.program.plain, "",
        "a field that was disabled takes no old paste"
    );

    send(&mut rt, Event::Pasted(Secret::from("unasked")));
    assert_eq!(rt.program.plain, "", "a paste nobody asked for is dropped");
    key(&mut rt, Key::Char('v'), true, false);
    send(&mut rt, Event::Pasted(Secret::from("asked")));
    assert_eq!(rt.program.plain, "asked");
}

#[test]
fn an_app_key_handler_takes_clipboard_keys_first() {
    let mut rt = runtime(Form {
        keyed_copy: true,
        plain: "abc".into(),
        ..Form::default()
    });
    focus(&mut rt, "plain");
    select_all(&mut rt);
    for c in ['c', 'x', 'v'] {
        key(&mut rt, Key::Char(c), true, false);
    }
    assert_eq!(rt.program.taken, 3);
    assert!(rt.clipboard().is_empty());
    assert_eq!(rt.program.plain, "abc");
}

#[test]
fn the_app_copies_a_secret_with_a_clear_time() {
    let mut rt = runtime(Form {
        secret: Secret::from("hunter2"),
        ..Form::default()
    });
    focus(&mut rt, "copy");
    key(&mut rt, Key::Enter, false, false);
    assert_eq!(
        copies(&rt.clipboard()),
        vec![("hunter2".into(), true, Some(Duration::from_secs(30)))]
    );
    assert!(rt.clipboard().is_empty());
}

#[test]
fn native_cut_deletes_only_after_a_successful_transfer() {
    let mut rt = runtime(Form::default());
    focus(&mut rt, "plain");
    typed(&mut rt, "hello");
    select_all(&mut rt);
    let mut writes = 0;
    rt.cut_selection(&CUT, &mut |text| {
        assert_eq!(text.expose(), "hello");
        writes += 1;
        false
    });
    assert_eq!(rt.program.plain, "hello");
    assert_eq!(
        rt.view().field(node(&rt, "plain")).unwrap().selection(),
        (0, 5)
    );
    rt.cut_selection(&CUT, &mut |text| {
        assert_eq!(text.expose(), "hello");
        writes += 1;
        true
    });
    assert_eq!(writes, 2);
    assert!(rt.program.plain.is_empty());
    assert!(rt.clipboard().is_empty());
    rt.cut_selection(&CUT, &mut |_| panic!("empty selection"));
    focus(&mut rt, "pw");
    typed(&mut rt, "fiction");
    select_all(&mut rt);
    rt.cut_selection(&CUT, &mut |_| panic!("masked selection"));
    assert_eq!(rt.program.secret.expose(), "fiction");
}

#[test]
fn native_cut_respects_readonly_and_retired_fields() {
    let mut rt = runtime(Form {
        readonly: true,
        plain: "fiction".into(),
        ..Default::default()
    });
    focus(&mut rt, "plain");
    select_all(&mut rt);
    let mut copied = false;
    rt.cut_selection(&CUT, &mut |text| {
        copied = text.expose() == "fiction";
        true
    });
    assert!(copied);
    assert_eq!(rt.program.plain, "fiction");
    rt.context().reset_session();
    assert!(
        rt.cut_selection(&CUT, &mut |_| panic!("retired selection"))
            .session_reset
    );
}

const CUT: KeyEvent = KeyEvent {
    key: Key::Char('x'),
    pressed: true,
    repeat: false,
    text: None,
    modifiers: Modifiers {
        ctrl: true,
        shift: false,
        alt: false,
        logo: false,
    },
};

#[test]
fn app_shortcuts_have_priority_over_native_cut() {
    let mut rt = runtime(Form {
        keyed_copy: true,
        plain: "fiction".into(),
        ..Form::default()
    });
    focus(&mut rt, "plain");
    select_all(&mut rt);
    rt.cut_selection(&CUT, &mut |_| panic!("handled shortcut"));
    assert_eq!(rt.program.taken, 1);
    assert_eq!(rt.program.plain, "fiction");
}

#[test]
fn rejected_paste_does_not_erase_the_selection_or_accept_a_replay() {
    let mut rt = runtime(Form::default());
    focus(&mut rt, "plain");
    typed(&mut rt, "abcd");
    select_all(&mut rt);
    for invalid in ["", "\r\n\u{7}"] {
        key(&mut rt, Key::Char('v'), true, false);
        assert_eq!(rt.clipboard(), vec![ClipboardRequest::Paste]);
        send(&mut rt, Event::Pasted(Secret::from(invalid)));
        send(&mut rt, Event::Pasted(Secret::from("late")));
        assert_eq!(rt.program.plain, "abcd");
        assert_eq!(
            rt.view().field(node(&rt, "plain")).unwrap().selection(),
            (0, 4)
        );
    }
}

#[test]
fn revealing_a_secret_does_not_authorize_selection_export() {
    let mut rt = runtime(Form {
        secret: Secret::from("fiction"),
        ..Form::default()
    });
    focus(&mut rt, "revealed");
    select_all(&mut rt);
    key(&mut rt, Key::Char('c'), true, false);
    key(&mut rt, Key::Delete, false, true);
    rt.cut_selection(&CUT, &mut |_| panic!("revealed selection"));
    assert!(rt.clipboard().is_empty());
    assert_eq!(rt.program.secret.expose(), "fiction");
    let field = rt.view().field(node(&rt, "revealed")).unwrap();
    assert_eq!(field.selection(), (0, 7));
}

#[test]
fn delayed_paste_cannot_overwrite_a_later_edit_or_follow_focus_back() {
    for interruption in 0..5 {
        let mut rt = runtime(Form {
            plain: "before".into(),
            ..Form::default()
        });
        focus(&mut rt, "plain");
        key(&mut rt, Key::Char('v'), true, false);
        assert_eq!(rt.clipboard(), vec![ClipboardRequest::Paste]);
        match interruption {
            0 => typed(&mut rt, "s"),
            1 => {
                key(&mut rt, Key::Left, false, false);
                key(&mut rt, Key::Right, false, false);
            }
            2 => {
                send(&mut rt, Event::Focus(false));
                send(&mut rt, Event::Focus(true));
            }
            3 => {
                rt.program.plain = "change".into();
                rt.sender().send(Msg::Refresh).unwrap();
                rt.advance(Duration::ZERO);
            }
            _ => select_all(&mut rt),
        }
        let expected = rt.program.plain.clone();
        send(&mut rt, Event::Pasted("z".into()));
        assert_eq!(rt.program.plain, expected, "interruption {interruption}");
    }
}

#[test]
fn releasing_modifiers_and_moving_the_pointer_preserve_the_paste_target() {
    let mut rt = runtime(Form::default());
    focus(&mut rt, "plain");
    key(&mut rt, Key::Char('v'), true, false);
    assert_eq!(rt.clipboard(), vec![ClipboardRequest::Paste]);
    send(&mut rt, Event::Modifiers(Modifiers::default()));
    send(&mut rt, Event::PointerMoved { x: 1., y: 1. });
    send(&mut rt, Event::Pasted("ok".into()));
    assert_eq!(rt.program.plain, "ok");
}
