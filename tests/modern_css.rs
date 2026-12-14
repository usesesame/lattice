use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId, State};
use latticeui::layout::{FixedAdvance, Rect};
use latticeui::platform::Event;
use latticeui::raster::Canvas;
use latticeui::style::cascade::{StyleResult, Stylist};
use latticeui::style::computed::{BoxDisplay, ContainerType};
use latticeui::style::value::Rgba;
use latticeui::view::View;
use std::rc::Rc;
use taffy::{Dimension, LengthPercentage, LengthPercentageAuto};

fn rgb(css: &str) -> Rgba {
    latticeui::style::value::parse_color(&latticeui::css::token::parse_str(css), Rgba::BLACK)
        .unwrap_or_default()
}

fn style_doc(
    css: &str,
    build: impl FnOnce(&mut Document) -> Vec<NodeId>,
) -> (StyleResult, Vec<NodeId>, Vec<String>) {
    let mut doc = Document::new();
    let ids = build(&mut doc);
    let mut stylist = Stylist::new(MediaEnv::default());
    let sheet = Stylesheet::parse(css);
    let warnings = sheet.warnings.clone();
    stylist.add_stylesheet(sheet);
    (stylist.compute(&doc), ids, warnings)
}

fn same_styles(a: &StyleResult, b: &StyleResult) {
    assert_eq!(a.styles.len(), b.styles.len());
    assert_eq!(a.pseudos, b.pseudos);
    for n in 0..a.styles.len() {
        assert_eq!(a.style(n), b.style(n), "node {n}");
    }
}

fn render_pixels(canvas: &Canvas) -> Vec<u8> {
    let mut out = Vec::new();
    canvas.write_argb8888(&mut out);
    out
}

fn fresh_pixels(
    doc: &Document,
    stylist: &Stylist,
    viewport: (f32, f32),
    bg: Rgba,
) -> (latticeui::Frame, Vec<u8>) {
    let frame = latticeui::render(doc, stylist, viewport, &mut FixedAdvance).expect("render");
    let mut canvas = Canvas::new(viewport.0 as usize, viewport.1 as usize, 1.0, bg);
    canvas.draw(&frame.display_list);
    (frame, render_pixels(&canvas))
}

#[test]
fn cascade_layer_statement_named_anonymous_sublayers_and_multi_sheet_order() {
    let css = "
        @layer reset, base, components;
        @layer components {
            div { color: blue; }
        }
        @layer base {
            #hero.card.featured { color: red; }
        }
        @layer {
            .anon { color: green; }
        }
        @layer {
            .anon { color: orange; }
        }
        @layer fw.base, fw.theme;
        @layer fw {
            .sub { color: purple; }
            @layer base {
                #sub.sub { color: red; }
            }
            @layer theme {
                .sub { color: yellow; }
            }
        }
        .unlayered { color: teal; }
        @layer components {
            #unlayered.unlayered { color: red; }
        }
    ";
    let (res, ids, warnings) = style_doc(css, |d| {
        vec![
            d.append(
                d.root(),
                Element::new("div").id("hero").class("card featured"),
            ),
            d.append(d.root(), Element::new("div").class("anon")),
            d.append(d.root(), Element::new("div").id("sub").class("sub")),
            d.append(
                d.root(),
                Element::new("div").id("unlayered").class("unlayered"),
            ),
        ]
    });
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(res.style(ids[0]).map(|s| s.color), Some(rgb("blue")));
    assert_eq!(res.style(ids[1]).map(|s| s.color), Some(rgb("orange")));
    assert_eq!(res.style(ids[2]).map(|s| s.color), Some(rgb("purple")));
    assert_eq!(res.style(ids[3]).map(|s| s.color), Some(rgb("teal")));

    let mut doc = Document::new();
    let box_id = doc.append(doc.root(), Element::new("div").id("x").class("a"));
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(
        "@layer base, theme; @layer { .a { width: 10px } }",
    ));
    stylist.add_stylesheet(Stylesheet::parse(
        "@layer theme { div { color: green } } @layer base { #x.a { color: red } } @layer { .a { width: 20px } }",
    ));
    let multi = stylist.compute(&doc);
    assert_eq!(multi.style(box_id).map(|s| s.color), Some(rgb("green")));
    assert_eq!(
        multi.style(box_id).map(|s| s.layout.size.width),
        Some(Dimension::length(20.0))
    );

    let bad = Stylesheet::parse(
        "@layer; @layer a, b { .x { color: red } } @layer a..b { .x { color: red } } @layer a . b { .x { color: red } } .ok { color: blue }",
    );
    assert_eq!(bad.rules.len(), 1);
    assert!(bad.warnings.len() >= 4, "{:?}", bad.warnings);
}

#[test]
fn cascade_layer_important_reverses_layer_order_and_respects_inline() {
    let css = "
        @layer a, b, fw.sub;
        @layer a {
            .c { color: red !important; background-color: red !important; }
        }
        @layer b {
            #x.c { color: blue !important; background-color: blue !important; }
        }
        #x.c { color: green !important; }
        @layer fw {
            #y { color: blue !important; }
            @layer sub {
                div { color: orange !important; }
            }
        }
    ";
    let (res, ids, warnings) = style_doc(css, |d| {
        vec![
            d.append(
                d.root(),
                Element::new("div")
                    .id("x")
                    .class("c")
                    .style("color: yellow; background-color: purple !important"),
            ),
            d.append(d.root(), Element::new("div").id("y")),
        ]
    });
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(res.style(ids[0]).map(|s| s.color), Some(rgb("red")));
    assert_eq!(
        res.style(ids[0]).map(|s| s.background_color),
        Some(rgb("purple"))
    );
    assert_eq!(res.style(ids[1]).map(|s| s.color), Some(rgb("orange")));
}

#[test]
fn revert_layer_rolls_back_current_layer_for_longhands_shorthands_font_custom_and_ua() {
    let css = "
        @layer a, b, c;
        .parent { color: green; }
        @layer a {
            .target {
                color: red;
                margin: 10px 20px;
                font-size: 20px;
                font-weight: 700;
                --accent: #112233;
            }
        }
        @layer b {
            .target {
                color: blue;
                margin: 30px;
                margin-left: revert-layer;
                font-size: 10px;
                font-size: revert-layer;
                padding-top: 2em;
                font-weight: 400;
                font: revert-layer;
                --accent: #998877;
                --accent: revert-layer;
                background-color: var(--accent);
            }
            #t {
                color: revert-layer;
            }
        }
        @layer c {
            #t {
                color: revert-layer;
            }
        }
        @layer a {
            .ua { display: inline; display: revert-layer; padding: 12px; padding: revert-layer; }
            .only { color: blue; color: revert-layer; }
        }
        @layer a {
            .imp { color: red !important; }
        }
        @layer b {
            .imp { color: blue !important; }
        }
        @layer a {
            #imp { color: revert-layer !important; }
        }
    ";
    let (res, ids, warnings) = style_doc(css, |d| {
        let parent = d.append(d.root(), Element::new("div").class("parent"));
        let target = d.append(parent, Element::new("div").id("t").class("target"));
        let ua = d.append(parent, Element::new("div").class("ua"));
        let only = d.append(parent, Element::new("div").class("only"));
        let imp = d.append(parent, Element::new("div").id("imp").class("imp"));
        vec![target, ua, only, imp]
    });
    assert!(warnings.is_empty(), "{warnings:?}");
    let target = res.style(ids[0]).expect("target");
    assert_eq!(target.color, rgb("red"));
    assert_eq!(target.layout.margin.top, LengthPercentageAuto::length(30.0));
    assert_eq!(
        target.layout.margin.left,
        LengthPercentageAuto::length(20.0)
    );
    assert_eq!(target.font_size, 20.0);
    assert_eq!(target.layout.padding.top, LengthPercentage::length(40.0));
    assert_eq!(target.font_weight, 700.0);
    assert_eq!(target.background_color, rgb("#112233"));

    let ua = res.style(ids[1]).expect("ua");
    assert_eq!(ua.display, BoxDisplay::Block);
    assert_eq!(ua.layout.padding.top, LengthPercentage::length(0.0));

    let only = res.style(ids[2]).expect("only");
    assert_eq!(only.color, rgb("green"));

    let imp = res.style(ids[3]).expect("imp");
    assert_eq!(imp.color, rgb("blue"));
}

#[test]
fn incremental_restyle_matches_full_compute_with_layers_and_revert_layer() {
    let css = "
        @layer base, theme;
        @layer base {
            .item { color: red; padding: 4px; }
            .item[data-mode=\"alt\"] { margin-top: 6px; }
            .item::before { content: \"a\"; color: red; }
        }
        @layer theme {
            .item { color: blue; }
            .item.reset { color: revert-layer; }
            .item:hover { background-color: gray; }
            .item.reset::before { content: \"b\"; color: revert-layer; }
        }
    ";
    let mut doc = Document::new();
    let list = doc.append(doc.root(), Element::new("div"));
    let mut items = Vec::new();
    for _ in 0..8 {
        items.push(doc.append(list, Element::new("div").class("item")));
    }
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(css));

    let prev = stylist.compute(&doc);
    doc.set_classes(items[2], &["item".into(), "reset".into()]);
    doc.set_state(items[2], State::HOVER, true);
    let next = stylist.restyle(&doc, &prev);
    assert!(!next.was_full_cascade());
    same_styles(&next, &stylist.compute(&doc));
    assert_eq!(next.style(items[2]).map(|s| s.color), Some(rgb("red")));
    assert_eq!(
        next.style(items[2]).map(|s| s.background_color),
        Some(rgb("gray"))
    );
    assert!(Rc::ptr_eq(
        &prev.styles[items[5]].as_ref().expect("prev").style,
        &next.styles[items[5]].as_ref().expect("next").style,
    ));

    doc.set_attr(items[3], "data-mode", Some("alt"));
    doc.set_inline_style(items[4], Some("color: revert-layer"));
    let after_attr_inline = stylist.restyle(&doc, &next);
    assert!(!after_attr_inline.was_full_cascade());
    same_styles(&after_attr_inline, &stylist.compute(&doc));
    assert_eq!(
        after_attr_inline
            .style(items[3])
            .map(|s| s.layout.margin.top),
        Some(LengthPercentageAuto::length(6.0))
    );
    assert_eq!(
        after_attr_inline.style(items[4]).map(|s| s.color),
        Some(rgb("blue"))
    );
    assert!(Rc::ptr_eq(
        &next.styles[items[5]].as_ref().expect("prev").style,
        &after_attr_inline.styles[items[5]]
            .as_ref()
            .expect("next")
            .style,
    ));

    let extra = doc.append(list, Element::new("div").class("item reset"));
    let after_add = stylist.restyle(&doc, &after_attr_inline);
    same_styles(&after_add, &stylist.compute(&doc));
    assert_eq!(after_add.style(extra).map(|s| s.color), Some(rgb("red")));
    doc.remove(extra).expect("remove");
    let after_rm = stylist.restyle(&doc, &after_add);
    same_styles(&after_rm, &stylist.compute(&doc));
}

#[test]
fn css_nesting_explicit_implicit_combinators_specificity_and_source_order() {
    let css = "
        .card {
            color: red;
            &:hover { background-color: blue; }
            &.active { border-top-width: 2px; border-top-style: solid; }
            & > .direct { padding-top: 6px; }
            > .rel { padding-left: 8px; }
            .desc { margin-top: 5px; }
            .dark & { color: white; }
            &::before { content: \"*\"; }
            span:hover { color: orange; }
            div& { margin-bottom: 7px; }
        }
        #hero, .panel {
            .title { color: purple; }
        }
        .panel .title.extra { color: gray; }
        .order {
            color: red;
            & { color: blue; }
            color: green;
        }
        .media-order {
            color: red;
            @media (min-width: 100px) {
                color: blue;
            }
            color: green;
        }
        .card2 {
            .sib { color: black; }
            .sib { + .adj { color: cyan; } }
        }
    ";
    let (res, ids, warnings) = style_doc(css, |d| {
        let dark = d.append(d.root(), Element::new("div").class("dark"));
        let card = d.append(dark, Element::new("div").class("card active"));
        d.set_state(card, State::HOVER, true);
        let direct = d.append(card, Element::new("div").class("direct rel"));
        let desc = d.append(direct, Element::new("span").class("desc"));
        d.set_state(desc, State::HOVER, true);

        let panel = d.append(d.root(), Element::new("div").class("panel"));
        let title = d.append(panel, Element::new("div").class("title extra"));

        let order = d.append(d.root(), Element::new("div").class("order"));
        let morder = d.append(d.root(), Element::new("div").class("media-order"));

        let card2 = d.append(d.root(), Element::new("div").class("card2"));
        let _sib = d.append(card2, Element::new("div").class("sib"));
        let adj = d.append(card2, Element::new("div").class("adj"));

        vec![card, direct, desc, title, order, morder, adj]
    });
    assert!(warnings.is_empty(), "{warnings:?}");
    let card = res.style(ids[0]).expect("card");
    assert_eq!(card.color, rgb("white"));
    assert_eq!(card.background_color, rgb("blue"));
    assert_eq!(card.border_widths[0], 2.0);
    assert_eq!(card.layout.margin.bottom, LengthPercentageAuto::length(7.0));
    assert!(res.pseudo_of(ids[0])[0].is_some());

    let direct = res.style(ids[1]).expect("direct");
    assert_eq!(direct.layout.padding.top, LengthPercentage::length(6.0));
    assert_eq!(direct.layout.padding.left, LengthPercentage::length(8.0));

    let desc = res.style(ids[2]).expect("desc");
    assert_eq!(desc.layout.margin.top, LengthPercentageAuto::length(5.0));
    assert_eq!(desc.color, rgb("orange"));

    assert_eq!(res.style(ids[3]).map(|s| s.color), Some(rgb("purple")));
    assert_eq!(res.style(ids[4]).map(|s| s.color), Some(rgb("green")));
    assert_eq!(res.style(ids[5]).map(|s| s.color), Some(rgb("green")));
    assert_eq!(res.style(ids[6]).map(|s| s.color), Some(rgb("cyan")));
}

#[test]
fn nested_media_supports_layer_and_container_inside_style_rules() {
    let css = "
        @layer base, override;
        .shell {
            container-type: inline-size;
            width: 320px;
            .card {
                color: black;
                @supports (display: grid) {
                    display: grid;
                    .inner { padding-top: 4px; }
                }
                @supports (display: table) {
                    color: yellow;
                }
                @layer base {
                    background-color: red;
                }
                @layer override {
                    background-color: green;
                }
                @media (min-width: 100px) {
                    @container (max-width: 360px) {
                        color: blue;
                        .inner { color: purple; }
                    }
                }
            }
        }
    ";
    let mut doc = Document::new();
    let shell = doc.append(doc.root(), Element::new("div").class("shell"));
    let card = doc.append(shell, Element::new("div").class("card"));
    let inner = doc.append(card, Element::new("div").class("inner"));

    let mut stylist = Stylist::new(MediaEnv::default());
    let sheet = Stylesheet::parse(css);
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    stylist.add_stylesheet(sheet);

    let frame = latticeui::render(&doc, &stylist, (800.0, 600.0), &mut FixedAdvance).expect("ok");
    let cs = frame.styles.style(card).expect("card");
    assert_eq!(cs.display, BoxDisplay::Grid);
    assert_eq!(cs.background_color, rgb("green"));
    assert_eq!(cs.color, rgb("blue"));
    let is = frame.styles.style(inner).expect("inner");
    assert_eq!(is.layout.padding.top, LengthPercentage::length(4.0));
    assert_eq!(is.color, rgb("purple"));
}

#[test]
fn hostile_nesting_depth_and_exponential_fanout_are_bounded_without_panic() {
    let mut fanout = String::new();
    for i in 0..24 {
        fanout.push_str(&format!(".a{i}, .b{i} {{ "));
    }
    fanout.push_str("color: red;");
    for _ in 0..24 {
        fanout.push_str(" }");
    }
    fanout.push_str(" .survivor { color: green; }");
    let sheet = Stylesheet::parse(&fanout);
    assert!(
        sheet
            .warnings
            .iter()
            .any(|w| w.contains("complexity limit")),
        "{:?}",
        sheet.warnings
    );
    assert!(sheet.rules.len() <= 20, "rules={}", sheet.rules.len());
    assert!(
        sheet
            .rules
            .last()
            .is_some_and(|r| r.declarations.iter().any(|d| d.name == "color")),
        "survivor rule preserved"
    );

    let mut amp = String::from(".root { ");
    for _ in 0..24 {
        amp.push_str("& + & { ");
    }
    amp.push_str("color: red;");
    for _ in 0..24 {
        amp.push_str(" }");
    }
    amp.push_str(" } .survivor { color: blue; }");
    let amp_sheet = Stylesheet::parse(&amp);
    assert!(
        amp_sheet
            .warnings
            .iter()
            .any(|w| w.contains("complexity limit")),
        "{:?}",
        amp_sheet.warnings
    );

    let deep_style = format!(
        "{} color: red; {} .survivor {{ color: green; }}",
        ".x { ".repeat(100),
        " }".repeat(100)
    );
    let deep_sheet = Stylesheet::parse(&deep_style);
    assert!(
        deep_sheet
            .warnings
            .iter()
            .any(|w| w.contains("maximum depth")),
        "{:?}",
        deep_sheet.warnings
    );

    let deep_at = format!(
        "{} .a {{ color: red }} {} .survivor {{ color: blue }}",
        "@supports (display: block) { ".repeat(120),
        " }".repeat(120)
    );
    let at_sheet = Stylesheet::parse(&deep_at);
    assert!(
        at_sheet
            .warnings
            .iter()
            .any(|w| w.contains("maximum depth")),
        "{:?}",
        at_sheet.warnings
    );

    let deep_not_supports = format!(
        "@supports not {}(display: block){} {{ .a {{ color: red }} }} .ok {{ color: green }}",
        "(".repeat(70),
        ")".repeat(70)
    );
    let dns_sheet = Stylesheet::parse(&deep_not_supports);
    assert_eq!(dns_sheet.rules.len(), 1);
    assert!(
        dns_sheet
            .warnings
            .iter()
            .any(|w| w.contains("maximum depth")),
        "{:?}",
        dns_sheet.warnings
    );

    let deep_supports = format!(
        "@supports {}(display: block){} {{ .a {{ color: red }} }}",
        "(".repeat(70),
        ")".repeat(70)
    );
    let ds_sheet = Stylesheet::parse(&deep_supports);
    assert!(ds_sheet.rules.is_empty());
    assert!(
        ds_sheet
            .warnings
            .iter()
            .any(|w| w.contains("maximum depth")),
        "{:?}",
        ds_sheet.warnings
    );

    let deep_container = format!(
        "@container {}(min-width: 1px){} {{ .a {{ color: red }} }} .ok {{ color: green }}",
        "(".repeat(70),
        ")".repeat(70)
    );
    let dc_sheet = Stylesheet::parse(&deep_container);
    assert_eq!(dc_sheet.rules.len(), 1);
    assert!(
        dc_sheet
            .warnings
            .iter()
            .any(|w| w.contains("maximum depth")),
        "{:?}",
        dc_sheet.warnings
    );
}

#[test]
fn supports_evaluates_real_lattice_properties_booleans_and_malformed_inputs() {
    let css = "
        @supports (display: grid) and (gap: 8px) {
            .a { color: green; }
        }
        @supports (display: table) or (padding-inline: 12px) {
            .b { padding-left: 12px; }
        }
        @supports not (display: table) {
            .c { width: 50px; }
        }
        @supports (inline-size: 100px) and (container-type: inline-size) and (container: card / size) {
            .d { height: 40px; }
        }
        @supports (--custom-token: 1px solid red) and (color: var(--custom-token)) {
            .e { opacity: 0.5; }
        }
        @supports ((display: table) or (color: revert-layer)) and (not (backdrop-filter: blur(8px))) {
            .f { margin-top: 9px; }
        }
        @supports (width: calc(100% - 20px)) {
            .h { padding-right: 7px; }
        }
        @supports (width: calc(1px * 2px)) {
            .a { color: red; }
        }
        @supports (container: initial / inline-size) {
            .a { color: red; }
        }
        @supports (container: card / initial) {
            .a { color: red; }
        }
        @supports (margin: initial 10px) {
            .a { color: red; }
        }
        @supports (grid-row: initial / 2) {
            .a { color: red; }
        }
        @supports (transform: translate3d(0, 0, 0)) {
            .a { color: red; }
        }
        @supports (font-size: bogus) {
            .a { color: red; }
        }
        @supports (color: var(bad-name)) {
            .a { color: red; }
        }
        @supports (display: grid) and (gap: 8px) or (color: red) {
            .a { color: red; }
        }
        @supports (display: grid) and {
            .a { color: red; }
        }
        @supports () {
            .a { color: red; }
        }
        @supports unknown-fn(1) {
            .a { color: red; }
        }
        @media (min-width: 100px) {
            @layer demo {
                @supports (display: flex) {
                    .g { display: flex; }
                }
            }
        }
    ";
    let (res, ids, _) = style_doc(css, |d| {
        vec![
            d.append(d.root(), Element::new("div").class("a")),
            d.append(d.root(), Element::new("div").class("b")),
            d.append(d.root(), Element::new("div").class("c")),
            d.append(d.root(), Element::new("div").class("d")),
            d.append(d.root(), Element::new("div").class("e")),
            d.append(d.root(), Element::new("div").class("f")),
            d.append(d.root(), Element::new("div").class("g")),
            d.append(d.root(), Element::new("div").class("h")),
        ]
    });
    assert_eq!(res.style(ids[0]).map(|s| s.color), Some(rgb("green")));
    assert_eq!(
        res.style(ids[1]).map(|s| s.layout.padding.left),
        Some(LengthPercentage::length(12.0))
    );
    assert_eq!(
        res.style(ids[2]).map(|s| s.layout.size.width),
        Some(Dimension::length(50.0))
    );
    assert_eq!(
        res.style(ids[3]).map(|s| s.layout.size.height),
        Some(Dimension::length(40.0))
    );
    assert_eq!(res.style(ids[4]).map(|s| s.opacity), Some(0.5));
    assert_eq!(
        res.style(ids[5]).map(|s| s.layout.margin.top),
        Some(LengthPercentageAuto::length(9.0))
    );
    assert_eq!(res.style(ids[6]).map(|s| s.display), Some(BoxDisplay::Flex));
    assert_eq!(
        res.style(ids[7]).map(|s| s.layout.padding.right),
        Some(LengthPercentage::length(7.0))
    );
}

#[test]
fn container_properties_and_shorthand_parse_and_validate() {
    let css = "
        .a { container-type: inline-size; container-name: Sidebar MainPanel; }
        .b { container: card layout / size; }
        .c { container-type: size; container: onlyname; }
        .d { container-name: valid; container-name: none extra; container-type: inline-size; container-type: bogus; }
        .e { container-name: keep; container: and / inline-size; }
        .f { container-name: keep; container: card / bogus; }
        .g { container-name: card; container-name: none; }
        .h { container-name: keep; container: initial / inline-size; }
        .i { container-name: keep; container-type: size; container: card / initial; }
    ";
    let (res, ids, warnings) = style_doc(css, |d| {
        vec![
            d.append(d.root(), Element::new("div").class("a")),
            d.append(d.root(), Element::new("div").class("b")),
            d.append(d.root(), Element::new("div").class("c")),
            d.append(d.root(), Element::new("div").class("d")),
            d.append(d.root(), Element::new("div").class("e")),
            d.append(d.root(), Element::new("div").class("f")),
            d.append(d.root(), Element::new("div").class("g")),
            d.append(d.root(), Element::new("div").class("h")),
            d.append(d.root(), Element::new("div").class("i")),
        ]
    });
    assert!(warnings.is_empty(), "{warnings:?}");
    let a = res.style(ids[0]).expect("a");
    assert_eq!(a.container_type, ContainerType::InlineSize);
    assert_eq!(a.container_name, vec!["Sidebar", "MainPanel"]);

    let b = res.style(ids[1]).expect("b");
    assert_eq!(b.container_type, ContainerType::Size);
    assert_eq!(b.container_name, vec!["card", "layout"]);

    let c = res.style(ids[2]).expect("c");
    assert_eq!(c.container_type, ContainerType::Normal);
    assert_eq!(c.container_name, vec!["onlyname"]);

    let d = res.style(ids[3]).expect("d");
    assert_eq!(d.container_name, vec!["valid"]);
    assert_eq!(d.container_type, ContainerType::InlineSize);

    let e = res.style(ids[4]).expect("e");
    assert_eq!(e.container_name, vec!["keep"]);
    assert_eq!(e.container_type, ContainerType::Normal);

    let f = res.style(ids[5]).expect("f");
    assert_eq!(f.container_name, vec!["keep"]);
    assert_eq!(f.container_type, ContainerType::Normal);

    let g = res.style(ids[6]).expect("g");
    assert!(g.container_name.is_empty());

    let h = res.style(ids[7]).expect("h");
    assert_eq!(h.container_name, vec!["keep"]);
    assert_eq!(h.container_type, ContainerType::Normal);

    let i = res.style(ids[8]).expect("i");
    assert_eq!(i.container_name, vec!["keep"]);
    assert_eq!(i.container_type, ContainerType::Size);
}

#[test]
fn container_queries_size_ranges_named_nested_pseudos_and_containment() {
    let css = "
        .outer {
            container: outer / size;
            width: 520px;
            height: 320px;
            padding: 10px;
            box-sizing: border-box;
        }
        .inner {
            container: inner / inline-size;
            width: 300px;
            font-size: 20px;
        }
        .child {
            height: 80px;
            color: black;
        }
        .inner::before {
            content: \"x\";
            color: gray;
        }
        @container (max-width: 350px) {
            .inner { background-color: yellow; }
            .inner::before { color: green; }
            .child { color: blue; }
        }
        @container (200px <= width < 400px) and (min-width: 15em) {
            .child { padding-left: 14px; }
        }
        @container outer (width = 500px) and (height = 300px) {
            .child { margin-top: 9px; }
        }
        @container (height >= 250px) {
            .child { margin-left: 11px; }
        }
        .inline-only {
            container-type: inline-size;
            display: inline-block;
            padding: 5px;
        }
        .wide-kid {
            width: 400px;
            height: 45px;
        }
        @container not (height > 10px) {
            .wide-kid { color: red; }
        }
        @container (width <= 10px) {
            .wide-kid { background-color: cyan; }
        }
        .size-box {
            container-type: size;
            width: 120px;
            padding: 4px;
        }
        .tall-kid {
            height: 200px;
        }
        .flex-host {
            display: flex;
            width: 400px;
        }
        .inline-flex-item {
            display: inline;
            container-type: inline-size;
        }
        .inline-flex-kid {
            width: 250px;
            height: 20px;
            color: black;
        }
        @container (width > 100px) {
            .inline-flex-kid { color: red; }
        }
        @container (width <= 10px) {
            .inline-flex-kid { margin-top: 3px; }
        }
        .flow-host {
            display: block;
            width: 400px;
        }
        .flow-inline {
            display: inline;
            container-type: inline-size;
        }
        .flow-em {
            color: black;
        }
        @container (width > 1px) {
            .flow-em { color: red; }
        }
    ";
    let mut doc = Document::new();
    let outer = doc.append(doc.root(), Element::new("div").class("outer"));
    let inner = doc.append(outer, Element::new("div").class("inner"));
    let child = doc.append(inner, Element::new("div").class("child"));

    let inline_only = doc.append(doc.root(), Element::new("div").class("inline-only"));
    let wide_kid = doc.append(inline_only, Element::new("div").class("wide-kid"));

    let size_box = doc.append(doc.root(), Element::new("div").class("size-box"));
    let _tall_kid = doc.append(size_box, Element::new("div").class("tall-kid"));

    let flex_host = doc.append(doc.root(), Element::new("div").class("flex-host"));
    let inline_flex_item = doc.append(flex_host, Element::new("span").class("inline-flex-item"));
    let inline_flex_kid = doc.append(
        inline_flex_item,
        Element::new("div").class("inline-flex-kid"),
    );

    let flow_host = doc.append(doc.root(), Element::new("div").class("flow-host"));
    let flow_inline = doc.append(flow_host, Element::new("span").class("flow-inline"));
    doc.append_text(flow_inline, "hello ");
    let flow_em = doc.append(flow_inline, Element::new("em").class("flow-em"));
    doc.append_text(flow_em, "world");

    let mut stylist = Stylist::new(MediaEnv::default());
    let sheet = Stylesheet::parse(css);
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    stylist.add_stylesheet(sheet);

    let frame = latticeui::render(&doc, &stylist, (800.0, 600.0), &mut FixedAdvance).expect("ok");

    assert_eq!(
        frame.styles.style(inner).map(|s| s.background_color),
        Some(Rgba::TRANSPARENT)
    );
    let inner_before = frame.styles.pseudo_of(inner)[0].expect("before");
    assert_eq!(
        frame.styles.style(inner_before).map(|s| s.color),
        Some(rgb("green"))
    );

    let cs = frame.styles.style(child).expect("child");
    assert_eq!(cs.color, rgb("blue"));
    assert_eq!(cs.layout.padding.left, LengthPercentage::length(14.0));
    assert_eq!(cs.layout.margin.top, LengthPercentageAuto::length(9.0));
    assert_eq!(cs.layout.margin.left, LengthPercentageAuto::length(11.0));

    let inline_box = frame.layout.get(inline_only).expect("inline-only box");
    assert_eq!(inline_box.border_box.width, 10.0);
    assert_eq!(inline_box.border_box.height, 55.0);
    assert_eq!(
        frame.styles.style(wide_kid).map(|s| s.color),
        Some(Rgba::BLACK)
    );
    assert_eq!(
        frame.styles.style(wide_kid).map(|s| s.background_color),
        Some(rgb("cyan"))
    );

    let size_b = frame.layout.get(size_box).expect("size-box");
    assert_eq!(size_b.border_box.height, 8.0);

    let ifi_box = frame
        .layout
        .get(inline_flex_item)
        .expect("inline-flex-item");
    assert_eq!(ifi_box.border_box.width, 0.0);
    assert_eq!(
        frame.styles.style(inline_flex_kid).map(|s| s.color),
        Some(Rgba::BLACK)
    );
    assert_eq!(
        frame
            .styles
            .style(inline_flex_kid)
            .map(|s| s.layout.margin.top),
        Some(LengthPercentageAuto::length(3.0))
    );
    assert_eq!(
        frame.styles.style(flow_em).map(|s| s.color),
        Some(Rgba::BLACK)
    );
}

#[test]
fn container_queries_view_resize_dynamic_updates_hittest_damage_and_cpu_parity() {
    let css = "
        .row { display: flex; width: 100%; height: 200px; }
        .side { width: 100px; height: 200px; flex: none; background-color: #dddddd; }
        .side.wide { width: 320px; }
        .panel {
            flex: 1;
            min-width: 0;
            height: 200px;
            container: main / inline-size;
            background-color: #ffffff;
        }
        .grid { display: flex; flex-direction: row; gap: 10px; }
        .btn { width: 80px; height: 40px; background-color: #2255aa; }
        .unrelated { width: 40px; height: 40px; background-color: #444444; }
        @container main (max-width: 300px) {
            .grid { flex-direction: column; }
            .btn { width: 120px; background-color: #cc3333; }
        }
        @container alt (min-width: 100px) {
            .btn { background-color: #22aa44; }
        }
        @container (max-width: 10em) {
            .btn { color: #ffaa00; }
        }
    ";
    let mut doc = Document::new();
    let row = doc.append(doc.root(), Element::new("div").class("row"));
    let side = doc.append(row, Element::new("div").class("side"));
    let panel = doc.append(row, Element::new("div").class("panel"));
    let grid = doc.append(panel, Element::new("div").class("grid"));
    let btn1 = doc.append(grid, Element::new("button").class("btn"));
    let label_text = doc.append_text(btn1, "Go");
    let btn2 = doc.append(grid, Element::new("button").class("btn"));
    let unrelated = doc.append(doc.root(), Element::new("div").class("unrelated"));

    let mut stylist = Stylist::new(MediaEnv {
        width: 500.0,
        height: 300.0,
        ..MediaEnv::default()
    });
    let sheet = Stylesheet::parse(css);
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    stylist.add_stylesheet(sheet);

    let mut view = View::new(doc, stylist, FixedAdvance);
    let mut canvas = Canvas::new(500, 300, 1.0, Rgba::WHITE);
    let dmg1 = view.draw(&mut canvas);
    assert!(!dmg1.is_empty());

    let (fresh1, px1) = fresh_pixels(&view.doc, &view.stylist, (500.0, 300.0), Rgba::WHITE);
    assert_eq!(render_pixels(&canvas), px1);
    assert_eq!(
        view.frame()
            .expect("f1")
            .layout
            .get(btn2)
            .map(|b| b.border_box),
        Some(Rect {
            x: 190.0,
            y: 0.0,
            width: 80.0,
            height: 40.0,
        })
    );
    assert_eq!(view.hit_test(200.0, 10.0), Some(btn2));
    assert_eq!(fresh1.display_list.hit_test(200.0, 10.0), Some(btn2));

    let serial_before = view.frame_serial();
    let idle = view.draw(&mut canvas);
    assert!(idle.is_empty());
    assert_eq!(view.frame_serial(), serial_before);

    let unrelated_rc_before = view.frame().expect("f").styles.styles[unrelated]
        .as_ref()
        .expect("u")
        .style
        .clone();
    view.doc.set_classes(side, &["side".into(), "wide".into()]);
    let dmg2 = view.draw(&mut canvas);
    assert!(!dmg2.is_empty());
    let (fresh2, px2) = fresh_pixels(&view.doc, &view.stylist, (500.0, 300.0), Rgba::WHITE);
    assert_eq!(render_pixels(&canvas), px2);
    assert_eq!(
        view.frame()
            .expect("f2")
            .layout
            .get(btn2)
            .map(|b| b.border_box),
        Some(Rect {
            x: 320.0,
            y: 50.0,
            width: 120.0,
            height: 40.0,
        })
    );
    assert_eq!(view.hit_test(350.0, 60.0), Some(btn2));
    assert_eq!(fresh2.display_list.hit_test(350.0, 60.0), Some(btn2));
    let unrelated_rc_after = view.frame().expect("f").styles.styles[unrelated]
        .as_ref()
        .expect("u")
        .style
        .clone();
    assert!(Rc::ptr_eq(&unrelated_rc_before, &unrelated_rc_after));

    view.doc.set_classes(side, &["side".into()]);
    let mut actions = Vec::new();
    view.handle(
        &Event::Resized {
            width: 360.0,
            height: 300.0,
            scale: 1.0,
        },
        &mut actions,
    );
    let mut narrow_canvas = Canvas::new(360, 300, 1.0, Rgba::WHITE);
    let dmg3 = view.draw(&mut narrow_canvas);
    assert!(!dmg3.is_empty());
    let (_, px3) = fresh_pixels(&view.doc, &view.stylist, (360.0, 300.0), Rgba::WHITE);
    assert_eq!(render_pixels(&narrow_canvas), px3);
    assert_eq!(
        view.frame()
            .expect("f3")
            .styles
            .style(btn1)
            .map(|s| s.background_color),
        Some(rgb("#cc3333"))
    );

    view.doc
        .set_inline_style(panel, Some("container-name: alt"));
    let dmg4 = view.draw(&mut narrow_canvas);
    assert!(!dmg4.is_empty());
    let (_, px4) = fresh_pixels(&view.doc, &view.stylist, (360.0, 300.0), Rgba::WHITE);
    assert_eq!(render_pixels(&narrow_canvas), px4);
    assert_eq!(
        view.frame()
            .expect("f4")
            .styles
            .style(btn1)
            .map(|s| s.background_color),
        Some(rgb("#22aa44"))
    );

    view.doc
        .set_inline_style(panel, Some("container-type: normal"));
    let dmg5 = view.draw(&mut narrow_canvas);
    assert!(!dmg5.is_empty());
    let (_, px5) = fresh_pixels(&view.doc, &view.stylist, (360.0, 300.0), Rgba::WHITE);
    assert_eq!(render_pixels(&narrow_canvas), px5);
    assert_eq!(
        view.frame()
            .expect("f5")
            .styles
            .style(btn1)
            .map(|s| s.background_color),
        Some(rgb("#2255aa"))
    );

    view.doc
        .set_inline_style(panel, Some("container-type: inline-size; font-size: 30px"));
    view.doc.set_text(label_text, "Updated");
    let dmg6 = view.draw(&mut narrow_canvas);
    assert!(!dmg6.is_empty());
    let (_, px6) = fresh_pixels(&view.doc, &view.stylist, (360.0, 300.0), Rgba::WHITE);
    assert_eq!(render_pixels(&narrow_canvas), px6);
    assert_eq!(
        view.frame()
            .expect("f6")
            .styles
            .style(btn1)
            .map(|s| s.color),
        Some(rgb("#ffaa00"))
    );
}

#[test]
fn container_pass_cap_terminates_cleanly_and_malformed_modern_css_never_panics() {
    let mut css = String::new();
    let depth = latticeui::MAX_CONTAINER_PASSES + 4;
    for i in 0..depth {
        let initial_w = if i == 0 { 100 } else { 500 };
        css.push_str(&format!(
            ".c{i} {{ container: n{i} / inline-size; width: {initial_w}px; }}\n"
        ));
        if i > 0 {
            let prev = i - 1;
            css.push_str(&format!(
                "@container n{prev} (max-width: 200px) {{ .c{i} {{ width: 100px; }} }}\n"
            ));
        }
    }
    let mut doc = Document::new();
    let mut parent = doc.root();
    for i in 0..depth {
        parent = doc.append(parent, Element::new("div").class(&format!("c{i}")));
    }
    let mut stylist = Stylist::new(MediaEnv::default());
    let sheet = Stylesheet::parse(&css);
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    stylist.add_stylesheet(sheet);
    let frame = latticeui::render(&doc, &stylist, (800.0, 600.0), &mut FixedAdvance).expect("ok");
    assert!(
        frame.warnings.iter().any(|w| w.contains("exceeded")),
        "{:?}",
        frame.warnings
    );

    let malformed = [
        "@layer; @layer { .a { color: red } } @layer a..b { }",
        "@supports (display: grid) and (gap: 1px) or (color: red) { .a { color: red } }",
        "@supports not { .a { color: red } } @supports (()) { .a { color: red } }",
        "@container none (width > 100px) { .a { color: red } }",
        "@container (100px < width > 200px) { .a { color: red } }",
        "@container (width < = 100px) { .a { color: red } }",
        "@container name (width > 10px) and (height < 20px) or (width > 5px) { .a { color: red } }",
        ".a { & { && { > { + { ~ { color: red } } } } } }",
        ".a { div:unknown { color: red } color: blue; }",
        ".a { container: / inline-size; container-name: and not or; }",
    ];
    for seed in malformed {
        for cut in (0..seed.len()).filter(|i| seed.is_char_boundary(*i)) {
            let s = Stylesheet::parse(&seed[..cut]);
            let mut st = Stylist::new(MediaEnv::default());
            st.add_stylesheet(s);
            let _ = latticeui::render(&doc, &st, (320.0, 200.0), &mut FixedAdvance);
        }
    }
}
