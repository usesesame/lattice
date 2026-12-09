use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId, State};
use latticeui::layout::FixedAdvance;
use latticeui::paint::Item;
use latticeui::style::cascade::Stylist;
use latticeui::{Frame, render, rerender};

const CSS: &str = ".list { display: flex; flex-direction: column; width: calc(100% - 20px) }
.card { height: 40px; border: 1px solid #ccc; margin: min(2%, 4px) }
.card:hover { border-color: #3b6e5a }
.card:focus { height: 60px }";

fn setup() -> (Document, Stylist, NodeId, NodeId) {
    let mut doc = Document::new();
    let list = doc.append(doc.root(), Element::new("div").class("list"));
    let card = doc.append(list, Element::new("div").class("card"));
    let label = doc.append_text(card, "Example");
    doc.append(list, Element::new("div").class("card"));
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(CSS));
    (doc, stylist, card, label)
}

fn again(frame: Frame, doc: &Document, stylist: &Stylist, viewport: (f32, f32)) -> Frame {
    rerender(frame, doc, stylist, viewport, &mut FixedAdvance).expect("rerender")
}

fn border_colour(frame: &Frame) -> Option<[u8; 4]> {
    frame.display_list.items.iter().find_map(|i| match i {
        Item::Border { colors, .. } => Some(colors[0].to_u8()),
        _ => None,
    })
}

#[test]
fn a_paint_only_change_keeps_the_layout() {
    let (mut doc, stylist, card, _) = setup();
    let first = render(&doc, &stylist, (400.0, 300.0), &mut FixedAdvance).expect("render");
    assert!(!first.layout_reused);
    let before = border_colour(&first);
    let unchanged = again(first, &doc, &stylist, (400.0, 300.0));
    assert!(unchanged.layout_reused);
    doc.set_state(card, State::HOVER, true);
    let hovered = again(unchanged, &doc, &stylist, (400.0, 300.0));
    assert!(hovered.layout_reused);
    assert_ne!(border_colour(&hovered), before);
    assert_eq!(border_colour(&hovered), Some([0x3b, 0x6e, 0x5a, 255]));
}

#[test]
fn layout_changes_run_layout_again() {
    let (mut doc, stylist, card, label) = setup();
    let first = render(&doc, &stylist, (400.0, 300.0), &mut FixedAdvance).expect("render");
    assert_eq!(
        first.layout.get(card).map(|b| b.border_box.height),
        Some(42.0)
    );

    doc.set_state(card, State::FOCUS, true);
    let focused = again(first, &doc, &stylist, (400.0, 300.0));
    assert!(!focused.layout_reused);
    assert_eq!(
        focused.layout.get(card).map(|b| b.border_box.height),
        Some(62.0)
    );

    let resized = again(focused, &doc, &stylist, (500.0, 300.0));
    assert!(!resized.layout_reused);

    doc.set_text(label, "Example");
    let same_text = again(resized, &doc, &stylist, (500.0, 300.0));
    assert!(same_text.layout_reused);

    doc.set_text(label, "A longer example label");
    let edited = again(same_text, &doc, &stylist, (500.0, 300.0));
    assert!(!edited.layout_reused);
    assert_eq!(
        edited
            .layout
            .get(label)
            .and_then(|b| b.text.clone())
            .as_deref(),
        Some("A longer example label")
    );

    doc.append(edited.layout.root, Element::new("div").class("card"));
    let appended = again(edited, &doc, &stylist, (500.0, 300.0));
    assert!(!appended.layout_reused);
}

#[test]
fn a_reused_layout_matches_a_fresh_one() {
    let (mut doc, stylist, card, _) = setup();
    let first = render(&doc, &stylist, (400.0, 300.0), &mut FixedAdvance).expect("render");
    doc.set_state(card, State::HOVER, true);
    let reused = again(first, &doc, &stylist, (400.0, 300.0));
    let fresh = render(&doc, &stylist, (400.0, 300.0), &mut FixedAdvance).expect("render");
    assert!(reused.layout_reused);
    assert_eq!(reused.layout.boxes, fresh.layout.boxes);
    assert_eq!(reused.display_list.items, fresh.display_list.items);
}

#[test]
fn a_frame_from_another_document_is_never_reused() {
    let build = |text: &str| {
        let mut doc = Document::new();
        let card = doc.append(doc.root(), Element::new("div").class("card"));
        doc.append_text(card, text);
        doc
    };
    let a = build("hi");
    let b = build("a much longer line of text here");
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(".card { width: 40px }"));
    let frame = render(&a, &stylist, (400.0, 300.0), &mut FixedAdvance).expect("render");
    let other = again(frame, &b, &stylist, (400.0, 300.0));
    assert!(!other.layout_reused);
    assert_eq!(
        other.layout.get(2).and_then(|l| l.text.clone()).as_deref(),
        Some("a much longer line of text here")
    );
}

struct Measurer(u64);

impl latticeui::layout::TextMeasure for Measurer {
    fn measure(
        &mut self,
        text: &str,
        style: &latticeui::style::computed::ComputedStyle,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        FixedAdvance.measure(text, style, max_width)
    }

    fn generation(&self) -> u64 {
        self.0
    }
}

#[test]
fn new_fonts_force_a_new_layout() {
    let (doc, stylist, _, _) = setup();
    let frame = render(&doc, &stylist, (400.0, 300.0), &mut Measurer(1)).expect("render");
    let same = rerender(frame, &doc, &stylist, (400.0, 300.0), &mut Measurer(1)).expect("rerender");
    assert!(same.layout_reused);
    let fonts_changed =
        rerender(same, &doc, &stylist, (400.0, 300.0), &mut Measurer(2)).expect("rerender");
    assert!(!fonts_changed.layout_reused);
}

#[test]
fn layout_reuse_survives_a_full_calc_table() {
    let mut many = Document::new();
    let mut css = String::new();
    for i in 0..5000 {
        many.append(many.root(), Element::new("div").class(&format!("c{i}")));
        css.push_str(&format!(".c{i} {{ width: calc(1% + {i}px) }}\n"));
    }
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(&css));
    render(&many, &stylist, (400.0, 300.0), &mut FixedAdvance).expect("render");
    let (doc, stylist, _, _) = setup();
    let first = render(&doc, &stylist, (400.0, 300.0), &mut FixedAdvance).expect("render");
    let second = again(first, &doc, &stylist, (400.0, 300.0));
    assert!(second.layout_reused);
}
