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
