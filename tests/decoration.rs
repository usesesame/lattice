use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId, State};
use latticeui::layout::Rect;
use latticeui::paint::Item;
use latticeui::raster::Canvas;
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::style::computed::{OVERLINE, Thickness, UNDERLINE};
use latticeui::style::value::Rgba;
use latticeui::text::SystemText;
use latticeui::view::View;
use latticeui::{Frame, render};
use skrifa::MetadataProvider;

const MONO_WOFF2: &[u8] = include_bytes!("fonts/spline-sans-mono-latin-wght-normal.woff2");
const BASE: &str = "body { margin: 0; font-family: Mono; color: rgb(20, 20, 20) } p { margin: 0 }";

fn mono() -> SystemText {
    let mut text = SystemText::new();
    assert!(text.register_font_as(MONO_WOFF2.to_vec(), "Mono") > 0);
    text
}

fn frame(css: &str, build: impl FnOnce(&mut Document) -> Vec<NodeId>) -> (Frame, Vec<NodeId>) {
    let mut doc = Document::new();
    let ids = build(&mut doc);
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(&format!("{BASE} {css}")));
    let f = render(&doc, &stylist, (600.0, 400.0), &mut mono()).expect("render");
    (f, ids)
}

fn paragraph(css: &str, text: &str) -> Frame {
    frame(css, |d| {
        let body = d.append(d.root(), Element::new("body"));
        let p = d.append(body, Element::new("p"));
        vec![d.append_text(p, text)]
    })
    .0
}

fn decorations(f: &Frame) -> Vec<(Rect, Rgba)> {
    f.display_list
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Decoration { rect, color, .. } => Some((*rect, *color)),
            _ => None,
        })
        .collect()
}

fn baseline(f: &Frame) -> f32 {
    f.display_list
        .items
        .iter()
        .find_map(|i| match i {
            Item::Glyphs { y, runs, .. } => Some(y + runs[0].glyphs[0].y),
            _ => None,
        })
        .expect("glyphs")
}

fn ascent(size: f32) -> f32 {
    let font = latticeui::text::decode_font(MONO_WOFF2.to_vec()).expect("decoded");
    let font = skrifa::FontRef::new(&font).expect("font");
    font.metrics(
        skrifa::instance::Size::new(size),
        skrifa::instance::LocationRef::default(),
    )
    .ascent
}

#[test]
fn an_underline_sits_one_pixel_below_the_baseline_in_whole_pixels() {
    for (size, thick) in [
        (12.0, 1.0),
        (13.0, 1.0),
        (15.0, 1.0),
        (18.0, 2.0),
        (24.0, 2.0),
    ] {
        let f = paragraph(
            &format!("p {{ font-size: {size}px; text-decoration: underline }}"),
            "Contoso",
        );
        let found = decorations(&f);
        assert_eq!(found.len(), 1, "{size}");
        let (r, color) = found[0];
        assert_eq!(r.y, baseline(&f).round() + 1.0, "{size}");
        assert_eq!(r.height, thick, "{size}");
        assert_eq!(color, Rgba::from_u8(20, 20, 20, 255));
        assert!(r.width > 3.0 * size, "{size} {r:?}");
    }
}

#[test]
fn thickness_and_offset_round_to_whole_pixels() {
    for (thickness, want) in [("0.5px", 1.0), ("1.3px", 2.0), ("3px", 3.0)] {
        let f = paragraph(
            &format!("p {{ font-size: 13px; text-decoration: underline {thickness} }}"),
            "Contoso",
        );
        assert_eq!(decorations(&f)[0].0.height, want, "{thickness}");
    }
    let f = paragraph(
        "p { font-size: 13px; text-decoration: underline from-font }",
        "Contoso",
    );
    assert_eq!(decorations(&f)[0].0.height, 1.0);
    for (offset, shift) in [("0px", 0.0), ("1.95px", 2.0), ("-2px", -2.0)] {
        let f = frame(
            &format!("p {{ font-size: 13px; text-underline-offset: {offset} }} span {{ text-decoration: underline }}"),
            |d| {
                let body = d.append(d.root(), Element::new("body"));
                let p = d.append(body, Element::new("p"));
                let s = d.append(p, Element::new("span"));
                vec![d.append_text(s, "Contoso")]
            },
        )
        .0;
        assert_eq!(
            decorations(&f)[0].0.y,
            baseline(&f).round() + shift,
            "{offset}"
        );
    }
}

#[test]
fn overlines_grow_up_from_the_ascent_and_line_through_crosses_the_middle() {
    let size = 24.0;
    let f = paragraph(
        "p { font-size: 24px; text-decoration: overline 3px }",
        "Contoso",
    );
    let (r, _) = decorations(&f)[0];
    let top = baseline(&f).round() - ascent(size).round();
    assert_eq!(r.y + r.height, top + 2.0);
    assert_eq!(r.height, 3.0);
    let f = paragraph(
        "p { font-size: 24px; text-decoration: line-through underline }",
        "Contoso",
    );
    let found = decorations(&f);
    assert_eq!(found.len(), 2);
    let base = baseline(&f);
    assert_eq!(found[0].0.y, base.round() + 1.0);
    assert_eq!(found[1].0.y, (base - 0.2695 * size - 1.0).round());
    let order: Vec<&str> = f
        .display_list
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Decoration { ink: Some(_), .. } => Some("under"),
            Item::Decoration { ink: None, .. } => Some("through"),
            Item::Glyphs { .. } => Some("text"),
            _ => None,
        })
        .collect();
    assert_eq!(order, ["under", "text", "through"]);
}

#[test]
fn decorations_reach_inline_text_with_the_decorating_colour_but_skip_atomic_and_positioned_boxes() {
    let css = "p { color: rgb(0, 120, 0); text-decoration: underline } span { color: rgb(0, 0, 200) }
        .ib { display: inline-block } .abs { position: absolute; top: 200px } a { color: rgb(9, 9, 9) } .plain { text-decoration: none }";
    let (f, ids) = frame(css, |d| {
        let body = d.append(d.root(), Element::new("body"));
        let p = d.append(body, Element::new("p"));
        let s = d.append(p, Element::new("span"));
        let inner = d.append_text(s, "Inner");
        let ib = d.append(p, Element::new("span").class("ib"));
        let boxed = d.append_text(ib, "Boxed");
        let abs = d.append(p, Element::new("span").class("abs"));
        let away = d.append_text(abs, "Away");
        let q = d.append(body, Element::new("p").class("plain"));
        let a = d.append(q, Element::new("a").attr("href", "https://contoso.example"));
        let link = d.append_text(a, "Link");
        let b = d.append(q, Element::new("a").class("plain").attr("href", "#"));
        let bare = d.append_text(b, "Bare");
        let c = d.append(q, Element::new("a"));
        let anchor = d.append_text(c, "Anchor");
        vec![inner, boxed, away, link, bare, anchor]
    });
    let deco = |n: NodeId| f.styles.style(n).expect("style").decorations.clone();
    let inner = deco(ids[0]);
    assert_eq!(inner.len(), 1);
    assert_eq!(inner[0].color, Rgba::from_u8(0, 120, 0, 255));
    assert_eq!(inner[0].lines, UNDERLINE);
    assert!(deco(ids[1]).is_empty());
    assert!(deco(ids[2]).is_empty());
    let link = deco(ids[3]);
    assert_eq!(link.len(), 1);
    assert_eq!(link[0].color, Rgba::from_u8(9, 9, 9, 255));
    assert!(deco(ids[4]).is_empty());
    assert!(deco(ids[5]).is_empty());
}

#[test]
fn the_shorthand_sets_lines_colour_and_thickness_and_rejects_other_styles() {
    let (f, ids) = frame(
        ".a { text-decoration: underline overline 2px rgb(200, 30, 30) } .b { text-decoration: underline; text-decoration: wavy underline } .c { text-decoration: underline; text-decoration-style: dotted } .d { text-decoration: underline solid; text-decoration-thickness: from-font }",
        |d| {
            let body = d.append(d.root(), Element::new("body"));
            ["a", "b", "c", "d"]
                .iter()
                .map(|c| d.append(body, Element::new("p").class(c)))
                .collect()
        },
    );
    let style = |n: NodeId| f.styles.style(n).expect("style");
    let a = style(ids[0]);
    assert_eq!(a.decoration_line, UNDERLINE | OVERLINE);
    assert_eq!(a.decoration_color, Some(Rgba::from_u8(200, 30, 30, 255)));
    assert_eq!(a.decoration_thickness, Thickness::Px(2.0));
    assert_eq!(style(ids[1]).decoration_line, UNDERLINE);
    assert_eq!(style(ids[2]).decoration_line, UNDERLINE);
    assert_eq!(style(ids[3]).decoration_thickness, Thickness::FromFont);
    assert!(
        f.warnings.iter().any(|w| w.contains("text-decoration")),
        "{:?}",
        f.warnings
    );
    assert!(
        f.warnings
            .iter()
            .any(|w| w.contains("text-decoration-style")),
        "{:?}",
        f.warnings
    );
}

fn band(f: &Frame) -> (Vec<bool>, Rect) {
    let (r, _) = decorations(f)[0];
    let mut canvas = Canvas::new(400, 120, 1.0, Rgba::WHITE);
    canvas.draw(&f.display_list);
    let y = r.y as usize;
    let inked = (r.x.ceil() as usize..(r.x + r.width).floor() as usize)
        .map(|x| canvas.pixel(x, y)[0] < 128)
        .collect();
    (inked, r)
}

#[test]
fn underlines_skip_the_ink_of_descenders_and_nothing_else() {
    let css = "p { font-size: 24px; text-decoration: underline; color: black }";
    let (plain, _) = band(&paragraph(css, "nmnm"));
    assert!(plain.iter().all(|on| *on), "{plain:?}");
    let (skipped, _) = band(&paragraph(css, "gypq"));
    let gaps = skipped.windows(2).filter(|w| w[0] && !w[1]).count();
    assert!(gaps >= 2, "{skipped:?}");
    assert!(skipped.iter().filter(|on| **on).count() >= 4, "{skipped:?}");
    let through = paragraph(
        "p { font-size: 24px; text-decoration: line-through; color: black }",
        "gypq",
    );
    let (r, _) = decorations(&through)[0];
    let mut canvas = Canvas::new(400, 120, 1.0, Rgba::WHITE);
    canvas.draw(&through.display_list);
    let row: Vec<bool> = (r.x.ceil() as usize..(r.x + r.width).floor() as usize)
        .map(|x| canvas.pixel(x, r.y as usize)[0] < 128)
        .collect();
    assert!(row.iter().all(|on| *on), "{row:?}");
}

#[test]
fn fields_and_their_secrets_never_get_a_decoration() {
    let (f, _) = frame(
        "input { text-decoration: underline line-through } form { text-decoration: underline }",
        |d| {
            let body = d.append(d.root(), Element::new("body"));
            let form = d.append(body, Element::new("form"));
            d.append(
                form,
                Element::new("input")
                    .attr("type", "password")
                    .secret_value(&Secret::from("Fictional pass 7")),
            );
            d.append(form, Element::new("input").attr("value", "Visible value"));
            vec![]
        },
    );
    assert!(decorations(&f).is_empty());
    let dump = format!("{:?}", f.display_list.items);
    assert!(!dump.contains("Fictional pass 7"));
}

#[test]
fn an_underline_on_hover_damages_only_the_text_it_decorates() {
    let mut doc = Document::new();
    let body = doc.append(doc.root(), Element::new("body"));
    let p = doc.append(body, Element::new("p").class("t"));
    doc.append_text(p, "Download");
    let other = doc.append(body, Element::new("p"));
    doc.append_text(other, "Contoso notes stay still");
    let mut stylist = Stylist::new(MediaEnv {
        width: 400.0,
        height: 200.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(&format!(
        "{BASE} p {{ font-size: 13px; width: 200px }} .t:hover {{ text-decoration: underline }}"
    )));
    let mut v = View::new(doc, stylist, mono());
    v.update().expect("layout");
    let mut canvas = Canvas::new(400, 200, 1.0, Rgba::WHITE);
    v.draw(&mut canvas);
    assert!(v.draw(&mut canvas).is_empty());
    v.doc.set_state(p, State::HOVER, true);
    v.update().expect("layout");
    let damage = v.draw(&mut canvas);
    let line = decorations(v.frame().expect("frame"))[0].0;
    assert!(!damage.is_empty());
    let text = v
        .frame()
        .expect("frame")
        .layout
        .get(p)
        .expect("p")
        .border_box;
    for d in &damage {
        assert!(
            (d.y as f32) >= text.y - 2.0 && ((d.y + d.height) as f32) <= text.y + text.height + 4.0,
            "{d:?} {text:?}"
        );
    }
    assert!(
        damage.iter().any(|d| {
            (d.y as f32) <= line.y && ((d.y + d.height) as f32) >= line.y + line.height
        })
    );
    assert!(v.draw(&mut canvas).is_empty());
}
