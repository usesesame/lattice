use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId};
use latticeui::layout::{Rect, TextMeasure};
use latticeui::paint::Item;
use latticeui::raster::Canvas;
use latticeui::style::cascade::Stylist;
use latticeui::style::value::Rgba;
use latticeui::text::SystemText;
use latticeui::{Frame, render};

fn frame(css: &str, build: impl FnOnce(&mut Document) -> Vec<NodeId>) -> (Frame, Vec<NodeId>) {
    let mut doc = Document::new();
    let ids = build(&mut doc);
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(css));
    let f = render(&doc, &stylist, (800.0, 600.0), &mut SystemText::new()).expect("render");
    (f, ids)
}

fn glyph_lines(f: &Frame) -> Vec<usize> {
    f.display_list
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Glyphs { runs, .. } => {
                let mut ys: Vec<i64> = runs
                    .iter()
                    .flat_map(|r| r.glyphs.iter().map(|g| (g.y * 10.0).round() as i64))
                    .collect();
                ys.sort();
                ys.dedup();
                Some(ys.len())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn shrink_wrapped_text_paints_on_the_lines_it_was_measured_on() {
    let css = ".row { display: flex; justify-content: space-between; font-size: 30px }
        .card { display: flex; width: 300px } .info { display: flex; flex-direction: column }";
    let (f, _) = frame(css, |d| {
        let row = d.append(d.root(), Element::new("div").class("row"));
        let a = d.append(row, Element::new("h1"));
        d.append_text(a, "All items");
        let b = d.append(row, Element::new("span"));
        d.append_text(b, "6 items");
        let card = d.append(d.root(), Element::new("div").class("card"));
        let info = d.append(card, Element::new("div").class("info"));
        for t in ["Contoso Bank", "Woodgrove Notes", "a.rivera"] {
            let n = d.append(info, Element::new("div"));
            d.append_text(n, t);
        }
        vec![]
    });
    let lines = glyph_lines(&f);
    assert_eq!(lines.len(), 5, "{lines:?}");
    assert!(lines.iter().all(|n| *n == 1), "{lines:?}");
}

#[test]
fn wrapping_text_grows_its_box_and_paints_every_line() {
    let css = ".w { width: 120px; font-size: 16px; line-height: 20px }";
    let (f, ids) = frame(css, |d| {
        let w = d.append(d.root(), Element::new("div").class("w"));
        d.append_text(w, "one two three four five six seven eight");
        vec![w]
    });
    let h = f.layout.get(ids[0]).expect("box").border_box.height;
    let lines = glyph_lines(&f);
    assert!(h >= 60.0 && (h / 20.0).fract() == 0.0, "{h}");
    assert_eq!(lines, vec![(h / 20.0) as usize]);
}

#[test]
fn glyphs_put_ink_inside_their_box_and_none_outside() {
    let css = ":root { background-color: white } .t { position: absolute; left: 20px; top: 20px; font-size: 24px; color: black }";
    let (f, ids) = frame(css, |d| {
        let t = d.append(d.root(), Element::new("div").class("t"));
        d.append_text(t, "Sesame");
        vec![t]
    });
    let b = f.layout.get(ids[0]).expect("box").border_box;
    let mut canvas = Canvas::new(200, 100, 1.0, Rgba::WHITE);
    canvas.draw(&f.display_list);
    let mut inside = 0;
    let mut outside = 0;
    for y in 0..100 {
        for x in 0..200 {
            let dark = canvas.pixel(x, y)[0] < 128;
            let within = (x as f32) >= b.x - 2.0
                && (x as f32) <= b.x + b.width + 2.0
                && (y as f32) >= b.y - 2.0
                && (y as f32) <= b.y + b.height + 2.0;
            match (dark, within) {
                (true, true) => inside += 1,
                (true, false) => outside += 1,
                _ => {}
            }
        }
    }
    assert!(inside > 100, "{inside}");
    assert_eq!(outside, 0);
}

#[test]
fn hostile_text_shapes_without_panic_or_non_finite_values() {
    let long = "x".repeat(200_000);
    let marks = format!("a{}", "\u{301}".repeat(5_000));
    let samples = [
        "",
        "\u{0}\u{1}\u{7f}\u{feff}\u{200b}\u{202e}reversed\u{202c}",
        long.as_str(),
        marks.as_str(),
        "مرحبا بالعالم and English",
        "\u{1F511}\u{200D}\u{1F512} 🔑",
        "\u{FFFD}\u{E000}\u{10FFFF}",
    ];
    for s in samples {
        for css in [
            ".t { font-size: 16px }",
            ".t { font-size: 1e7px }",
            ".t { font-size: 0 }",
            ".t { letter-spacing: 1e7px }",
            ".t { white-space: pre; font-family: nonexistent-family-x }",
        ] {
            let (f, _) = frame(css, |d| {
                let t = d.append(d.root(), Element::new("div").class("t"));
                d.append_text(t, s);
                vec![t]
            });
            let text = format!("{:?}", f.display_list.items);
            assert!(!text.contains("inf") && !text.contains("NaN"), "{css}");
            let mut canvas = Canvas::new(64, 48, 1.0, Rgba::WHITE);
            canvas.draw(&f.display_list);
        }
    }
}

#[test]
fn caret_positions_follow_the_shaped_text_in_both_directions() {
    use latticeui::layout::TextMeasure;
    use latticeui::style::computed::ComputedStyle;
    let style = ComputedStyle::default();
    let mut t = SystemText::new();
    let ltr = "Hello, wide W";
    let at: Vec<usize> = (0..=ltr.len()).collect();
    let xs = t.caret_xs(ltr, &style, &at);
    let width = t.shape(ltr, &style, f32::INFINITY).expect("shaped").width;
    assert_eq!(xs[0], 0.0);
    assert!((xs[ltr.len()] - width).abs() < 0.01, "{xs:?} {width}");
    assert!(xs.windows(2).all(|w| w[1] > w[0]), "{xs:?}");
    let rtl = "\u{5e9}\u{5dc}\u{5d5}\u{5dd}";
    let at: Vec<usize> = (0..=rtl.len()).step_by(2).collect();
    let xs = t.caret_xs(rtl, &style, &at);
    let width = t.shape(rtl, &style, f32::INFINITY).expect("shaped").width;
    assert!((xs[0] - width).abs() < 0.01, "{xs:?} {width}");
    assert!(xs[at.len() - 1].abs() < 0.01, "{xs:?}");
    assert!(xs.windows(2).all(|w| w[1] < w[0]), "{xs:?}");
    assert_eq!(t.caret_xs("", &style, &[0, 5]), vec![0.0, 0.0]);
}

type Placed = (f32, f32, Vec<(f32, f32)>);

fn glyph_items(f: &Frame) -> Vec<Placed> {
    f.display_list
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Glyphs { x, y, runs, .. } => Some((
                *x,
                *y,
                runs.iter()
                    .flat_map(|r| r.glyphs.iter().map(|g| (g.x, g.y)))
                    .collect(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn an_inline_flex_box_sits_on_the_baseline_of_its_first_item() {
    let css = "div { font-size: 16px } .b { display: inline-flex; height: 38px; align-items: center } .b i { display: block; width: 15px; height: 15px }";
    let (f, ids) = frame(css, |d| {
        let div = d.append(d.root(), Element::new("div"));
        let b = d.append(div, Element::new("span").class("b"));
        d.append(b, Element::new("i"));
        vec![div, b]
    });
    let div = f.layout.get(ids[0]).expect("div").border_box;
    let b = f.layout.get(ids[1]).expect("b").border_box;
    assert_eq!(div.height, 38.0);
    assert_eq!(b.y, div.y);
}

#[test]
fn inline_text_and_generated_content_paint_inside_their_boxes() {
    let css = "p { font-size: 16px } p::before { content: \"\u{b7}\"; margin-right: 6px; background: red }";
    let (f, ids) = frame(css, |d| {
        let p = d.append(d.root(), Element::new("p"));
        let bdi = d.append(p, Element::new("bdi"));
        let t = d.append_text(bdi, "Name");
        vec![p, bdi, t]
    });
    let text = f.layout.get(ids[2]).expect("text").border_box;
    let bdi = f.layout.get(ids[1]).expect("bdi").border_box;
    assert_eq!((text.x, text.width), (bdi.x, bdi.width));
    let items = glyph_items(&f);
    assert_eq!(items.len(), 2, "{items:?}");
    let (bx, by, before) = &items[0];
    let (nx, ny, name) = &items[1];
    let dot = bx + before[0].0;
    let n = nx + name[0].0;
    assert!(dot < text.x - 6.0, "{dot} {}", text.x);
    assert!((n - text.x).abs() < 1.0, "{n} {}", text.x);
    assert!((by + before[0].1 - (ny + name[0].1)).abs() < 0.01);
    let baseline = ny + name[0].1;
    assert!(baseline > text.y && baseline < text.y + text.height);
    let hit = f.display_list.hit_test(dot + 1.0, baseline - 2.0);
    assert_eq!(hit, Some(ids[0]));
    assert!(
        f.display_list
            .items
            .iter()
            .any(|i| matches!(i, Item::Fill { .. }))
    );
}

#[test]
fn overflowing_text_ends_in_an_ellipsis_inside_its_box() {
    let css = "div { width: 80px; overflow: hidden; white-space: nowrap; font-size: 16px } .t { text-overflow: ellipsis } .wide { width: 400px } .fit { display: inline-block; width: auto }";
    let words = "Fictional subtitle text";
    let (f, ids) = frame(css, |d| {
        for class in ["t", "t", "", "t wide"] {
            let div = d.append(d.root(), Element::new("div").class(class));
            if class == "t" && d.children(d.root()).len() == 2 {
                let bdi = d.append(div, Element::new("bdi"));
                d.append_text(bdi, words);
            } else {
                d.append_text(div, words);
            }
        }
        let dots = d.append(d.root(), Element::new("div").class("fit"));
        d.append_text(dots, "\u{2026}");
        vec![dots]
    });
    let advance = f.layout.get(ids[0]).expect("ellipsis box").border_box.width;
    assert!(advance > 4.0, "{advance}");
    let runs: Vec<(f32, Vec<(u32, f32)>)> = f
        .display_list
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Glyphs { x, runs, .. } => Some((
                *x,
                runs.iter()
                    .flat_map(|r| r.glyphs.iter().map(|g| (g.id, g.x)))
                    .collect(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(runs.len(), 5);
    let dot = runs[4].1[0].0;
    let full = runs[2].1.len();
    assert_eq!(runs[3].1.len(), full);
    assert!(runs[3].1.iter().all(|g| g.0 != dot));
    for cut in &runs[..2] {
        let (x, glyphs) = cut;
        assert!(glyphs.len() < full, "{glyphs:?}");
        assert_eq!(glyphs.last().map(|g| g.0), Some(dot));
        assert_eq!(glyphs.iter().filter(|g| g.0 == dot).count(), 1);
        let last = x + glyphs.last().map_or(0.0, |g| g.1);
        assert!(last + advance <= 80.01, "{last} {advance}");
        assert!(last > 60.0, "{last}");
        assert_eq!(&glyphs[..glyphs.len() - 1], &runs[2].1[..glyphs.len() - 1]);
    }
}

#[test]
fn inline_text_reports_one_fragment_per_line() {
    let css = "p { width: 120px; font-size: 16px; line-height: 20px }";
    let (f, ids) = frame(css, |d| {
        let p = d.append(d.root(), Element::new("p"));
        let b = d.append(p, Element::new("b"));
        let t = d.append_text(b, "Fictional notes wrap onto more than one line here");
        let one = d.append(d.root(), Element::new("p"));
        let i = d.append(one, Element::new("i"));
        let u = d.append_text(i, "Short");
        vec![t, u]
    });
    let lines = f.layout.line_fragments(ids[0]).expect("fragments");
    let text = f.layout.get(ids[0]).expect("text").border_box;
    assert!(lines.len() >= 3, "{lines:?}");
    for pair in lines.windows(2) {
        assert!((pair[1].y - pair[0].y - 20.0).abs() < 0.01, "{lines:?}");
    }
    for l in &lines {
        assert!(
            l.x >= text.x - 0.01 && l.x + l.width <= text.x + 120.01,
            "{l:?}"
        );
    }
    let short = f.layout.line_fragments(ids[1]).expect("short");
    let b = f.layout.get(ids[1]).expect("short box").border_box;
    assert_eq!(short.len(), 1);
    assert!((short[0].width - b.width).abs() < 0.01);
}

#[test]
fn text_that_fits_its_unrounded_box_ends_without_an_ellipsis() {
    let css = "div { display: flex; flex-direction: column; align-items: start; font-size: 13px } .t { overflow: hidden; text-overflow: ellipsis; white-space: nowrap }";
    let words = [
        "adatum.example",
        "fabrikam.example",
        "forum.litware.example",
        "contoso.example",
        "tailspin.example",
        "northwind.example",
        "wingtip.example",
        "proseware.example",
        "fourthcoffee.example",
        "lucerne.example",
    ];
    let (f, ids) = frame(css, |d| {
        let div = d.append(d.root(), Element::new("div"));
        let mut ids = Vec::new();
        for w in words {
            let s = d.append(div, Element::new("span").class("t"));
            let bdi = d.append(s, Element::new("bdi"));
            let text = d.append_text(bdi, w);
            ids.push(s);
            ids.push(text);
        }
        let dots = d.append(div, Element::new("span"));
        d.append_text(dots, "\u{2026}");
        ids
    });
    let mut rounded_down = 0;
    for pair in ids.chunks(2) {
        let shown = f.layout.get(pair[0]).expect("span").border_box.width;
        let exact = f.layout.line_fragments(pair[1]).expect("line")[0].width;
        if exact > shown + 0.01 {
            rounded_down += 1;
        }
    }
    assert!(rounded_down > 0, "no box was rounded below its text");
    let runs: Vec<Vec<u32>> = f
        .display_list
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Glyphs { runs, .. } => Some(
                runs.iter()
                    .flat_map(|r| r.glyphs.iter().map(|g| g.id))
                    .collect(),
            ),
            _ => None,
        })
        .collect();
    let dot = runs.last().expect("dots")[0];
    for run in &runs[..runs.len() - 1] {
        assert!(!run.contains(&dot), "{run:?}");
    }
}

#[test]
fn wrapped_lines_drop_trailing_spaces_and_align_to_the_box_width() {
    let css = "body { margin: 0 } .fit { display: inline-block; white-space: nowrap } p { margin: 0; width: 160px; font-size: 16px; line-height: 20px } .c { text-align: center } .n { white-space: nowrap }";
    let (f, ids) = frame(css, |d| {
        let body = d.append(d.root(), Element::new("body"));
        let fit = d.append(body, Element::new("span").class("fit"));
        let first = d.append_text(fit, "Fictional notes");
        let plain = d.append(body, Element::new("p"));
        let a = d.append_text(plain, "Fictional notes wrapping here");
        let nested = d.append(body, Element::new("p"));
        let b = d.append(nested, Element::new("span"));
        let c = d.append_text(b, "Fictional notes wrapping here");
        let centred = d.append(body, Element::new("p").class("c"));
        let e = d.append_text(centred, "Fictional notes wrapping here");
        let single = d.append(body, Element::new("p").class("c"));
        let g = d.append_text(single, "Fictional notes");
        let kept = d.append(body, Element::new("p").class("c n"));
        let h = d.append_text(kept, "Fictional notes");
        vec![first, a, c, e, g, h]
    });
    let lines = |t: NodeId| {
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
    };
    let want = lines(ids[0])[0].width;
    assert!(want > 80.0 && want < 150.0, "{want}");
    for &t in &ids[1..4] {
        let lines = lines(t);
        assert!(lines.len() >= 2, "{lines:?}");
        assert!((lines[0].width - want).abs() < 0.05, "{want} {lines:?}");
    }
    for t in [ids[3], ids[4], ids[5]] {
        let centred = lines(t);
        let p = f.layout.get(t).expect("centred text").border_box;
        let left = centred[0].x - p.x;
        let right = p.x + 160.0 - centred[0].x - centred[0].width;
        assert!(p.width > 159.0, "{p:?}");
        assert!((left - right).abs() < 0.05, "{left} {right}");
    }
}

#[test]
fn text_breaks_where_its_unrounded_box_ends() {
    let words = "Fictional notes";
    let (size, natural) = (13..=24)
        .find_map(|size| {
            let css =
                format!("body {{ margin: 0 }} span {{ font-size: {size}px; white-space: nowrap }}");
            let (f, ids) = frame(&css, |d| {
                let body = d.append(d.root(), Element::new("body"));
                let s = d.append(body, Element::new("span"));
                vec![d.append_text(s, words)]
            });
            let style = f.styles.style(ids[0]).expect("style");
            let w = SystemText::new()
                .shape(words, style, f32::INFINITY)
                .expect("shaped")
                .width;
            (w.fract() > 0.1 && w.fract() < 0.5).then_some((size, w))
        })
        .expect("a size whose width ends early in a pixel");
    let css = format!(
        "body {{ margin: 0 }} p, span {{ margin: 0; font-size: {size}px; line-height: 20px }} .under {{ width: {}px }} .over {{ width: {}px }} span {{ display: inline-block }}",
        natural.floor(),
        natural.ceil()
    );
    for (class, tag, want) in [("under", "p", 2), ("over", "p", 1), ("shrink", "span", 1)] {
        let (f, _) = frame(&css, |d| {
            let body = d.append(d.root(), Element::new("body"));
            let p = d.append(body, Element::new(tag).class(class));
            vec![d.append_text(p, words)]
        });
        assert_eq!(glyph_lines(&f), vec![want], "{class} at {natural}");
    }
}
