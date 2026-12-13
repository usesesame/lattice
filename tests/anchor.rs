use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId};
use latticeui::layout::FixedAdvance;
use latticeui::style::cascade::Stylist;
use latticeui::view::View;

const CSS: &str = "
body { margin: 0 }
.s { height: 300px; width: 240px; overflow-y: auto }
.s > div { height: 50px }
.none { overflow-anchor: none }
.cv { height: 300px; width: 240px; overflow-y: auto }
.cv > div { content-visibility: auto; contain-intrinsic-size: auto 100px }
.cv > div > div { height: 40px }
.cv button { height: 30px; display: block; padding: 0; border: 0 }
";

struct Page {
    v: View<FixedAdvance>,
    list: NodeId,
    rows: Vec<NodeId>,
}

fn view(doc: Document, css: &str, height: f32) -> View<FixedAdvance> {
    let mut stylist = Stylist::new(MediaEnv {
        width: 800.0,
        height,
        ..MediaEnv::default()
    });
    let sheet = Stylesheet::parse(css);
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    stylist.add_stylesheet(sheet);
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    v
}

fn page(class: &str, count: usize) -> Page {
    let mut doc = Document::new();
    let list = doc.append(doc.root(), Element::new("div").class(class));
    let rows = (0..count)
        .map(|_| doc.append(list, Element::new("div")))
        .collect();
    Page {
        v: view(doc, CSS, 600.0),
        list,
        rows,
    }
}

fn top_in_port(v: &View<FixedAdvance>, list: NodeId, node: NodeId) -> f32 {
    let f = v.frame().expect("frame");
    let port = f
        .layout
        .scrollers
        .iter()
        .find(|s| s.node == list)
        .expect("scroller")
        .port;
    f.layout.get(node).expect("box").border_box.y - port.y
}

fn scrolled(class: &str) -> Page {
    let mut p = page(class, 60);
    assert!(p.v.scroll_to(p.list, 0.0, 1000.0));
    p.v.update().expect("layout");
    assert_eq!(top_in_port(&p.v, p.list, p.rows[25]), 250.0);
    p
}

fn resize(p: &mut Page, row: usize, height: f32) {
    p.v.doc
        .set_inline_style(p.rows[row], Some(&format!("height: {height}px")));
    p.v.update().expect("layout");
}

#[test]
fn a_row_growing_above_the_port_keeps_the_rows_in_view_still() {
    let mut p = scrolled("s");
    resize(&mut p, 10, 150.0);
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 1100.0));
    assert_eq!(top_in_port(&p.v, p.list, p.rows[25]), 250.0);
}

#[test]
fn a_row_shrinking_above_the_port_keeps_the_rows_in_view_still() {
    let mut p = scrolled("s");
    resize(&mut p, 10, 10.0);
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 960.0));
    assert_eq!(top_in_port(&p.v, p.list, p.rows[25]), 250.0);
}

#[test]
fn overflow_anchor_none_lets_the_content_move() {
    let mut p = scrolled("s none");
    resize(&mut p, 10, 150.0);
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 1000.0));
    assert_eq!(top_in_port(&p.v, p.list, p.rows[25]), 350.0);
}

#[test]
fn an_excluded_row_is_never_the_anchor() {
    let mut p = scrolled("s");
    p.v.doc
        .set_inline_style(p.rows[20], Some("overflow-anchor: none"));
    p.v.update().expect("layout");
    p.v.doc
        .set_inline_style(p.rows[20], Some("overflow-anchor: none; height: 150px"));
    p.v.update().expect("layout");
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 1100.0));
    assert_eq!(top_in_port(&p.v, p.list, p.rows[25]), 250.0);
}

#[test]
fn changes_to_the_anchor_or_below_it_move_nothing() {
    let mut p = scrolled("s");
    resize(&mut p, 20, 150.0);
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 1000.0));
    assert_eq!(top_in_port(&p.v, p.list, p.rows[20]), 0.0);
    let mut p = scrolled("s");
    resize(&mut p, 30, 150.0);
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 1000.0));
    assert_eq!(top_in_port(&p.v, p.list, p.rows[25]), 250.0);
}

#[test]
fn a_partly_shown_row_anchors_when_nothing_inside_it_is_fully_shown() {
    let mut p = page("s", 60);
    assert!(p.v.scroll_to(p.list, 0.0, 1020.0));
    p.v.update().expect("layout");
    resize(&mut p, 20, 150.0);
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 1020.0));
    resize(&mut p, 19, 150.0);
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 1120.0));
}

#[test]
fn removing_the_anchor_anchors_the_next_row() {
    let mut p = scrolled("s");
    p.v.doc.remove(p.rows[20]).expect("remove");
    p.v.update().expect("layout");
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 950.0));
    assert_eq!(top_in_port(&p.v, p.list, p.rows[21]), 50.0);
    assert_eq!(top_in_port(&p.v, p.list, p.rows[25]), 250.0);
}

#[test]
fn a_change_to_the_anchors_own_box_suppresses_the_adjustment() {
    let mut p = scrolled("s");
    p.v.doc
        .set_inline_style(p.rows[20], Some("height: 50px; margin-top: 30px"));
    resize(&mut p, 10, 150.0);
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 1000.0));
}

#[test]
fn a_scroller_at_its_start_does_not_anchor() {
    let mut p = page("s", 60);
    resize(&mut p, 0, 150.0);
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 0.0));
    assert_eq!(top_in_port(&p.v, p.list, p.rows[0]), 0.0);
}

#[test]
fn a_large_change_above_keeps_the_anchor_row_in_place() {
    let mut p = page("s", 60);
    assert!(p.v.scroll_to(p.list, 0.0, 2700.0));
    p.v.update().expect("layout");
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 2700.0));
    for row in 0..40 {
        p.v.doc.set_inline_style(p.rows[row], Some("height: 0px"));
    }
    p.v.update().expect("layout");
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 700.0));
    assert_eq!(top_in_port(&p.v, p.list, p.rows[54]), 0.0);
}

#[test]
fn the_document_scroller_anchors_too() {
    let mut doc = Document::new();
    let rows: Vec<NodeId> = (0..60)
        .map(|_| doc.append(doc.root(), Element::new("div").class("r")))
        .collect();
    let css = "body { margin: 0 } .r { height: 50px }";
    let mut v = view(doc, css, 600.0);
    let scroller = v.scrollers().first().expect("scroller").node;
    assert!(v.scroll_to(scroller, 0.0, 1600.0));
    v.update().expect("layout");
    let before = v
        .frame()
        .expect("frame")
        .layout
        .get(rows[37])
        .expect("box")
        .border_box
        .y;
    v.doc.set_inline_style(rows[3], Some("height: 150px"));
    v.update().expect("layout");
    assert_eq!(v.scroll_offset(scroller), (0.0, 1700.0));
    let after = v
        .frame()
        .expect("frame")
        .layout
        .get(rows[37])
        .expect("box")
        .border_box
        .y;
    assert_eq!(after, before);
}

fn skipped(class: &str) -> (View<FixedAdvance>, NodeId, Vec<NodeId>, Vec<NodeId>) {
    let mut doc = Document::new();
    let list = doc.append(doc.root(), Element::new("div").class(class));
    let mut rows = Vec::new();
    let mut buttons = Vec::new();
    for _ in 0..80 {
        let r = doc.append(list, Element::new("div"));
        let inner = doc.append(r, Element::new("div"));
        buttons.push(doc.append(inner, Element::new("button")));
        rows.push(r);
    }
    (view(doc, CSS, 600.0), list, rows, buttons)
}

#[test]
fn a_skipped_row_above_that_turns_visible_keeps_the_view_still() {
    let (mut v, list, rows, _) = skipped("cv");
    let start = top_in_port(&v, list, rows[45]);
    assert!(v.scroll_to(list, 0.0, start));
    v.update().expect("layout");
    assert_eq!(start, 4020.0);
    assert_eq!(v.scroll_offset(list).1, 3960.0);
    assert_eq!(top_in_port(&v, list, rows[45]), 0.0);
    v.doc
        .set_inline_style(rows[44], Some("content-visibility: visible; height: 200px"));
    v.update().expect("layout");
    assert_eq!(top_in_port(&v, list, rows[45]), 0.0);
    assert_eq!(v.scroll_offset(list).1, 4120.0);
}

#[test]
fn revealing_a_skipped_row_moves_like_webkitgtk_with_or_without_anchoring() {
    let mut seen = Vec::new();
    for class in ["cv", "cv none"] {
        let (mut v, list, _, buttons) = skipped(class);
        v.focus(Some(buttons[60]), true);
        v.update().expect("layout");
        assert!(v.scroll_into_view(buttons[60]));
        for _ in 0..4 {
            v.update().expect("layout");
        }
        seen.push((v.scroll_offset(list), top_in_port(&v, list, buttons[60])));
    }
    assert_eq!(seen[0], seen[1]);
}

#[test]
fn content_added_at_the_top_of_an_unscrolled_list_stays_in_view() {
    let mut p = page("s", 60);
    let first = p.v.doc.children(p.list)[0];
    let added =
        p.v.doc
            .insert_before(p.list, Element::new("div"), Some(first))
            .expect("insert");
    p.v.update().expect("layout");
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 0.0));
    assert_eq!(top_in_port(&p.v, p.list, added), 0.0);
}

#[test]
fn an_absolutely_positioned_box_is_never_the_anchor() {
    let mut doc = Document::new();
    let list = doc.append(doc.root(), Element::new("div").class("s rel"));
    let pinned = doc.append(list, Element::new("div").class("pin"));
    let rows: Vec<NodeId> = (0..60)
        .map(|_| doc.append(list, Element::new("div")))
        .collect();
    let css = format!(
        "{CSS} .rel {{ position: relative }} .s > .pin {{ position: absolute; top: 1010px; height: 20px; width: 20px }}"
    );
    let mut p = Page {
        v: view(doc, &css, 600.0),
        list,
        rows,
    };
    assert!(p.v.scroll_to(p.list, 0.0, 1000.0));
    p.v.update().expect("layout");
    resize(&mut p, 10, 150.0);
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 1100.0));
    assert_eq!(top_in_port(&p.v, p.list, p.rows[25]), 250.0);
    assert!(p.v.frame().expect("frame").layout.get(pinned).is_some());
}

fn nested(class: &str) -> (Page, Vec<NodeId>) {
    let mut doc = Document::new();
    let list = doc.append(doc.root(), Element::new("div").class(class));
    let mut rows = Vec::new();
    let mut parts = Vec::new();
    for _ in 0..60 {
        let r = doc.append(list, Element::new("div").class("row"));
        parts.push(doc.append(r, Element::new("div").class("a")));
        parts.push(doc.append(r, Element::new("div").class("b")));
        rows.push(r);
    }
    let css = format!("{CSS} .row > div {{ height: 25px }}");
    (
        Page {
            v: view(doc, &css, 600.0),
            list,
            rows,
        },
        parts,
    )
}

#[test]
fn a_change_inside_a_fully_shown_anchor_moves_nothing() {
    let (mut p, parts) = nested("s");
    assert!(p.v.scroll_to(p.list, 0.0, 1000.0));
    p.v.update().expect("layout");
    p.v.doc
        .insert_before(p.rows[20], Element::new("div"), Some(parts[40]))
        .expect("insert");
    p.v.update().expect("layout");
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 1000.0));
}

#[test]
fn a_partly_shown_row_hands_the_anchor_to_its_first_shown_child() {
    let (mut p, parts) = nested("s");
    assert!(p.v.scroll_to(p.list, 0.0, 1010.0));
    p.v.update().expect("layout");
    p.v.doc
        .insert_before(p.rows[20], Element::new("div"), Some(parts[40]))
        .expect("insert");
    p.v.update().expect("layout");
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 1035.0));
    assert_eq!(top_in_port(&p.v, p.list, parts[40]), -10.0);
}

#[test]
fn scrolling_a_nested_scroller_leaves_the_outer_offset_alone() {
    let mut doc = Document::new();
    let list = doc.append(doc.root(), Element::new("div").class("s"));
    let mut rows = Vec::new();
    for i in 0..60 {
        if i == 20 {
            let inner = doc.append(list, Element::new("div").class("inner"));
            for _ in 0..10 {
                doc.append(inner, Element::new("div").class("item"));
            }
            rows.push(inner);
        } else {
            rows.push(doc.append(list, Element::new("div")));
        }
    }
    let css =
        format!("{CSS} .s > .inner {{ height: 100px; overflow-y: auto }} .item {{ height: 30px }}");
    let mut v = view(doc, &css, 600.0);
    assert!(v.scroll_to(list, 0.0, 1010.0));
    v.update().expect("layout");
    assert!(v.scroll_to(rows[20], 0.0, 30.0));
    v.update().expect("layout");
    assert_eq!(v.scroll_offset(rows[20]), (0.0, 30.0));
    assert_eq!(v.scroll_offset(list), (0.0, 1010.0));
}

#[test]
fn scroll_padding_moves_the_anchor_below_the_padded_edge() {
    let mut p = page("s pad", 60);
    p.v.doc
        .set_inline_style(p.list, Some("scroll-padding-top: 60px"));
    p.v.update().expect("layout");
    assert!(p.v.scroll_to(p.list, 0.0, 1000.0));
    p.v.update().expect("layout");
    resize(&mut p, 20, 150.0);
    assert_eq!(p.v.scroll_offset(p.list), (0.0, 1100.0));
    assert_eq!(top_in_port(&p.v, p.list, p.rows[21]), 50.0);
}
