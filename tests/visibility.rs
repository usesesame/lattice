use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId};
use latticeui::layout::FixedAdvance;
use latticeui::platform::Event;
use latticeui::style::cascade::Stylist;
use latticeui::view::View;

const CSS: &str = "
.list { height: 300px; overflow-y: auto; display: grid; gap: 2px; align-content: start; width: 300px }
.row { content-visibility: auto; contain-intrinsic-size: auto 58px; padding: 12px }
.in { height: 36px }
.free { position: absolute; left: 400px; top: 0; width: 200px }
.fixed { content-visibility: auto; contain-intrinsic-size: 58px; padding: 12px }
.gone { content-visibility: hidden; contain-intrinsic-size: 10px 20px }
";

struct Page {
    v: View<FixedAdvance>,
    list: NodeId,
    rows: Vec<NodeId>,
    free: Vec<NodeId>,
    inner: Vec<NodeId>,
}

fn page(css: &str) -> Page {
    let mut doc = Document::new();
    let list = doc.append(doc.root(), Element::new("div").class("list"));
    let mut rows = Vec::new();
    let mut inner = Vec::new();
    for _ in 0..20 {
        let r = doc.append(list, Element::new("div").class("row"));
        inner.push(doc.append(r, Element::new("div").class("in")));
        rows.push(r);
    }
    let free_box = doc.append(doc.root(), Element::new("div").class("free"));
    let free = (0..30)
        .map(|i| {
            let r = doc.append(
                free_box,
                Element::new("div").class(if i % 2 == 1 { "row" } else { "fixed" }),
            );
            doc.append(r, Element::new("div").class("in"));
            r
        })
        .collect();
    let mut stylist = Stylist::new(MediaEnv {
        width: 1000.0,
        height: 600.0,
        ..MediaEnv::default()
    });
    let sheet = Stylesheet::parse(css);
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    stylist.add_stylesheet(sheet);
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    Page {
        v,
        list,
        rows,
        free,
        inner,
    }
}

fn heights(v: &View<FixedAdvance>, nodes: &[NodeId]) -> Vec<f32> {
    let f = v.frame().expect("frame");
    nodes
        .iter()
        .map(|n| f.layout.get(*n).expect("box").border_box.height)
        .collect()
}

fn max_y(v: &View<FixedAdvance>, node: NodeId) -> f32 {
    let f = v.frame().expect("frame");
    f.layout
        .scrollers
        .iter()
        .find(|s| s.node == node)
        .expect("scroller")
        .max
        .1
}

fn scroll(v: &mut View<FixedAdvance>, dy: f32) {
    let mut actions = Vec::new();
    v.handle(&Event::PointerMoved { x: 50.0, y: 50.0 }, &mut actions);
    v.update().expect("layout");
    v.handle(&Event::Scroll { dx: 0.0, dy }, &mut actions);
    v.update().expect("layout");
}

#[test]
fn rows_outside_the_clip_skip_their_contents_like_webkitgtk() {
    let mut p = page(CSS);
    let mut want = vec![60.0; 5];
    want.extend([82.0; 15]);
    assert_eq!(heights(&p.v, &p.rows), want);
    assert_eq!(max_y(&p.v, p.list), 1268.0);
    let f = p.v.frame().expect("frame");
    assert!(f.layout.get(p.inner[4]).is_some());
    assert!(f.layout.get(p.inner[5]).is_none());
    let free = heights(&p.v, &p.free);
    assert_eq!(&free[..11], &[60.0; 11]);
    assert_eq!(&free[11..], &[82.0; 19]);

    scroll(&mut p.v, 100_000.0);
    let mut want = vec![60.0; 5];
    want.extend([82.0; 10]);
    want.extend([60.0; 5]);
    assert_eq!(heights(&p.v, &p.rows), want);
    assert_eq!(max_y(&p.v, p.list), 1158.0);

    scroll(&mut p.v, -100_000.0);
    assert_eq!(heights(&p.v, &p.rows), want);
    assert_eq!(max_y(&p.v, p.list), 1158.0);
}

#[test]
fn hidden_content_never_lays_out_and_uses_its_intrinsic_size() {
    let p = page(&format!(
        "{CSS} .list > .row:first-child {{ content-visibility: hidden; contain-intrinsic-size: 10px 20px }}"
    ));
    let f = p.v.frame().expect("frame");
    assert_eq!(heights(&p.v, &p.rows[..1]), vec![44.0]);
    assert!(f.layout.get(p.inner[0]).is_none());
}

#[test]
fn a_focused_row_stays_laid_out_when_it_scrolls_away() {
    let css = format!("{CSS} .in {{ height: 36px }}");
    let mut doc = Document::new();
    let list = doc.append(doc.root(), Element::new("div").class("list"));
    let mut rows = Vec::new();
    let mut buttons = Vec::new();
    for _ in 0..20 {
        let r = doc.append(list, Element::new("div").class("row"));
        buttons.push(doc.append(r, Element::new("button").class("in")));
        rows.push(r);
    }
    let mut stylist = Stylist::new(MediaEnv {
        width: 1000.0,
        height: 600.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(&css));
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    v.focus(Some(buttons[0]), false);
    v.update().expect("layout");
    scroll(&mut v, 100_000.0);
    let f = v.frame().expect("frame");
    assert!(f.layout.get(buttons[0]).is_some());
    assert_eq!(heights(&v, &rows[..1]), vec![60.0]);
}

#[test]
fn an_unchanged_frame_reuses_the_layout_with_skipped_rows() {
    let mut p = page(CSS);
    p.v.update().expect("layout");
    assert!(p.v.frame().expect("frame").layout_reused);
}
