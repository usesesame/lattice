use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId};
use latticeui::layout::FixedAdvance;
use latticeui::raster::Canvas;
use latticeui::style::cascade::Stylist;
use latticeui::style::value::Rgba;
use latticeui::{Frame, render};

const BASE: &str = "html, body { margin: 0 } div { box-sizing: border-box }";

fn frame(doc: &Document, css: &str) -> Frame {
    let mut stylist = Stylist::new(MediaEnv {
        width: 400.0,
        height: 300.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(BASE));
    stylist.add_stylesheet(Stylesheet::parse(css));
    render(doc, &stylist, (400.0, 300.0), &mut FixedAdvance).expect("render")
}

fn pixel(frame: &Frame, x: usize, y: usize) -> [u8; 4] {
    let mut canvas = Canvas::new(400, 300, 1.0, Rgba::WHITE);
    canvas.draw(&frame.display_list);
    canvas.pixel(x, y)
}

fn div(doc: &mut Document, parent: NodeId, class: &str) -> NodeId {
    doc.append(parent, Element::new("div").class(class))
}

fn top(doc: &mut Document, class: &str) -> NodeId {
    let root = doc.root();
    div(doc, root, class)
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 128, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

#[test]
fn positioned_children_are_clipped_by_an_overflow_box_on_their_containing_block_chain() {
    let mut doc = Document::new();
    let clip = top(&mut doc, "clip");
    let abs = div(&mut doc, clip, "abs");
    let rel = div(&mut doc, clip, "rel");
    let f = frame(
        &doc,
        ".clip { position: relative; width: 100px; height: 40px; overflow: hidden }
         .abs { position: absolute; left: 0; top: 0; width: 400px; height: 100px; background-color: red }
         .rel { position: relative; top: -40px; width: 300px; height: 300px; background-color: blue }",
    );
    assert_eq!(f.display_list.hit_test(50.0, 20.0), Some(rel));
    assert_eq!(f.display_list.hit_test(300.0, 20.0), Some(doc.root()));
    assert_eq!(f.display_list.hit_test(50.0, 80.0), Some(doc.root()));
    assert_eq!(pixel(&f, 50, 20), BLUE);
    assert_eq!(pixel(&f, 300, 20), WHITE);
    assert_eq!(pixel(&f, 50, 80), WHITE);
    let _ = abs;
}

#[test]
fn absolute_children_escape_an_overflow_box_below_their_containing_block() {
    let mut doc = Document::new();
    let cb = top(&mut doc, "cb");
    let clip = div(&mut doc, cb, "clip");
    let abs = div(&mut doc, clip, "abs");
    div(&mut doc, clip, "rel");
    let f = frame(
        &doc,
        ".cb { position: relative; width: 400px; height: 100px }
         .rel { position: relative; top: 40px; width: 300px; height: 40px; background-color: blue }
         .clip { width: 100px; height: 40px; overflow: hidden }
         .abs { position: absolute; left: 0; top: 0; width: 300px; height: 80px; background-color: red }",
    );
    assert_eq!(f.display_list.hit_test(250.0, 60.0), Some(abs));
    assert_eq!(pixel(&f, 250, 60), RED);
}

#[test]
fn auto_z_index_does_not_make_a_stacking_context() {
    let mut doc = Document::new();
    let wrap = top(&mut doc, "wrap");
    let high = div(&mut doc, wrap, "high");
    let sibling = top(&mut doc, "sibling");
    let f = frame(
        &doc,
        ".wrap { position: relative; width: 100px; height: 100px }
         .high { position: absolute; left: 0; top: 0; width: 100px; height: 100px; z-index: 10; background-color: red }
         .sibling { position: absolute; left: 0; top: 0; width: 100px; height: 100px; z-index: 1; background-color: blue }",
    );
    assert_eq!(f.display_list.hit_test(50.0, 50.0), Some(high));
    assert_eq!(pixel(&f, 50, 50), RED);
    let _ = sibling;
}

#[test]
fn negative_z_index_inside_an_auto_wrapper_paints_under_the_page_flow() {
    let mut doc = Document::new();
    let wrap = top(&mut doc, "wrap");
    let under = div(&mut doc, wrap, "under");
    let flow = top(&mut doc, "flow");
    let f = frame(
        &doc,
        ".wrap { position: relative; width: 100px; height: 0 }
         .under { position: absolute; left: 0; top: 0; width: 200px; height: 100px; z-index: -1; background-color: red }
         .flow { width: 100px; height: 100px; background-color: green }",
    );
    assert_eq!(pixel(&f, 50, 50), GREEN);
    assert_eq!(pixel(&f, 150, 50), RED);
    assert_eq!(f.display_list.hit_test(50.0, 50.0), Some(flow));
    assert_eq!(f.display_list.hit_test(150.0, 50.0), Some(under));
}

#[test]
fn rounded_corners_take_no_hits() {
    let mut doc = Document::new();
    let pill = top(&mut doc, "pill");
    let round = top(&mut doc, "round");
    let inner = div(&mut doc, round, "inner");
    let f = frame(
        &doc,
        ".pill { width: 100px; height: 40px; border-radius: 20px; background-color: blue }
         .round { width: 100px; height: 100px; border-radius: 50px; overflow: hidden }
         .inner { width: 100px; height: 100px; background-color: red }",
    );
    assert_eq!(f.display_list.hit_test(50.0, 20.0), Some(pill));
    assert_eq!(f.display_list.hit_test(2.0, 2.0), Some(doc.root()));
    assert_eq!(f.display_list.hit_test(98.0, 38.0), Some(doc.root()));
    assert_eq!(f.display_list.hit_test(50.0, 90.0), Some(inner));
    assert_eq!(f.display_list.hit_test(4.0, 44.0), Some(doc.root()));
}

#[test]
fn a_radius_larger_than_half_the_box_paints_and_hits_the_same_curve() {
    let mut doc = Document::new();
    let q = top(&mut doc, "q");
    let f = frame(
        &doc,
        ".q { width: 100px; height: 100px; background-color: red; border-radius: 100px 0 0 0 }",
    );
    assert_eq!(pixel(&f, 20, 20), WHITE);
    assert_eq!(f.display_list.hit_test(20.0, 20.0), Some(doc.root()));
    assert_eq!(pixel(&f, 60, 60), RED);
    assert_eq!(f.display_list.hit_test(60.0, 60.0), Some(q));
    assert_eq!(pixel(&f, 95, 5), RED);
}

#[test]
fn z_index_applies_to_flex_items_and_not_to_plain_blocks() {
    let mut doc = Document::new();
    let bar = top(&mut doc, "bar");
    let x = div(&mut doc, bar, "x");
    div(&mut doc, bar, "y");
    let o = top(&mut doc, "o");
    top(&mut doc, "n");
    let f = frame(
        &doc,
        ".bar { display: flex; height: 100px }
         .x { width: 100px; height: 100px; z-index: 1; background-color: red }
         .y { width: 100px; height: 100px; margin-left: -50px; background-color: blue }
         .o { width: 100px; height: 100px; opacity: .99; z-index: -1; background-color: red }
         .n { width: 100px; height: 100px; margin-top: -50px; background-color: blue }",
    );
    assert_eq!(pixel(&f, 75, 50), RED);
    assert_eq!(f.display_list.hit_test(75.0, 50.0), Some(x));
    assert_eq!(f.display_list.hit_test(50.0, 175.0), Some(o));
}

#[test]
fn text_in_block_flow_paints_above_later_block_backgrounds() {
    let mut doc = Document::new();
    let a = top(&mut doc, "a");
    doc.append_text(a, "Overflowing label");
    top(&mut doc, "b");
    let f = frame(
        &doc,
        ".a { height: 10px; line-height: 40px }
         .b { height: 40px; background-color: red }",
    );
    let items = &f.display_list.items;
    let text = items
        .iter()
        .position(|i| matches!(i, latticeui::paint::Item::Text { .. }))
        .expect("text");
    let fill = items
        .iter()
        .position(|i| matches!(i, latticeui::paint::Item::Fill { .. }))
        .expect("fill");
    assert!(text > fill, "text {text} fill {fill}");
}

#[test]
fn root_overflow_clips_at_the_viewport_and_clip_on_one_axis_keeps_the_other() {
    let mut doc = Document::new();
    let tall = top(&mut doc, "tall");
    let c = top(&mut doc, "c");
    let wide = div(&mut doc, c, "wide");
    let f = frame(
        &doc,
        ":root { overflow: hidden; height: 50px }
         .tall { width: 100px; height: 100px; background-color: red }
         .c { width: 100px; height: 20px; overflow-x: clip }
         .wide { width: 300px; height: 100px; background-color: blue }",
    );
    assert_eq!(pixel(&f, 50, 75), RED);
    assert_eq!(f.display_list.hit_test(50.0, 75.0), Some(tall));
    assert_eq!(pixel(&f, 50, 150), BLUE);
    assert_eq!(f.display_list.hit_test(50.0, 150.0), Some(wide));
    assert_eq!(pixel(&f, 200, 110), WHITE);
}

#[test]
fn text_takes_the_hit_where_it_paints_over_a_later_block() {
    let mut doc = Document::new();
    let a = top(&mut doc, "a");
    doc.append_text(a, "AAAA");
    top(&mut doc, "b");
    let f = frame(
        &doc,
        ".a { height: 40px } .b { margin-top: -40px; height: 40px; background-color: blue }",
    );
    assert_eq!(f.display_list.hit_test(5.0, 5.0), Some(a));
    assert_eq!(f.display_list.hit_test(f32::NAN, f32::NAN), None);
    assert_eq!(f.display_list.hit_test(5.0, f32::INFINITY), None);
}

#[test]
fn an_empty_box_casts_no_blurred_shadow() {
    let mut doc = Document::new();
    top(&mut doc, "line");
    let f = frame(
        &doc,
        ".line { width: 100px; height: 0; margin-top: 20px; box-shadow: 0 0 10px black }",
    );
    assert_eq!(pixel(&f, 50, 20), WHITE);
}

#[test]
fn controls_in_a_disabled_fieldset_match_disabled_in_css() {
    let mut doc = Document::new();
    let set = doc.append(doc.root(), Element::new("fieldset").attr("disabled", ""));
    let legend = doc.append(set, Element::new("legend"));
    doc.append(legend, Element::new("button").class("in-legend"));
    doc.append(set, Element::new("button").class("inside"));
    doc.append(
        set,
        Element::new("optgroup").attr("disabled", "").class("group"),
    );
    let f = frame(
        &doc,
        "fieldset, legend { display: block; margin: 0; padding: 0; border: 0 }
         button, optgroup { display: block; width: 50px; height: 20px; border: 0; padding: 0; margin: 0 }
         :enabled { background-color: blue } :disabled { background-color: red }",
    );
    assert_eq!(pixel(&f, 10, 10), BLUE);
    assert_eq!(pixel(&f, 10, 30), RED);
    assert_eq!(pixel(&f, 10, 50), RED);
}
