use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId};
use latticeui::layout::FixedAdvance;
use latticeui::platform::{AccessAction, AccessRequest, Event, Key, KeyEvent, Modifiers};
use latticeui::style::cascade::Stylist;
use latticeui::view::Action;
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

fn tab(v: &mut View<FixedAdvance>, shift: bool) {
    let mut actions = Vec::new();
    v.handle(
        &Event::Key(KeyEvent {
            key: Key::Tab,
            pressed: true,
            repeat: false,
            text: None,
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
        }),
        &mut actions,
    );
    v.update().expect("layout");
}

fn skipped_buttons() -> (View<FixedAdvance>, NodeId, Vec<NodeId>) {
    let css = format!(
        "{CSS} .in {{ height: 36px; display: block }} .none {{ display: none }} .ghost {{ content-visibility: hidden }}"
    );
    let mut doc = Document::new();
    let list = doc.append(doc.root(), Element::new("div").class("list"));
    let mut buttons = Vec::new();
    for i in 0..20 {
        let r = doc.append(list, Element::new("div").class("row"));
        let b = doc.append(r, Element::new("button").class("in"));
        doc.append_text(b, &format!("Entry {i}"));
        buttons.push(b);
        if i == 19 {
            let hidden = doc.append(r, Element::new("button").attr("hidden", ""));
            doc.append_text(hidden, "Hidden");
            let gone = doc.append(r, Element::new("div").class("none"));
            let inner = doc.append(gone, Element::new("button").class("in"));
            doc.append_text(inner, "Gone");
        }
    }
    let ghost = doc.append(doc.root(), Element::new("div").class("ghost"));
    let b = doc.append(ghost, Element::new("button").class("in"));
    doc.append_text(b, "Ghost");
    let mut stylist = Stylist::new(MediaEnv {
        width: 1000.0,
        height: 600.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(&css));
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    assert!(v.frame().expect("frame").layout.get(buttons[19]).is_none());
    (v, list, buttons)
}

#[test]
fn tab_reaches_buttons_in_skipped_rows_and_scrolls_them_into_view() {
    let (mut v, _, buttons) = skipped_buttons();
    tab(&mut v, true);
    assert_eq!(v.focused(), Some(buttons[19]));

    let (mut v, list, buttons) = skipped_buttons();
    let mut seen = Vec::new();
    for _ in 0..21 {
        tab(&mut v, false);
        seen.push(v.focused().expect("focus"));
    }
    let mut want = buttons.clone();
    want.push(buttons[0]);
    assert_eq!(seen, want);
    tab(&mut v, true);
    assert_eq!(v.focused(), Some(buttons[19]));
    let f = v.frame().expect("frame");
    let b = f.layout.get(buttons[19]).expect("focused box").border_box;
    let l = f.layout.get(list).expect("list").border_box;
    let offset = f
        .layout
        .scrollers
        .iter()
        .find(|s| s.node == list)
        .expect("scroller")
        .offset
        .1;
    assert!(offset > 0.0, "{offset}");
    let top = b.y;
    assert!(
        top >= l.y - 0.01 && top + b.height <= l.y + l.height + 0.01,
        "{top} {offset} {b:?} {l:?}"
    );
}

#[test]
fn screen_readers_find_buttons_in_skipped_rows() {
    let (mut v, _, buttons) = skipped_buttons();
    assert!(v.frame().expect("frame").layout.get(buttons[19]).is_none());
    let update = v.accessibility("List", true);
    let named: Vec<_> = update
        .nodes
        .iter()
        .map(|(_, n)| n)
        .filter(|n| n.role() == accesskit::Role::Button)
        .collect();
    let labels: Vec<_> = named.iter().filter_map(|n| n.label()).collect();
    let want: Vec<String> = (0..20).map(|i| format!("Entry {i}")).collect();
    assert_eq!(labels, want);
    assert_eq!(named.len(), 20);
    assert!(named.iter().all(|n| n.bounds().is_some()));
    for (_, n) in &update.nodes {
        for text in [n.label(), n.value()].into_iter().flatten() {
            assert!(!["Hidden", "Gone", "Ghost"].contains(&text), "{text}");
        }
    }
}

#[test]
fn rows_keep_turning_relevant_until_the_screen_is_filled() {
    let mut p = page(&format!(
        "{CSS} * {{ scrollbar-width: none }} .row {{ contain-intrinsic-size: auto 2000px }} .in {{ height: 20px }}"
    ));
    let laid_out = |v: &View<FixedAdvance>| {
        let f = v.frame().expect("frame");
        p.inner
            .iter()
            .take_while(|r| f.layout.get(**r).is_some())
            .count()
    };
    assert!(laid_out(&p.v) < 7);
    let mut frames = 0;
    while let Some(at) = p.v.wake() {
        frames += 1;
        assert!(frames < 10, "relevance never settled");
        p.v.tick(at);
        p.v.update().expect("layout");
    }
    assert_eq!(laid_out(&p.v), 7);
    let f = p.v.frame().expect("frame");
    let list = f.layout.get(p.list).expect("list").border_box;
    let last = f.layout.get(p.rows[6]).expect("row").border_box;
    assert!(last.y < list.y + list.height && last.y + last.height > list.y + list.height);
}

fn access(v: &mut View<FixedAdvance>, label: &str, action: AccessAction) -> Vec<Action> {
    let update = v.accessibility("List", true);
    let target = update
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(label))
        .map(|(id, _)| id.0)
        .expect("button in the tree");
    let mut actions = Vec::new();
    v.handle(
        &Event::Access(AccessRequest { target, action }),
        &mut actions,
    );
    v.update().expect("layout");
    actions
}

fn shown_in_list(v: &View<FixedAdvance>, list: NodeId, node: NodeId) -> bool {
    let f = v.frame().expect("frame");
    let (Some(b), Some(l)) = (f.layout.get(node), f.layout.get(list)) else {
        return false;
    };
    let (b, l) = (b.border_box, l.border_box);
    b.y >= l.y - 0.01 && b.y + b.height <= l.y + l.height + 0.01
}

#[test]
fn screen_reader_actions_reach_buttons_in_skipped_rows() {
    let (mut v, list, buttons) = skipped_buttons();
    let actions = access(&mut v, "Entry 19", AccessAction::Focus);
    assert_eq!(v.focused(), Some(buttons[19]));
    assert!(actions.contains(&Action::FocusChanged(Some(buttons[19]))));
    assert!(shown_in_list(&v, list, buttons[19]));

    let (mut v, _, buttons) = skipped_buttons();
    let actions = access(&mut v, "Entry 18", AccessAction::Click);
    assert!(actions.contains(&Action::Click(buttons[18])));
    assert_eq!(v.focused(), Some(buttons[18]));

    let (mut v, list, buttons) = skipped_buttons();
    assert!(access(&mut v, "Entry 17", AccessAction::ScrollIntoView).is_empty());
    assert_eq!(v.focused(), None);
    assert!(shown_in_list(&v, list, buttons[17]));
    let offset = v.scroll_offset(list).1;
    assert_eq!(offset, offset.round());
}

#[test]
fn relevance_that_never_settles_stops_asking_for_frames() {
    let css = "
* { scrollbar-width: none }
.box { position: relative; height: 1000px }
.x { position: absolute; bottom: 0; left: 0; width: 100px; content-visibility: auto; contain-intrinsic-size: 100px 900px }
.in { height: 10px }
";
    let mut doc = Document::new();
    let b = doc.append(doc.root(), Element::new("div").class("box"));
    let x = doc.append(b, Element::new("div").class("x"));
    doc.append(x, Element::new("div").class("in"));
    let mut stylist = Stylist::new(MediaEnv {
        width: 400.0,
        height: 600.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    let mut frames = 0;
    while let Some(at) = v.wake() {
        frames += 1;
        assert!(frames < 40, "relevance keeps asking for frames");
        v.tick(at);
        v.update().expect("layout");
    }
    assert!(frames > 0, "the case never oscillated");
}

fn centred_in_list(v: &View<FixedAdvance>, list: NodeId, node: NodeId) -> bool {
    let f = v.frame().expect("frame");
    let (Some(b), Some(l)) = (f.layout.get(node), f.layout.get(list)) else {
        return false;
    };
    let (b, l) = (b.border_box, l.border_box);
    ((b.y + b.height / 2.0) - (l.y + l.height / 2.0)).abs() <= 1.0
}

#[test]
fn a_skipped_button_is_laid_out_before_it_is_revealed() {
    let tall = format!(
        "{CSS} * {{ scrollbar-width: none }} .row {{ contain-intrinsic-size: 36px }} .big {{ contain-intrinsic-size: 200px }} .in {{ height: 36px; display: block }}"
    );
    let build = || {
        let mut doc = Document::new();
        let list = doc.append(doc.root(), Element::new("div").class("list"));
        let mut buttons = Vec::new();
        for i in 0..20 {
            let row = Element::new("div").class("row");
            let row = if i == 15 { row.class("big") } else { row };
            let r = doc.append(list, row);
            let b = doc.append(r, Element::new("button").class("in"));
            doc.append_text(b, &format!("Entry {i}"));
            buttons.push(b);
        }
        let mut stylist = Stylist::new(MediaEnv {
            width: 1000.0,
            height: 600.0,
            ..MediaEnv::default()
        });
        stylist.add_stylesheet(Stylesheet::parse(&tall));
        let mut v = View::new(doc, stylist, FixedAdvance);
        v.update().expect("layout");
        assert!(v.frame().expect("frame").layout.get(buttons[15]).is_none());
        (v, list, buttons)
    };
    for action in [AccessAction::Focus, AccessAction::ScrollIntoView] {
        let (mut v, list, buttons) = build();
        let focus = action == AccessAction::Focus;
        access(&mut v, "Entry 15", action);
        assert_eq!(v.focused(), focus.then_some(buttons[15]));
        assert!(centred_in_list(&v, list, buttons[15]), "{focus}");
    }
}

fn clip_rects(v: &View<FixedAdvance>) -> Vec<latticeui::layout::Rect> {
    let items = &v.frame().expect("frame").display_list.items;
    let mut pushes = 0;
    let mut pops = 0;
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        match item {
            latticeui::paint::Item::PushClip { rect, .. } => {
                pushes += 1;
                out.push(*rect);
                let next = items[i + 1..]
                    .iter()
                    .find(|n| !matches!(n, latticeui::paint::Item::SetTransform(_)));
                assert!(
                    !matches!(next, Some(latticeui::paint::Item::PopClip)),
                    "an empty clip pair at item {i}"
                );
            }
            latticeui::paint::Item::PopClip => pops += 1,
            _ => {}
        }
    }
    assert_eq!(pushes, pops);
    out
}

#[test]
fn clips_that_enclose_no_drawing_leave_the_display_list() {
    let css = format!(
        "{CSS} .list {{ display: block }} .row {{ overflow: hidden }} .in {{ background-color: rgb(1, 2, 3) }}
        .outer {{ overflow: hidden; width: 50px; height: 20px }}
        .inner {{ overflow: hidden; width: 20px; height: 10px; transform: translateX(3px) }}
        .full {{ overflow: hidden; width: 60px; height: 20px }}"
    );
    let mut p = page(&css);
    let mut doc_nodes = Vec::new();
    {
        let doc = &mut p.v.doc;
        let outer = doc.append(doc.root(), Element::new("div").class("outer"));
        let inner = doc.append(outer, Element::new("div").class("inner"));
        doc.append(inner, Element::new("div").class("inner"));
        let full = doc.append(doc.root(), Element::new("div").class("full"));
        let empty = doc.append(full, Element::new("div").class("inner"));
        doc.append_text(full, "kept");
        doc_nodes.extend([outer, inner, full, empty]);
    }
    p.v.update().expect("layout");
    scroll(&mut p.v, 600.0);
    let shown = heights(&p.v, &p.rows);
    assert!(shown.contains(&82.0) && shown.contains(&60.0), "{shown:?}");
    let rects = clip_rects(&p.v);
    let f = p.v.frame().expect("frame");
    let pad = |n: NodeId| f.layout.get(n).expect("box").padding_box();
    let visible_rows: Vec<NodeId> = p
        .rows
        .iter()
        .copied()
        .filter(|r| {
            f.layout
                .get(p.inner[p.rows.iter().position(|x| x == r).unwrap()])
                .is_some()
        })
        .collect();
    assert!(!visible_rows.is_empty());
    for r in &p.rows {
        let laid = f
            .layout
            .get(p.inner[p.rows.iter().position(|x| x == r).unwrap()])
            .is_some();
        assert_eq!(rects.contains(&pad(*r)), laid, "row {r}");
    }
    for n in [doc_nodes[0], doc_nodes[1], doc_nodes[3]] {
        assert!(!rects.contains(&pad(n)), "node {n}");
    }
    assert!(rects.contains(&pad(doc_nodes[2])));
}

fn canvas_bytes(canvas: &latticeui::raster::Canvas) -> Vec<u8> {
    let mut out = Vec::new();
    canvas.write_argb8888(&mut out);
    out
}

fn fresh_pixels(v: &View<FixedAdvance>, css: &str, w: usize, h: usize) -> Vec<u8> {
    let mut stylist = Stylist::new(v.stylist.env);
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut fresh = View::new(v.doc.clone(), stylist, FixedAdvance);
    fresh.update().expect("layout");
    for sc in v.scrollers() {
        let off = v.scroll_offset(sc.node);
        if off != (0.0, 0.0) {
            fresh.scroll_to(sc.node, off.0, off.1);
        }
    }
    let mut canvas =
        latticeui::raster::Canvas::new(w, h, 1.0, latticeui::style::value::Rgba::WHITE);
    fresh.draw(&mut canvas);
    canvas_bytes(&canvas)
}

#[test]
fn scroll_skip_splice_matches_full_layout_and_falls_back_on_variable_rows() {
    let css = "
* { scrollbar-width: none }
.list { height: 180px; width: 320px; overflow: auto; display: flex; flex-direction: column }
.row { position: relative; content-visibility: auto; contain-intrinsic-size: auto 36px; display: flex; align-items: center; height: 36px; flex-shrink: 0 }
.row .label { height: 20px; width: 140px; background-color: rgb(40, 80, 120) }
.row.tall { height: auto }
.row.tall .label { height: 120px }
.row.xform { transform: translateX(4px) }
.row.has-fixed .pin { position: fixed; top: 0; left: 0; width: 10px; height: 10px }
";
    let mut doc = Document::new();
    let list = doc.append(doc.root(), Element::new("div").class("list"));
    let mut rows = Vec::new();
    let mut labels = Vec::new();
    for i in 0..80 {
        let r = doc.append(list, Element::new("div").class("row"));
        let l = doc.append(r, Element::new("div").class("label"));
        doc.append_text(l, &format!("Row {i}"));
        rows.push(r);
        labels.push(l);
    }
    let mut stylist = Stylist::new(MediaEnv {
        width: 320.0,
        height: 200.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut v = View::new(doc, stylist, FixedAdvance);
    let mut canvas =
        latticeui::raster::Canvas::new(320, 200, 1.0, latticeui::style::value::Rgba::WHITE);
    v.draw(&mut canvas);

    for offset in [120.0f32, 360.0, 1200.0, 0.0] {
        v.scroll_to(list, 0.0, offset);
        v.draw(&mut canvas);
        assert!(
            v.frame().expect("frame").layout_reused,
            "uniform scroll to {offset} should splice without full layout"
        );
        assert_eq!(canvas_bytes(&canvas), fresh_pixels(&v, css, 320, 200));
    }

    v.doc.set_classes(rows[25], &["row".into(), "tall".into()]);
    v.draw(&mut canvas);
    v.scroll_to(list, 0.0, 25.0 * 36.0);
    v.draw(&mut canvas);
    let tall_h = v
        .frame()
        .expect("frame")
        .layout
        .get(rows[25])
        .expect("tall row")
        .border_box
        .height;
    assert!((tall_h - 120.0).abs() < 1.0, "tall row height {tall_h}");
    assert_eq!(canvas_bytes(&canvas), fresh_pixels(&v, css, 320, 200));

    v.doc.set_classes(rows[25], &["row".into()]);
    v.doc.set_classes(rows[40], &["row".into(), "xform".into()]);
    let pin = v.doc.append(rows[41], Element::new("div").class("pin"));
    v.doc
        .set_classes(rows[41], &["row".into(), "has-fixed".into()]);
    v.scroll_to(list, 0.0, 0.0);
    v.draw(&mut canvas);
    v.scroll_to(list, 0.0, 40.0 * 36.0);
    v.draw(&mut canvas);
    assert!(v.frame().expect("frame").layout.get(pin).is_some());
    assert_eq!(canvas_bytes(&canvas), fresh_pixels(&v, css, 320, 200));
    let _ = labels;
}

#[test]
fn fast_visibility_matches_nested_scrollers_focus_reveal_and_removals() {
    let css = "
* { scrollbar-width: none }
.outer { height: 220px; width: 320px; overflow: auto }
.partial { overflow-x: hidden; overflow-y: visible; width: 300px }
.inner { height: 140px; width: 280px; overflow: auto }
.row { content-visibility: auto; contain-intrinsic-size: auto 40px }
.in { height: 40px; display: block }
";
    let mut doc = Document::new();
    let outer = doc.append(doc.root(), Element::new("div").class("outer"));
    let partial = doc.append(outer, Element::new("div").class("partial"));
    let inner = doc.append(partial, Element::new("div").class("inner"));
    let mut rows = Vec::new();
    let mut btns = Vec::new();
    for i in 0..30 {
        let r = doc.append(inner, Element::new("div").class("row"));
        let b = doc.append(r, Element::new("button").class("in"));
        doc.append_text(b, &format!("Item {i}"));
        rows.push(r);
        btns.push(b);
    }
    let mut stylist = Stylist::new(MediaEnv {
        width: 320.0,
        height: 240.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    assert!(v.frame().expect("frame").layout.get(btns[0]).is_some());
    assert!(v.frame().expect("frame").layout.get(btns[20]).is_none());

    v.focus(Some(btns[20]), true);
    v.update().expect("layout");
    assert!(v.frame().expect("frame").layout.get(btns[20]).is_some());

    v.scroll_to(inner, 0.0, 240.0);
    v.update().expect("layout");
    assert!(v.frame().expect("frame").layout.get(btns[20]).is_some());
    assert!(v.frame().expect("frame").layout.get(btns[6]).is_some());

    v.doc.remove(rows[0]).expect("remove");
    v.update().expect("layout");
    let mut canvas =
        latticeui::raster::Canvas::new(320, 240, 1.0, latticeui::style::value::Rgba::WHITE);
    v.draw(&mut canvas);
    assert_eq!(canvas_bytes(&canvas), fresh_pixels(&v, css, 320, 240));
}

#[test]
fn clip_culled_skipped_rows_match_pixels_hit_test_and_shadows() {
    let css = "
* { scrollbar-width: none }
.list { height: 120px; width: 240px; overflow: hidden; display: flex; flex-direction: column }
.row { position: relative; content-visibility: auto; contain-intrinsic-size: auto 40px; height: 40px; flex-shrink: 0; background-color: rgb(230, 235, 240) }
.row.glow { box-shadow: 0 -24px 8px 4px rgb(220, 40, 40) }
.row .label { height: 20px }
";
    let mut doc = Document::new();
    let list = doc.append(doc.root(), Element::new("div").class("list"));
    let mut rows = Vec::new();
    for i in 0..400 {
        let el = if i == 3 {
            Element::new("div").class("row glow")
        } else {
            Element::new("div").class("row")
        };
        let r = doc.append(list, el);
        let l = doc.append(r, Element::new("div").class("label"));
        doc.append_text(l, &format!("R{i}"));
        rows.push(r);
    }
    let mut stylist = Stylist::new(MediaEnv {
        width: 240.0,
        height: 200.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut v = View::new(doc, stylist, FixedAdvance);
    let mut canvas =
        latticeui::raster::Canvas::new(240, 200, 1.0, latticeui::style::value::Rgba::WHITE);
    v.draw(&mut canvas);

    let f = v.frame().expect("frame");
    assert!(
        f.display_list.items.len() < 80,
        "clipped skipped rows inflated display list to {}",
        f.display_list.items.len()
    );
    assert_eq!(
        v.hit_test(20.0, 10.0).map(|n| v
            .doc
            .ancestors(n)
            .chain(std::iter::once(n))
            .any(|a| a == rows[0])),
        Some(true)
    );
    assert!(v.hit_test(20.0, 160.0).is_none_or(|n| n == v.doc.root()));

    let mut saw_red_glow = false;
    for y in 95..120 {
        let px = canvas.pixel(120, y);
        if px[0] > px[1] + 5 {
            saw_red_glow = true;
            break;
        }
    }
    assert!(
        saw_red_glow,
        "shadow from skipped row below clip was culled"
    );
}
