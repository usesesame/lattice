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
        let kept = Rc::ptr_eq(&a.style, &b.style);
        assert_eq!(kept, a.style == b.style, "node {n}");
        assert!(kept || inside(n), "node {n}");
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

fn set_chain_state(doc: &mut Document, node: NodeId, state: State, on: bool) {
    let mut at = Some(node);
    while let Some(n) = at {
        doc.set_state(n, state, on);
        at = doc.parent(n);
    }
}

#[test]
fn active_and_hover_chains_restyle_like_a_full_cascade() {
    for extra in [
        "",
        ".entry:active { background-color: rgb(11, 22, 33) }",
        ".entry:active > button { color: rgb(22, 33, 44) }",
        ".entry:hover .label { opacity: 0.7 }",
        ":not(:active) .label { font-weight: 600 }",
        ":is(.entry:active .label) { width: 12px }",
        "body:active { color: rgb(33, 44, 55) }",
        ":root:active { font-size: 20px } .label { margin-left: 1rem }",
        ".entry:active + .entry { margin-top: 5px }",
        ".entry:hover ~ .entry { margin-bottom: 4px }",
        ".entry:active::after { content: \"a\"; color: rgb(1, 2, 3) }",
        ".entry:hover::before { content: \"h\"; color: rgb(4, 5, 6) }",
    ] {
        let s = stylist(&format!("{FOCUS_CSS}{extra}"));
        let mut p = focus_page(8);
        let mut prev = s.compute(&p.doc);
        for (target, state, on) in [
            (p.buttons[2], State::HOVER, true),
            (p.buttons[2], State::ACTIVE, true),
            (p.buttons[2], State::ACTIVE, false),
            (p.buttons[2], State::HOVER, false),
            (p.buttons[5], State::HOVER, true),
            (p.buttons[5], State::ACTIVE, true),
            (p.buttons[5], State::ACTIVE, false),
            (p.buttons[5], State::HOVER, false),
        ] {
            set_chain_state(&mut p.doc, target, state, on);
            let next = s.restyle(&p.doc, &prev);
            same(&next, &s.compute(&p.doc));
            prev = next;
        }
    }
}

#[test]
fn active_and_hover_chains_reuse_unrelated_rows_on_a_large_list() {
    let sheet = "
        .entry { background-color: transparent }
        .entry:hover { background-color: rgb(10, 10, 10) }
        .entry button:active { background-color: rgb(20, 20, 20) }
        .entry button:hover .label { color: rgb(30, 30, 30) }
        :is(.other, :where(.entry button, .control)):hover .label { opacity: 0.6 }
        .search:focus-within { background-color: rgb(40, 40, 40) }
        .other > div:first-child { min-width: 0 }
        .other > div:nth-child(2) { min-width: 0 }
    ";
    let s = stylist(sheet);
    let mut p = focus_page(2000);
    let mut prev = s.compute(&p.doc);

    set_chain_state(&mut p.doc, p.buttons[500], State::HOVER, true);
    let after_hover = s.restyle(&p.doc, &prev);
    same(&after_hover, &s.compute(&p.doc));
    assert!(
        after_hover.restyled() <= 30,
        "hover chain restyled {} nodes",
        after_hover.restyled()
    );
    for untouched in [p.entries[0], p.entries[1000], p.entries[1999]] {
        assert!(Rc::ptr_eq(
            &prev.styles[untouched].as_ref().expect("style").style,
            &after_hover.styles[untouched].as_ref().expect("style").style
        ));
    }
    prev = after_hover;

    set_chain_state(&mut p.doc, p.buttons[500], State::ACTIVE, true);
    let after_active = s.restyle(&p.doc, &prev);
    same(&after_active, &s.compute(&p.doc));
    assert!(
        after_active.restyled() <= 30,
        "active chain restyled {} nodes",
        after_active.restyled()
    );
    for untouched in [p.entries[0], p.entries[1000], p.entries[1999]] {
        assert!(Rc::ptr_eq(
            &prev.styles[untouched].as_ref().expect("style").style,
            &after_active.styles[untouched]
                .as_ref()
                .expect("style")
                .style
        ));
    }
}

#[test]
fn uppercase_mutated_tag_still_matches_tag_rules() {
    let mut doc = Document::new();
    let d = doc.append(doc.root(), Element::new("div"));
    doc.element_mut(d).expect("el").tag = "DIV".into();
    let s = stylist("div { opacity: 0.4 }");
    let res = s.compute(&doc);
    assert!((res.style(d).expect("style").opacity - 0.4).abs() < 1e-4);
}

#[test]
fn class_and_attr_selection_change_restyles_only_touched_rows_in_large_list() {
    let sheet = "
        .entry { background-color: transparent }
        .entry.selected { background-color: rgb(20, 30, 40) }
        .entry.selected .label { color: rgb(10, 80, 160) }
        .entry button[aria-current=\"true\"] { font-weight: 700 }
        .card + .card { margin-top: 4px }
    ";
    let s = stylist(sheet);
    let mut p = focus_page(2000);
    p.doc
        .set_classes(p.entries[10], &["entry".into(), "selected".into()]);
    p.doc.set_attr(p.buttons[11], "aria-current", Some("true"));
    let prev = s.compute(&p.doc);

    p.doc.set_classes(p.entries[10], &["entry".into()]);
    p.doc.set_attr(p.buttons[11], "aria-current", None);
    p.doc
        .set_classes(p.entries[11], &["entry".into(), "selected".into()]);
    p.doc.set_attr(p.buttons[12], "aria-current", Some("true"));

    let next = s.restyle(&p.doc, &prev);
    assert!(!next.was_full_cascade());
    same(&next, &s.compute(&p.doc));
    assert!(
        next.restyled() <= 40,
        "selection mutation restyled {} nodes",
        next.restyled()
    );
    for untouched in [p.entries[0], p.entries[500], p.entries[1999]] {
        assert!(Rc::ptr_eq(
            &prev.styles[untouched].as_ref().expect("style").style,
            &next.styles[untouched].as_ref().expect("style").style
        ));
    }
}

#[test]
fn sibling_combinators_restyle_on_class_and_attr_mutations() {
    for extra in [
        ".entry.flag + .entry { margin-top: 6px } .entry.flag + .entry .label { color: rgb(9, 8, 7) }",
        ".entry.flag + .entry + .entry { margin-left: 9px }",
        ".entry[data-flag] ~ .entry { opacity: 0.6 }",
    ] {
        let s = stylist(&format!("{FOCUS_CSS}{extra}"));
        let mut p = focus_page(8);
        let mut prev = s.compute(&p.doc);

        p.doc
            .set_classes(p.entries[2], &["entry".into(), "flag".into()]);
        p.doc.set_attr(p.entries[2], "data-flag", Some("1"));
        let next = s.restyle(&p.doc, &prev);
        assert!(!next.was_full_cascade());
        same(&next, &s.compute(&p.doc));
        prev = next;

        p.doc.set_classes(p.entries[2], &["entry".into()]);
        p.doc.set_attr(p.entries[2], "data-flag", None);
        let next = s.restyle(&p.doc, &prev);
        assert!(!next.was_full_cascade());
        same(&next, &s.compute(&p.doc));
    }
}

#[test]
fn inline_style_and_text_empty_mutations_restyle_accurately() {
    let s = stylist(
        ".entry { color: rgb(1, 2, 3) } .label:empty { opacity: 0.2 } .label { margin-left: 1rem }",
    );
    let mut p = focus_page(20);
    let mut prev = s.compute(&p.doc);

    p.doc
        .set_inline_style(p.entries[3], Some("color: rgb(90, 80, 70)"));
    let next = s.restyle(&p.doc, &prev);
    assert!(!next.was_full_cascade());
    same(&next, &s.compute(&p.doc));
    assert!(Rc::ptr_eq(
        &prev.styles[p.entries[10]].as_ref().expect("style").style,
        &next.styles[p.entries[10]].as_ref().expect("style").style
    ));
    prev = next;

    let label = p.doc.children(p.buttons[4])[0];
    let text_node = p.doc.children(label)[0];
    p.doc.set_text(text_node, "");
    let next = s.restyle(&p.doc, &prev);
    assert!(!next.was_full_cascade());
    same(&next, &s.compute(&p.doc));
    prev = next;

    p.doc
        .set_inline_style(p.doc.root(), Some("font-size: 24px"));
    let next = s.restyle(&p.doc, &prev);
    assert!(next.was_full_cascade());
    same(&next, &s.compute(&p.doc));

    let no_empty = stylist(".entry { color: rgb(1, 2, 3) }");
    let prev2 = no_empty.compute(&p.doc);
    p.doc.set_text(text_node, "back");
    let next2 = no_empty.restyle(&p.doc, &prev2);
    assert!(!next2.was_full_cascade());
    assert_eq!(next2.restyled(), 0);
    same(&next2, &no_empty.compute(&p.doc));
}

#[test]
fn localized_tree_edits_and_slot_growth_restyle_only_mutated_container() {
    let sheet = "
        .entry { background-color: transparent }
        .toast > div:first-child { margin-top: 2px }
        .toast > div:last-child { margin-bottom: 4px }
        .chip::before { content: \"*\" }
    ";
    let s = stylist(sheet);
    let mut p = focus_page(500);
    let toast = p.doc.parent(p.toast_button).expect("toast");
    let mut prev = s.compute(&p.doc);

    p.doc.remove(p.timer).expect("remove timer");
    let a = p.doc.append(toast, Element::new("div").class("chip"));
    let b = p.doc.append(toast, Element::new("div").class("chip"));
    let c = p.doc.append(toast, Element::new("span").class("extra"));
    p.doc.append_text(c, "new");
    let next = s.restyle(&p.doc, &prev);
    assert!(!next.was_full_cascade());
    same(&next, &s.compute(&p.doc));
    assert!(
        next.restyled() <= 20,
        "detail swap restyled {} nodes",
        next.restyled()
    );
    assert!(Rc::ptr_eq(
        &prev.styles[p.entries[100]].as_ref().expect("style").style,
        &next.styles[p.entries[100]].as_ref().expect("style").style
    ));
    prev = next;

    p.doc.move_before(b, toast, Some(a)).expect("move_before");
    let next = s.restyle(&p.doc, &prev);
    assert!(!next.was_full_cascade());
    same(&next, &s.compute(&p.doc));
    prev = next;

    let mut order: Vec<NodeId> = p.doc.children(toast).to_vec();
    order.reverse();
    p.doc.reorder_children(toast, &order).expect("reorder");
    let next = s.restyle(&p.doc, &prev);
    assert!(!next.was_full_cascade());
    same(&next, &s.compute(&p.doc));
    prev = next;

    p.doc.remove(a).expect("remove chip");
    let next = s.restyle(&p.doc, &prev);
    assert!(!next.was_full_cascade());
    same(&next, &s.compute(&p.doc));
}

#[test]
fn removing_focused_node_updates_focus_within_ancestors() {
    let s = stylist(
        ".toast:focus-within { background-color: rgb(1, 2, 3) } .toast:focus-within .timer { opacity: 0.4 }",
    );
    let mut p = focus_page(10);
    p.doc.set_state(p.toast_button, State::FOCUS, true);
    let prev = s.compute(&p.doc);
    let toast = p.doc.parent(p.toast_button).expect("toast");
    assert!((prev.style(p.timer).expect("style").opacity - 0.4).abs() < 1e-4);

    p.doc.remove(p.toast_button).expect("remove focused");
    let next = s.restyle(&p.doc, &prev);
    assert!(!next.was_full_cascade());
    same(&next, &s.compute(&p.doc));
    assert!((next.style(p.timer).expect("style").opacity - 1.0).abs() < 1e-4);
    let _ = toast;
}

#[test]
fn element_mut_tag_change_invalidates_sibling_of_type_rules() {
    let s = stylist("span:first-of-type { opacity: 0.3 } div:nth-of-type(2) { margin-left: 7px }");
    let mut doc = Document::new();
    let wrap = doc.append(doc.root(), Element::new("section"));
    let a = doc.append(wrap, Element::new("div"));
    let b = doc.append(wrap, Element::new("span"));
    let c = doc.append(wrap, Element::new("div"));
    let prev = s.compute(&doc);

    doc.element_mut(a).expect("el").tag = "span".into();
    let next = s.restyle(&doc, &prev);
    assert!(!next.was_full_cascade());
    same(&next, &s.compute(&doc));
    let _ = (b, c);
}

#[test]
fn change_log_overflow_and_cloned_document_fall_back_to_full_cascade() {
    let s = stylist(".entry { color: rgb(1, 2, 3) } .entry.on { color: rgb(9, 8, 7) }");
    let mut p = focus_page(5);
    let prev = s.compute(&p.doc);

    let mut cloned = p.doc.clone();
    cloned.set_classes(p.entries[0], &["entry".into(), "on".into()]);
    let cloned_res = s.restyle(&cloned, &prev);
    assert!(cloned_res.was_full_cascade());
    same(&cloned_res, &s.compute(&cloned));

    for i in 0..4200 {
        let on = i % 2 == 0;
        let classes = if on {
            vec!["entry".into(), "on".into()]
        } else {
            vec!["entry".into()]
        };
        p.doc.set_classes(p.entries[0], &classes);
    }
    let overflowed = s.restyle(&p.doc, &prev);
    assert!(overflowed.was_full_cascade());
    same(&overflowed, &s.compute(&p.doc));

    p.doc
        .set_classes(p.entries[1], &["entry".into(), "on".into()]);
    let recovered = s.restyle(&p.doc, &overflowed);
    assert!(!recovered.was_full_cascade());
    same(&recovered, &s.compute(&p.doc));
}

#[test]
fn incremental_restyle_parity_with_pseudos_cv_nodes_and_slot_growth() {
    let sheet = "
        .entry { content-visibility: auto; contain-intrinsic-size: auto 36px; background-color: transparent }
        .entry.selected { background-color: rgb(15, 25, 35) }
        .entry.selected::after { content: \"*\"; color: rgb(200, 10, 10) }
        .entry.shown { content-visibility: visible }
        .entry[data-flag=\"1\"] .label { color: rgb(5, 90, 180) }
        .entry:focus-within { border-left-width: 3px }
    ";
    let s = stylist(&format!("{FOCUS_CSS}{sheet}"));
    let mut p = focus_page(400);
    let prev = s.compute(&p.doc);

    p.doc
        .set_classes(p.entries[10], &["entry".into(), "selected".into()]);
    p.doc.set_attr(p.entries[10], "data-flag", Some("1"));
    p.doc.set_inline_style(p.buttons[11], Some("opacity: 0.75"));
    let r1 = s.restyle(&p.doc, &prev);
    assert!(!r1.was_full_cascade());
    assert!(r1.restyled() < 30, "restyled {}", r1.restyled());
    same(&r1, &s.compute(&p.doc));
    assert!(Rc::ptr_eq(
        &prev.styles[p.entries[200]].as_ref().expect("style").style,
        &r1.styles[p.entries[200]].as_ref().expect("style").style
    ));

    let list = p.doc.parent(p.entries[0]).expect("list");
    let removed_row = p.entries[20];
    p.doc.remove(removed_row).expect("remove");
    let added = p
        .doc
        .append(list, Element::new("div").class("entry selected"));
    let added_btn = p.doc.append(added, Element::new("button"));
    let added_lbl = p.doc.append(added_btn, Element::new("span").class("label"));
    p.doc.append_text(added_lbl, "New");
    let extra = p.doc.append(list, Element::new("div").class("entry"));
    let extra_btn = p.doc.append(extra, Element::new("button"));
    let extra_lbl = p.doc.append(extra_btn, Element::new("span").class("label"));
    p.doc.append_text(extra_lbl, "Extra");
    let r2 = s.restyle(&p.doc, &r1);
    assert!(!r2.was_full_cascade());
    same(&r2, &s.compute(&p.doc));

    p.doc
        .set_classes(p.entries[50], &["entry".into(), "shown".into()]);
    let r3 = s.restyle(&p.doc, &r2);
    assert!(!r3.was_full_cascade());
    same(&r3, &s.compute(&p.doc));

    move_focus(&mut p.doc, None, Some(added_btn));
    let r4 = s.restyle(&p.doc, &r3);
    assert!(!r4.was_full_cascade());
    same(&r4, &s.compute(&p.doc));
}

#[test]
fn attributes_do_not_invalidate_unrelated_class_queries() {
    let Page {
        mut doc,
        rows,
        inputs,
    } = page();
    let css = stylist(
        ".row:has(.flag) {width:44px} [data-placed] + .label {color:red} #active {height:28px}",
    );
    let base = css.compute(&doc);
    doc.set_attr(inputs[0], "data-placed", Some(""));
    doc.set_id(inputs[0], Some("active"));
    let next = css.restyle(&doc, &base);
    same(&next, &css.compute(&doc));
    assert!(next.restyled() < rows.len());
    doc.set_classes(inputs[0], &["flag".to_string()]);
    let changed = css.restyle(&doc, &next);
    same(&changed, &css.compute(&doc));
    assert_ne!(changed.style(rows[0]), next.style(rows[0]));
}

#[test]
fn unrelated_relational_rules_leave_other_branches_alone() {
    let Page {
        mut doc,
        rows,
        inputs,
    } = page();
    let css =
        stylist(".tools:has(.pending) + .row{color:red} .tools:has(.pending) .icon{height:15px}");
    let base = css.compute(&doc);
    let node = doc.append(rows[4], Element::new("span").class("pending"));
    let next = css.restyle(&doc, &base);
    same(&next, &css.compute(&doc));
    assert!(!next.was_full_cascade());
    doc.set_classes(rows[0], &["tools".into()]);
    doc.move_before(node, rows[0], Some(inputs[0])).unwrap();
    let changed = css.restyle(&doc, &next);
    same(&changed, &css.compute(&doc));
    assert_ne!(changed.style(rows[1]), next.style(rows[1]));
    doc.remove(node).unwrap();
    same(&css.restyle(&doc, &changed), &css.compute(&doc));
}

#[test]
fn mixed_selector_syntax_preserves_other_diagnostics() {
    let sheet = Stylesheet::parse(
        "input:is(:checked,:indeterminate){color:red} input:indeterminate::before{content:''} input:unknown{opacity:0}",
    );
    assert_eq!(sheet.warnings.len(), 1, "{:?}", sheet.warnings);
    assert!(sheet.warnings[0].contains("unknown"));
}

#[test]
fn a_description_restyles_only_when_a_selector_reads_it() {
    let quiet = stylist(".list ~ .list { margin-top: 1px }");
    let read = stylist(
        "[aria-label=\"Open\"] .label { color: rgb(3, 3, 3) } .row:not([title]) + .row { margin-top: 2px }",
    );
    let changes: [(&str, Option<&str>); 6] = [
        ("aria-valuenow", Some("12")),
        ("aria-label", Some("Open")),
        ("title", Some("Drag")),
        ("aria-label", Some("Shut")),
        ("title", None),
        ("aria-label", None),
    ];
    for (stylist, reads) in [(&quiet, false), (&read, true)] {
        for at_once in [false, true] {
            let mut p = page();
            let mut prev = stylist.compute(&p.doc);
            for (name, value) in changes {
                if at_once {
                    let attrs: Vec<_> = value
                        .map(|v| (name.to_string(), v.to_string()))
                        .into_iter()
                        .collect();
                    p.doc.set_attrs(p.rows[1], &attrs);
                } else {
                    p.doc.set_attr(p.rows[1], name, value);
                }
                let next = stylist.restyle(&p.doc, &prev);
                same(&next, &stylist.compute(&p.doc));
                let touched = reads && (at_once || name != "aria-valuenow");
                if !at_once {
                    assert_eq!(next.restyled() > 0, touched, "{name}");
                } else if !reads {
                    assert_eq!(next.restyled(), 0, "{name}");
                }
                prev = next;
            }
            p.doc.set_attrs(
                p.rows[1],
                &[
                    ("aria-label".into(), "Open".into()),
                    ("hidden".into(), String::new()),
                ],
            );
            let next = stylist.restyle(&p.doc, &prev);
            same(&next, &stylist.compute(&p.doc));
            assert!(next.restyled() > 0);
        }
    }
}

#[test]
fn a_description_that_a_relational_rule_reads_is_remembered() {
    let s = stylist(
        ".row:has(.absent) { margin-top: 1px } .row[aria-expanded=true]:has(.mark) { margin-top: 2px }",
    );
    let mut p = page();
    let row = p.rows[2];
    let mark = p.doc.append(row, Element::new("i").class("mark"));
    let mut prev = s.compute(&p.doc);
    p.doc.set_attr(row, "aria-expanded", Some("true"));
    for remove in [false, true] {
        if remove {
            p.doc.remove(mark).unwrap();
        }
        let next = s.restyle(&p.doc, &prev);
        same(&next, &s.compute(&p.doc));
        prev = next;
    }
}

#[test]
fn a_new_first_legend_takes_the_exemption_of_a_disabled_fieldset() {
    let s = stylist("input:disabled { opacity: 0.25 }");
    let mut doc = Document::new();
    let set = doc.append(doc.root(), Element::new("fieldset").attr("disabled", ""));
    let legend = doc.append(set, Element::new("legend"));
    let input = doc.append(legend, Element::new("input"));
    let before = s.compute(&doc);
    assert_eq!(before.style(input).unwrap().opacity, 1.0);
    doc.insert_before(set, Element::new("legend"), Some(legend))
        .unwrap();
    let after = s.restyle(&doc, &before);
    assert_eq!(after.style(input).unwrap().opacity, 0.25);
    same(&after, &s.compute(&doc));
}

const TREE_CSS: &str = "
.box { color: rgb(1, 1, 1) }
.box:empty { padding: 3px }
.box:empty + .box { color: rgb(2, 2, 2) }
.tools > :nth-child(2) { margin-left: 5px }
.tools :last-child { margin-right: 6px }
.rows .box:nth-child(odd) { background-color: rgb(3, 3, 3) }
.rows > .box:first-child { border-top-width: 4px }
.rows .mark ~ .box { opacity: 0.5 }
.mark + .plain { width: 7px }
.box:has(.mark) { height: 8px }
.box:has(.mark) + .box { height: 9px }
.box:not(:empty) .plain { min-width: 11px }
:is(.tools, .side) > .plain:only-child { min-height: 12px }
.side .box:nth-last-child(2) { max-width: 13px }
";

fn tree_stylist() -> Stylist {
    let mut s = Stylist::new(MediaEnv::default());
    let sheet = Stylesheet::parse(TREE_CSS);
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    s.add_stylesheet(sheet);
    s
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

#[test]
fn random_tree_edits_restyle_like_a_full_cascade() {
    const NAMES: [&str; 6] = ["box", "box mark", "plain", "mark", "rows box", "side"];
    let s = tree_stylist();
    for seed in 1..=12u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut doc = Document::new();
        for name in ["tools", "rows", "side"] {
            let part = doc.append(doc.root(), Element::new("div").class(name));
            for _ in 0..3 {
                doc.append(part, Element::new("div").class("box"));
            }
        }
        let mut prev = s.compute(&doc);
        for step in 0..120 {
            for _ in 0..=dice.roll(2) {
                let root = doc.root();
                let all: Vec<NodeId> = doc
                    .descendants(root)
                    .into_iter()
                    .filter(|&n| n != root && doc.element(n).is_some())
                    .collect();
                let node = all[dice.roll(all.len())];
                let place = all[dice.roll(all.len())];
                let name = NAMES[dice.roll(NAMES.len())];
                match dice.roll(6) {
                    0 | 1 if all.len() < 60 => {
                        let children = doc.children(place).to_vec();
                        let before = children.get(dice.roll(children.len() + 1)).copied();
                        doc.insert_before(place, Element::new("div").class(name), before)
                            .unwrap();
                    }
                    2 if all.len() > 12 && doc.descendants(node).len() < 5 => {
                        doc.remove(node).unwrap();
                    }
                    3 if !doc.descendants(node).contains(&place) => {
                        let children = doc.children(place).to_vec();
                        let before = children
                            .get(dice.roll(children.len() + 1))
                            .copied()
                            .filter(|&n| n != node);
                        doc.move_before(node, place, before).unwrap();
                    }
                    4 => {
                        doc.append_text(node, ["", "words"][dice.roll(2)]);
                    }
                    _ => {
                        let classes: Vec<String> = name.split(' ').map(str::to_string).collect();
                        doc.set_classes(node, &classes);
                    }
                }
            }
            let next = s.restyle(&doc, &prev);
            let whole = s.compute(&doc);
            for n in doc.descendants(doc.root()) {
                assert_eq!(
                    next.style(n),
                    whole.style(n),
                    "seed {seed} step {step} node {n}"
                );
            }
            prev = next;
        }
    }
}

#[test]
fn a_node_moved_to_another_parent_takes_the_styles_of_its_new_place() {
    let mut s = Stylist::new(MediaEnv::default());
    s.add_stylesheet(Stylesheet::parse(
        ".warm { color: rgb(200, 0, 0) } .cold { color: rgb(0, 0, 200) }",
    ));
    let mut doc = Document::new();
    let warm = doc.append(doc.root(), Element::new("div").class("warm"));
    let cold = doc.append(doc.root(), Element::new("div").class("cold"));
    let note = doc.append(warm, Element::new("p"));
    let inner = doc.append(note, Element::new("b"));
    let prev = s.compute(&doc);
    doc.move_before(note, cold, None).unwrap();
    let next = s.restyle(&doc, &prev);
    for node in [note, inner] {
        assert_eq!(
            next.style(node).map(|s| s.color),
            next.style(cold).map(|s| s.color)
        );
    }
}

fn long_list(extra: &str) -> (Stylist, Document, NodeId, Vec<NodeId>) {
    let s = stylist(extra);
    let mut doc = Document::new();
    let list = doc.append(doc.root(), Element::new("div").class("list"));
    let rows = (0..200)
        .map(|_| {
            let row = doc.append(list, Element::new("div").class("row"));
            doc.append(row, Element::new("span").class("label"));
            row
        })
        .collect();
    (s, doc, list, rows)
}

#[test]
fn a_new_row_leaves_the_others_alone_when_rules_about_place_are_about_other_boxes() {
    for extra in [
        "",
        ".toolbar > :nth-child(2) { margin-left: 5px }",
        ".toolbar :last-child { margin-left: 5px }",
        ".note:empty { display: none }",
        ".note:has(.row) { padding: 3px }",
        ".toolbar > * + * { margin-left: 5px }",
    ] {
        let (s, mut doc, list, rows) = long_list(extra);
        let prev = s.compute(&doc);
        doc.remove(rows[0]).unwrap();
        let row = doc.append(list, Element::new("div").class("row"));
        doc.append(row, Element::new("span").class("label"));
        let next = s.restyle(&doc, &prev);
        assert!(
            next.restyled() < 8,
            "{} restyled for {extra:?}",
            next.restyled()
        );
        for n in doc.descendants(doc.root()) {
            assert_eq!(
                next.style(n),
                s.compute(&doc).style(n),
                "{extra:?} node {n}"
            );
        }
    }
}

#[test]
fn a_rule_about_place_still_reaches_every_row_it_names() {
    let (s, mut doc, _, rows) = long_list(".list > .row:nth-child(2n) { margin-top: 3px }");
    let prev = s.compute(&doc);
    doc.remove(rows[0]).unwrap();
    let next = s.restyle(&doc, &prev);
    assert!(next.restyled() >= 199);
    let whole = s.compute(&doc);
    for &row in &rows[1..] {
        assert_eq!(next.style(row), whole.style(row));
    }
}

#[test]
fn the_first_child_ends_an_empty_box_and_the_next_one_changes_nothing() {
    let mut s = Stylist::new(MediaEnv::default());
    s.add_stylesheet(Stylesheet::parse(
        "div:empty { padding: 9px } div:empty + p { margin-top: 4px }",
    ));
    let mut doc = Document::new();
    let holder = doc.append(doc.root(), Element::new("div"));
    let after = doc.append(doc.root(), Element::new("p"));
    let mut prev = s.compute(&doc);
    let alone = prev.style(after).cloned();
    for (expected, changes_place) in [(true, true), (false, false)] {
        doc.append(holder, Element::new("i"));
        let next = s.restyle(&doc, &prev);
        let whole = s.compute(&doc);
        assert_eq!(next.style(holder), whole.style(holder));
        assert_eq!(next.style(after), whole.style(after));
        assert_eq!(
            next.style(after).cloned() != prev.style(after).cloned(),
            changes_place
        );
        assert_eq!(next.restyled() > 1, expected);
        prev = next;
    }
    for child in doc.children(holder).to_vec() {
        doc.remove(child).unwrap();
    }
    let next = s.restyle(&doc, &prev);
    assert_eq!(next.style(after).cloned(), alone);
}

const SEARCH_CSS: &str = "
.list { --edge: 3px; font-size: 15px }
.row { padding: var(--edge); border-top-width: calc(var(--edge) / 3) }
.row:nth-child(odd) { background-color: rgb(3, 3, 3) }
.row:first-child { border-left-width: 4px }
.row:last-child .title { margin-bottom: 2px }
.row.open { --edge: 6px }
.row.open + .row { margin-top: 5px }
.row.open ~ .row .note { opacity: 0.5 }
.row:has(.mark) .icon { width: 2em }
.row:focus .title, .row:focus-within .note { color: rgb(9, 9, 9) }
.search:focus-within + .list .icon { height: 1em }
.row:hover .title::after { content: \"x\"; width: var(--edge) }
.title::before { content: \"a\"; margin-left: 1em }
.title .mark { font-weight: 700; font-size: 1.2em; zoom: 2 }
.note { font-size: 0.8em; text-decoration: underline }
.note:empty { display: none }
@media (max-width: 700px) { .row { margin-left: 1vw } .note { width: 50vw } }
";

struct Search {
    doc: Document,
    box_: NodeId,
    list: NodeId,
    rows: Vec<(usize, NodeId)>,
}

impl Search {
    fn new() -> Self {
        let mut doc = Document::new();
        let bar = doc.append(doc.root(), Element::new("div").class("search"));
        let box_ = doc.append(bar, Element::new("input"));
        let list = doc.append(doc.root(), Element::new("div").class("list"));
        let side = doc.append(doc.root(), Element::new("div").class("side"));
        for _ in 0..30 {
            let line = doc.append(side, Element::new("p").class("title"));
            doc.append_text(line, "Beside the list");
        }
        Self {
            doc,
            box_,
            list,
            rows: Vec::new(),
        }
    }

    fn fill(&mut self, row: NodeId, entry: usize, letters: usize) {
        for child in self.doc.children(row).to_vec() {
            self.doc.remove(child).unwrap();
        }
        self.doc.append(row, Element::new("i").class("icon"));
        let title = self.doc.append(row, Element::new("span").class("title"));
        if letters > 0 {
            let mark = self.doc.append(title, Element::new("b").class("mark"));
            self.doc.append_text(mark, &"entry"[..letters.min(5)]);
        }
        self.doc.append_text(title, &format!("Entry {entry}"));
        let note = self.doc.append(row, Element::new("span").class("note"));
        if !entry.is_multiple_of(3) {
            self.doc.append_text(note, "note");
        }
    }

    fn show(&mut self, entries: &[usize], letters: usize) {
        let (kept, gone): (Vec<_>, Vec<_>) =
            self.rows.iter().partition(|(e, _)| entries.contains(e));
        for (_, row) in gone {
            self.doc.remove(row).unwrap();
        }
        self.rows = entries
            .iter()
            .map(|&entry| {
                let row = match kept.iter().find(|(e, _)| *e == entry) {
                    Some(&(_, row)) => {
                        self.doc.move_before(row, self.list, None).unwrap();
                        row
                    }
                    None => {
                        let row = Element::new("div").class("row").attr("tabindex", "0");
                        self.doc.append(self.list, row)
                    }
                };
                self.fill(row, entry, letters);
                (entry, row)
            })
            .collect();
    }
}

#[test]
fn searching_a_list_restyles_like_a_full_cascade() {
    let mut whole_runs = 0;
    let mut part_runs = 0;
    for seed in 1..=10u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let mut s = stylist(SEARCH_CSS);
        let mut page = Search::new();
        page.show(&(0..12).collect::<Vec<_>>(), 0);
        let mut prev = s.compute(&page.doc);
        for step in 0..60 {
            for _ in 0..=dice.roll(2) {
                let row = (!page.rows.is_empty()).then(|| {
                    let at = dice.roll(page.rows.len());
                    page.rows[at].1
                });
                match (dice.roll(8), row) {
                    (0..=2, _) => {
                        let every = 1 + dice.roll(4);
                        let from = dice.roll(6);
                        let count = dice.roll(14);
                        let entries: Vec<_> = (from..).step_by(every).take(count).collect();
                        page.show(&entries, dice.roll(6));
                    }
                    (3, Some(row)) => {
                        let on = page.doc.element(row).unwrap().classes.len() == 1;
                        let names = ["row".to_string(), "open".to_string()];
                        page.doc.set_classes(row, &names[..1 + usize::from(on)]);
                    }
                    (4, Some(row)) => {
                        let on = page.doc.state(row).contains(State::HOVER);
                        page.doc.set_state(row, State::HOVER, !on);
                    }
                    (5, Some(row)) => {
                        for (_, other) in &page.rows {
                            page.doc.set_state(*other, State::FOCUS, false);
                        }
                        page.doc.set_state(row, State::FOCUS, true);
                    }
                    (6, _) => {
                        let on = page.doc.state(page.box_).contains(State::FOCUS);
                        page.doc.set_state(page.box_, State::FOCUS, !on);
                    }
                    (7, Some(row)) if page.rows.len() > 1 => {
                        page.doc.move_before(row, page.list, None).unwrap();
                        let at = page.rows.iter().position(|r| r.1 == row).unwrap();
                        let moved = page.rows.remove(at);
                        page.rows.push(moved);
                    }
                    _ => {}
                }
            }
            if dice.roll(12) == 0 {
                s.env.width = [600.0, 800.0][dice.roll(2)];
            }
            let next = s.restyle(&page.doc, &prev);
            let whole = s.compute(&page.doc);
            for n in page.doc.descendants(page.doc.root()) {
                assert_eq!(
                    next.style(n),
                    whole.style(n),
                    "seed {seed} step {step} node {n}"
                );
                assert_eq!(
                    next.pseudo_of(n).map(|n| n.and_then(|n| next.style(n))),
                    whole.pseudo_of(n).map(|n| n.and_then(|n| whole.style(n))),
                    "seed {seed} step {step} generated by node {n}"
                );
                assert_eq!(next.custom(n, "--edge"), whole.custom(n, "--edge"));
            }
            assert!(next.warnings.is_superset(&whole.warnings), "step {step}");
            if next.was_full_cascade() {
                assert_eq!(next.warnings, whole.warnings, "step {step}");
                whole_runs += 1;
            } else {
                part_runs += 1;
            }
            prev = next;
        }
    }
    assert!(
        whole_runs > 20 && part_runs > 200,
        "{whole_runs} {part_runs}"
    );
}

#[test]
fn new_search_results_take_the_styles_of_the_rows_they_replace() {
    let s = stylist(SEARCH_CSS);
    let mut page = Search::new();
    page.show(&(0..20).collect::<Vec<_>>(), 2);
    let start = s.compute(&page.doc);
    page.show(&(20..40).collect::<Vec<_>>(), 2);
    let first = s.restyle(&page.doc, &start);
    page.show(&(40..60).collect::<Vec<_>>(), 2);
    let second = s.restyle(&page.doc, &first);
    let inside = page.doc.descendants(page.list);
    assert!(!first.was_full_cascade() && !second.was_full_cascade());
    assert_eq!(second.restyled(), inside.len() - 1);
    let known: std::collections::HashSet<_> = first
        .styles
        .iter()
        .flatten()
        .map(|s| Rc::as_ptr(&s.style))
        .collect();
    for (n, style) in second.styles.iter().enumerate() {
        let Some(style) = style else { continue };
        assert!(known.contains(&Rc::as_ptr(&style.style)), "node {n}");
    }
}

#[test]
fn a_page_with_too_many_changes_keeps_the_styles_that_stay_the_same() {
    let s = stylist(SEARCH_CSS);
    let mut page = Search::new();
    page.show(&(0..20).collect::<Vec<_>>(), 2);
    let prev = s.compute(&page.doc);
    for _ in 0..3000 {
        for on in [true, false] {
            page.doc.set_state(page.box_, State::HOVER, on);
        }
    }
    let next = s.restyle(&page.doc, &prev);
    assert!(next.was_full_cascade());
    same(&next, &s.compute(&page.doc));
    assert_eq!(next.warnings, prev.warnings);
    assert!(next.warnings.iter().any(|w| w.contains("zoom")));
    for (n, (a, b)) in prev.styles.iter().zip(&next.styles).enumerate() {
        let (Some(a), Some(b)) = (a, b) else { continue };
        assert!(
            Rc::ptr_eq(&a.style, &b.style) || n >= next.first_pseudo,
            "node {n}"
        );
    }
}

#[test]
fn text_areas_that_differ_only_in_their_placeholder_do_not_share_a_style() {
    let s = stylist(
        "textarea { width: 90px }
        .plain::placeholder { color: rgb(1, 1, 1) }
        .bright::placeholder { color: rgb(200, 1, 1) }",
    );
    let mut doc = Document::new();
    for name in ["plain", "bright"] {
        doc.append(doc.root(), Element::new("textarea").class(name));
    }
    let whole = s.compute(&doc);
    let shown: Vec<_> = doc
        .children(doc.root())
        .iter()
        .map(|&n| whole.style(n).unwrap().placeholder_color)
        .collect();
    assert!(shown[0].is_some() && shown[1].is_some());
    assert_ne!(shown[0], shown[1]);
}
