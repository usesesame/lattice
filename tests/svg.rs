#[path = "../apps/sesame/src/icons.rs"]
#[allow(dead_code)]
mod icons;

use latticeui::{
    accesskit as ak,
    css::sheet::{MediaEnv, Stylesheet},
    dom::{Document, Element, NodeId},
    layout::FixedAdvance,
    paint::Item,
    platform::{App, Button, Event, Key, KeyEvent, Modifiers, Settings},
    raster::{Canvas, PixelRect},
    secret::Secret,
    style::{cascade::Stylist, value::Rgba},
    svg::{Fit, Graphic, Paint, Shape, SvgError, ViewBox},
    ui::{Context, El, Program, Runtime, Tree, el},
    view::{Action, View},
};
use std::sync::Arc;
use std::time::Duration;

type V = View<FixedAdvance>;

const W: f32 = 320.;
const H: f32 = 240.;

fn stylist(css: &str) -> Stylist {
    let mut s = Stylist::new(MediaEnv {
        width: W,
        height: H,
        ..Default::default()
    });
    s.add_stylesheet(Stylesheet::parse(css));
    s
}

fn graphic(name: &str) -> Graphic {
    icons::build(icons::parts(name)).expect("corpus icon")
}

fn svg(name: &str, size: u32) -> Element {
    let size = size.to_string();
    Element::new("svg")
        .attr("width", &size)
        .attr("height", &size)
        .attr("viewBox", "0 0 24 24")
        .attr("fill", "none")
        .attr("stroke", "currentColor")
        .attr("stroke-width", "1.8")
        .attr("stroke-linecap", "round")
        .attr("stroke-linejoin", "round")
        .attr("aria-hidden", "true")
        .graphic(graphic(name))
}

fn scene(css: &str, build: impl FnOnce(&mut Document) -> Vec<NodeId>) -> (V, Vec<NodeId>) {
    let mut doc = Document::new();
    let ids = build(&mut doc);
    let mut v = View::new(doc, stylist(css), FixedAdvance);
    at(&mut v, 0.);
    (v, ids)
}

fn one(css: &str, el: Element) -> (V, NodeId) {
    let (v, ids) = scene(css, |d| vec![d.append(d.root(), el)]);
    (v, ids[0])
}

fn at(v: &mut V, t: f64) {
    v.tick(v.origin() + Duration::from_secs_f64(t));
    v.update().unwrap()
}

fn canvas(scale: f32) -> Canvas {
    Canvas::new(
        (W * scale).round() as usize,
        (H * scale).round() as usize,
        scale,
        Rgba::TRANSPARENT,
    )
}

fn full(v: &V, scale: f32) -> Canvas {
    let mut c = canvas(scale);
    c.draw(&v.frame().unwrap().display_list);
    c
}

fn ink(c: &Canvas, x0: usize, y0: usize, x1: usize, y1: usize) -> u32 {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            n += (c.pixel(x, y)[3] > 0) as u32;
        }
    }
    n
}

fn alpha(c: &Canvas, x0: usize, y0: usize, x1: usize, y1: usize) -> u32 {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            n += c.pixel(x, y)[3] as u32;
        }
    }
    n
}

fn graphics(v: &V) -> Vec<&latticeui::svg::Drawing> {
    v.frame()
        .unwrap()
        .display_list
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Graphic(d) => Some(d.as_ref()),
            _ => None,
        })
        .collect()
}

fn border_box(v: &V, n: NodeId) -> latticeui::layout::Rect {
    v.frame().unwrap().layout.get(n).unwrap().border_box
}

fn same_as_full(v: &mut V, c: &mut Canvas, scale: f32, what: &str) -> Vec<PixelRect> {
    let areas = v.draw(c);
    assert!(c.to_png() == full(v, scale).to_png(), "{what} {areas:?}");
    areas
}

fn quarters() -> Graphic {
    let rgba: Vec<u8> = (0..40 * 20)
        .flat_map(|i| match (i % 40 < 20, i / 40 < 10) {
            (true, true) => [255, 0, 0, 255],
            (false, true) => [0, 255, 0, 255],
            (true, false) => [0, 0, 255, 255],
            (false, false) => [0, 0, 0, 0],
        })
        .collect();
    Graphic::picture(40, 20, &rgba).unwrap()
}

#[test]
fn a_picture_fills_its_box_keeps_its_shape_and_needs_no_paint() {
    let (v, id) = one(
        "svg{display:block;width:80px;height:80px;fill:none;stroke:none}",
        Element::new("svg").graphic(quarters()),
    );
    let c = full(&v, 1.);
    assert_eq!(c.pixel(20, 30), [255, 0, 0, 255]);
    assert_eq!(c.pixel(60, 30), [0, 255, 0, 255]);
    assert_eq!(c.pixel(20, 50), [0, 0, 255, 255]);
    assert_eq!(c.pixel(60, 50)[3], 0);
    assert_eq!(ink(&c, 0, 0, 80, 20) + ink(&c, 0, 60, 80, 80), 0);
    assert_eq!(
        v.frame().unwrap().layout.get(id).unwrap().border_box.width,
        80.
    );

    let (v, _) = one(
        "svg{display:block;width:80px;object-fit:fill}",
        Element::new("svg").graphic(quarters()),
    );
    let c = full(&v, 1.);
    assert_eq!(c.pixel(20, 30), [0, 0, 255, 255]);
    assert_eq!(ink(&c, 0, 40, 80, 80), 0);

    for css in ["svg{visibility:hidden}", "svg{display:none}"] {
        let (v, _) = one(css, Element::new("svg").graphic(quarters()));
        assert!(graphics(&v).is_empty(), "{css}");
    }
}

#[test]
fn shapes_draw_above_a_picture() {
    let badge = Shape::rect(0., 0., 20., 10., None, None)
        .unwrap()
        .fill(Paint::Color(Rgba::WHITE))
        .stroke(Paint::None);
    let (v, _) = one(
        "svg{display:block;width:40px}",
        Element::new("svg").graphic(quarters().with(badge).unwrap()),
    );
    let c = full(&v, 1.);
    assert_eq!(c.pixel(10, 5), [255, 255, 255, 255]);
    assert_eq!(c.pixel(30, 5), [0, 255, 0, 255]);
}

#[test]
fn a_picture_that_does_not_add_up_is_refused() {
    for (width, height, bytes) in [(4, 4, 63), (4, 4, 65), (0, 4, 0), (257, 4, 257 * 16)] {
        assert_eq!(
            Graphic::picture(width, height, &vec![7; bytes]).unwrap_err(),
            SvgError::Picture
        );
    }
}

#[test]
fn a_new_picture_repaints_only_its_own_place() {
    let (mut v, ids) = scene(
        "body{margin:0}svg{display:block;width:40px;height:20px}",
        |d| {
            let mut add = || d.append(d.root(), Element::new("svg").graphic(quarters()));
            vec![add(), add()]
        },
    );
    let mut shown = canvas(1.);
    v.draw(&mut shown);
    let plain = Graphic::picture(1, 1, &[9, 90, 200, 255]).unwrap();
    v.doc
        .set_graphic(ids[1], Some(Arc::new(plain.fit(Fit::Stretch))));
    at(&mut v, 0.1);
    let areas = v.draw(&mut shown);
    assert!(!areas.is_empty());
    for area in &areas {
        assert!(area.y >= 18 && area.y + area.height <= 42, "{areas:?}");
    }
    assert_eq!(shown.pixel(10, 30), [9, 90, 200, 255]);
    assert_eq!(shown.pixel(10, 5), [255, 0, 0, 255]);
}

#[test]
fn every_corpus_icon_builds_and_paints_its_features() {
    assert_eq!(icons::ICONS.len(), 46);
    let mut doc = Document::new();
    let mut ids = Vec::new();
    for (i, (name, _)) in icons::ICONS.iter().enumerate() {
        let x = (i % 8) * 40;
        let y = (i / 8) * 40;
        let n = doc.append(
            doc.root(),
            svg(name, 24).style(&format!(
                "position:absolute;left:{x}px;top:{y}px;overflow:visible"
            )),
        );
        ids.push((*name, n, x, y));
    }
    let mut v = View::new(doc, stylist(""), FixedAdvance);
    at(&mut v, 0.);
    let mut c = canvas(1.);
    v.draw(&mut c);
    for (name, _, x, y) in &ids {
        assert!(
            ink(&c, *x, *y, x + 24, y + 24) > 8,
            "{name} painted nothing"
        );
    }
    let find = |name: &str| *ids.iter().find(|i| i.0 == name).unwrap();
    let (_, _, x, y) = find("info");
    assert!(ink(&c, x + 11, y + 7, x + 13, y + 9) > 0);
    assert!(ink(&c, x + 11, y + 12, x + 13, y + 16) > 3);
    let (_, _, x, y) = find("tag");
    assert!(ink(&c, x + 6, y + 6, x + 10, y + 10) > 3);
    let (_, _, x, y) = find("star-filled");
    assert_eq!(c.pixel(x + 12, y + 12)[3], 255);
    let (_, _, x, y) = find("star");
    assert_eq!(c.pixel(x + 12, y + 12)[3], 0);
    let (_, _, x, y) = find("more");
    assert!(alpha(&c, x + 11, y + 11, x + 13, y + 13) > 700);
    assert_eq!(c.pixel(x + 12, y + 8)[3], 0);
    let (_, _, x, y) = find("vault");
    for dot in [8, 12, 16] {
        assert!(c.pixel(x + dot, y + 14)[3] > 100, "vault dot {dot}");
    }
    assert!(c.pixel(x + 3, y + 4)[3] < c.pixel(x + 12, y + 4)[3]);
    let (_, _, x, y) = find("keyboard");
    for dot in [6, 9, 13, 16] {
        assert!(c.pixel(x + dot, y + 10)[3] > 100, "keyboard dot {dot}");
    }
    let (_, _, x, y) = find("search");
    assert!(c.pixel(x + 10, y + 5)[3] > 100);
    assert_eq!(c.pixel(x + 10, y + 10)[3], 0);
    let (_, _, x, y) = find("folder");
    assert!(c.pixel(x + 4, y + 6)[3] > 0);
    let fallback = icons::build(icons::FALLBACK).unwrap();
    assert_eq!(fallback.shapes().len(), 1);
    let chevron = icons::chevron_down().unwrap();
    assert_eq!(chevron.view_box().ratio(), 1.);
}

#[test]
fn invalid_geometry_is_rejected_before_paint() {
    let vb = ViewBox::new(0., 0., 24., 24.).unwrap();
    for d in [
        "M1 2 L3",
        "M4 4 L8",
        "L5 5",
        "M1 2 C1 2 3",
        "M1e2",
        "M0 0 1e40 0",
    ] {
        let err = Graphic::new(vb).path(d).unwrap_err();
        assert!(!err.to_string().contains(d), "{d}");
    }
    assert_eq!(ViewBox::new(0., 0., 0., 24.), Err(SvgError::ViewBox));
    let (mut v, n) = one(
        "",
        Element::new("svg").attr("width", "24").attr("height", "24"),
    );
    let mut c = canvas(1.);
    v.draw(&mut c);
    assert_eq!(ink(&c, 0, 0, 320, 240), 0);
    assert_eq!(border_box(&v, n).width, 24.);
    let huge = Graphic::new(ViewBox::new(0., 0., 1., 1.).unwrap())
        .path("M0 0L100000 100000")
        .unwrap();
    let (mut v, _) = one(
        "",
        Element::new("svg")
            .attr("width", "24")
            .attr("height", "24")
            .attr("stroke", "red")
            .style("overflow:visible")
            .graphic(huge),
    );
    let mut c = canvas(1.);
    let started = std::time::Instant::now();
    let areas = v.draw(&mut c);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(ink(&c, 0, 0, 320, 240), 0, "{areas:?}");
    let (mut v, n) = one("root{overflow:hidden}svg{stroke:red}", svg("search", 24));
    for t in [
        "scale(100000)",
        "scale(0)",
        "matrix(1,2,2,4,0,0)",
        "scale(1e30)",
    ] {
        v.doc.set_inline_style(n, Some(&format!("transform:{t}")));
        v.update().unwrap();
        let mut c = canvas(1.);
        let started = std::time::Instant::now();
        v.draw(&mut c);
        assert!(started.elapsed() < Duration::from_secs(2), "{t}");
        assert_eq!(ink(&c, 0, 0, 320, 240), 0, "{t}");
    }
    for width in ["100000px", "1e30px", "3e38px"] {
        let (mut v, _) = one(
            &format!("root{{overflow:hidden}}svg{{stroke:red;stroke-width:{width}}}"),
            svg("search", 24),
        );
        let mut c = canvas(2.);
        let started = std::time::Instant::now();
        v.draw(&mut c);
        assert!(started.elapsed() < Duration::from_secs(2), "{width}");
        assert_eq!(ink(&c, 0, 0, 640, 480), 0, "{width}");
    }
}

#[test]
fn zero_radius_and_zero_size_shapes_draw_nothing() {
    let vb = ViewBox::new(0., 0., 24., 24.).unwrap();
    let shapes = [
        Graphic::new(vb).circle(12., 12., 0.).unwrap(),
        Graphic::new(vb).rect(4., 4., 0., 10., 2.).unwrap(),
        Graphic::new(vb).rect(4., 4., 10., 0., 2.).unwrap(),
    ];
    for g in shapes {
        for cap in ["round", "square", "butt"] {
            let (mut v, _) = one(
                &format!("svg{{stroke:red;fill:red;stroke-width:4px;stroke-linecap:{cap}}}"),
                Element::new("svg")
                    .attr("width", "48")
                    .attr("height", "48")
                    .style("overflow:visible")
                    .graphic(g.clone()),
            );
            let mut c = canvas(1.);
            v.draw(&mut c);
            assert_eq!(ink(&c, 0, 0, 320, 240), 0, "{cap}");
        }
    }
}

#[test]
fn sizing_follows_attributes_css_and_the_view_box() {
    let wide = || {
        Graphic::new(ViewBox::new(0., 0., 24., 12.).unwrap())
            .with(Shape::rect(0., 0., 24., 12., None, None).unwrap())
            .unwrap()
    };
    let (v, ids) = scene(
        ".row{display:flex;width:30px}.big{width:17px;height:17px}.svelte{flex:none}",
        |d| {
            let row = d.append(d.root(), Element::new("div").class("row"));
            vec![
                d.append(d.root(), svg("vault", 18)),
                d.append(d.root(), svg("vault", 18).class("big")),
                d.append(
                    d.root(),
                    Element::new("svg").attr("width", "40").graphic(wide()),
                ),
                d.append(d.root(), Element::new("svg").graphic(wide())),
                d.append(d.root(), Element::new("svg")),
                d.append(row, svg("vault", 24).class("svelte")),
                d.append(row, svg("vault", 24).class("svelte")),
            ]
        },
    );
    let size = |n: NodeId| {
        let b = border_box(&v, n);
        (b.width, b.height)
    };
    assert_eq!(size(ids[0]), (18., 18.));
    assert_eq!(size(ids[1]), (17., 17.));
    assert_eq!(size(ids[2]), (40., 20.));
    assert_eq!(size(ids[3]), (300., 150.));
    assert_eq!(size(ids[4]), (300., 150.));
    assert_eq!(size(ids[5]), (24., 24.));
    assert_eq!(size(ids[6]), (24., 24.));
    let (mut v, n) = one(
        "svg{fill:red;stroke:none}",
        Element::new("svg")
            .attr("width", "24")
            .attr("height", "24")
            .graphic(wide()),
    );
    let mut c = canvas(1.);
    v.draw(&mut c);
    assert_eq!(c.pixel(12, 3)[3], 0);
    assert_eq!(c.pixel(12, 12)[3], 255);
    assert_eq!(c.pixel(12, 20)[3], 0);
    v.doc
        .set_graphic(n, Some(Arc::new(wide().fit(Fit::Stretch))));
    v.update().unwrap();
    v.draw(&mut c);
    assert_eq!(c.pixel(12, 3)[3], 255);
    v.doc
        .element_mut(n)
        .unwrap()
        .attrs
        .retain(|(k, _)| k != "height");
    v.update().unwrap();
    assert_eq!(border_box(&v, n).height, 12.);
    let tall = Graphic::new(ViewBox::new(0., 0., 12., 24.).unwrap());
    v.doc.set_graphic(n, Some(Arc::new(tall)));
    v.update().unwrap();
    assert!(!v.frame().unwrap().layout_reused);
    assert_eq!(border_box(&v, n).height, 48.);
    v.doc.append_text(n, "ignored text");
    v.update().unwrap();
    assert_eq!(border_box(&v, n).height, 48.);
    assert!(
        !v.frame()
            .unwrap()
            .display_list
            .items
            .iter()
            .any(|i| matches!(i, Item::Glyphs { .. } | Item::Text { .. }))
    );
}

#[test]
fn paint_cascade_follows_presentation_attributes_and_author_rules() {
    let (mut v, ids) = scene(
        ".p{color:rgb(0,0,255)}.author{stroke:rgb(255,0,0)}svg{position:absolute;top:0}",
        |d| {
            let p = d.append(d.root(), Element::new("div").class("p"));
            vec![
                d.append(p, svg("plus", 24).style("left:0")),
                d.append(p, svg("plus", 24).class("author").style("left:40px")),
                d.append(
                    p,
                    svg("plus", 24)
                        .class("author")
                        .style("left:80px;stroke:rgb(0,128,0)"),
                ),
                d.append(
                    p,
                    svg("plus", 24).attr("stroke", "none").style("left:120px"),
                ),
                d.append(
                    p,
                    svg("plus", 24)
                        .attr("stroke", "var(--x)")
                        .style("left:160px"),
                ),
                d.append(p, svg("more", 24).style("left:200px")),
            ]
        },
    );
    let mut c = canvas(1.);
    v.draw(&mut c);
    assert_eq!(c.pixel(12, 12), [0, 0, 255, 255]);
    assert_eq!(c.pixel(52, 12), [255, 0, 0, 255]);
    assert_eq!(c.pixel(92, 12), [0, 128, 0, 255]);
    assert_eq!(ink(&c, 120, 0, 144, 24), 0);
    assert_eq!(c.pixel(172, 12)[3], 0);
    assert!(alpha(&c, 211, 11, 213, 13) > 700);
    assert_eq!(c.pixel(212, 12)[..3], [0, 0, 255]);
    let style = |v: &V, n: NodeId| v.frame().unwrap().styles.style(n).unwrap().clone();
    assert_eq!(style(&v, ids[0]).stroke, Paint::CurrentColor);
    assert_eq!(style(&v, ids[3]).stroke, Paint::None);
    assert_eq!(style(&v, ids[0]).stroke_width, 1.8);
    assert_eq!(style(&v, ids[0]).fill, Paint::None);
    v.doc.set_attr(ids[0], "stroke-width", Some("4"));
    v.doc.set_attr(ids[0], "stroke-linecap", Some("butt"));
    v.update().unwrap();
    assert_eq!(style(&v, ids[0]).stroke_width, 4.);
    assert_ne!(
        style(&v, ids[0]).stroke_width,
        style(&v, ids[1]).stroke_width
    );
    let mut thick = canvas(1.);
    v.draw(&mut thick);
    assert!(ink(&thick, 0, 0, 24, 24) > ink(&c, 0, 0, 24, 24));
    assert_eq!(thick.pixel(12, 4)[3], 0);
    assert!(c.pixel(12, 4)[3] > 0);
    let (v, ids) = scene("", |d| {
        vec![
            d.append(d.root(), svg("plus", 24).attr("stroke", "red")),
            d.append(d.root(), svg("plus", 24).attr("stroke", "blue")),
        ]
    });
    let s = |n: NodeId| v.frame().unwrap().styles.style(n).unwrap().stroke;
    assert_ne!(s(ids[0]), s(ids[1]));
    assert!(
        v.frame()
            .unwrap()
            .warnings
            .iter()
            .all(|w| !w.contains("stroke"))
    );
    let (v, _) = one("svg{shape-rendering:crispEdges}", svg("plus", 24));
    assert!(
        v.frame()
            .unwrap()
            .warnings
            .iter()
            .any(|w| w.contains("shape-rendering"))
    );
}

#[test]
fn invisible_paint_adds_no_item_and_no_ink() {
    for css in [
        "svg{stroke:red;stroke-width:0}",
        "svg{stroke:transparent;stroke-width:2px}",
        "svg{stroke:rgba(255,0,0,0);stroke-width:2px}",
        "svg{stroke:currentColor;color:transparent;stroke-width:2px}",
    ] {
        let (v, _) = one(css, svg("search", 24));
        assert!(graphics(&v).is_empty(), "{css}");
    }
    let (v, _) = one("svg{stroke:red;stroke-width:2px}", svg("search", 24));
    assert_eq!(graphics(&v).len(), 1);
}

#[test]
fn presentation_attributes_parse_like_chromium() {
    let red = Paint::Color(Rgba::new(1., 0., 0., 1.));
    let blue = Paint::Color(Rgba::new(0., 0., 1., 1.));
    let (v, ids) = scene(
        "div{--x:rgb(255,0,0)}.z{stroke:rgb(0,0,255)}:where(.w){stroke:rgb(0,0,255)}*{stroke-linecap:square}.parent{stroke:rgb(0,0,255);fill:rgb(255,0,0)}",
        |d| {
            let p = d.append(d.root(), Element::new("div"));
            let parent = d.append(d.root(), Element::new("div").class("parent"));
            let plain = |attrs: &[(&str, &str)]| {
                attrs
                    .iter()
                    .fold(Element::new("svg").graphic(graphic("plus")), |e, (k, v)| {
                        e.attr(k, v)
                    })
            };
            vec![
                d.append(p, plain(&[("stroke", "var(--x)")])),
                d.append(p, plain(&[("stroke-width", "calc(2px + 1px)")])),
                d.append(p, plain(&[("width", "calc(10px + 5px)"), ("height", "20")])),
                d.append(p, plain(&[("stroke", "rgb(255,0,0);stroke:rgb(0,0,255)")])),
                d.append(
                    p,
                    plain(&[("stroke", "rgb(255,0,0) !important")]).class("z"),
                ),
                d.append(p, plain(&[("width", "20;"), ("height", "30")])),
                d.append(p, plain(&[("stroke-width", "-2")])),
                d.append(p, plain(&[("stroke", "rgb(255,0,0)")]).class("w")),
                d.append(p, plain(&[("stroke-linecap", "round")])),
                d.append(parent, plain(&[])),
                d.append(
                    p,
                    plain(&[("stroke", "rgb(255,0,0)")])
                        .style("stroke-width:3px;stroke-width:-2px"),
                ),
            ]
        },
    );
    let style = |n: NodeId| v.frame().unwrap().styles.style(n).unwrap().clone();
    assert_eq!(style(ids[0]).stroke, red);
    assert_eq!(style(ids[1]).stroke_width, 3.);
    let b = border_box(&v, ids[2]);
    assert_eq!((b.width, b.height), (15., 20.));
    assert_eq!(style(ids[3]).stroke, Paint::None);
    assert_eq!(style(ids[4]).stroke, blue);
    assert_eq!(border_box(&v, ids[5]).width, 30.);
    assert_eq!(style(ids[6]).stroke_width, 1.);
    assert_eq!(style(ids[7]).stroke, blue);
    assert_eq!(
        style(ids[8]).stroke_linecap,
        latticeui::svg::LineCap::Square
    );
    assert_eq!(style(ids[9]).stroke, blue);
    assert_eq!(style(ids[9]).fill, red);
    assert_eq!(style(ids[10]).stroke_width, 3.);
}

#[test]
fn overflow_clips_to_the_content_box_unless_visible() {
    let line = || {
        Graphic::new(ViewBox::new(0., 0., 20., 20.).unwrap())
            .path("M0 2V18")
            .unwrap()
    };
    let make = |css: &str| {
        one(
            &format!(
                "svg{{position:absolute;left:10px;top:10px;padding:0;stroke:red;stroke-width:6px}}{css}"
            ),
            Element::new("svg")
                .attr("width", "20")
                .attr("height", "20")
                .graphic(line()),
        )
    };
    let (mut v, _) = make("");
    let mut c = canvas(1.);
    v.draw(&mut c);
    assert_eq!(c.pixel(8, 15)[3], 0);
    assert_eq!(c.pixel(11, 15)[3], 255);
    let (mut v, _) = make("svg{overflow:visible}");
    let mut c = canvas(1.);
    v.draw(&mut c);
    assert_eq!(c.pixel(8, 15)[3], 255);
    let (mut v, _) = make("svg{overflow:visible;opacity:.5}");
    let mut c = canvas(1.);
    v.draw(&mut c);
    assert!((126..=129).contains(&c.pixel(8, 15)[3]));
    let (mut v, _) = make("svg{overflow:visible}root{overflow:hidden;width:13px;height:100px}");
    let mut c = canvas(1.);
    v.draw(&mut c);
    assert_eq!(c.pixel(14, 15)[3], 0);
    for (css, outside) in [
        ("svg{padding:4px}", false),
        ("svg{padding:4px;overflow:visible}", true),
    ] {
        let (mut v, n) = make(css);
        let b = v.frame().unwrap().layout.get(n).unwrap().content_box();
        assert_eq!((b.x, b.width), (14., 20.), "{css}");
        let mut c = canvas(1.);
        v.draw(&mut c);
        assert_eq!(c.pixel(12, 22)[3] > 0, outside, "{css}");
        assert_eq!(c.pixel(15, 22)[3], 255, "{css}");
    }
}

#[test]
fn geometry_follows_the_device_scale_and_the_mask_cap() {
    let square = || {
        Graphic::new(ViewBox::new(0., 0., 24., 24.).unwrap())
            .with(
                Shape::rect(0., 0., 24., 24., None, None)
                    .unwrap()
                    .fill(Paint::Color(Rgba::BLACK)),
            )
            .unwrap()
    };
    let (mut v, _) = one(
        "svg{position:absolute;left:10px;top:10px}",
        Element::new("svg")
            .attr("width", "24")
            .attr("height", "24")
            .graphic(square()),
    );
    let mut c = canvas(2.);
    v.draw(&mut c);
    assert_eq!(c.pixel(20, 20)[3], 255);
    assert_eq!(c.pixel(67, 67)[3], 255);
    assert_eq!(c.pixel(68, 68)[3], 0);
    assert_eq!(c.pixel(19, 19)[3], 0);
    for (size, drawn) in [(2000, true), (2100, false)] {
        let (mut v, _) = one(
            "svg{display:block}",
            Element::new("svg")
                .attr("width", &size.to_string())
                .attr("height", "10")
                .attr("preserveAspectRatio", "none")
                .graphic(square().fit(Fit::Stretch)),
        );
        let mut c = canvas(1.);
        let areas = v.draw(&mut c);
        assert_eq!(c.pixel(5, 5)[3] == 255, drawn, "{size}");
        assert!(!areas.is_empty() || !drawn);
    }
    let rounded = |rx: f32, ry: f32| {
        let g = Graphic::new(ViewBox::new(0., 0., 24., 24.).unwrap())
            .with(
                Shape::rect(2., 2., 20., 10., Some(rx), Some(ry))
                    .unwrap()
                    .fill(Paint::Color(Rgba::BLACK)),
            )
            .unwrap();
        let (mut v, _) = one(
            "svg{display:block}",
            Element::new("svg")
                .attr("width", "48")
                .attr("height", "48")
                .graphic(g),
        );
        let mut c = canvas(1.);
        v.draw(&mut c);
        c.to_png()
    };
    assert!(rounded(50., 50.) == rounded(10., 5.));
    assert!(rounded(4., 4.) != rounded(10., 5.));
    let arc = Graphic::new(ViewBox::new(0., 0., 24., 24.).unwrap())
        .path("M4 12A8 8 0 0 1 20 12")
        .unwrap();
    let (mut v, _) = one(
        "svg{display:block;stroke:red;stroke-width:2px}",
        Element::new("svg")
            .attr("width", "48")
            .attr("height", "48")
            .graphic(arc),
    );
    let mut c = canvas(1.);
    v.draw(&mut c);
    assert!(c.pixel(24, 8)[3] > 200);
    assert_eq!(c.pixel(24, 40)[3], 0);
}

#[test]
fn short_and_zero_length_strokes_follow_the_cap() {
    let dots = |d: &str, cap: &str| {
        let g = Graphic::new(ViewBox::new(0., 0., 24., 24.).unwrap())
            .path(d)
            .unwrap();
        let (mut v, _) = one(
            &format!("svg{{stroke:red;stroke-width:2px;stroke-linecap:{cap}}}"),
            Element::new("svg")
                .attr("width", "48")
                .attr("height", "48")
                .graphic(g),
        );
        let mut c = canvas(1.);
        v.draw(&mut c);
        alpha(&c, 10, 22, 22, 34)
    };
    for d in ["M8 14h.01", "M8 14h0", "M8 14z", "M8 14l0 0"] {
        assert!(dots(d, "round") > 2000, "{d}");
        assert!(dots(d, "square") > dots(d, "round"), "{d}");
    }
    assert!(dots("M8 14h.01", "butt") < 200);
    assert_eq!(dots("M8 14h0", "butt"), 0);
    assert_eq!(dots("M8 14", "round"), 0);
    let g = Graphic::new(ViewBox::new(0., 0., 24., 24.).unwrap())
        .path("M8 14l.01 .01")
        .unwrap();
    let (mut v, _) = one(
        "svg{stroke:red;stroke-width:20px;stroke-linecap:square}",
        Element::new("svg")
            .attr("width", "24")
            .attr("height", "24")
            .graphic(g),
    );
    let mut c = canvas(1.);
    v.draw(&mut c);
    assert_eq!(c.pixel(16, 22)[3], 0);
    assert!(c.pixel(20, 14)[3] > 200);
    assert!(c.pixel(8, 2)[3] > 200);
    for scale in [0.75, 1.0, 1.25, 2.0] {
        let (mut v, _) = one(
            &format!("svg{{zoom:1}}root{{transform:scale({scale});transform-origin:0 0}}"),
            svg("keyboard", 24),
        );
        let mut c = canvas(1.);
        v.draw(&mut c);
        for x in [6., 9.5, 13., 16.5] {
            let (px, py) = ((x * scale) as usize, (10. * scale) as usize);
            assert!(c.pixel(px, py)[3] > 0, "{scale} {x}");
        }
    }
}

#[test]
fn partial_redraws_match_full_redraws_at_fractional_scales() {
    for scale in [1.0, 1.25, 1.5] {
        let (mut v, ids) = scene(
            ".row{position:absolute;left:30px;top:30px;width:120px;height:30px;color:rgb(10,20,30)}.row svg{overflow:visible;transition:none}.far{position:absolute;left:200px;top:150px}",
            |d| {
                let row = d.append(d.root(), Element::new("div").class("row"));
                let far = d.append(d.root(), Element::new("div").class("far"));
                d.append(far, svg("trash", 15));
                vec![
                    row,
                    d.append(row, svg("chevron-right", 18)),
                    d.append(row, svg("vault", 15)),
                ]
            },
        );
        let (row, chevron, vault) = (ids[0], ids[1], ids[2]);
        let mut c = canvas(scale);
        v.draw(&mut c);
        assert!(v.draw(&mut c).is_empty());
        let steps: [(NodeId, Option<&str>); 8] = [
            (row, Some("color:rgb(200,40,40)")),
            (chevron, Some("transform:translateX(2px)")),
            (chevron, Some("transform:rotate(90deg)")),
            (chevron, Some("transform:rotate(33deg) scale(1.3)")),
            (chevron, Some("height:19px")),
            (vault, Some("visibility:hidden")),
            (vault, None),
            (vault, Some("display:none")),
        ];
        for (n, style) in steps {
            v.doc.set_inline_style(n, style);
            v.update().unwrap();
            let areas = same_as_full(&mut v, &mut c, scale, style.unwrap_or(""));
            assert!(!areas.is_empty(), "{style:?}");
            for a in &areas {
                assert!(
                    (a.x as f32) < 160. * scale && (a.y as f32) < 70. * scale,
                    "{style:?} {a:?}"
                );
            }
        }
        v.doc.remove(chevron).unwrap();
        v.update().unwrap();
        same_as_full(&mut v, &mut c, scale, "removed");
        assert!(v.draw(&mut c).is_empty());
    }
}

const ROW_CSS: &str = "
button{display:grid;grid-template-columns:auto auto;width:120px;height:30px;color:rgb(0,0,0)}
button > svg{color:rgb(100,100,100);overflow:visible;transition:color .15s ease,transform .18s linear}
button:hover:not(:disabled) > svg{color:rgb(0,0,255);transform:translateX(2px)}
details > summary > svg{transition:transform .2s linear}
details[open] > summary > svg{transform:rotate(90deg)}
summary{display:flex;width:100px;height:20px}
@media (prefers-reduced-motion: reduce){*{transition-duration:.01ms!important}}
";

fn row_scene() -> (V, NodeId, NodeId, NodeId, NodeId) {
    let (v, ids) = scene(ROW_CSS, |d| {
        let a = d.append(d.root(), Element::new("button").attr("type", "button"));
        d.append_text(a, "Weak");
        let ia = d.append(a, svg("chevron-right", 18));
        let b = d.append(
            d.root(),
            Element::new("button")
                .attr("type", "button")
                .attr("disabled", ""),
        );
        let ib = d.append(b, svg("chevron-right", 15));
        vec![a, ia, b, ib]
    });
    (v, ids[0], ids[1], ids[2], ids[3])
}

fn color_of(v: &V, n: NodeId) -> Rgba {
    v.frame().unwrap().styles.style(n).unwrap().color
}

fn stroke_colors(v: &V) -> Vec<Rgba> {
    graphics(v)
        .iter()
        .flat_map(|d| d.paints.iter().filter_map(|p| p.stroke.map(|s| s.color)))
        .collect()
}

#[test]
fn hover_moves_and_recolours_the_icon_each_frame_and_reverses() {
    let (mut v, button, icon, _, _) = row_scene();
    let b = border_box(&v, icon);
    let rest = v.frame().unwrap().layout.matrix(icon);
    v.handle(
        &Event::PointerMoved {
            x: b.x + 9.,
            y: b.y + 9.,
        },
        &mut vec![],
    );
    at(&mut v, 0.);
    assert!(v.wake_time().is_some());
    at(&mut v, 0.075);
    let mid = color_of(&v, icon);
    assert!(mid.b > 0.45 && mid.b < 0.95, "{mid:?}");
    assert!(stroke_colors(&v).contains(&mid));
    let dx = v.frame().unwrap().layout.matrix(icon).0[4] - rest.0[4];
    assert!(dx > 0.3 && dx < 1.7, "{dx}");
    at(&mut v, 0.3);
    assert_eq!(color_of(&v, icon), Rgba::new(0., 0., 1., 1.));
    assert_eq!(v.frame().unwrap().layout.matrix(icon).0[4] - rest.0[4], 2.);
    assert_eq!(v.wake_time(), None);
    assert_eq!(v.hit_test(b.x + 19.5, b.y + 9.), Some(icon));
    let mut actions = Vec::new();
    v.handle(
        &Event::PointerButton {
            button: Button::Left,
            pressed: true,
        },
        &mut actions,
    );
    v.handle(
        &Event::PointerButton {
            button: Button::Left,
            pressed: false,
        },
        &mut actions,
    );
    assert!(actions.contains(&Action::Click(icon)));
    v.handle(&Event::PointerLeft, &mut vec![]);
    v.update().unwrap();
    at(&mut v, 0.35);
    let back = v.frame().unwrap().layout.matrix(icon).0[4] - rest.0[4];
    assert!(back > 0. && back < 2., "{back}");
    v.handle(
        &Event::PointerMoved {
            x: b.x + 9.,
            y: b.y + 9.,
        },
        &mut vec![],
    );
    at(&mut v, 0.36);
    let turned = v.frame().unwrap().layout.matrix(icon).0[4] - rest.0[4];
    assert!(turned > 0. && turned < back, "{back} {turned}");
    at(&mut v, 0.39);
    let again = v.frame().unwrap().layout.matrix(icon).0[4] - rest.0[4];
    assert!(again > turned && again < 2., "{turned} {again}");
    v.handle(&Event::PointerLeft, &mut vec![]);
    v.update().unwrap();
    at(&mut v, 1.);
    assert_eq!(v.frame().unwrap().layout.matrix(icon), rest);
    assert_eq!(
        color_of(&v, icon),
        Rgba::new(100. / 255., 100. / 255., 100. / 255., 1.)
    );
    assert_eq!(v.wake_time(), None);
    let _ = button;
}

#[test]
fn disabled_rows_hidden_icons_and_reduced_motion_stay_still() {
    let (mut v, _, icon, _, still) = row_scene();
    let b = border_box(&v, still);
    let rest = v.frame().unwrap().layout.matrix(still);
    v.handle(
        &Event::PointerMoved {
            x: b.x + 7.,
            y: b.y + 7.,
        },
        &mut vec![],
    );
    at(&mut v, 0.1);
    assert_eq!(v.wake_time(), None);
    assert_eq!(v.frame().unwrap().layout.matrix(still), rest);
    let mut actions = Vec::new();
    v.handle(
        &Event::PointerButton {
            button: Button::Left,
            pressed: true,
        },
        &mut actions,
    );
    v.handle(
        &Event::PointerButton {
            button: Button::Left,
            pressed: false,
        },
        &mut actions,
    );
    assert!(!actions.iter().any(|a| matches!(a, Action::Click(_))));
    let ib = border_box(&v, icon);
    v.handle(
        &Event::PointerMoved {
            x: ib.x + 9.,
            y: ib.y + 9.,
        },
        &mut vec![],
    );
    at(&mut v, 0.2);
    assert!(v.wake_time().is_some());
    v.doc.set_inline_style(icon, Some("display:none"));
    v.update().unwrap();
    assert_eq!(v.wake_time(), None);
    v.doc.set_inline_style(icon, None);
    v.update().unwrap();
    v.handle(&Event::PointerLeft, &mut vec![]);
    at(&mut v, 0.25);
    assert!(v.wake_time().is_some());
    v.doc.remove(icon).unwrap();
    v.update().unwrap();
    assert_eq!(v.wake_time(), None);
    let (mut v, _, icon, _, _) = row_scene();
    v.set_settings(Settings {
        reduced_motion: true,
        blink: Default::default(),
    });
    let b = border_box(&v, icon);
    let rest = v.frame().unwrap().layout.matrix(icon);
    v.handle(
        &Event::PointerMoved {
            x: b.x + 9.,
            y: b.y + 9.,
        },
        &mut vec![],
    );
    at(&mut v, 0.001);
    at(&mut v, 0.01);
    assert_eq!(v.frame().unwrap().layout.matrix(icon).0[4] - rest.0[4], 2.);
    assert_eq!(v.wake_time(), None);
}

#[test]
fn opening_a_disclosure_turns_the_icon_around_its_centre() {
    let (mut v, ids) = scene(ROW_CSS, |d| {
        let details = d.append(d.root(), Element::new("details"));
        let summary = d.append(details, Element::new("summary"));
        let icon = d.append(summary, svg("chevron-right", 14));
        d.append_text(summary, "Recent activity");
        vec![details, summary, icon]
    });
    let (details, summary, icon) = (ids[0], ids[1], ids[2]);
    let b = border_box(&v, icon);
    let mut c = canvas(1.25);
    v.draw(&mut c);
    v.doc.set_attr(details, "open", Some(""));
    v.update().unwrap();
    at(&mut v, 0.1);
    let m = v.frame().unwrap().layout.matrix(icon);
    let (cx, cy) = m.point(b.x + b.width / 2., b.y + b.height / 2.);
    assert!((cx - (b.x + 7.)).abs() < 1e-3 && (cy - (b.y + 7.)).abs() < 1e-3);
    assert!((m.0[1] - (45f64).to_radians().sin()).abs() < 1e-3, "{m:?}");
    same_as_full(&mut v, &mut c, 1.25, "mid turn");
    at(&mut v, 0.3);
    let m = v.frame().unwrap().layout.matrix(icon);
    assert!((m.0[1] - 1.).abs() < 1e-9);
    same_as_full(&mut v, &mut c, 1.25, "turned");
    v.doc.set_attr(details, "open", None);
    v.update().unwrap();
    at(&mut v, 0.35);
    let m = v.frame().unwrap().layout.matrix(icon);
    assert!(m.0[1] > 0.5 && m.0[1] < 1.);
    at(&mut v, 1.);
    assert_eq!(v.wake_time(), None);
    assert!(v.focusable(summary));
    v.focus(Some(summary), true);
    for key in [Key::Enter, Key::Space] {
        let mut actions = Vec::new();
        v.handle(
            &Event::Key(KeyEvent {
                key: key.clone(),
                pressed: true,
                repeat: false,
                text: None,
                modifiers: Modifiers::default(),
            }),
            &mut actions,
        );
        v.handle(
            &Event::Key(KeyEvent {
                key: key.clone(),
                pressed: false,
                repeat: false,
                text: None,
                modifiers: Modifiers::default(),
            }),
            &mut actions,
        );
        assert!(
            actions.contains(&Action::Click(summary)),
            "{key:?} {actions:?}"
        );
    }
}

#[test]
fn offscreen_motion_sleeps_but_ink_overflow_keeps_it_awake() {
    let css = "*{scrollbar-width:none}@keyframes pulse{to{color:red}}svg{position:absolute;stroke-width:30px;animation:pulse 1s linear infinite}";
    let edge = |overflow: &str, top: f32| {
        let (v, _) = one(
            &format!("{css}svg{{overflow:{overflow};top:{top}px;left:10px}}"),
            svg("plus", 24),
        );
        v.wake_time().is_some()
    };
    assert!(edge("visible", 10.));
    assert!(!edge("visible", 400.));
    assert!(edge("visible", 245.));
    assert!(!edge("hidden", 245.));
    let css = "*{scrollbar-width:none}@keyframes spin{to{transform:rotate(360deg)}}svg{animation:spin 1s linear infinite}";
    let (mut v, ids) = scene(
        &format!(
            "{css}.port{{overflow:auto;height:60px;width:100px}}.spacer{{height:300px}}svg{{position:static}}"
        ),
        |d| {
            let port = d.append(d.root(), Element::new("div").class("port"));
            d.append(port, svg("plus", 24));
            d.append(port, Element::new("div").class("spacer"));
            vec![port]
        },
    );
    assert!(v.wake_time().is_some());
    assert!(v.scroll_to(ids[0], 0., 200.));
    v.update().unwrap();
    assert_eq!(v.wake_time(), None);
}

#[test]
fn inline_icons_still_transform() {
    let (v, n) = one(
        "svg{transform:translateX(5px)}",
        Element::new("svg")
            .attr("width", "10")
            .attr("height", "10")
            .graphic(graphic("plus")),
    );
    let s = v.frame().unwrap().styles.style(n).unwrap();
    assert_eq!(s.display, latticeui::style::computed::BoxDisplay::Inline);
    assert_eq!(v.frame().unwrap().layout.matrix(n).0[4], 5.);
}

fn nodes(update: &ak::TreeUpdate) -> Vec<&ak::Node> {
    update.nodes.iter().map(|(_, n)| n).collect()
}

#[test]
fn icons_stay_out_of_the_accessibility_tree_unless_labelled() {
    let (mut v, ids) = scene("svg{display:block}.turned{transform:rotate(90deg)}", |d| {
        let button = d.append(d.root(), Element::new("button"));
        d.append(button, svg("trash", 16));
        d.append_text(button, "Delete");
        let hidden = d.append(d.root(), svg("trash", 16));
        let labelled = d.append(
            d.root(),
            Element::new("svg")
                .class("turned")
                .attr("width", "40")
                .attr("height", "10")
                .attr("aria-label", "Warning")
                .graphic(graphic("alert")),
        );
        d.append_text(labelled, "inner words");
        let quiet = d.append(d.root(), Element::new("svg").graphic(graphic("alert")));
        d.append_text(quiet, "more inner words");
        let contents = d.append(
            d.root(),
            Element::new("svg")
                .style("display:contents")
                .graphic(graphic("alert")),
        );
        d.append_text(contents, "contents inner words");
        let named = d.append(d.root(), Element::new("button"));
        d.append(
            named,
            Element::new("svg")
                .attr("aria-label", "Remove")
                .graphic(graphic("trash")),
        );
        vec![button, hidden, labelled, named, contents]
    });
    let update = v.accessibility("Icons", true);
    let all = nodes(&update);
    let images: Vec<_> = all.iter().filter(|n| n.role() == ak::Role::Image).collect();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].label(), Some("Warning"));
    let b = images[0].bounds().unwrap();
    assert!(
        (b.width() - 10.).abs() < 0.01 && (b.height() - 40.).abs() < 0.01,
        "{b:?}"
    );
    let buttons: Vec<_> = all
        .iter()
        .filter(|n| n.role() == ak::Role::Button)
        .collect();
    assert_eq!(buttons[0].label(), Some("Delete"));
    assert_eq!(buttons[1].label(), Some("Remove"));
    for n in &all {
        for text in [n.label(), n.value()].into_iter().flatten() {
            assert!(!text.contains("inner words"), "{text}");
        }
    }
    assert!(
        v.accessibility_warnings().is_empty(),
        "{:?}",
        v.accessibility_warnings()
    );
    let contents = ids[4];
    let text = v.doc.children(contents)[0];
    assert!(v.frame().unwrap().layout.get(text).is_none());
    assert!(v.frame().unwrap().layout.get(contents).is_none());
    let (mut v, ids) = scene("", |d| {
        let details = d.append(d.root(), Element::new("details"));
        let summary = d.append(details, Element::new("summary"));
        d.append(summary, svg("chevron-right", 14));
        d.append_text(summary, "Recent activity");
        let second = d.append(details, Element::new("summary"));
        d.append_text(second, "Second");
        let loose = d.append(d.root(), Element::new("summary"));
        d.append_text(loose, "Loose");
        vec![details, summary, second, loose]
    });
    assert!(v.focusable(ids[1]));
    assert!(!v.focusable(ids[2]));
    assert!(!v.focusable(ids[3]));
    let tri = |v: &mut V| {
        let u = v.accessibility("Icons", true);
        nodes(&u)
            .into_iter()
            .filter(|n| n.role() == ak::Role::DisclosureTriangle)
            .map(|n| (n.label().map(str::to_string), n.is_expanded()))
            .collect::<Vec<_>>()
    };
    assert_eq!(tri(&mut v), [(Some("Recent activity".into()), Some(false))]);
    v.doc.set_attr(ids[0], "open", Some(""));
    v.update().unwrap();
    assert_eq!(tri(&mut v), [(Some("Recent activity".into()), Some(true))]);
}

#[derive(Default)]
struct Rows {
    opened: Vec<&'static str>,
    open: bool,
}

#[derive(Clone, Debug)]
enum Msg {
    Open(&'static str),
    Toggle,
}

fn icon_el(name: &str, size: u32) -> El<Msg> {
    let size = size.to_string();
    el("svg")
        .attr("width", &size)
        .attr("height", &size)
        .attr("fill", "none")
        .attr("stroke", "currentColor")
        .attr("aria-hidden", "true")
        .graphic(Arc::new(graphic(name)))
}

impl Program for Rows {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        el("body")
            .child(
                el("button")
                    .id("row")
                    .on_click(Msg::Open("row"))
                    .text("Weak passwords")
                    .child(icon_el("chevron-right", 18)),
            )
            .child(
                el("button")
                    .id("off")
                    .attr("disabled", "")
                    .on_click(Msg::Open("off"))
                    .text("Deleted login")
                    .child(icon_el("chevron-right", 15)),
            )
            .child(
                el("details").attr_if("open", "", self.open).child(
                    el("summary")
                        .id("summary")
                        .on_click(Msg::Toggle)
                        .child(icon_el("chevron-right", 15))
                        .text("No issues"),
                ),
            )
    }
    fn update(&mut self, msg: Msg, _: &mut Context<Self::Msg>) {
        match msg {
            Msg::Open(name) => self.opened.push(name),
            Msg::Toggle => self.open = !self.open,
        }
    }
}

#[test]
fn clicks_on_icons_reach_the_control_that_owns_them() {
    let mut rt = Runtime::new(
        Rows::default(),
        stylist("button,summary{display:flex;width:200px;height:30px}svg{display:block}"),
        FixedAdvance,
    );
    let mut c = canvas(1.);
    rt.draw(&mut c);
    let doc = &rt.view().doc;
    let find = |id: &str| {
        doc.descendants(doc.root())
            .into_iter()
            .find(|n| doc.element(*n).and_then(|e| e.id.as_deref()) == Some(id))
            .unwrap()
    };
    let icon_of = |id: &str| {
        let n = find(id);
        *doc.children(n)
            .iter()
            .find(|c| doc.element(**c).is_some_and(|e| e.tag == "svg"))
            .unwrap()
    };
    let targets: Vec<_> = ["row", "off", "summary"]
        .into_iter()
        .map(|id| {
            let icon = icon_of(id);
            let b = rt
                .view()
                .frame()
                .unwrap()
                .layout
                .get(icon)
                .unwrap()
                .border_box;
            (b.x + b.width / 2., b.y + b.height / 2.)
        })
        .collect();
    for (x, y) in targets {
        rt.event(&Event::PointerMoved { x, y });
        rt.event(&Event::PointerButton {
            button: Button::Left,
            pressed: true,
        });
        rt.event(&Event::PointerButton {
            button: Button::Left,
            pressed: false,
        });
        rt.draw(&mut c);
    }
    assert_eq!(rt.program.opened, ["row"]);
    assert!(rt.program.open);
    let doc = &rt.view().doc;
    let details = doc
        .descendants(doc.root())
        .into_iter()
        .find(|n| doc.element(*n).is_some_and(|e| e.tag == "details"))
        .unwrap();
    assert!(doc.element(details).unwrap().get_attr("open").is_some());
}

#[test]
fn rerendered_elements_take_new_geometry() {
    let mut doc = Document::new();
    let root = doc.root();
    let mut tree: Tree<()> = Tree::new(&doc, root);
    let icon = |name: &str| {
        el("svg")
            .attr("width", "24")
            .attr("height", "24")
            .attr("stroke", "red")
            .graphic(Arc::new(graphic(name)))
    };
    tree.patch(&mut doc, icon("chevron-right"));
    let mut v = View::new(doc, stylist(""), FixedAdvance);
    at(&mut v, 0.);
    let mut c = canvas(1.);
    v.draw(&mut c);
    let before = c.to_png();
    tree.patch(&mut v.doc, icon("chevron-left"));
    v.update().unwrap();
    let areas = same_as_full(&mut v, &mut c, 1., "new geometry");
    assert!(!areas.is_empty());
    assert!(c.to_png() != before);
    tree.patch(&mut v.doc, icon("chevron-left"));
    v.update().unwrap();
    assert!(v.draw(&mut c).is_empty());
}

#[test]
fn theme_changes_repaint_the_icon_in_the_next_frame() {
    let mut doc = Document::new();
    let root = doc.root();
    let n = doc.append(root, svg("search", 24));
    let mut v = View::new(
        doc,
        stylist(
            "svg{color:rgb(0,0,0)}@media (prefers-color-scheme: dark){svg{color:rgb(255,255,255)}}",
        ),
        FixedAdvance,
    );
    at(&mut v, 0.);
    let mut c = canvas(1.5);
    v.draw(&mut c);
    assert_eq!(c.pixel(15, 6)[..3], [0, 0, 0]);
    v.stylist.env.dark = true;
    v.doc.set_attr(root, "data-theme", Some("dark"));
    v.update().unwrap();
    let areas = same_as_full(&mut v, &mut c, 1.5, "theme");
    assert!(!areas.is_empty());
    assert_eq!(c.pixel(15, 6)[..3], [255, 255, 255]);
    let _ = n;
}

#[test]
fn field_text_never_reaches_icon_geometry_or_messages() {
    let secret = "correct-horse-battery-42";
    let (mut v, ids) = scene("svg{stroke:red}", |d| {
        let input = d.append(
            d.root(),
            Element::new("input")
                .attr("type", "password")
                .secret_value(&Secret::from(secret)),
        );
        let label = d.append(d.root(), Element::new("label"));
        d.append(label, svg("lock", 15));
        vec![input, label]
    });
    let mut c = canvas(1.);
    v.draw(&mut c);
    let list = format!("{:?}", graphics(&v));
    assert!(!list.contains(secret));
    for w in &v.frame().unwrap().warnings {
        assert!(!w.contains(secret), "{w}");
    }
    let update = v.accessibility("Icons", true);
    assert!(!format!("{update:?}").contains(secret));
    let _ = ids;
}
