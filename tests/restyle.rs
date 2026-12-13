use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId, State};
use latticeui::style::cascade::{StyleResult, Stylist};
use std::rc::Rc;

const CSS: &str = "
.row { color: rgb(1, 2, 3); padding: 4px }
.row:hover { background-color: rgb(9, 9, 9) }
.row:hover .icon { width: 20px }
.row:active > .label { font-weight: 700 }
.row:not(:hover) .label { opacity: 0.5 }
.row .label::before { content: \"a\" }
.row:hover .label::before { content: \"b\"; color: rgb(5, 5, 5) }
input:checked + .label { color: rgb(0, 128, 0) }
";

struct Page {
    doc: Document,
    rows: Vec<NodeId>,
    inputs: Vec<NodeId>,
}

fn page() -> Page {
    let mut doc = Document::new();
    let list = doc.append(doc.root(), Element::new("div").class("list"));
    let mut rows = Vec::new();
    let mut inputs = Vec::new();
    for i in 0..6 {
        let r = doc.append(list, Element::new("div").class("row"));
        doc.append(r, Element::new("span").class("icon"));
        let input = doc.append(r, Element::new("input").attr("type", "checkbox"));
        let label = doc.append(r, Element::new("span").class("label"));
        doc.append_text(label, &format!("Entry {i}"));
        rows.push(r);
        inputs.push(input);
    }
    Page { doc, rows, inputs }
}

fn stylist(extra: &str) -> Stylist {
    let mut s = Stylist::new(MediaEnv {
        width: 800.0,
        height: 600.0,
        ..MediaEnv::default()
    });
    let sheet = Stylesheet::parse(&format!("{CSS}{extra}"));
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    s.add_stylesheet(sheet);
    s
}

fn same(a: &StyleResult, b: &StyleResult) {
    assert_eq!(a.styles.len(), b.styles.len());
    assert_eq!(a.pseudos, b.pseudos);
    for n in 0..a.styles.len() {
        assert_eq!(a.style(n), b.style(n), "node {n}");
    }
}

fn hover(doc: &mut Document, node: NodeId, on: bool) {
    let mut at = Some(node);
    while let Some(n) = at {
        doc.set_state(n, State::HOVER, on);
        at = doc.parent(n);
    }
}

#[test]
fn a_state_change_restyles_like_a_full_cascade() {
    for extra in [
        "",
        ".row:hover ~ .row { margin-top: 3px }",
        ".list:focus-within .label { color: rgb(7, 7, 7) }",
    ] {
        let s = stylist(extra);
        let mut p = page();
        let mut prev = s.compute(&p.doc);
        let steps: [(usize, State, bool); 7] = [
            (1, State::HOVER, true),
            (1, State::ACTIVE, true),
            (1, State::HOVER, false),
            (4, State::HOVER, true),
            (2, State::CHECKED, true),
            (3, State::FOCUS, true),
            (3, State::FOCUS, false),
        ];
        for (row, state, on) in steps {
            match state {
                State::HOVER => hover(&mut p.doc, p.rows[row], on),
                State::CHECKED => p.doc.set_state(p.inputs[row], state, on),
                _ => p.doc.set_state(p.rows[row], state, on),
            }
            let next = s.restyle(&p.doc, &prev);
            same(&next, &s.compute(&p.doc));
            prev = next;
        }
        let again = s.restyle(&p.doc, &prev);
        same(&again, &prev);
    }
}

#[test]
fn a_hover_change_reuses_every_style_outside_the_hovered_rows() {
    let s = stylist("");
    let mut p = page();
    hover(&mut p.doc, p.rows[1], true);
    let prev = s.compute(&p.doc);
    hover(&mut p.doc, p.rows[1], false);
    hover(&mut p.doc, p.rows[4], true);
    let next = s.restyle(&p.doc, &prev);
    let inside = |n: NodeId| {
        [p.rows[1], p.rows[4]]
            .iter()
            .any(|r| p.doc.descendants(*r).contains(&n))
    };
    for n in 0..p.doc.len() {
        let (Some(a), Some(b)) = (&prev.styles[n], &next.styles[n]) else {
            continue;
        };
        assert_eq!(Rc::ptr_eq(&a.style, &b.style), !inside(n), "node {n}");
    }
}

fn view(doc: Document) -> latticeui::view::View<latticeui::layout::FixedAdvance> {
    let mut v = latticeui::view::View::new(doc, stylist(""), latticeui::layout::FixedAdvance);
    v.update().expect("layout");
    v
}

fn point_at(v: &mut latticeui::view::View<latticeui::layout::FixedAdvance>, node: NodeId) {
    let b = v
        .frame()
        .expect("frame")
        .layout
        .get(node)
        .expect("box")
        .border_box;
    let mut actions = Vec::new();
    v.handle(
        &latticeui::platform::Event::PointerMoved {
            x: b.x + 1.0,
            y: b.y + 1.0,
        },
        &mut actions,
    );
    v.update().expect("layout");
}

#[test]
fn a_view_keeps_styles_outside_the_rows_the_pointer_left_and_entered() {
    let p = page();
    let (rows, list) = (p.rows.clone(), p.doc.parent(p.rows[0]).expect("list"));
    let mut v = view(p.doc);
    point_at(&mut v, rows[1]);
    let before = v.frame().expect("frame").styles.styles.clone();
    point_at(&mut v, rows[4]);
    let after = &v.frame().expect("frame").styles.styles;
    let kept = |n: NodeId| match (&before[n], &after[n]) {
        (Some(a), Some(b)) => Rc::ptr_eq(&a.style, &b.style),
        _ => false,
    };
    assert!(kept(list));
    assert!(kept(rows[2]));
    assert!(!kept(rows[1]));
    assert!(!kept(rows[4]));
}

#[test]
fn a_replaced_document_is_styled_from_scratch() {
    let build = |class: &str| {
        let mut doc = Document::new();
        let d = doc.append(doc.root(), Element::new("div").class(class));
        (doc, d)
    };
    let (a, _) = build("row");
    let (b, node) = build("other");
    assert_eq!(a.revision(), b.revision());
    let want = stylist("").compute(&b).style(node).cloned();
    assert_ne!(stylist("").compute(&a).style(node).cloned(), want);
    let mut v = view(a);
    v.doc = b;
    v.update().expect("layout");
    assert_eq!(v.frame().expect("frame").styles.style(node).cloned(), want);
}

const FOCUS_CSS: &str = "
.search:focus-within { background-color: rgb(1, 1, 1) }
.search:hover:not(:focus-within) { background-color: rgb(2, 2, 2) }
.toast:focus-within .timer { opacity: 0.5 }
.entry button:focus { color: rgb(3, 3, 3) }
.entry:focus-within { border-left-width: 2px }
.list { color: rgb(4, 4, 4) }
.entry .label::before { content: \"x\" }
.entry:focus-within .label::before { content: \"y\" }
";

struct FocusPage {
    doc: Document,
    search: NodeId,
    entries: Vec<NodeId>,
    buttons: Vec<NodeId>,
    toast_button: NodeId,
    timer: NodeId,
}

fn focus_page(count: usize) -> FocusPage {
    let mut doc = Document::new();
    let body = doc.append(doc.root(), Element::new("body"));
    let search = doc.append(body, Element::new("div").class("search"));
    let input = doc.append(search, Element::new("input"));
    let list = doc.append(body, Element::new("div").class("list"));
    let mut entries = Vec::new();
    let mut buttons = Vec::new();
    for i in 0..count {
        let e = doc.append(list, Element::new("div").class("entry"));
        let b = doc.append(e, Element::new("button"));
        let label = doc.append(b, Element::new("span").class("label"));
        doc.append_text(label, &format!("Entry {i}"));
        entries.push(e);
        buttons.push(b);
    }
    let toast = doc.append(body, Element::new("div").class("toast"));
    let toast_button = doc.append(toast, Element::new("button"));
    let timer = doc.append(toast, Element::new("div").class("timer"));
    buttons.insert(0, input);
    FocusPage {
        doc,
        search,
        entries,
        buttons,
        toast_button,
        timer,
    }
}

fn move_focus(doc: &mut Document, from: Option<NodeId>, to: Option<NodeId>) {
    if let Some(f) = from {
        doc.set_state(f, State::FOCUS, false);
    }
    if let Some(t) = to {
        doc.set_state(t, State::FOCUS, true);
    }
}

#[test]
fn focus_changes_restyle_like_a_full_cascade() {
    for extra in [
        "",
        ".entry:focus-within + .entry { margin-top: 3px }",
        ":is(.toast:focus-within .timer) { width: 9px }",
        ":is(.list:focus-within .label) { opacity: 0.25 }",
        ":root:focus-within { font-size: 20px }",
        ":root:focus-within { font-size: 20px } .entry { font-size: 13px } .label { margin-left: 1rem }",
        ".entry:focus-within { color: rgb(10, 20, 30) }",
        ".list:focus-within .label { font-weight: 700 }",
        "body:focus-within { color: rgb(10, 20, 30) }",
    ] {
        let s = stylist(&format!("{FOCUS_CSS}{extra}"));
        let mut p = focus_page(8);
        let mut prev = s.compute(&p.doc);
        let path = [
            Some(p.buttons[0]),
            Some(p.buttons[3]),
            Some(p.buttons[4]),
            Some(p.toast_button),
            Some(p.buttons[8]),
            None,
            Some(p.buttons[2]),
        ];
        let mut at = None;
        for to in path {
            move_focus(&mut p.doc, at, to);
            at = to;
            let next = s.restyle(&p.doc, &prev);
            same(&next, &s.compute(&p.doc));
            prev = next;
        }
        assert_eq!(
            prev.style(p.timer).map(|t| t.opacity),
            s.compute(&p.doc).style(p.timer).map(|t| t.opacity)
        );
        let _ = (p.search, &p.entries);
    }
}

#[test]
fn a_tab_press_restyles_only_the_rows_it_leaves_and_enters() {
    let s = stylist(FOCUS_CSS);
    let mut p = focus_page(2000);
    move_focus(&mut p.doc, None, Some(p.buttons[1]));
    let mut prev = s.compute(&p.doc);
    for (from, to) in [(1, 2), (2, 3), (3, 1000)] {
        move_focus(&mut p.doc, Some(p.buttons[from]), Some(p.buttons[to]));
        let next = s.restyle(&p.doc, &prev);
        same(&next, &s.compute(&p.doc));
        let touched = [p.entries[from - 1], p.entries[to - 1]];
        let inside = |n: NodeId| touched.iter().any(|e| p.doc.descendants(*e).contains(&n));
        for n in 0..p.doc.len() {
            let (Some(a), Some(b)) = (&prev.styles[n], &next.styles[n]) else {
                continue;
            };
            if !inside(n) {
                assert!(Rc::ptr_eq(&a.style, &b.style), "node {n} was restyled");
            }
        }
        assert!(next.restyled() <= 12, "{} nodes restyled", next.restyled());
        assert!(next.restyled() >= 2);
        prev = next;
    }
    move_focus(&mut p.doc, Some(p.buttons[1000]), Some(p.buttons[0]));
    let next = s.restyle(&p.doc, &prev);
    same(&next, &s.compute(&p.doc));
    assert!(next.restyled() <= 16, "{} nodes restyled", next.restyled());
    assert!(Rc::ptr_eq(
        &prev.styles[p.entries[5]].as_ref().expect("style").style,
        &next.styles[p.entries[5]].as_ref().expect("style").style
    ));
}
