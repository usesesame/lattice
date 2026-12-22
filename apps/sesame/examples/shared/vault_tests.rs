use super::*;
use latticeui::css::sheet::Stylesheet;
use latticeui::layout::{FixedAdvance, Rect};
use latticeui::platform::{Button, Key, KeyEvent};
use latticeui::style::value::Rgba;
use sesame::{Desktop, Msg};

type Test = Runtime<Desktop, FixedAdvance>;
fn setup(name: &str, width: f32) -> Test {
    let css=Stylesheet::parse("
    :root{--space-3:12px}
    html,body{margin:0} .app-chrome,.sidebar,.sr-only,.panel-heading,.vault-list-tools,.security-summary-button,.add-item-menu,.entry-select-box{display:none}
    .vault-view-header{height:48px} .vault-layout{display:grid;grid-template-columns:minmax(0,1fr)}
    .entry-list{display:grid;grid-template-columns:minmax(0,1fr);height:400px;overflow:auto;align-content:start}
    .entry-list.grid{grid-template-columns:repeat(2,minmax(0,1fr));gap:12px}
    .entry-row{display:flex;height:56px;min-width:0} .grid .entry-row{height:72px}
    .entry-row-main{flex:1;min-width:0;height:40px} .entry-title{overflow:hidden;white-space:nowrap} .entry-favourite{width:32px}
    .login-card-area{height:400px;overflow:auto} @media(max-width:960px){.pane-detail .entry-list-panel{display:none}}");
    let mut rt = Runtime::new(
        Desktop::scene(false, width > 960., name),
        sesame::stylist(css, width, 600., false),
        FixedAdvance,
    );
    sesame::start(&mut rt);
    update(&mut rt);
    rt
}
fn update(rt: &mut Test) {
    sesame::selection::place_markers(rt);
    rt.view_mut().update().unwrap();
}
fn nodes(rt: &Test, class: &str) -> Vec<usize> {
    let d = &rt.view().doc;
    d.descendants(d.root())
        .into_iter()
        .filter(|&n| d.element(n).is_some_and(|e| e.has_class(class)))
        .collect()
}
fn id(rt: &Test, name: &str) -> usize {
    let d = &rt.view().doc;
    d.descendants(d.root())
        .into_iter()
        .find(|&n| d.element(n).is_some_and(|e| e.id.as_deref() == Some(name)))
        .unwrap_or_else(|| panic!("missing {name}"))
}
fn rect(rt: &Test, n: usize) -> Rect {
    rt.view().frame().unwrap().layout.get(n).unwrap().border_box
}
fn send(rt: &mut Test, event: Event) {
    sesame::dispatch(rt, &event);
    update(rt);
}
fn button(rt: &mut Test, pressed: bool) {
    send(
        rt,
        Event::PointerButton {
            button: Button::Left,
            pressed,
        },
    );
}
fn key(rt: &mut Test, key: Key) {
    send(
        rt,
        Event::Key(KeyEvent {
            key,
            pressed: true,
            repeat: false,
            text: None,
            modifiers: Default::default(),
        }),
    );
}
fn message(rt: &mut Test, msg: Msg) {
    rt.sender().send(msg).unwrap();
    rt.advance(std::time::Duration::ZERO);
    update(rt);
}
fn focus_search(rt: &mut Test) {
    let n = id(rt, "vault-search");
    rt.view_mut().focus(Some(n), true);
    update(rt);
}
fn focused(rt: &Test, i: usize) {
    assert_eq!(rt.view().focused(), Some(id(rt, &format!("account-{i}"))));
    assert_eq!(rt.program.selected_index(), Some(i));
}
fn offset(rt: &Test) -> f32 {
    rt.view().scroll_offset(nodes(rt, "entry-list")[0]).1
}

#[test]
fn second_card_opens_the_second_account() {
    let mut rt = setup("grid", 1260.);
    let rows = nodes(&rt, "entry-row");
    let a = rect(&rt, rows[0]);
    let b = rect(&rt, rows[1]);
    let second = rt.program.shown_indices()[1];
    let port = rect(&rt, nodes(&rt, "entry-list")[0]);
    send(
        &mut rt,
        Event::PointerMoved {
            x: port.x + port.width * 0.65,
            y: a.y + 25.,
        },
    );
    button(&mut rt, true);
    button(&mut rt, false);
    assert_eq!(rt.program.selected_index(), Some(second), "{a:?} {b:?}");
    assert_eq!((a.y, b.x - a.x - a.width), (b.y, 12.));
    assert!(rt.program.detail_open());
    assert_eq!(rt.program.selected_title(), Some("GitHub"));
    assert!(
        rt.accessibility("Preview", true)
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("GitHub, alex-example"))
    );
    key(&mut rt, Key::Escape);
    focused(&rt, second);
}

#[test]
fn keyboard_crosses_windows_and_restores_the_same_account() {
    let mut rt = setup("long-grid", 1260.);
    focus_search(&mut rt);
    let shown = rt.program.shown_indices().to_vec();
    for (keycode, index) in [
        (Key::Down, 0),
        (Key::Right, 1),
        (Key::Right, 1),
        (Key::Down, 3),
        (Key::Left, 2),
        (Key::Left, 2),
        (Key::Up, 0),
        (Key::End, 1999),
        (Key::Home, 0),
        (Key::End, 1999),
    ] {
        key(&mut rt, keycode);
        focused(&rt, shown[index]);
        assert!(!rt.program.detail_open());
    }
    assert!(nodes(&rt, "entry-row").len() < 40);
    let y = offset(&rt);
    assert!(y > 50000.);
    key(&mut rt, Key::Enter);
    assert!(rt.program.detail_open());
    assert_eq!(
        rt.view().focused(),
        Some(nodes(&rt, "vault-back-button")[0])
    );
    key(&mut rt, Key::Enter);
    focused(&rt, shown[1999]);
    assert!((offset(&rt) - y).abs() <= 1.);
    for width in [960., 961.] {
        send(
            &mut rt,
            Event::Resized {
                width,
                height: 600.,
                scale: 1.,
            },
        );
        focused(&rt, shown[1999]);
        let rows = nodes(&rt, "entry-row");
        assert_eq!(rect(&rt, rows[0]).y == rect(&rt, rows[1]).y, width > 960.);
        assert!(rect(&rt, rt.view().focused().unwrap()).y < 448.);
    }
}

#[test]
fn narrow_focus_is_not_activation_and_removed_accounts_cannot_open() {
    let mut rt = setup("grid", 390.);
    focus_search(&mut rt);
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Down);
    let second = rt.program.shown_indices()[1];
    focused(&rt, second);
    assert!(!rt.program.detail_open());
    key(&mut rt, Key::Enter);
    assert!(rt.program.detail_open());
    key(&mut rt, Key::Escape);
    focused(&rt, second);
    message(&mut rt, Msg::Search("does not exist".into()));
    assert_eq!(rt.program.selected_index(), None);
    assert_eq!(rt.view().focused(), Some(id(&rt, "vault-search")));
    message(&mut rt, Msg::Select(second));
    assert!(!rt.program.detail_open());
    message(&mut rt, Msg::ClearSearch);
    key(&mut rt, Key::Enter);
    message(&mut rt, Msg::Lock);
    message(&mut rt, Msg::Select(second));
    assert!(!rt.program.detail_open());
    assert!(nodes(&rt, "entry-row").is_empty());
}

#[test]
fn filters_keep_query_and_identity_through_empty_and_sort() {
    use sesame::Collection::*;
    let mut rt = setup("grid", 1260.);
    message(&mut rt, Msg::Search("google studio.test".into()));
    assert_eq!(rt.program.shown_indices(), [5]);
    message(&mut rt, Msg::Collection(Folder("Personal")));
    assert_eq!(rt.program.shown_count(), 0);
    assert_eq!(nodes(&rt, "empty-vault").len(), 1);
    message(&mut rt, Msg::ClearFilters);
    message(&mut rt, Msg::Grid(false));
    message(&mut rt, Msg::Sort(2));
    assert_eq!(rt.program.query(), "google studio.test");
    assert_eq!(rt.program.shown_indices(), [5]);
    focus_search(&mut rt);
    key(&mut rt, Key::Enter);
    assert_eq!(rt.program.selected_index(), Some(5));
    let tree = rt.accessibility("Preview", true);
    assert!(
        tree.nodes
            .iter()
            .any(|(_, n)| n.label() == Some("Google, alex@studio.test"))
    );
    let doc = &rt.view().doc;
    let card = nodes(&rt, "login-card-area")[0];
    assert!(
        doc.descendants(card)
            .iter()
            .any(|&n| doc.text(n) == Some("alex@studio.test"))
    );
    key(&mut rt, Key::Escape);
    key(&mut rt, Key::Escape);
    assert!(rt.program.query().is_empty());
    let by_date = rt.program.shown_indices().to_vec();
    message(&mut rt, Msg::Sort(0));
    assert_ne!(rt.program.shown_indices(), by_date);
    message(&mut rt, Msg::Grid(true));
    message(&mut rt, Msg::Collection(Favourites));
    assert_eq!(rt.program.shown_count(), 3);
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Right);
    key(&mut rt, Key::Down);
    let last = rt.program.shown_indices()[2];
    focused(&rt, last);
    key(&mut rt, Key::Right);
    focused(&rt, last);
    message(&mut rt, Msg::ToggleFavourite(last));
    assert_eq!(rt.program.selected_index(), None);
    assert_eq!(rt.view().focused(), Some(id(&rt, "vault-search")));
    assert_eq!(rt.program.shown_count(), 2);
    message(&mut rt, Msg::Select(last));
    assert!(!rt.program.detail_open());
}

#[test]
fn dragging_scrolling_and_recycling_keep_hits_bound_to_the_account() {
    let mut rt = setup("long-grid", 1260.);
    let list = nodes(&rt, "entry-list")[0];
    let point = Event::PointerMoved { x: 800., y: 100. };
    send(&mut rt, point.clone());
    button(&mut rt, true);
    send(&mut rt, Event::Scroll { dx: 0., dy: 4000. });
    button(&mut rt, false);
    assert!(offset(&rt) > 3000.);
    assert!(!rt.program.detail_open());
    assert!(rt.view_mut().begin_touch_pan(800., 100.));
    assert!(rt.view_mut().touch_pan_by(0., 900.));
    rt.view_mut().end_touch_pan();
    update(&mut rt);
    let before = offset(&rt);
    let thumb = rt
        .view()
        .scrollers()
        .iter()
        .find(|s| s.node == list)
        .unwrap()
        .thumb(true, 5.)
        .unwrap();
    send(
        &mut rt,
        Event::PointerMoved {
            x: thumb.x + 2.,
            y: thumb.y + 3.,
        },
    );
    button(&mut rt, true);
    send(&mut rt, Event::PointerMoved { x: 800., y: 300. });
    button(&mut rt, false);
    assert!(offset(&rt) > before);
    assert!(!rt.program.detail_open());
    let window = rt.view().doc.virtual_window(list).unwrap();
    let port = rect(&rt, list);
    let (slot, target) = nodes(&rt, "entry-row-main")
        .into_iter()
        .enumerate()
        .find(|(slot, n)| {
            let r = rect(&rt, *n);
            slot % 2 == 1 && r.y > port.y && r.y + r.height < port.y + port.height
        })
        .unwrap();
    let account = rt.program.shown_indices()[window.range.start * 2 + slot];
    let before = offset(&rt);
    let r = rect(&rt, target);
    send(
        &mut rt,
        Event::PointerMoved {
            x: r.x + 10.,
            y: r.y + 10.,
        },
    );
    button(&mut rt, true);
    button(&mut rt, false);
    assert_eq!(rt.program.selected_index(), Some(account));
    key(&mut rt, Key::Escape);
    focused(&rt, account);
    assert!((offset(&rt) - before).abs() <= 1.);
}

#[test]
fn lock_and_result_changes_cancel_pending_activation() {
    let mut rt = setup("grid", 1260.);
    for msg in [
        Msg::Search("studio".into()),
        Msg::Sort(1),
        Msg::Grid(false),
        Msg::Lock,
    ] {
        send(&mut rt, Event::PointerMoved { x: 155., y: 76. });
        button(&mut rt, true);
        message(&mut rt, msg);
        button(&mut rt, false);
        assert!(!rt.program.detail_open());
    }
    assert!(rt.program.query().is_empty());
    assert_eq!(rt.program.selected_index(), None);
    assert!(nodes(&rt, "entry-row").is_empty());
}

#[test]
fn slash_focus_and_typing_do_not_replay_a_shortcut() {
    let mut rt = setup("grid", 1260.);
    key(&mut rt, Key::Char('/'));
    assert_eq!(rt.view().focused(), Some(id(&rt, "vault-search")));
    send(
        &mut rt,
        Event::Key(KeyEvent {
            key: Key::Char('/'),
            pressed: true,
            repeat: false,
            text: Some("/".into()),
            modifiers: Default::default(),
        }),
    );
    assert_eq!(rt.program.query(), "/");
}

#[test]
fn mounting_depends_on_viewport_and_incremental_layout_matches_fresh() {
    let mut counts = Vec::new();
    for count in [100, 2000] {
        let mut rt = setup("long-grid", 1260.);
        rt.program = Desktop::overview(false, true, count);
        message(&mut rt, Msg::Grid(true));
        let list = nodes(&rt, "entry-list")[0];
        let window = rt.view().doc.virtual_window(list).unwrap();
        assert_eq!(window.count, count / 2);
        counts.push(window.range.len());
        assert!(window.range.len() <= 10);
    }
    assert_eq!(counts[0], counts[1]);
    let mut rt = setup("grid", 1260.);
    let mut fresh = setup("grid", 1260.);
    let mut c = Canvas::new(1260, 600, 1., latticeui::style::value::Rgba::WHITE);
    let mut other = Canvas::new(1260, 600, 1., latticeui::style::value::Rgba::WHITE);
    fresh.draw(&mut other);
    rt.draw(&mut c);
    for width in [960., 961., 1260.] {
        send(
            &mut rt,
            Event::Resized {
                width,
                height: 600.,
                scale: 1.,
            },
        );
        rt.draw(&mut c);
    }
    assert!(c.to_png() == other.to_png());
}

#[test]
fn stale_copy_actions_cannot_cross_selection_or_lock() {
    let mut rt = setup("grid", 1260.);
    let first = id(&rt, "account-0");
    click(&mut rt, first);
    message(&mut rt, Msg::CopyPassword(1));
    message(&mut rt, Msg::CopyUsername(usize::MAX));
    assert!(rt.take_clipboard().is_empty());
    message(&mut rt, Msg::CopyPassword(0));
    assert!(rt.take_clipboard().is_empty());
    let copy = rt
        .view()
        .doc
        .descendants(rt.view().doc.root())
        .into_iter()
        .find(|&n| {
            rt.view()
                .doc
                .element(n)
                .is_some_and(|e| e.get_attr("aria-label") == Some("Copy password"))
        })
        .unwrap();
    rt.apply(vec![latticeui::view::Action::Click(copy)]);
    assert_eq!(rt.take_clipboard().len(), 1);
    message(&mut rt, Msg::Lock);
    message(&mut rt, Msg::CopyPassword(0));
    assert!(rt.take_clipboard().is_empty());
}

#[test]
fn resize_follows_the_focused_button_even_before_activation() {
    let mut rt = setup("grid", 1260.);
    let account = rt.program.shown_indices()[3];
    let name = format!("account-{account}");
    let target = id(&rt, &name);
    rt.view_mut().focus(Some(target), true);
    for width in [960., 961.] {
        send(
            &mut rt,
            Event::Resized {
                width,
                height: 600.,
                scale: 1.,
            },
        );
        assert_eq!(rt.view().focused(), Some(id(&rt, &name)));
        assert!(!rt.program.detail_open());
    }
    key(&mut rt, Key::Enter);
    assert_eq!(rt.program.selected_index(), Some(account));
}

fn click(rt: &mut Test, n: usize) {
    let r = rt
        .view()
        .frame()
        .unwrap()
        .layout
        .matrix(n)
        .bounds(rect(rt, n));
    send(
        rt,
        Event::PointerMoved {
            x: r.x + r.width / 2.,
            y: r.y + r.height / 2.,
        },
    );
    button(rt, true);
    button(rt, false);
}
fn ring(rt: &Test) -> bool {
    rt.view().focused().is_some_and(|n| {
        rt.view()
            .doc
            .state(n)
            .contains(latticeui::dom::State::FOCUS_VISIBLE)
    })
}
fn controls() -> Test {
    let mut rt = setup("grid", 1260.);
    rt.view_mut().stylist.add_stylesheet(Stylesheet::parse(
        "
    .vault-list-tools{display:flex!important;gap:12px}
    .vault-list-tools button{height:36px;width:90px}
    .vault-segments{display:flex;position:relative;gap:4px;padding:3px}
    .segment-marker{position:absolute;left:0;top:0;pointer-events:none}
    .segment-marker[data-moving]{transition:transform .28s linear,width .28s linear}
    .choice-menu{position:absolute;z-index:5;display:grid;align-content:start}
    .choice-menu button{height:32px}
    @media(prefers-reduced-motion:reduce){.segment-marker{transition:none!important}}
    ",
    ));
    send(
        &mut rt,
        Event::Resized {
            width: 1260.,
            height: 600.,
            scale: 1.,
        },
    );
    rt
}
#[test]
fn pointer_menu_and_back_keep_focus_without_keyboard_rings() {
    let mut rt = controls();
    let filter = id(&rt, "filter");
    click(&mut rt, filter);
    assert_eq!(rt.view().focused(), Some(id(&rt, "filter-0")));
    assert!(!ring(&rt));
    key(&mut rt, Key::Down);
    assert_eq!(rt.view().focused(), Some(id(&rt, "filter-1")));
    assert!(ring(&rt));
    key(&mut rt, Key::Escape);
    assert!(ring(&rt));
    let sort = id(&rt, "sort");
    click(&mut rt, sort);
    assert!(!ring(&rt));
    let option = id(&rt, "sort-1");
    click(&mut rt, option);
    assert_eq!(rt.view().focused(), Some(id(&rt, "sort")));
    assert!(!ring(&rt));
    key(&mut rt, Key::Enter);
    assert!(ring(&rt));
    key(&mut rt, Key::Escape);
    let account = rt.program.shown_indices()[1];
    let row = id(&rt, &format!("account-{account}"));
    click(&mut rt, row);
    let back = id(&rt, "back");
    assert_eq!(rt.view().focused(), Some(back));
    assert!(!ring(&rt));
    click(&mut rt, back);
    focused(&rt, account);
    assert!(!ring(&rt));
    key(&mut rt, Key::Left);
    assert!(ring(&rt));
}

#[test]
fn markers_follow_measured_buttons_and_leave_with_the_overview() {
    let mut rt = controls();
    assert_eq!(nodes(&rt, "segment-marker").len(), 3);
    let n = nodes(&rt, "entry-row-main")[0];
    click(&mut rt, n);
    assert_eq!(nodes(&rt, "segment-marker").len(), 1);
    message(&mut rt, Msg::Lock);
    assert!(nodes(&rt, "segment-marker").is_empty());
}
#[test]
fn opening_is_an_inert_sibling_of_the_live_masked_form() {
    let mut rt = setup("locked", 1260.);
    let scene = nodes(&rt, "opening-scene");
    assert_eq!(scene.len(), 1);
    assert_eq!(
        rt.view()
            .doc
            .element(scene[0])
            .unwrap()
            .get_attr("aria-hidden"),
        Some("true")
    );
    let input = id(&rt, "master-password");
    assert_eq!(rt.view().focused(), Some(input));
    let handle = rt.view().doc.handle(scene[0]).unwrap();
    message(&mut rt, Msg::Unlock);
    assert_eq!(rt.view().doc.resolve(handle), Some(scene[0]));
    assert_eq!(rt.view().focused(), Some(input));
    message(&mut rt, Msg::Password("fictional".into()));
    assert_eq!(rt.view().doc.resolve(handle), Some(scene[0]));
    assert_eq!(
        rt.view().doc.element(input).unwrap().get_attr("value"),
        None
    );
    key(&mut rt, Key::Enter);
    assert!(rt.view().doc.resolve(handle).is_none());
    assert_eq!(nodes(&rt, "entry-list").len(), 1);
}

fn draw_at(rt: &mut Test, canvas: &mut Canvas, ms: u64) {
    let now = rt.view().origin() + std::time::Duration::from_millis(ms);
    rt.view_mut().tick(now);
    sesame::selection::place_markers(rt);
    rt.draw(canvas);
}

fn painted(rt: &Test, n: usize) -> Rect {
    let r = rect(rt, n);
    let s = rt.view().frame().unwrap().styles.style(n).unwrap();
    s.transform.at(r, s.transform_origin).bounds(r)
}

fn reduce_motion(rt: &mut Test) {
    send(
        rt,
        Event::Settings(latticeui::platform::Settings {
            reduced_motion: true,
            ..Default::default()
        }),
    );
}

#[test]
fn highlight_retargets_in_flight_and_snaps_on_mount_resize_and_reduced_motion() {
    let mut rt = controls();
    let mut c = Canvas::new(1260, 600, 1., Rgba::WHITE);
    draw_at(&mut rt, &mut c, 0);
    let mark = nodes(&rt, "segment-marker")[1];
    let group = nodes(&rt, "collections")[0];
    let buttons: Vec<_> = rt
        .view()
        .doc
        .descendants(group)
        .into_iter()
        .filter(|&n| rt.view().doc.element(n).is_some_and(|e| e.tag == "button"))
        .collect();
    let first = rect(&rt, buttons[0]);
    let second = rect(&rt, buttons[1]);
    assert!(first.width > 0. && second.x > first.x);
    assert_eq!(painted(&rt, mark), first);
    click(&mut rt, buttons[1]);
    draw_at(&mut rt, &mut c, 0);
    assert_eq!(painted(&rt, mark), first);
    draw_at(&mut rt, &mut c, 140);
    let mid = painted(&rt, mark);
    assert!((mid.x - (first.x + second.x) * 0.5).abs() < 0.1, "{mid:?}");
    click(&mut rt, buttons[0]);
    draw_at(&mut rt, &mut c, 140);
    assert_eq!(painted(&rt, mark), mid);
    draw_at(&mut rt, &mut c, 440);
    assert_eq!(painted(&rt, mark), first);
    reduce_motion(&mut rt);
    click(&mut rt, buttons[1]);
    draw_at(&mut rt, &mut c, 440);
    assert_eq!(painted(&rt, mark), second);
    for width in [960., 1260.] {
        send(
            &mut rt,
            Event::Resized {
                width,
                height: 600.,
                scale: 1.,
            },
        );
        draw_at(&mut rt, &mut c, 450);
        assert_eq!(
            nodes(&rt, "segment-marker").len(),
            if width > 960. { 3 } else { 1 }
        );
    }
    let fresh = nodes(&rt, "segment-marker")[1];
    assert_eq!(painted(&rt, fresh), second);
    assert_eq!(
        rt.view()
            .doc
            .element(fresh)
            .unwrap()
            .get_attr("data-moving"),
        None
    );
}

#[test]
fn opening_moves_once_and_reduced_motion_starts_at_the_final_frame() {
    let mut c = Canvas::new(1260, 600, 1., Rgba::WHITE);
    for reduced in [false, true] {
        let mut rt = setup("locked", 1260.);
        rt.view_mut().stylist.add_stylesheet(Stylesheet::parse(":root{--space-5:24px;--space-7:40px;--t-slow:.7s;--t-fast:.16s;--t-mid:.28s;--ease-out:linear;--ease-inout:linear}"));
        rt.view_mut()
            .stylist
            .add_stylesheet(Stylesheet::parse(include_str!("../../src/opening.css")));
        if reduced {
            reduce_motion(&mut rt);
        }
        let keyhole = nodes(&rt, "keyhole")[0];
        let river = nodes(&rt, "river")[0];
        draw_at(&mut rt, &mut c, 0);
        let full = rect(&rt, keyhole);
        assert!(full.width > 0.);
        assert_eq!(painted(&rt, keyhole).width == full.width, reduced);
        assert_eq!(rect(&rt, river).height == full.height, reduced);
        draw_at(&mut rt, &mut c, 350);
        let middle = painted(&rt, keyhole).width;
        if !reduced {
            assert!(middle > 0.9 * full.width && middle < full.width);
            assert!((rect(&rt, river).height - full.height / 2.).abs() <= 1.);
        }
        message(&mut rt, Msg::Password("fictional".into()));
        draw_at(&mut rt, &mut c, 350);
        assert_eq!(painted(&rt, keyhole).width, middle);
        draw_at(&mut rt, &mut c, 900);
        assert_eq!(painted(&rt, keyhole), full);
        assert_eq!(rect(&rt, river).height, full.height);
        assert_eq!(rt.view().focused(), Some(id(&rt, "master-password")));
    }
}

fn ctrl(rt: &mut Test, ch: char) {
    send(
        rt,
        Event::Key(KeyEvent {
            key: Key::Char(ch),
            pressed: true,
            repeat: false,
            text: None,
            modifiers: latticeui::platform::Modifiers {
                ctrl: true,
                ..Default::default()
            },
        }),
    );
}

#[test]
fn settings_selection_changes_panel_and_lock_removes_every_moving_control() {
    let mut rt = controls();
    message(&mut rt, Msg::Navigate(sesame::Page::Settings));
    assert!(nodes(&rt, "entry-list").is_empty());
    assert_eq!(nodes(&rt, "segment-marker").len(), 3);
    let general = id(&rt, "settings-tab-general");
    rt.view_mut().focus(Some(general), true);
    key(&mut rt, Key::Down);
    assert_eq!(rt.view().focused(), Some(id(&rt, "settings-tab-security")));
    let markers = nodes(&rt, "segment-marker");
    assert_eq!(markers.len(), 4);
    for class in ["auto-lock-options", "clipboard-clear-options"] {
        let group = nodes(&rt, class);
        assert_eq!(group.len(), 1);
        assert!(
            markers
                .iter()
                .any(|&marker| rt.view().doc.parent(marker) == Some(group[0]))
        );
    }
    let data = id(&rt, "settings-tab-data");
    click(&mut rt, data);
    assert_eq!(rt.view().focused(), Some(id(&rt, "settings-tab-data")));
    assert_eq!(nodes(&rt, "diagnostics-detail").len(), 1);
    assert_eq!(nodes(&rt, "segment-marker").len(), 2);
    key(&mut rt, Key::Home);
    let dark = id(&rt, "theme-dark");
    click(&mut rt, dark);
    assert!(!ring(&rt));
    assert!(rt.program.dark && rt.view().stylist.env.dark);
    ctrl(&mut rt, 't');
    assert!(!rt.program.dark && !rt.view().stylist.env.dark);
    assert_eq!(
        rt.view()
            .doc
            .element(dark)
            .unwrap()
            .get_attr("aria-pressed"),
        Some("false")
    );
    ctrl(&mut rt, 'l');
    assert!(nodes(&rt, "segment-marker").is_empty());
    assert!(nodes(&rt, "settings-view").is_empty());
    assert_eq!(rt.view().focused(), Some(id(&rt, "master-password")));
    ctrl(&mut rt, 't');
    assert!(rt.program.dark && rt.view().stylist.env.dark);
    assert_eq!(rt.view().focused(), Some(id(&rt, "master-password")));
}

#[test]
fn context_second_card() {
    let mut rt = setup("long-grid", 1260.);
    let list = id(&rt, "results");
    assert!(rt.view_mut().scroll_to_index(list, 895));
    update(&mut rt);
    let account = rt.program.shown_indices()[1791];
    let b = rect(&rt, id(&rt, &format!("account-{account}")));
    send(
        &mut rt,
        Event::PointerMoved {
            x: b.x + 15.,
            y: b.y + 20.,
        },
    );
    for pressed in [true, false] {
        send(
            &mut rt,
            Event::PointerButton {
                button: Button::Right,
                pressed,
            },
        );
    }
    assert!(!rt.program.detail_open());
    assert_eq!(nodes(&rt, "entry-context-menu").len(), 1);
}

fn context_at(rt: &mut Test, i: usize) {
    let n = id(rt, &format!("account-{i}"));
    let b = painted(rt, n);
    send(
        rt,
        Event::PointerMoved {
            x: b.x + 17.,
            y: b.y + 19.,
        },
    );
    for pressed in [true, false] {
        send(
            rt,
            Event::PointerButton {
                button: Button::Right,
                pressed,
            },
        );
    }
    assert_eq!(rt.view().focused(), Some(id(rt, "account-open")));
    assert!(!ring(rt));
}
#[test]
fn keyboard_folders_and_favourite_actions() {
    let mut rt = setup("grid", 1260.);
    let i = rt.program.shown_indices()[1];
    context_at(&mut rt, i);
    let old = rt.view().doc.handle(id(&rt, "account-open")).unwrap();
    key(&mut rt, Key::End);
    assert_eq!(rt.view().focused(), Some(id(&rt, "account-move")));
    key(&mut rt, Key::Right);
    assert_eq!(rt.view().focused(), Some(id(&rt, "destination-0")));
    key(&mut rt, Key::Escape);
    assert_eq!(rt.view().focused(), Some(id(&rt, "account-move")));
    key(&mut rt, Key::Escape);
    assert_eq!(rt.view().focused(), Some(id(&rt, &format!("account-{i}"))));
    assert!(rt.view().doc.resolve(old).is_none());
    key(&mut rt, Key::Menu);
    key(&mut rt, Key::Char('m'));
    key(&mut rt, Key::Right);
    key(&mut rt, Key::Char('w'));
    assert_eq!(rt.view().focused(), Some(id(&rt, "destination-1")));
    key(&mut rt, Key::Space);
    assert!(nodes(&rt, "entry-context-menu").is_empty());
    message(&mut rt, Msg::Collection(sesame::Collection::Folder("Work")));
    assert!(rt.program.shown_indices().contains(&i));
    context_at(&mut rt, i);
    let star = id(&rt, "account-star");
    let initial = rt
        .view()
        .doc
        .element(star)
        .unwrap()
        .get_attr("aria-checked")
        == Some("true");
    key(&mut rt, Key::Down);
    assert_eq!(rt.view().focused(), Some(star));
    key(&mut rt, Key::Enter);
    context_at(&mut rt, i);
    let star = id(&rt, "account-star");
    assert_eq!(
        rt.view()
            .doc
            .element(star)
            .unwrap()
            .get_attr("aria-checked")
            == Some("true"),
        !initial
    );
    let tree = rt.accessibility("Preview", true);
    assert!(tree.nodes.iter().any(|(_, n)| n.role()
        == latticeui::accesskit::Role::MenuItemCheckBox
        && n.toggled()
            == Some(if initial {
                latticeui::accesskit::Toggled::False
            } else {
                latticeui::accesskit::Toggled::True
            })));
    let count = rt.program.shown_count();
    key(&mut rt, Key::End);
    key(&mut rt, Key::Right);
    assert!(
        rt.accessibility("Preview", true)
            .nodes
            .into_iter()
            .any(
                |(_, n)| n.role() == latticeui::accesskit::Role::MenuItemRadio
                    && n.label() == Some("Work")
                    && n.toggled() == Some(latticeui::accesskit::Toggled::True)
            )
    );
    key(&mut rt, Key::End);
    key(&mut rt, Key::Enter);
    assert_eq!(rt.program.shown_count(), count - 1);
    assert!(!rt.program.shown_indices().contains(&i));
    assert_eq!(rt.view().focused(), Some(id(&rt, "vault-search")));
    assert!(rt.take_clipboard().is_empty());
}
#[test]
fn replace_dismiss_lock_and_late_access() {
    let mut rt = setup("grid", 1260.);
    let a = rt.program.shown_indices()[0];
    let b = rt.program.shown_indices()[1];
    context_at(&mut rt, a);
    let action = rt
        .accessibility("test", true)
        .nodes
        .into_iter()
        .find(|(_, n)| n.label() == Some("Open details"))
        .unwrap()
        .0;
    context_at(&mut rt, b);
    send(
        &mut rt,
        Event::Access(platform::AccessRequest {
            target: action.0,
            action: platform::AccessAction::Click,
        }),
    );
    assert!(!rt.program.detail_open());
    key(&mut rt, Key::Enter);
    assert_eq!(rt.program.selected_index(), Some(b));
    assert!(rt.program.detail_open());
    key(&mut rt, Key::Escape);
    context_at(&mut rt, b);
    let n = id(&rt, &format!("account-{a}"));
    click(&mut rt, n);
    assert!(!rt.program.detail_open());
    assert!(nodes(&rt, "entry-context-menu").is_empty());
    let r = painted(&rt, n);
    send(
        &mut rt,
        Event::TouchDown {
            id: 4,
            x: r.x + 15.,
            y: r.y + 10.,
        },
    );
    assert!(rt.task_deadline().is_some());
    ctrl(&mut rt, 'l');
    rt.advance(latticeui::view::HOLD_DELAY);
    send(&mut rt, Event::TouchUp { id: 4 });
    assert!(nodes(&rt, "entry-row").is_empty());
    assert!(nodes(&rt, "entry-context-menu").is_empty());
    assert!(rt.task_deadline().is_none());
}
#[test]
fn keyboard_menu_is_modal_and_restores_the_deep_offset() {
    let mut rt = setup("long-grid", 1260.);
    let list = id(&rt, "results");
    rt.view_mut().scroll_to_index(list, 895);
    update(&mut rt);
    let account = rt.program.shown_indices()[1791];
    let row = id(&rt, &format!("account-{account}"));
    let y = offset(&rt);
    context_at(&mut rt, account);
    send(&mut rt, Event::PointerMoved { x: 180., y: 170. });
    send(&mut rt, Event::Scroll { dx: 0., dy: 120. });
    key(&mut rt, Key::PageDown);
    key(&mut rt, Key::Escape);
    assert_eq!(rt.view().focused(), Some(row));
    assert_eq!(offset(&rt), y);
}

#[test]
fn recycled_anchor_rejects_late_keyboard_and_accessibility_commands() {
    let mut rt = setup("long-grid", 1260.);
    let i = rt.program.shown_indices()[1];
    context_at(&mut rt, i);
    let action = rt
        .accessibility("Preview", true)
        .nodes
        .into_iter()
        .find(|(_, n)| n.label() == Some("Open details"))
        .unwrap()
        .0;
    let list = id(&rt, "results");
    assert!(rt.view_mut().scroll_to_index(list, 945));
    assert!(
        !rt.accessibility("Preview", true)
            .nodes
            .into_iter()
            .any(|(id, _)| id == action)
    );
    send(
        &mut rt,
        Event::Access(platform::AccessRequest {
            target: action.0,
            action: platform::AccessAction::Click,
        }),
    );
    key(&mut rt, Key::Enter);
    assert!(!rt.program.detail_open());
    assert!(nodes(&rt, "entry-context-menu").is_empty());
}
#[test]
fn tab_both_directions_and_partial_last_row() {
    for shift in [false, true] {
        let mut rt = setup("grid", 1260.);
        let i = rt.program.shown_indices()[1];
        context_at(&mut rt, i);
        send(
            &mut rt,
            Event::Key(KeyEvent {
                key: Key::Tab,
                pressed: true,
                repeat: false,
                modifiers: platform::Modifiers {
                    shift,
                    ..Default::default()
                },
                text: None,
            }),
        );
        assert!(nodes(&rt, "entry-context-menu").is_empty());
        assert!(rt.view().focused().is_some());
        assert!(!rt.program.detail_open());
        message(&mut rt, Msg::Collection(sesame::Collection::Favourites));
        let count = rt.program.shown_count();
        assert_eq!(count, 3);
        {
            let last = rt.program.shown_indices()[count - 1];
            context_at(&mut rt, last);
            key(&mut rt, Key::Enter);
            assert_eq!(rt.program.selected_index(), Some(last));
        }
    }
}
#[cfg(feature = "bench-metrics")]
#[test]
fn opening_and_dismissing_keep_virtual_rows_mounted() {
    let mut rt = setup("long-grid", 1260.);
    rt.track_element_class("entry-row");
    let handles = |rt: &Test| {
        nodes(rt, "entry-row")
            .into_iter()
            .map(|n| rt.view().doc.handle(n).unwrap())
            .collect::<Vec<_>>()
    };
    let before = handles(&rt);
    let i = rt.program.shown_indices()[1];
    context_at(&mut rt, i);
    assert_eq!(
        rt.last_dispatch_metrics()
            .patch_counts
            .tracked_elements_built,
        0
    );
    assert_eq!(handles(&rt), before);
    key(&mut rt, Key::Escape);
    assert_eq!(
        rt.last_dispatch_metrics()
            .patch_counts
            .tracked_elements_built,
        0
    );
    assert_eq!(handles(&rt), before);
}

#[test]
fn lock_replaces_the_half_open_menu_on_the_next_frame() {
    let mut rt = setup("grid", 1260.);
    rt.view_mut().stylist.add_stylesheet(Stylesheet::parse("@keyframes enter{from{opacity:0;transform:translateY(-3px)}to{opacity:1;transform:none}}.entry-context-menu{background:red;width:280px;height:184px;animation:enter 160ms linear both}"));
    let mut c = Canvas::new(1260, 600, 1., Rgba::WHITE);
    draw_at(&mut rt, &mut c, 0);
    let i = rt.program.shown_indices()[1];
    context_at(&mut rt, i);
    let menu = id(&rt, "account-actions");
    draw_at(&mut rt, &mut c, 0);
    draw_at(&mut rt, &mut c, 80);
    let opacity = rt
        .view()
        .frame()
        .unwrap()
        .styles
        .style(menu)
        .unwrap()
        .opacity;
    assert!((opacity - 0.5).abs() < 0.01);
    let old = rt.view().doc.handle(id(&rt, "account-open")).unwrap();
    ctrl(&mut rt, 'l');
    draw_at(&mut rt, &mut c, 81);
    assert_eq!(rt.view().focused(), Some(id(&rt, "master-password")));
    assert!(nodes(&rt, "entry-context-menu").is_empty() && nodes(&rt, "entry-row").is_empty());
    assert!(rt.view().doc.resolve(old).is_none());
    assert!(
        rt.accessibility("locked", true)
            .nodes
            .into_iter()
            .all(|(id, n)| id.0 != old.generation()
                && !n.supports_action(latticeui::accesskit::Action::ShowContextMenu))
    );
    let mut full = Canvas::new(1260, 600, 1., Rgba::WHITE);
    full.draw(&rt.view().frame().unwrap().display_list);
    let (mut a, mut b) = (vec![], vec![]);
    c.write_argb8888(&mut a);
    full.write_argb8888(&mut b);
    assert!(a == b);
}

#[test]
fn queued_back_cannot_dismiss_a_new_detail() {
    let mut rt = setup("long-grid", 1260.);
    focus_search(&mut rt);
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Enter);
    rt.context()
        .after(std::time::Duration::from_secs(1), Msg::Back)
        .unwrap();
    key(&mut rt, Key::Escape);
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Enter);
    let current = rt.program.selected_index();
    rt.advance(std::time::Duration::from_secs(1));
    assert!(rt.program.detail_open());
    assert_eq!(rt.program.selected_index(), current);
    assert_eq!(rt.view().focused(), Some(id(&rt, "back")));
}

#[test]
fn narrow_detail_unmounts_the_inactive_collection() {
    let mut rt = setup("long-grid", 390.);
    focus_search(&mut rt);
    key(&mut rt, Key::Down);
    key(&mut rt, Key::End);
    let last = rt.program.selected_index().unwrap();
    let before = offset(&rt);
    key(&mut rt, Key::Enter);
    assert!(nodes(&rt, "entry-row").is_empty());
    key(&mut rt, Key::Escape);
    focused(&rt, last);
    assert!((offset(&rt) - before).abs() <= 1.);
}

#[test]
fn deep_second_card_returns_before_the_next_input() {
    let mut rt = setup("long-grid", 1260.);
    let list = id(&rt, "results");
    assert!(rt.view_mut().scroll_to_index(list, 895));
    update(&mut rt);
    let i = rt.program.shown_indices()[1791];
    let next = rt.program.shown_indices()[1793];
    let before = offset(&rt);
    let y = rect(&rt, id(&rt, &format!("account-{i}"))).y;
    context_at(&mut rt, i);
    key(&mut rt, Key::Enter);
    for code in [Key::Escape, Key::Down, Key::Enter] {
        let back = code == Key::Escape;
        sesame::dispatch(
            &mut rt,
            &Event::Key(KeyEvent {
                key: code,
                pressed: true,
                repeat: false,
                text: None,
                modifiers: Default::default(),
            }),
        );
        if back {
            focused(&rt, i);
            assert!((offset(&rt) - before).abs() <= 1.);
            assert!((rect(&rt, rt.view().focused().unwrap()).y - y).abs() <= 1.);
        }
    }
    assert!(rt.program.detail_open());
    assert_eq!(rt.program.selected_index(), Some(next));
}

fn accessible_click(rt: &mut Test, target: u64) {
    send(
        rt,
        Event::Access(platform::AccessRequest {
            target,
            action: platform::AccessAction::Click,
        }),
    );
}

fn accessible_control(rt: &mut Test, label: &str) -> u64 {
    rt.accessibility("Preview", true)
        .nodes
        .into_iter()
        .find(|(_, n)| n.label() == Some(label))
        .unwrap()
        .0
        .0
}

#[test]
fn split_selection_retires_accessible_copy_actions() {
    let mut rt = setup("long-grid", 1260.);
    let first = rt.program.shown_indices()[0];
    let second = rt.program.shown_indices()[1];
    let mut retired = Vec::new();
    for account in [first, second, first] {
        let row = id(&rt, &format!("account-{account}"));
        let target = rt.view().doc.handle(row).unwrap().generation();
        rt.accessibility("Preview", true);
        accessible_click(&mut rt, target);
        assert!(rt.program.detail_open());
        assert_eq!(rt.program.selected_index(), Some(account));
        let username = accessible_control(&mut rt, "Copy username");
        let password = accessible_control(&mut rt, "Copy password");
        for &old in &retired {
            accessible_click(&mut rt, old);
            assert!(rt.take_clipboard().is_empty());
        }
        accessible_click(&mut rt, username);
        assert!(matches!(
            rt.take_clipboard().as_slice(),
            [ClipboardRequest::Copy {
                sensitive: false,
                ..
            }]
        ));
        accessible_click(&mut rt, password);
        assert!(
            matches!(rt.take_clipboard().as_slice(),[ClipboardRequest::Copy{sensitive:true,clear_after:Some(d),..}] if *d==std::time::Duration::from_secs(30))
        );
        retired.extend([username, password]);
    }
}

#[test]
fn accessibility_returns_to_the_second_card_and_revokes_old_copy_controls() {
    let mut rt = setup("long-grid", 1260.);
    let list = id(&rt, "results");
    assert!(rt.view_mut().scroll_to_index(list, 895));
    update(&mut rt);
    let account = rt.program.shown_indices()[1791];
    let row = id(&rt, &format!("account-{account}"));
    let token = rt.view().doc.handle(row).unwrap().generation();
    rt.accessibility("Preview", true);
    send(
        &mut rt,
        Event::Access(platform::AccessRequest {
            target: token,
            action: platform::AccessAction::ShowContextMenu,
        }),
    );
    let open = accessible_control(&mut rt, "Open details");
    accessible_click(&mut rt, open);
    assert_eq!(rt.program.selected_index(), Some(account));
    let old = accessible_control(&mut rt, "Copy password");
    accessible_click(&mut rt, old);
    assert!(
        matches!(rt.take_clipboard().as_slice(),[ClipboardRequest::Copy{sensitive:true,clear_after:Some(d),..}] if *d==std::time::Duration::from_secs(30))
    );
    let back = id(&rt, "back");
    let back = rt.view().doc.handle(back).unwrap().generation();
    accessible_click(&mut rt, back);
    focused(&rt, account);
    assert!(ring(&rt));
    key(&mut rt, Key::Enter);
    rt.accessibility("Preview", true);
    accessible_click(&mut rt, old);
    assert!(rt.take_clipboard().is_empty());
    ctrl(&mut rt, 'l');
    accessible_click(&mut rt, old);
    assert!(rt.take_clipboard().is_empty());
    assert_eq!(rt.view().focused(), Some(id(&rt, "master-password")));
}

#[test]
fn discarded_detail_and_resized_return_cannot_survive_lock() {
    use latticeui::view::PreparedFrame;
    let mut rt = setup("long-grid", 1260.);
    let list = id(&rt, "results");
    rt.view_mut().scroll_to_index(list, 895);
    update(&mut rt);
    let key_id = rt.program.shown_indices()[1791];
    context_at(&mut rt, key_id);
    key(&mut rt, Key::Enter);
    let c = Canvas::new(1260, 600, 1., Rgba::WHITE);
    let Some(PreparedFrame::Ready {
        frame_serial: detail,
        ..
    }) = rt.prepare(c.surface_info())
    else {
        panic!("detail")
    };
    let old = rt.view().doc.handle(id(&rt, "back")).unwrap();
    key(&mut rt, Key::Escape);
    send(
        &mut rt,
        Event::Resized {
            width: 960.,
            height: 600.,
            scale: 1.25,
        },
    );
    let mut resized = Canvas::new(1200, 750, 1.25, Rgba::WHITE);
    let Some(PreparedFrame::Ready {
        frame_serial: returned,
        ..
    }) = rt.prepare(resized.surface_info())
    else {
        panic!("return")
    };
    assert!(returned > detail);
    focused(&rt, key_id);
    assert!(rt.view().doc.resolve(old).is_none());
    let card = rt.view().focused().unwrap();
    let bounds = rt.view().visible_bounds(card).unwrap();
    let (x, y) = (bounds.x + 5., bounds.y + 5.);
    let old = rt.view().doc.handle(card).unwrap();
    rt.accessibility("Preview", true);
    send(&mut rt, Event::TouchDown { id: 31, x, y });
    assert!(rt.task_deadline().is_some());
    ctrl(&mut rt, 'l');
    let Some(PreparedFrame::Ready {
        frame_serial: locked,
        ..
    }) = rt.prepare(resized.surface_info())
    else {
        panic!("lock")
    };
    assert!(locked > returned);
    rt.draw(&mut resized);
    let mut reference = setup("locked", 960.);
    send(
        &mut reference,
        Event::Resized {
            width: 960.,
            height: 600.,
            scale: 1.25,
        },
    );
    let password = id(&reference, "master-password");
    reference.view_mut().scroll_into_view(password);
    update(&mut reference);
    assert!(reference.view().visible_bounds(password).is_some());
    let mut expected = Canvas::new(1200, 750, 1.25, Rgba::WHITE);
    reference.draw(&mut expected);
    let (mut a, mut b) = (vec![], vec![]);
    resized.write_argb8888(&mut a);
    expected.write_argb8888(&mut b);
    assert!(a == b);
    assert!(rt.view().doc.resolve(old).is_none());
    assert_eq!(rt.view().focused(), Some(id(&rt, "master-password")));
    assert!(
        !rt.accessibility("Preview", true)
            .nodes
            .into_iter()
            .any(|(i, n)| i.0 == old.generation()
                || n.supports_action(latticeui::accesskit::Action::ShowContextMenu))
    );
    rt.advance(latticeui::view::HOLD_DELAY);
    send(&mut rt, Event::TouchUp { id: 31 });
    assert!(rt.task_deadline().is_none() && rt.take_clipboard().is_empty());
    assert!(nodes(&rt, "entry-row").is_empty());
}

#[cfg(feature = "bench-metrics")]
#[test]
fn returning_builds_only_the_final_window() {
    for count in [100, 2000, 10000] {
        let mut rt = setup("long-grid", 1260.);
        rt.program = Desktop::overview(false, true, count);
        message(&mut rt, Msg::Grid(true));
        rt.track_element_class("entry-row");
        let list = id(&rt, "results");
        let pos = count * 9 / 10 - 9;
        rt.view_mut().scroll_to_index(list, pos / 2);
        update(&mut rt);
        let account = rt.program.shown_indices()[pos];
        let before = nodes(&rt, "entry-row").len();
        context_at(&mut rt, account);
        key(&mut rt, Key::Enter);
        let mut c = Canvas::new(1260, 600, 1., Rgba::WHITE);
        rt.draw(&mut c);
        key(&mut rt, Key::Escape);
        let pre = rt.view_mut().take_render_metrics();
        rt.draw(&mut c);
        let d = rt.last_dispatch_metrics();
        let passes = pre.layout_passes
            + d.handle_render.layout_passes
            + d.post_focus_render.layout_passes
            + rt.last_draw_metrics().render.layout_passes;
        assert!(passes <= 2, "{count} layouts {passes}");
        assert_eq!(nodes(&rt, "entry-row").len(), before);
        assert!(before <= 32);
        assert_eq!(d.patch_counts.tracked_elements_built, before);
        focused(&rt, account);
    }
}

#[test]
fn split_context_action_opens_the_advertised_account() {
    let mut rt = setup("long-grid", 1260.);
    let first = rt.program.shown_indices()[0];
    let second = rt.program.shown_indices()[1];
    let start = id(&rt, &format!("account-{first}"));
    click(&mut rt, start);
    assert!(rt.program.detail_open());
    let control = id(&rt, &format!("account-{second}"));
    let target = rt.view().doc.handle(control).unwrap().generation();
    assert!(
        rt.accessibility("Preview", true)
            .nodes
            .iter()
            .any(|(id, node)| id.0 == target
                && node.supports_action(latticeui::accesskit::Action::ShowContextMenu))
    );
    send(
        &mut rt,
        Event::Access(platform::AccessRequest {
            target,
            action: platform::AccessAction::ShowContextMenu,
        }),
    );
    assert_eq!(nodes(&rt, "entry-context-menu").len(), 1);
    assert_eq!(rt.program.selected_index(), Some(first));
    let open = accessible_control(&mut rt, "Open details");
    accessible_click(&mut rt, open);
    assert_eq!(rt.program.selected_index(), Some(second));
    assert!(rt.program.detail_open());
    assert_eq!(rt.view().focused(), Some(id(&rt, "back")));
    assert!(nodes(&rt, "entry-context-menu").is_empty());
    key(&mut rt, Key::Escape);
    focused(&rt, second);
}

#[test]
fn select_enters_bulk_mode_without_opening_detail() {
    let mut rt = setup("long-grid", 1260.);
    let select = nodes(&rt, "select-logins-button")[0];
    rt.apply(vec![latticeui::view::Action::Click(select)]);
    update(&mut rt);
    assert_eq!(nodes(&rt, "bulk-toolbar").len(), 1);
    assert!(!rt.program.detail_open());
}

fn bulk_fixture(count: usize) -> Test {
    let css=Stylesheet::parse("
        html,body{margin:0}.app-chrome,.sidebar,.sr-only,.panel-heading,.security-summary-button,.add-item-menu,.entry-favourite{display:none}
        .vault-view-header{height:40px}.vault-layout{display:grid;grid-template-columns:minmax(0,1fr)}
        .vault-list-tools,.bulk-toolbar,.bulk-toolbar-actions,.bulk-tag-form,.bulk-select-all,.sort-control{display:flex;height:40px;align-items:center}
        button{height:36px;width:80px} input{width:128px;height:24px} input[type=checkbox]{width:20px;height:20px}
        .entry-list{display:grid;grid-template-columns:minmax(0,1fr);height:380px;overflow:auto;align-content:start}
        .entry-list.grid{grid-template-columns:repeat(2,minmax(0,1fr));gap:12px}
        .entry-row{display:flex;height:56px;min-width:0;align-items:center}.grid .entry-row{height:72px}
        .entry-row-main{flex:1;min-width:0;height:40px}.entry-title{overflow:hidden;white-space:nowrap}
        .choice-menu{display:grid;position:absolute;align-content:start}.choice-menu button{height:32px}
        .login-card-area{height:380px;overflow:auto}");
    assert!(css.warnings.is_empty(), "{:?}", css.warnings);
    let mut rt = Runtime::new(
        Desktop::overview(false, true, count),
        sesame::stylist(css, 1260., 600., false),
        FixedAdvance,
    );
    sesame::start(&mut rt);
    update(&mut rt);
    rt
}

fn activate(rt: &mut Test, name: &str) {
    let target = id(rt, name);
    assert!(!rt.view().doc.is_disabled(target), "{name}");
    rt.apply(vec![latticeui::view::Action::Click(target)]);
    update(rt);
}

fn extend(rt: &mut Test, direction: Key) {
    send(
        rt,
        Event::Key(KeyEvent {
            key: direction,
            pressed: true,
            repeat: false,
            text: None,
            modifiers: platform::Modifiers {
                shift: true,
                ..Default::default()
            },
        }),
    );
}

fn picks(rt: &Test) -> &std::collections::HashSet<usize> {
    rt.program.selection().unwrap().keys()
}

#[test]
fn bulk_deep_range_reverses_recycles_and_reveals_after_sort_and_resize() {
    let mut rt = bulk_fixture(10000);
    activate(&mut rt, "select");
    let list = id(&rt, "results");
    assert!(rt.view_mut().scroll_to_index(list, 4495));
    update(&mut rt);
    let shown = rt.program.shown_indices().to_vec();
    let start = 8991;
    let check = id(&rt, &format!("check-{}", shown[start]));
    click(&mut rt, check);
    assert!(!rt.program.detail_open());
    assert_eq!(picks(&rt).len(), 1);
    for _ in 0..17 {
        extend(&mut rt, Key::Up);
    }
    for _ in 0..5 {
        extend(&mut rt, Key::Down);
    }
    let end = start - 24;
    let key_id = shown[end];
    assert_eq!(*picks(&rt), shown[end..=start].iter().copied().collect());
    for row in [100, 4495] {
        assert!(rt.view_mut().scroll_to_index(list, row));
        update(&mut rt);
        for n in nodes(&rt, "entry-select-box") {
            let doc = &rt.view().doc;
            let k: usize = doc.element(n).unwrap().id.as_ref().unwrap()[6..]
                .parse()
                .unwrap();
            assert_eq!(
                doc.state(n).contains(latticeui::dom::State::CHECKED),
                picks(&rt).contains(&k)
            );
        }
    }
    message(&mut rt, Msg::Sort(1));
    let name = format!("account-{key_id}");
    assert_eq!(rt.view().focused(), Some(id(&rt, &name)));
    send(
        &mut rt,
        Event::Resized {
            width: 390.,
            height: 600.,
            scale: 1.25,
        },
    );
    assert_eq!(rt.view().focused(), Some(id(&rt, &name)));
    assert!(rt.view().visible_bounds(id(&rt, &name)).is_some());
    assert_eq!(*picks(&rt), shown[end..=start].iter().copied().collect());
}

#[test]
fn bulk_scope_uses_hidden_keys_until_all_replaces_and_tag_commits_once() {
    use latticeui::accesskit::Toggled;
    let mut rt = bulk_fixture(10000);
    activate(&mut rt, "select");
    let first = rt.program.shown_indices()[0];
    activate(&mut rt, &format!("account-{first}"));
    message(&mut rt, Msg::Search("northwind".into()));
    assert!(rt.program.shown_count() > 100);
    assert!(!rt.program.shown_indices().contains(&first));
    assert!(picks(&rt).contains(&first));
    ctrl(&mut rt, 'a');
    assert_eq!(picks(&rt).len(), 1);
    let all = accessible_control(&mut rt, "Select all matching items");
    accessible_click(&mut rt, all);
    let mut matches: std::collections::HashSet<_> =
        rt.program.shown_indices().iter().copied().collect();
    assert_eq!(*picks(&rt), matches);
    assert!(!picks(&rt).contains(&first));
    assert!(
        rt.view()
            .doc
            .state(id(&rt, "select-all"))
            .contains(latticeui::dom::State::CHECKED)
    );
    accessible_click(&mut rt, all);
    assert!(picks(&rt).is_empty());
    accessible_click(&mut rt, all);
    let target = rt.program.shown_indices()[1];
    let check = id(&rt, &format!("check-{target}"));
    let b = rect(&rt, check);
    let touch = Event::TouchDown {
        id: 31,
        x: b.x + 8.,
        y: b.y + 8.,
    };
    send(&mut rt, touch.clone());
    send(&mut rt, Event::Focus(false));
    send(&mut rt, Event::TouchUp { id: 31 });
    assert_eq!(*picks(&rt), matches);
    send(&mut rt, Event::Focus(true));
    send(&mut rt, touch);
    send(&mut rt, Event::TouchUp { id: 31 });
    matches.remove(&target);
    assert_eq!(*picks(&rt), matches);
    assert!(!rt.program.detail_open());
    let tree = rt.accessibility("Preview", true);
    assert_eq!(
        tree.nodes
            .iter()
            .find(|(k, _)| k.0 == all)
            .unwrap()
            .1
            .toggled(),
        Some(Toggled::Mixed)
    );
    assert!(tree.nodes.len() < 1000);
    activate(&mut rt, "move");
    activate(&mut rt, "destination");
    key(&mut rt, Key::Escape);
    assert_eq!(rt.view().focused(), Some(id(&rt, "destination")));
    key(&mut rt, Key::Escape);
    assert_eq!(rt.view().focused(), Some(id(&rt, "move")));
    activate(&mut rt, "tag");
    ctrl(&mut rt, 'v');
    send(&mut rt, Event::Pasted("  ".into()));
    key(&mut rt, Key::Enter);
    assert_eq!(*picks(&rt), matches);
    ctrl(&mut rt, 'a');
    ctrl(&mut rt, 'v');
    send(&mut rt, Event::Pasted("  CedarBatch  ".into()));
    assert_eq!(*picks(&rt), matches);
    let submit = accessible_control(&mut rt, "Add tag");
    accessible_click(&mut rt, submit);
    accessible_click(&mut rt, submit);
    assert!(rt.program.selection().is_none());
    for i in 0..10000 {
        let tags = rt.program.tags(i).unwrap();
        if matches.contains(&i) {
            assert_eq!(tags, ["CedarBatch"]);
        } else {
            assert!(tags.is_empty());
        }
    }
    let before = offset(&rt);
    key(&mut rt, Key::Enter);
    assert_eq!(rt.program.selected_index(), Some(target));
    assert!(rt.program.detail_open());
    key(&mut rt, Key::Escape);
    assert!((offset(&rt) - before).abs() <= 1.);
    message(&mut rt, Msg::Search("CedarBatch".into()));
    assert_eq!(rt.program.shown_count(), matches.len());
}

#[test]
fn bulk_favourites_and_move_can_empty_a_collection_without_leaking_drafts() {
    let mut rt = bulk_fixture(100);
    message(&mut rt, Msg::Collection(sesame::Collection::Favourites));
    activate(&mut rt, "select");
    activate(&mut rt, "select-all");
    activate(&mut rt, "favourite");
    assert_eq!(rt.program.shown_count(), 0);
    assert_eq!(rt.view().focused(), Some(id(&rt, "vault-search")));
    message(
        &mut rt,
        Msg::Collection(sesame::Collection::Folder("Money")),
    );
    let original = rt.program.shown_indices().to_vec();
    assert!(!original.is_empty());
    activate(&mut rt, "select");
    activate(&mut rt, "select-all");
    activate(&mut rt, "favourite");
    assert!(
        original
            .iter()
            .all(|&k| rt.program.favourite(k) == Some(true))
    );
    activate(&mut rt, "select");
    activate(&mut rt, "select-all");
    activate(&mut rt, "move");
    activate(&mut rt, "destination");
    activate(&mut rt, "destination-option-2");
    let tree = rt.accessibility("Preview", true);
    assert!(tree.nodes.iter().any(
        |(_, node)| node.role() == latticeui::accesskit::Role::ComboBox
            && node.label() == Some("Destination collection")
            && node.value() == Some("Work")
    ));
    assert!(
        original
            .iter()
            .all(|&k| rt.program.folder(k) == Some("Money"))
    );
    key(&mut rt, Key::Escape);
    assert_eq!(picks(&rt).len(), original.len());
    activate(&mut rt, "move");
    activate(&mut rt, "destination");
    activate(&mut rt, "destination-option-2");
    activate(&mut rt, "submit");
    assert!(
        original
            .iter()
            .all(|&k| rt.program.folder(k) == Some("Work"))
    );
    assert_eq!(rt.program.shown_count(), 0);
    assert!(rt.program.selection().is_none());
}

#[test]
fn bulk_delete_is_bound_to_the_confirmation_and_session() {
    let mut rt = bulk_fixture(100);
    let a = rt.program.shown_indices()[1];
    let b = rt.program.shown_indices()[2];
    activate(&mut rt, "select");
    activate(&mut rt, &format!("check-{a}"));
    activate(&mut rt, "delete");
    let stale = accessible_control(&mut rt, "Confirm deletion");
    activate(&mut rt, &format!("check-{b}"));
    accessible_click(&mut rt, stale);
    assert_eq!(rt.program.entry_count(), 100);
    activate(&mut rt, "delete");
    key(&mut rt, Key::Escape);
    assert_eq!(rt.view().focused(), Some(id(&rt, "delete")));
    activate(&mut rt, "delete");
    let old = accessible_control(&mut rt, "Confirm deletion");
    ctrl(&mut rt, 'l');
    assert!(rt.program.selection().is_none());
    assert!(nodes(&rt, "entry-row").is_empty());
    message(&mut rt, Msg::Password("fictional".into()));
    message(&mut rt, Msg::Unlock);
    activate(&mut rt, "select");
    activate(&mut rt, &format!("account-{b}"));
    activate(&mut rt, "delete");
    accessible_click(&mut rt, old);
    assert_eq!(rt.program.entry_count(), 100);
    activate(&mut rt, "submit");
    assert_eq!(rt.program.entry_count(), 99);
    assert!(rt.program.entry_title(b).is_none());
    assert!(rt.program.entry_title(a).is_some());
    assert!(!rt.program.shown_indices().contains(&b));
    assert!(rt.program.selection().is_none());
}

#[cfg(feature = "bench-metrics")]
#[test]
fn bulk_one_toggle_builds_one_card_and_all_stays_virtual() {
    let mut rt = bulk_fixture(10000);
    rt.track_element_class("entry-row");
    activate(&mut rt, "select");
    let k = rt.program.shown_indices()[1];
    let check = id(&rt, &format!("check-{k}"));
    click(&mut rt, check);
    assert_eq!(
        rt.last_dispatch_metrics()
            .patch_counts
            .tracked_elements_built,
        1
    );
    let rows = nodes(&rt, "entry-row").len();
    assert!(rows < 40);
    ctrl(&mut rt, 'a');
    assert_eq!(picks(&rt).len(), 10000);
    assert_eq!(nodes(&rt, "entry-row").len(), rows);
    assert!(rt.accessibility("Preview", true).nodes.len() < 1000);
    let mut c = Canvas::new(1260, 600, 1., Rgba::WHITE);
    draw_at(&mut rt, &mut c, 2000);
    assert!(rt.draw(&mut c).is_empty());
}

#[test]
fn keyboard_focus_marks_only_the_current_account_title() {
    use latticeui::style::computed::{BorderStyle, UNDERLINE};

    let mut rt = bulk_fixture(100);
    rt.view_mut().stylist.add_stylesheet(Stylesheet::parse(
        ":root {--focus-ring:green} button:focus-visible {outline:2px solid green} .entry-row-main:focus-visible {outline-offset:4px}",
    ));
    rt.view_mut()
        .stylist
        .add_stylesheet(Stylesheet::parse(include_str!("../../src/compact.css")));
    activate(&mut rt, "select");
    let keys = rt.program.shown_indices()[..5].to_vec();
    let account = |rt: &Test, pos: usize| id(rt, &format!("account-{}", keys[pos]));
    let check = |rt: &Test, pos: usize, keyboard: bool| {
        let n = account(rt, pos);
        let doc = &rt.view().doc;
        let title = doc
            .descendants(n)
            .into_iter()
            .find(|&child| doc.element(child).is_some_and(|e| e.tag == "strong"))
            .unwrap();
        let styles = &rt.view().frame().unwrap().styles;
        assert_eq!(styles.style(n).unwrap().outline_style, BorderStyle::None);
        assert_eq!(
            styles.style(title).unwrap().decoration_line & UNDERLINE != 0,
            keyboard
        );
    };
    let checkbox = id(&rt, &format!("check-{}", keys[0]));
    click(&mut rt, checkbox);
    check(&rt, 0, false);
    let initial = rect(&rt, account(&rt, 2));
    extend(&mut rt, Key::Down);
    assert_eq!(rt.view().focused(), Some(account(&rt, 2)));
    check(&rt, 2, true);
    assert_eq!(rect(&rt, account(&rt, 2)), initial);
    extend(&mut rt, Key::Down);
    assert_eq!(picks(&rt).len(), 5);
    check(&rt, 2, false);
    check(&rt, 4, true);
    let action = id(&rt, "move");
    rt.view_mut().focus(Some(action), true);
    update(&mut rt);
    check(&rt, 4, false);
    assert_eq!(
        rt.view()
            .frame()
            .unwrap()
            .styles
            .style(action)
            .unwrap()
            .outline_style,
        BorderStyle::Solid
    );
}

#[test]
fn edit_login_opens_named_modal_with_blank_secret() {
    let mut rt = setup("long-grid", 1260.);
    let second = rt.program.shown_indices()[1];
    let row = id(&rt, &format!("account-{second}"));
    rt.apply(vec![latticeui::view::Action::Click(row)]);
    update(&mut rt);
    let edit = accessible_control(&mut rt, "Edit login");
    accessible_click(&mut rt, edit);
    assert_eq!(rt.view().focused(), Some(id(&rt, "login-title")));
    let pass = id(&rt, "login-password");
    assert!(rt.view().field(pass).unwrap().value().is_empty());
    assert!(
        rt.accessibility("Preview", true)
            .nodes
            .iter()
            .any(|(_, n)| n.role() == latticeui::accesskit::Role::Dialog && n.is_modal())
    );
}

fn edit_field(rt: &mut Test, name: &str, value: &str) {
    let target = rt.view().doc.handle(id(rt, name)).unwrap().generation();
    rt.accessibility("Preview", true);
    send(
        rt,
        Event::Access(platform::AccessRequest {
            target,
            action: platform::AccessAction::SetValue(value.into()),
        }),
    );
}

fn finish_save(rt: &mut Test) {
    assert!(rt.program.saving());
    rt.advance(std::time::Duration::from_millis(40));
    update(rt);
    assert!(!rt.program.saving());
}

#[test]
fn editor_deep_second_card_rename_resize_folder_escape_and_back() {
    let mut rt = bulk_fixture(10000);
    rt.view_mut().stylist.add_stylesheet(Stylesheet::parse(".native-editor{position:fixed;inset:0}.editor-fields{height:110px;overflow:auto}.editor-fields label{display:block;height:48px}"));
    let list = id(&rt, "results");
    assert!(rt.view_mut().scroll_to_index(list, 4700));
    update(&mut rt);
    let k = rt.program.shown_indices()[9401];
    activate(&mut rt, &format!("account-{k}"));
    activate(&mut rt, "edit-login");
    let offset_before = offset(&rt);
    edit_field(&mut rt, "login-title", "  Cypress Research  ");
    send(&mut rt, Event::Scroll { dx: 0., dy: 120. });
    assert_eq!(offset_before, offset(&rt));
    send(
        &mut rt,
        Event::Resized {
            width: 390.,
            height: 450.,
            scale: 1.25,
        },
    );
    let folder = accessible_control(&mut rt, "Folder");
    accessible_click(&mut rt, folder);
    assert!(
        rt.view()
            .visible_bounds(id(&rt, "login-folder-list"))
            .is_some()
    );
    key(&mut rt, Key::Escape);
    assert!(rt.program.editing());
    assert!(rt.view().visible_bounds(id(&rt, "login-folder")).is_some());
    assert_eq!(rt.view().focused(), Some(id(&rt, "login-folder")));
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Char('w'));
    assert_eq!(rt.view().focused(), Some(id(&rt, "login-folder-option-2")));
    key(&mut rt, Key::Enter);
    assert!(rt.view().visible_bounds(id(&rt, "login-folder")).is_some());
    key(&mut rt, Key::Enter);
    assert_eq!(rt.view().focused(), Some(id(&rt, "login-folder-option-2")));
    key(&mut rt, Key::Escape);
    edit_field(&mut rt, "login-notes", "Field one\nField two");
    key(&mut rt, Key::Escape);
    assert_eq!(rt.view().focused(), Some(id(&rt, "keep-editing")));
    activate(&mut rt, "keep-editing");
    let n = id(&rt, "login-notes");
    assert!(rt.view().field(n).unwrap().value() == "Field one\nField two");
    activate(&mut rt, "save-login");
    finish_save(&mut rt);
    assert_eq!(rt.program.selected_index(), Some(k));
    assert_eq!(rt.program.folder(k), Some("Work"));
    assert_eq!(rt.program.selected_title(), Some("Cypress Research"));
    send(
        &mut rt,
        Event::Resized {
            width: 1260.,
            height: 600.,
            scale: 1.,
        },
    );
    key(&mut rt, Key::Escape);
    focused(&rt, k);
    assert!(
        rt.view()
            .visible_bounds(id(&rt, &format!("account-{k}")))
            .is_some()
    );
}

#[test]
fn editor_create_retry_search_edit_out_of_results_and_discard() {
    let mut rt = bulk_fixture(2000);
    activate(&mut rt, "add-item");
    activate(&mut rt, "add-login");
    activate(&mut rt, "save-login");
    assert!(rt.program.editor_error());
    assert_eq!(rt.view().focused(), Some(id(&rt, "login-title")));
    edit_field(&mut rt, "login-title", "Cypress ledger");
    edit_field(&mut rt, "login-url", "file:///refused");
    edit_field(&mut rt, "login-username", "  Riley  ");
    edit_field(&mut rt, "login-tags", " Desk, Office, Desk ");
    activate(&mut rt, "save-login");
    finish_save(&mut rt);
    assert!(rt.program.editor_error() && rt.program.editing());
    assert_eq!(rt.view().focused(), Some(id(&rt, "login-url")));
    edit_field(&mut rt, "login-url", "cypress.example");
    let save = id(&rt, "save-login");
    rt.apply(vec![
        latticeui::view::Action::Click(save),
        latticeui::view::Action::Click(save),
    ]);
    finish_save(&mut rt);
    assert_eq!(rt.program.entry_count(), 2001);
    assert_eq!(rt.program.tags(2000).unwrap(), ["Desk", "Office"]);
    let doc = &rt.view().doc;
    assert!(
        doc.descendants(doc.root())
            .into_iter()
            .any(|n| doc.text(n) == Some("No password saved"))
    );
    activate(&mut rt, "back");
    message(&mut rt, Msg::Search("ledger".into()));
    assert_eq!(rt.program.shown_indices(), [2000]);
    activate(&mut rt, "account-2000");
    activate(&mut rt, "edit-login");
    assert!(rt.view().field(id(&rt, "login-username")).unwrap().value() == "Riley");
    edit_field(&mut rt, "login-title", "Discarded");
    activate(&mut rt, "cancel-login");
    activate(&mut rt, "discard");
    assert_eq!(rt.program.selected_title(), Some("Cypress ledger"));
    activate(&mut rt, "edit-login");
    edit_field(&mut rt, "login-title", "Cypress receipts");
    activate(&mut rt, "save-login");
    finish_save(&mut rt);
    activate(&mut rt, "back");
    assert_eq!(rt.program.shown_count(), 0);
    assert_eq!(rt.program.selected_index(), None);
    assert_eq!(rt.view().focused(), Some(id(&rt, "vault-search")));
    assert_eq!(nodes(&rt, "editor-notice").len(), 1);
}

#[test]
fn editor_ime_enter_secret_retirement_and_late_reply() {
    use platform::ime::{ImeEvent, Preedit};
    let mut rt = bulk_fixture(100);
    activate(&mut rt, "add-item");
    activate(&mut rt, "add-login");
    assert!(rt.text_input().is_some());
    send(
        &mut rt,
        Event::Ime(ImeEvent::Done {
            preedit: Some(Preedit {
                text: "文".into(),
                cursor: Some((3, 3)),
            }),
            commit: None,
            delete: (0, 0),
        }),
    );
    key(&mut rt, Key::Enter);
    assert!(!rt.program.saving() && !rt.program.editor_error());
    send(
        &mut rt,
        Event::Ime(ImeEvent::Done {
            preedit: None,
            commit: Some("文".into()),
            delete: (0, 0),
        }),
    );
    assert!(rt.view().field(id(&rt, "login-title")).unwrap().value() == "文");
    let pass = id(&rt, "login-password");
    let handle = rt.view().doc.handle(pass).unwrap();
    rt.view_mut().focus(Some(pass), true);
    edit_field(&mut rt, "login-password", "private-test-marker");
    assert!(rt.text_input().is_none());
    ctrl(&mut rt, 'a');
    ctrl(&mut rt, 'c');
    assert!(rt.take_clipboard().is_empty());
    assert!(!format!("{:?}", rt.accessibility("Preview", true)).contains("private-test-marker"));
    activate(&mut rt, "save-login");
    assert!(rt.program.saving());
    ctrl(&mut rt, 'l');
    assert!(rt.view().doc.resolve(handle).is_none());
    assert!(!rt.program.editing());
    message(&mut rt, Msg::Password("fictional".into()));
    message(&mut rt, Msg::Unlock);
    rt.advance(std::time::Duration::from_secs(2));
    update(&mut rt);
    assert_eq!(rt.program.entry_count(), 100);
    activate(&mut rt, "add-item");
    activate(&mut rt, "add-login");
    accessible_click(&mut rt, handle.generation());
    assert!(
        rt.view()
            .field(id(&rt, "login-password"))
            .unwrap()
            .value()
            .is_empty()
    );
    rt.view_mut().doc = latticeui::dom::Document::new();
    rt.advance(std::time::Duration::ZERO);
    assert!(!rt.program.editing());
}

#[test]
fn editor_full_schedule_retains_input_and_can_retry() {
    let mut rt = bulk_fixture(100);
    activate(&mut rt, "add-item");
    activate(&mut rt, "add-login");
    edit_field(&mut rt, "login-title", "Cypress");
    let timers: Vec<_> = (0..latticeui::ui::TIMER_CAPACITY)
        .map(|_| {
            rt.context()
                .after(std::time::Duration::from_secs(10), Msg::Dismiss)
                .unwrap()
        })
        .collect();
    activate(&mut rt, "save-login");
    assert!(rt.program.editor_error() && !rt.program.saving());
    for id in timers {
        rt.context().cancel(id);
    }
    activate(&mut rt, "save-login");
    finish_save(&mut rt);
    assert_eq!(rt.program.selected_title(), Some("Cypress"));
}

#[test]
#[cfg(feature = "bench-metrics")]
fn editor_cycles_release_controls_handlers_and_scheduled_work() {
    let mut rt = bulk_fixture(10000);
    rt.track_element_class("entry-row");
    let mut warm = None;
    for cycle in 0..103 {
        let k = rt.program.shown_indices()[1];
        activate(&mut rt, &format!("account-{k}"));
        activate(&mut rt, "edit-login");
        edit_field(&mut rt, "login-notes", "Fictional page");
        key(&mut rt, Key::Escape);
        activate(&mut rt, "discard");
        activate(&mut rt, "edit-login");
        edit_field(&mut rt, "login-notes", &format!("Field notes {cycle}"));
        activate(&mut rt, "save-login");
        assert_eq!(rt.pending_work(), 1);
        rt.advance(std::time::Duration::from_millis(20));
        assert!(rt.program.saving());
        finish_save(&mut rt);
        assert!(
            rt.last_dispatch_metrics()
                .patch_counts
                .tracked_elements_built
                <= 1
        );
        assert_eq!(rt.program.selected_index(), Some(k));
        activate(&mut rt, "edit-login");
        assert_eq!(
            rt.view().field(id(&rt, "login-notes")).unwrap().value(),
            format!("Field notes {cycle}")
        );
        edit_field(&mut rt, "login-title", "Retired");
        activate(&mut rt, "save-login");
        ctrl(&mut rt, 'l');
        assert_eq!(rt.pending_work(), 0);
        assert!(!rt.program.editing());
        assert_eq!(rt.view().field_count(), 1);
        message(&mut rt, Msg::Password("fictional".into()));
        message(&mut rt, Msg::Unlock);
        rt.advance(std::time::Duration::from_millis(100));
        update(&mut rt);
        assert_ne!(rt.program.entry_title(k), Some("Retired"));
        let doc = &rt.view().doc;
        let counts = (
            doc.descendants(doc.root()).len(),
            rt.view().field_count(),
            rt.mounted_handlers(),
            rt.pending_work(),
            nodes(&rt, "entry-row").len(),
        );
        assert!(counts.4 < 40 && counts.3 == 0);
        if cycle >= 2 {
            assert_eq!(warm.get_or_insert(counts), &counts);
            let rss = std::fs::read_to_string("/proc/self/status")
                .ok()
                .and_then(|s| {
                    s.lines()
                        .find(|line| line.starts_with("VmRSS:"))?
                        .split_whitespace()
                        .nth(1)?
                        .parse::<usize>()
                        .ok()
                });
            println!("cycle {cycle} live_fields_handlers_queued_rows {counts:?} rss_kib {rss:?}");
        }
    }
}

#[test]
fn editor_repeated_enter_and_replayed_input_do_not_resubmit() {
    let mut rt = bulk_fixture(100);
    activate(&mut rt, "add-item");
    activate(&mut rt, "add-login");
    edit_field(&mut rt, "login-title", "Pine");
    send(
        &mut rt,
        Event::Key(KeyEvent {
            key: Key::Enter,
            pressed: true,
            repeat: true,
            text: None,
            modifiers: Default::default(),
        }),
    );
    assert!(!rt.program.saving());
    message(&mut rt, Msg::Edit(1, sesame::editor::Action::Save));
    assert!(!rt.program.saving());
    rt.program.fail_next_save();
    key(&mut rt, Key::Enter);
    finish_save(&mut rt);
    assert!(rt.program.editor_error());
    key(&mut rt, Key::Enter);
    finish_save(&mut rt);
    assert_eq!(rt.program.entry_count(), 101);
    activate(&mut rt, "edit-login");
    assert!(rt.program.editing() && !rt.program.saving());
    assert_eq!(rt.program.entry_count(), 101);
}

#[test]
fn idle_and_manual_lock_retire_the_open_editor_and_queued_work() {
    use std::time::Duration;
    let mut rt = bulk_fixture(100);
    for manual in [false, true] {
        activate(&mut rt, "add-item");
        activate(&mut rt, "add-login");
        edit_field(&mut rt, "login-title", "Fictional page");
        let sender = rt.sender();
        let title = rt.view().doc.handle(id(&rt, "login-title")).unwrap();
        if manual {
            ctrl(&mut rt, 'l');
        } else {
            assert!(!rt.advance(Duration::from_secs(299)).session_reset);
            assert!(rt.program.editing());
            sender.send(Msg::Unlock).unwrap();
            assert!(rt.advance(Duration::from_secs(1)).session_reset);
            update(&mut rt);
        }
        assert!(!rt.program.editing());
        assert!(rt.view().doc.resolve(title).is_none());
        assert!(sender.send(Msg::Unlock).is_err());
        assert_eq!(rt.view().focused(), Some(id(&rt, "master-password")));
        message(&mut rt, Msg::Password("fictional".into()));
        message(&mut rt, Msg::Unlock);
    }
}

#[test]
fn fresh_documents_restore_the_current_theme_after_manual_and_idle_lock() {
    let mut rt = bulk_fixture(100);
    for (dark, manual) in [(true, false), (false, true), (true, true)] {
        if rt.program.dark != dark {
            ctrl(&mut rt, 't');
        }
        assert_eq!(rt.program.dark, dark);
        if manual {
            ctrl(&mut rt, 'l');
        } else {
            assert!(
                rt.advance(std::time::Duration::from_secs(300))
                    .session_reset
            );
        }
        let doc = &rt.view().doc;
        let root = doc.element(doc.root()).unwrap();
        assert_eq!(root.tag, "html");
        assert_eq!(
            root.get_attr("data-theme"),
            Some(if dark { "dark" } else { "light" })
        );
        message(&mut rt, Msg::Password("fictional".into()));
        message(&mut rt, Msg::Unlock);
        assert_eq!(rt.view().stylist.env.dark, dark);
    }
}

#[test]
fn repeated_host_resets_preserve_keyboard_focus_without_reopening() {
    let mut rt = bulk_fixture(100);
    for _ in 0..3 {
        rt.reset_sender().send(Msg::Lock).unwrap();
        assert!(rt.advance(std::time::Duration::ZERO).session_reset);
        update(&mut rt);
        assert!(nodes(&rt, "entry-list").is_empty());
        assert_eq!(rt.view().focused(), Some(id(&rt, "master-password")));
    }
}

#[test]
fn navigation_obeys_modal_and_session_boundaries() {
    use sesame::Page;
    let mut rt = bulk_fixture(100);
    for page in [Page::Settings, Page::Security, Page::Tools, Page::Vault] {
        message(&mut rt, Msg::Navigate(page));
        assert_eq!(rt.program.page(), Some(page));
    }
    activate(&mut rt, "add-item");
    activate(&mut rt, "add-login");
    message(&mut rt, Msg::Navigate(Page::Security));
    assert_eq!(rt.program.page(), Some(Page::Vault));
    assert!(rt.program.editing());
    for _ in 0..2 {
        message(&mut rt, Msg::Lock);
        message(&mut rt, Msg::Navigate(Page::Vault));
        assert_eq!(rt.program.page(), None);
        assert!(!rt.program.editing());
    }
}

#[test]
fn unified_search_distinguishes_find_from_all_items() {
    let mut rt = setup("grid", 1260.);
    message(&mut rt, Msg::Search("google".into()));
    message(&mut rt, Msg::Collection(sesame::Collection::Favourites));
    assert_eq!(rt.program.shown_count(), 1);
    let row = rt.program.shown_indices()[0];
    activate(&mut rt, &format!("account-{row}"));
    ctrl(&mut rt, 'f');
    assert_eq!(rt.view().focused(), Some(id(&rt, "vault-search")));
    assert_eq!(rt.program.shown_count(), 1);
    ctrl(&mut rt, 'k');
    assert_eq!(rt.program.query(), "google");
    assert_eq!(rt.program.shown_count(), 2);
    activate(&mut rt, "nav-settings");
    ctrl(&mut rt, 'k');
    assert_eq!(rt.program.page(), Some(sesame::Page::Vault));
    assert_eq!(rt.view().focused(), Some(id(&rt, "vault-search")));
    assert_eq!(rt.program.query(), "google");
    key(&mut rt, Key::Enter);
    assert_eq!(rt.view().focused(), Some(id(&rt, "back")));
}

#[test]
fn unified_search_respects_menus_editors_and_lock() {
    let mut rt = setup("grid", 390.);
    rt.view_mut().stylist.add_stylesheet(Stylesheet::parse(
        ".add-item-menu{display:block!important}.choice-menu{position:absolute;display:grid;align-content:start}.choice-menu button{height:32px}"
    ));
    activate(&mut rt, "nav-settings");
    key(&mut rt, Key::Char('/'));
    assert_eq!(rt.program.page(), Some(sesame::Page::Vault));
    assert_eq!(rt.view().focused(), Some(id(&rt, "vault-search")));
    activate(&mut rt, "add-item");
    ctrl(&mut rt, 'k');
    assert_eq!(rt.view().focused(), Some(id(&rt, "add-login")));
    activate(&mut rt, "add-login");
    ctrl(&mut rt, 'k');
    key(&mut rt, Key::Char('/'));
    assert!(rt.program.editing());
    ctrl(&mut rt, 'l');
    ctrl(&mut rt, 'k');
    assert!(rt.program.page().is_none());
}

#[test]
fn unified_recent_switches_detail_and_restores_the_selected_row() {
    for width in [390., 1260.] {
        let mut rt = setup("list", width);
        let a = rt.program.shown_indices()[0];
        let b = rt.program.shown_indices()[1];
        activate(&mut rt, &format!("account-{a}"));
        assert!(nodes(&rt, "recent-chip").is_empty());
        activate(&mut rt, "back");
        activate(&mut rt, &format!("account-{b}"));
        assert_eq!(nodes(&rt, "recent-chip").len(), 1);
        activate(&mut rt, &format!("recent-{a}"));
        assert_eq!(rt.program.selected_index(), Some(a));
        assert_eq!(rt.view().focused(), Some(id(&rt, "back")));
        assert_eq!(nodes(&rt, "recent-chip").len(), 1);
        assert!(
            rt.view()
                .doc
                .element(id(&rt, &format!("recent-{b}")))
                .is_some()
        );
        activate(&mut rt, "back");
        focused(&rt, a);
        ctrl(&mut rt, 'l');
        assert!(nodes(&rt, "recent-chip").is_empty());
    }
}

#[test]
fn unified_recent_outside_the_results_preserves_the_search_on_back() {
    let mut rt = setup("list", 390.);
    let first = rt.program.shown_indices()[0];
    activate(&mut rt, &format!("account-{first}"));
    activate(&mut rt, "back");
    message(&mut rt, Msg::Search("google".into()));
    assert!(!rt.program.shown_indices().contains(&first));
    key(&mut rt, Key::Enter);
    activate(&mut rt, &format!("recent-{first}"));
    assert_eq!(rt.program.selected_index(), Some(first));
    activate(&mut rt, "back");
    assert_eq!(rt.program.selected_index(), None);
    assert_eq!(rt.program.query(), "google");
    assert_eq!(rt.view().focused(), Some(id(&rt, "vault-search")));
}
