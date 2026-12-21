use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    field::Field,
    layout::FixedAdvance,
    paint::Item,
    platform::{
        App, Button, Event, Key, KeyEvent, Modifiers,
        ime::{ImeEvent, Preedit},
    },
    secret::Secret,
    style::cascade::Stylist,
    ui::{Context, El, Program, Runtime, el},
};

#[derive(Default)]
struct Editor {
    text: String,
    policy: &'static str,
    key: usize,
    reject: bool,
    calls: usize,
}
enum Msg {
    Edit(Secret),
    Refresh,
    Reset,
}
impl Program for Editor {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        let mut field = el(if self.policy == "single" {
            "input"
        } else {
            "textarea"
        })
        .key(self.key.to_string())
        .id("draft")
        .attr_if("readonly", "", self.policy == "readonly")
        .attr_if("disabled", "", self.policy == "disabled")
        .attr_if("wrap", "off", self.policy == "off")
        .attr_if("maxlength", "2", self.policy == "limited")
        .attr_if("type", "password", self.policy == "password");
        if self.policy != "plain" {
            field = field.edit_history();
        }
        let field = if matches!(self.policy, "secret" | "password" | "reclassify") {
            field
                .secret_value(&Secret::from(self.text.as_str()))
                .on_secret_input(Msg::Edit)
        } else {
            field
                .attr("value", &self.text)
                .on_input(|s| Msg::Edit(s.into()))
        };
        el("main")
            .on_key(|e| match e.key {
                Key::Other(1) => Some(Msg::Refresh),
                Key::Other(2) => Some(Msg::Reset),
                _ => None,
            })
            .child(field)
    }
    fn update(&mut self, msg: Msg, cx: &mut Context<Msg>) {
        match msg {
            Msg::Edit(s) => {
                self.calls += 1;
                if self.policy == "reclassify" {
                    self.policy = "";
                }
                if !self.reject {
                    self.text = s.expose().into();
                }
            }
            Msg::Refresh => {}
            Msg::Reset => cx.reset_session(),
        }
    }
}
type Rt = Runtime<Editor, FixedAdvance>;
fn start(s: &str, policy: &'static str) -> Rt {
    let mut css = Stylist::new(MediaEnv {
        width: 320.,
        height: 240.,
        ..Default::default()
    });
    css.add_stylesheet(Stylesheet::parse("html,body{margin:0}textarea,input{display:block;width:12.5vw;height:60px;margin:0;padding:0;border:0;font-size:16px;line-height:20px}"));
    let mut rt = Runtime::new(
        Editor {
            text: s.into(),
            policy,
            ..Default::default()
        },
        css,
        FixedAdvance,
    );
    focus(&mut rt);
    rt
}
fn id(rt: &Rt) -> usize {
    let d = &rt.view().doc;
    d.descendants(d.root())
        .into_iter()
        .find(|&n| d.element(n).and_then(|e| e.id.as_deref()) == Some("draft"))
        .unwrap()
}
fn focus(rt: &mut Rt) {
    rt.view_mut().update().unwrap();
    let n = id(rt);
    rt.view_mut().focus(Some(n), true);
    rt.view_mut().update().unwrap();
}
fn field(rt: &Rt) -> &Field {
    rt.view().field(id(rt)).unwrap()
}
fn send(rt: &mut Rt, event: Event) {
    rt.dispatch(&event);
    rt.view_mut().update().unwrap();
}
fn key(rt: &mut Rt, key: Key, ctrl: bool, shift: bool) {
    let text = match key {
        Key::Char(c) => Some(c.to_string().into()),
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
                ..Default::default()
            },
        }),
    );
}
fn press(rt: &mut Rt, k: Key) {
    key(rt, k, false, false);
}
fn ctrl(rt: &mut Rt, c: char) {
    key(rt, Key::Char(c), true, false);
}
fn lines(rt: &Rt) -> Vec<&str> {
    rt.view()
        .frame()
        .unwrap()
        .display_list
        .items
        .iter()
        .filter_map(|i| {
            if let Item::Text { text, .. } = i {
                Some(text.as_str())
            } else {
                None
            }
        })
        .collect()
}
fn change(rt: &mut Rt, policy: &'static str) {
    rt.program.policy = policy;
    press(rt, Key::Other(1));
    focus(rt);
}

#[test]
fn edits_and_replay_wait_for_the_controlled_value() {
    for policy in ["single", ""] {
        let mut r = start("abc", policy);
        key(&mut r, Key::Left, false, true);
        press(&mut r, Key::Char('x'));
        assert_eq!(r.program.text, "abx");
        r.program.reject = true;
        ctrl(&mut r, 'z');
        assert_eq!(r.program.calls, 2);
        assert_eq!(r.program.text, "abx");
        r.program.reject = false;
        ctrl(&mut r, 'z');
        assert_eq!(r.program.text, "abc");
        assert_eq!((field(&r).anchor, field(&r).caret), (3, 2));
        key(&mut r, Key::Char('Z'), true, true);
        assert_eq!(r.program.text, "abx");
        ctrl(&mut r, 'z');
        press(&mut r, Key::Char('y'));
        ctrl(&mut r, 'y');
        assert_eq!(r.program.text, "aby");
    }
}
#[test]
fn typing_paste_and_composition_have_distinct_undo_steps() {
    let mut r = start("", "");
    for c in "ab".chars() {
        press(&mut r, Key::Char(c));
    }
    ctrl(&mut r, 'v');
    send(&mut r, Event::Pasted("c".into()));
    r.text_input().unwrap();
    send(
        &mut r,
        Event::Ime(ImeEvent::Done {
            preedit: None,
            commit: Some("字".into()),
            delete: (0, 0),
        }),
    );
    assert_eq!(r.program.text, "abc字");
    for expected in ["abc", "ab", ""] {
        ctrl(&mut r, 'z');
        assert_eq!(r.program.text, expected);
    }
    ctrl(&mut r, 'y');
    assert_eq!(r.program.text, "ab");
    press(&mut r, Key::Left);
    press(&mut r, Key::Char('x'));
    ctrl(&mut r, 'z');
    assert_eq!(r.program.text, "ab");
}
#[test]
fn history_is_explicit_and_never_crosses_secret_or_editability_boundaries() {
    let mut r = start("a", "");
    press(&mut r, Key::Char('x'));
    ctrl(&mut r, 'z');
    assert_eq!(r.program.text, "a");
    for p in [
        "plain", "secret", "password", "readonly", "disabled", "limited",
    ] {
        let mut r = start("a", "");
        press(&mut r, Key::Char('b'));
        change(&mut r, p);
        if matches!(p, "plain" | "secret" | "password") {
            press(&mut r, Key::Char('c'));
        }
        let calls = r.program.calls;
        ctrl(&mut r, 'z');
        change(&mut r, "");
        ctrl(&mut r, 'z');
        assert_eq!(r.program.calls, calls, "{p}");
    }
}
#[test]
fn history_is_cut_off_on_rewrite_remount_reset_and_preedit() {
    let mut r = start("", "");
    press(&mut r, Key::Char('a'));
    ctrl(&mut r, 'z');
    assert!(r.program.text.is_empty());
    for op in 0..4 {
        let mut r = start("a", "");
        press(&mut r, Key::Char('b'));
        match op {
            0 => {
                r.program.text = "other".into();
                press(&mut r, Key::Other(1));
            }
            1 => {
                r.program.key += 1;
                press(&mut r, Key::Other(1));
                focus(&mut r);
            }
            2 => {
                press(&mut r, Key::Other(2));
                focus(&mut r);
            }
            _ => {
                r.text_input().unwrap();
                send(
                    &mut r,
                    Event::Ime(ImeEvent::Done {
                        preedit: Some(Preedit {
                            text: "文".into(),
                            cursor: Some((3, 3)),
                        }),
                        commit: None,
                        delete: (0, 0),
                    }),
                );
            }
        }
        ctrl(&mut r, 'z');
        assert_eq!(r.program.calls, 1, "{op}");
    }
}
#[test]
fn wrap_uses_shared_offsets_for_paint_hit_testing_selection_and_ime() {
    let mut r = start("abcdeFGHIJk", "");
    assert_eq!(lines(&r), ["abcde", "FGHIJ", "k"]);
    let b = r
        .view()
        .frame()
        .unwrap()
        .layout
        .get(id(&r))
        .unwrap()
        .content_box();
    send(
        &mut r,
        Event::PointerMoved {
            x: b.x + 16.,
            y: b.y + 22.,
        },
    );
    send(
        &mut r,
        Event::PointerButton {
            button: Button::Left,
            pressed: true,
        },
    );
    assert_eq!(field(&r).caret, 7);
    send(
        &mut r,
        Event::PointerMoved {
            x: b.x + 8.,
            y: b.y + 48.,
        },
    );
    send(
        &mut r,
        Event::PointerButton {
            button: Button::Left,
            pressed: false,
        },
    );
    assert_eq!(field(&r).selection(), (7, 11));
    assert_eq!(r.text_input().unwrap().rect.y, b.y as i32 + 40);
    press(&mut r, Key::Char('x'));
    assert_eq!(r.program.text, "abcdeFGx");
    ctrl(&mut r, 'z');
    assert_eq!(field(&r).selection(), (7, 11));
    change(&mut r, "off");
    assert_eq!(lines(&r), ["abcdeFGHIJk"]);
}
#[test]
fn soft_edges_and_the_preferred_column_survive_short_lines() {
    let mut r = start("abcde12345\nx\nABCDE", "");
    press(&mut r, Key::Left);
    press(&mut r, Key::Up);
    press(&mut r, Key::Up);
    assert_eq!(field(&r).caret, 9);
    press(&mut r, Key::Home);
    assert_eq!(field(&r).caret, 5);
    key(&mut r, Key::Home, true, false);
    press(&mut r, Key::Down);
    assert_eq!(field(&r).caret, 5);
    let next = r.text_input().unwrap().rect;
    press(&mut r, Key::Up);
    press(&mut r, Key::End);
    assert_eq!(field(&r).caret, 5);
    let prev = r.text_input().unwrap().rect;
    press(&mut r, Key::Char('u'));
    ctrl(&mut r, 'z');
    assert_eq!(r.text_input().unwrap().rect, prev);
    assert!(prev.y < next.y && prev.x > next.x);
    press(&mut r, Key::Home);
    assert_eq!(field(&r).caret, 0);
    key(&mut r, Key::End, true, true);
    assert_eq!(field(&r).selection(), (0, r.program.text.len()));
}
#[test]
fn words_clusters_and_empty_rows_preserve_the_source() {
    let mut r = start("a bbbb\n\ne\u{301}xyzq", "");
    key(&mut r, Key::Home, true, false);
    assert_eq!(lines(&r), ["a ", "bbbb"]);
    key(&mut r, Key::End, true, false);
    assert_eq!(lines(&r), ["e\u{301}xyz", "q"]);
    assert_eq!(r.text_input().unwrap().text, r.program.text);
}
#[test]
fn wheel_is_independent_of_caret_and_paging_reveals_it() {
    let mut r = start("a\nb\nc\nd\ne\nf", "");
    let b = r
        .view()
        .frame()
        .unwrap()
        .layout
        .get(id(&r))
        .unwrap()
        .content_box();
    send(
        &mut r,
        Event::PointerMoved {
            x: b.x + 8.,
            y: b.y + 8.,
        },
    );
    send(&mut r, Event::Scroll { dx: 0., dy: -40. });
    assert_eq!(lines(&r), ["b", "c", "d"]);
    assert_eq!(field(&r).caret, 11);
    press(&mut r, Key::Char('x'));
    assert_eq!(lines(&r), ["d", "e", "fx"]);
    press(&mut r, Key::PageUp);
    assert_eq!(field(&r).caret, 5);
    key(&mut r, Key::PageDown, false, true);
    assert_eq!(field(&r).selection(), (5, 12));
}

#[test]
fn touch_uses_its_own_row_and_scroll_deltas_accumulate() {
    let mut r = start("abcdefghijklmno", "");
    let b = r
        .view()
        .frame()
        .unwrap()
        .layout
        .get(id(&r))
        .unwrap()
        .content_box();
    send(
        &mut r,
        Event::PointerMoved {
            x: b.x + 2.,
            y: b.y + 4.,
        },
    );
    send(
        &mut r,
        Event::TouchDown {
            id: 21,
            x: b.x + 8.,
            y: b.y + 42.,
        },
    );
    assert_eq!(field(&r).caret, 11);
    send(
        &mut r,
        Event::TouchMoved {
            id: 21,
            x: b.x + 16.,
            y: b.y + 26.,
        },
    );
    send(&mut r, Event::TouchUp { id: 21 });
    assert_eq!(field(&r).selection(), (7, 11));
    r.program.text = "a\nb\nc\nd".into();
    press(&mut r, Key::Other(1));
    key(&mut r, Key::Home, true, false);
    for dy in [5., 5., 5., 5.] {
        send(&mut r, Event::Scroll { dx: 0., dy });
    }
    assert_eq!(lines(&r), ["b", "c", "d"]);
}

#[test]
fn an_ime_commit_across_a_wrap_is_one_edit() {
    let mut r = start("abcd", "");
    let rect = r.text_input().unwrap().rect;
    send(
        &mut r,
        Event::Ime(ImeEvent::Done {
            preedit: Some(Preedit {
                text: "ef".into(),
                cursor: Some((2, 2)),
            }),
            commit: None,
            delete: (0, 0),
        }),
    );
    assert_eq!(lines(&r), ["abcde", "f"]);
    assert_eq!(r.text_input().unwrap().rect.y, rect.y + 20);
    assert_eq!(r.program.text, "abcd");
    send(
        &mut r,
        Event::Ime(ImeEvent::Done {
            preedit: None,
            commit: Some("ef".into()),
            delete: (0, 0),
        }),
    );
    assert_eq!(r.program.text, "abcdef");
    ctrl(&mut r, 'z');
    assert_eq!(r.program.text, "abcd");
}

#[test]
fn cut_branch_selection_and_window_focus_boundaries() {
    let mut r = start("abcdef", "");
    key(&mut r, Key::Home, true, true);
    ctrl(&mut r, 'x');
    assert_eq!(r.program.text, "");
    ctrl(&mut r, 'z');
    assert_eq!(field(&r).selection(), (0, 6));
    key(&mut r, Key::End, true, false);
    press(&mut r, Key::Char('x'));
    send(&mut r, Event::Focus(false));
    send(&mut r, Event::Focus(true));
    press(&mut r, Key::Char('y'));
    ctrl(&mut r, 'z');
    assert_eq!(r.program.text, "abcdefx");
    ctrl(&mut r, 'y');
    assert_eq!(r.program.text, "abcdefxy");
}

#[test]
fn opting_in_during_a_secret_callback_never_captures_the_previous_value() {
    let mut r = start("example", "reclassify");
    ctrl(&mut r, 'a');
    press(&mut r, Key::Char('a'));
    assert_eq!(r.program.policy, "");
    ctrl(&mut r, 'z');
    assert_eq!(r.program.calls, 1);
}

#[test]
fn replacing_a_selection_by_typing_is_one_step() {
    let mut r = start("original", "");
    ctrl(&mut r, 'a');
    for c in "new".chars() {
        press(&mut r, Key::Char(c));
    }
    ctrl(&mut r, 'z');
    assert_eq!(r.program.text, "original");
    assert_eq!(field(&r).selection(), (0, 8));
}

#[test]
fn resizing_reflows_the_same_selection_and_never_splits_a_cluster() {
    let mut r = start("a\u{301}bcdefghij", "");
    ctrl(&mut r, 'a');
    for (width, first) in [
        (640., "a\u{301}bcdefghi"),
        (64., "a\u{301}"),
        (320., "a\u{301}bcd"),
    ] {
        send(
            &mut r,
            Event::Resized {
                width,
                height: 240.,
                scale: 1.25,
            },
        );
        key(&mut r, Key::Home, true, false);
        assert_eq!(lines(&r)[0], first);
        key(&mut r, Key::End, true, true);
        assert_eq!(field(&r).selection(), (0, r.program.text.len()));
    }
}

#[test]
fn selecting_only_a_line_break_has_a_visible_highlight() {
    let mut r = start("a\n", "");
    key(&mut r, Key::Left, false, true);
    assert_eq!(field(&r).selection(), (1, 2));
    assert!(
        r.view()
            .frame()
            .unwrap()
            .display_list
            .items
            .iter()
            .any(|i| matches!(i,Item::Fill{color,rect,..} if color.a==0.4 && rect.width>0.))
    );
}

#[test]
fn accessible_replacement_uses_the_same_undo_boundary() {
    use latticeui::platform::{AccessAction, AccessRequest};
    let mut r = start("initial", "");
    let target = r.view().doc.handle(id(&r)).unwrap().generation();
    r.accessibility("Editor", true);
    send(
        &mut r,
        Event::Access(AccessRequest {
            target,
            action: AccessAction::SetValue("a\nb".into()),
        }),
    );
    assert_eq!(r.program.text, "a\nb");
    ctrl(&mut r, 'z');
    assert_eq!(r.program.text, "initial");
    ctrl(&mut r, 'y');
    assert_eq!(r.program.text, "a\nb");
}

#[test]
fn accessibility_keeps_hard_breaks_and_never_reveals_secret_paragraphs() {
    use latticeui::accesskit::Role;
    let sample = "long row\n\n字";
    for policy in ["", "secret", "password"] {
        let mut r = start(sample, policy);
        key(&mut r, Key::Home, true, false);
        key(&mut r, Key::End, true, true);
        let tree = r.accessibility("Editor", true);
        let run = tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::TextRun)
            .unwrap();
        let value = run.1.value().unwrap();
        if policy.is_empty() {
            assert_eq!(value, sample);
        } else {
            assert_eq!(value, "•".repeat(11));
        }
        let sel = tree
            .nodes
            .iter()
            .find_map(|(_, n)| n.text_selection())
            .unwrap();
        assert_eq!(sel.focus.node, run.0);
        assert_eq!(sel.focus.character_index, 11);
        assert_eq!(sel.anchor.character_index, 0);
    }
}
