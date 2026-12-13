use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId};
use latticeui::layout::inline::{InlineInput, InlineItem, InlineOutput};
use latticeui::layout::{Rect, TextMeasure};
use latticeui::style::cascade::Stylist;
use latticeui::style::computed::{ComputedStyle, UnicodeBidi, WhiteSpace};
use latticeui::text::SystemText;
use latticeui::{Frame, render};

const HEBREW: &str = "\u{5d0}\u{5d1}\u{5d2}";

fn frame(css: &str, build: impl FnOnce(&mut Document) -> Vec<NodeId>) -> (Frame, Vec<NodeId>) {
    let mut doc = Document::new();
    let ids = build(&mut doc);
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(css));
    let f = render(&doc, &stylist, (800.0, 600.0), &mut SystemText::new()).expect("render");
    (f, ids)
}

fn lines(f: &Frame, t: NodeId) -> Vec<Rect> {
    f.layout.line_fragments(t).unwrap_or_else(|| {
        let b = f.layout.get(t).expect("text");
        let style = f.styles.style(t).expect("style");
        let shown = b.text.clone().expect("shown text");
        SystemText::new()
            .shape(&shown, style, b.border_box.width)
            .expect("shaped")
            .lines
            .iter()
            .map(|l| Rect {
                x: l.x + b.border_box.x,
                ..*l
            })
            .collect()
    })
}

fn span(bidi: UnicodeBidi) -> ComputedStyle {
    ComputedStyle {
        unicode_bidi: bidi,
        ..ComputedStyle::default()
    }
}

fn three_parts(wrapper: &ComputedStyle, middle: &str) -> InlineOutput {
    let plain = ComputedStyle::default();
    let input = InlineInput {
        root: &plain,
        items: vec![
            InlineItem::Text {
                node: 1,
                text: "User ",
                style: &plain,
            },
            InlineItem::Open {
                node: 2,
                style: wrapper,
            },
            InlineItem::Text {
                node: 3,
                text: middle,
                style: wrapper,
            },
            InlineItem::Close,
            InlineItem::Text {
                node: 4,
                text: ": 3 items",
                style: &plain,
            },
        ],
    };
    SystemText::new().inline(&input, None)
}

fn xs(out: &InlineOutput, piece: usize) -> (f32, f32) {
    let r = out.pieces[piece].rect.expect("piece rect");
    (r.x, r.x + r.width)
}

#[test]
fn an_isolate_keeps_the_text_after_it_out_of_its_direction() {
    for bidi in [UnicodeBidi::Isolate, UnicodeBidi::Plaintext] {
        let out = three_parts(&span(bidi), HEBREW);
        let hebrew = xs(&out, 2);
        let after = xs(&out, 4);
        assert!(after.0 >= hebrew.1 - 0.01, "{bidi:?} {hebrew:?} {after:?}");
    }
    let out = three_parts(&span(UnicodeBidi::Normal), HEBREW);
    let hebrew = xs(&out, 2);
    let after = xs(&out, 4);
    assert!(after.0 < hebrew.0, "{hebrew:?} {after:?}");
}

#[test]
fn isolate_controls_add_no_width_and_no_pieces() {
    let plain = three_parts(&span(UnicodeBidi::Normal), "Contoso");
    for bidi in [UnicodeBidi::Isolate, UnicodeBidi::Plaintext] {
        let isolated = three_parts(&span(bidi), "Contoso");
        assert!((isolated.width - plain.width).abs() < 0.01, "{bidi:?}");
        assert_eq!(isolated.pieces.len(), plain.pieces.len());
        let glyphs = |o: &InlineOutput| -> usize {
            o.pieces
                .iter()
                .flat_map(|p| &p.runs)
                .map(|r| r.glyphs.len())
                .sum()
        };
        assert_eq!(glyphs(&isolated), glyphs(&plain), "{bidi:?}");
    }
}

#[test]
fn bdi_isolates_by_default_and_follows_its_first_strong_letter() {
    let (f, ids) = frame("", |d| {
        let p = d.append(d.root(), Element::new("p"));
        let a = d.append(p, Element::new("bdi"));
        let t = d.append_text(a, HEBREW);
        let b = d.append(p, Element::new("bdi").attr("dir", "ltr"));
        let s = d.append(p, Element::new("span"));
        vec![a, t, b, s]
    });
    let bidi = |n: NodeId| f.styles.style(n).expect("style").unicode_bidi;
    assert_eq!(bidi(ids[0]), UnicodeBidi::Plaintext);
    assert_eq!(bidi(ids[1]), UnicodeBidi::Plaintext);
    assert_eq!(bidi(ids[2]), UnicodeBidi::Isolate);
    assert_eq!(bidi(ids[3]), UnicodeBidi::Normal);
}

#[test]
fn plaintext_takes_its_direction_from_the_text_and_normal_stays_left_to_right() {
    let css = "body { margin: 0 } p { margin: 0; width: 300px; font-size: 16px } .p { unicode-bidi: plaintext } .i { unicode-bidi: isolate }";
    let (f, ids) = frame(css, |d| {
        let body = d.append(d.root(), Element::new("body"));
        let mut out = Vec::new();
        for class in ["p", "", "i"] {
            let p = d.append(body, Element::new("p").class(class));
            out.push(d.append_text(p, &format!("{HEBREW} {HEBREW} Sesame 2026")));
        }
        let p = d.append(body, Element::new("p").class("p"));
        out.push(d.append_text(p, "Note: \u{5e9}\u{5dc}\u{5d5}\u{5dd} 123"));
        out
    });
    let right = |t: NodeId| {
        let l = lines(&f, t)[0];
        let b = f.layout.get(t).expect("text").border_box;
        (l.x - b.x, b.x + b.width - l.x - l.width)
    };
    let (left, gap) = right(ids[0]);
    assert!(gap.abs() < 0.05 && left > 100.0, "{left} {gap}");
    for &t in &ids[1..] {
        let (left, gap) = right(t);
        assert!(left.abs() < 0.05 && gap > 100.0, "{left} {gap}");
    }
}

#[test]
fn pre_wrap_lines_reach_over_their_hanging_spaces_and_align_by_their_content() {
    let css = "body { margin: 0 } p { margin: 0; width: 160px; font-size: 16px; line-height: 20px } .w { white-space: pre-wrap } .c { text-align: center }";
    let text = "Fictional notes wrapping here";
    let (f, ids) = frame(css, |d| {
        let body = d.append(d.root(), Element::new("body"));
        ["", "w", "c", "w c"]
            .iter()
            .map(|class| {
                let p = d.append(body, Element::new("p").class(class));
                d.append_text(p, text)
            })
            .collect()
    });
    let space = {
        let style = ComputedStyle::default();
        let mut t = SystemText::new();
        let ab = t.shape("a b", &style, f32::INFINITY).expect("shaped").width;
        let tight = t.shape("ab", &style, f32::INFINITY).expect("shaped").width;
        ab - tight
    };
    assert!(space > 2.0, "{space}");
    let normal = lines(&f, ids[0])[0];
    let wrapped = lines(&f, ids[1])[0];
    assert_eq!(wrapped.x, normal.x);
    assert!((wrapped.width - normal.width - space).abs() < 0.05);
    let centred = lines(&f, ids[2])[0];
    let both = lines(&f, ids[3])[0];
    assert!((both.x - centred.x).abs() < 0.01, "{both:?} {centred:?}");
    assert!((both.width - centred.width - space).abs() < 0.05);
    let wide = {
        let style = ComputedStyle {
            white_space: WhiteSpace::PreWrap,
            ..ComputedStyle::default()
        };
        let mut t = SystemText::new();
        let room = t
            .shape("Fictional", &style, f32::INFINITY)
            .expect("shaped")
            .width
            + 1.0;
        let shaped = t.shape("Fictional   notes", &style, room).expect("shaped");
        shaped.lines[0].x + shaped.lines[0].width - room
    };
    assert!(wide > space, "{wide}");
}

#[test]
fn plaintext_isolates_take_their_direction_from_their_first_strong_letter() {
    let plain = ComputedStyle::default();
    let mut out = Vec::new();
    for bidi in [UnicodeBidi::Plaintext, UnicodeBidi::Isolate] {
        let wrapper = span(bidi);
        let input = InlineInput {
            root: &plain,
            items: vec![
                InlineItem::Text {
                    node: 1,
                    text: "User ",
                    style: &plain,
                },
                InlineItem::Open {
                    node: 2,
                    style: &wrapper,
                },
                InlineItem::Text {
                    node: 3,
                    text: HEBREW,
                    style: &wrapper,
                },
                InlineItem::Text {
                    node: 4,
                    text: " Contoso",
                    style: &wrapper,
                },
                InlineItem::Close,
            ],
        };
        let o = SystemText::new().inline(&input, None);
        out.push((xs(&o, 2), xs(&o, 3)));
    }
    let (hebrew, latin) = out[0];
    assert!(hebrew.0 >= latin.1 - 0.01, "{hebrew:?} {latin:?}");
    let (hebrew, latin) = out[1];
    assert!(latin.0 >= hebrew.1 - 0.01, "{hebrew:?} {latin:?}");
}

fn flow_start(root: &ComputedStyle, t: &mut SystemText) -> f32 {
    let plain = ComputedStyle::default();
    let input = InlineInput {
        root,
        items: vec![
            InlineItem::Text {
                node: 0,
                text: HEBREW,
                style: &plain,
            },
            InlineItem::Text {
                node: 1,
                text: " Contoso",
                style: &plain,
            },
        ],
    };
    let o = t.inline(&input, Some(300.0));
    o.pieces
        .iter()
        .filter_map(|p| p.rect)
        .map(|r| r.x)
        .fold(f32::INFINITY, f32::min)
}

#[test]
fn a_flow_is_left_to_right_unless_its_block_is_plaintext() {
    let mut t = SystemText::new();
    let normal = ComputedStyle::default();
    let plaintext = span(UnicodeBidi::Plaintext);
    assert!(flow_start(&plaintext, &mut t) > 100.0);
    assert!(flow_start(&normal, &mut t).abs() < 0.05);
    assert!(flow_start(&plaintext, &mut t) > 100.0);
}

#[test]
fn shaped_text_with_another_bidi_mode_is_not_served_from_the_cache() {
    let mut t = SystemText::new();
    let text = format!("{HEBREW} {HEBREW} Sesame 2026");
    let start = |t: &mut SystemText, style: &ComputedStyle| {
        t.shape(&text, style, 300.0).expect("shaped").lines[0].x
    };
    let plaintext = span(UnicodeBidi::Plaintext);
    let normal = ComputedStyle::default();
    assert!(start(&mut t, &plaintext) > 100.0);
    assert!(start(&mut t, &normal).abs() < 0.05);
    assert!(start(&mut t, &plaintext) > 100.0);
}
