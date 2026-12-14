use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element};
use latticeui::layout::FixedAdvance;
use latticeui::style::cascade::Stylist;

fn render(css: &str) {
    let mut doc = Document::new();
    let a = doc.append(
        doc.root(),
        Element::new("div").class("a b").id("x").attr("data-k", "v"),
    );
    doc.append(a, Element::new("span").class("c"));
    doc.append_text(a, "text");
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(css));
    if let Ok(frame) = latticeui::render(&doc, &stylist, (320.0, 200.0), &mut FixedAdvance) {
        let mut canvas =
            latticeui::raster::Canvas::new(64, 48, 1.5, latticeui::style::value::Rgba::WHITE);
        canvas.draw(&frame.display_list);
    }
}

#[test]
fn deeply_nested_blocks_do_not_overflow_the_stack() {
    let depth = 100_000;
    let parens = format!(
        ".a {{ width: {}1px{} }}",
        "calc(".repeat(depth),
        ")".repeat(depth)
    );
    render(&parens);
    let brackets = "[".repeat(depth).to_string();
    render(&brackets);
    let nots = format!(
        "{} {{ color: red }}",
        ".a:not(".repeat(5_000) + &")".repeat(5_000)
    );
    render(&nots);
    let media = format!(
        "{} .a {{ color: red }} {}",
        "@media (min-width: 1px) {".repeat(5_000),
        "}".repeat(5_000)
    );
    render(&media);
    let vars = (0..2_000)
        .map(|i| format!("--v{i}: var(--v{});", i + 1))
        .collect::<String>();
    render(&format!(":root {{ {vars} }} .a {{ width: var(--v0) }}"));
}

#[test]
fn malformed_input_never_panics() {
    let seeds = [
        ".a { color: #12; width: 1e40px; margin: -1e40px; grid-template-columns: repeat(99999, 1px) }",
        ".a { grid-template-areas: \"a\" \"b\" \"a\"; grid-area: a / b / c / d / e }",
        ".a { border-radius: 1e30px; box-shadow: 1e30px 1e30px 1e30px red; opacity: nan }",
        ".a { flex: 1 1 1 1; font: 12px/; font: ; background: linear-gradient(to, red); }",
        ".a { color: color-mix(in srgb, red 200%, blue -50%); color: rgb(1 2 3 / ); color: hsl(1e30 1% 1%) }",
        ":nth-child(99999999999n+1) {} :nth-child(-n-) {} :not() {} [a=] {} [ {} ] {} } {",
        "@media (min-width: ) and and {} @keyframes {} @keyframes x { 150% { a: b } } @font-face",
        ".a { width: calc(1px / 0); height: calc(1px * 1e38 * 1e38); padding: clamp(1px, 2px) }",
        "\u{0}\u{fffd}.\u{202e}a{color:red}",
        ":nth-child(-n-2147483647) { color: red } :nth-last-of-type(-2147483648n+2147483647) {}",
        ".a { width: 4px; height: 20px; border: 1px solid red; border-radius: 3.7px; box-shadow: 0 0 2px red }",
        ".a { grid-row: span 0 / span 0; grid-column: -99999 / 99999; order: 2147483647; z-index: -2147483648 }",
    ];
    for s in seeds {
        render(s);
        for cut in (0..s.len()).filter(|i| s.is_char_boundary(*i)) {
            render(&s[..cut]);
        }
    }
}

#[test]
fn huge_template_areas_are_rejected_without_panic() {
    let row = format!("\"{}\"", vec!["a"; 70_000].join(" "));
    render(&format!(
        ".a {{ display: grid; grid-template-areas: {row} }}"
    ));
}

#[test]
fn token_nesting_is_capped_by_the_tokenizer() {
    use latticeui::css::token::{Tok, parse_str};
    fn depth(t: &[Tok]) -> usize {
        t.iter()
            .map(|x| match x {
                Tok::Func(_, i) | Tok::Paren(i) | Tok::Square(i) => 1 + depth(i),
                _ => 0,
            })
            .max()
            .unwrap_or(0)
    }
    let shallow = format!("{}1px{}", "calc(".repeat(10), ")".repeat(10));
    assert_eq!(depth(&parse_str(&shallow)), 10);
    let deep = format!("{}1px{}", "calc(".repeat(1_000), ")".repeat(1_000));
    assert!(depth(&parse_str(&deep)) <= 76);
}

#[test]
fn many_distinct_template_areas_finish_quickly() {
    let rows = (0..64)
        .map(|r| {
            format!(
                "\"{}\"",
                (0..64)
                    .map(|c| format!("a{r}x{c}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        })
        .collect::<Vec<_>>()
        .join(" ");
    let start = std::time::Instant::now();
    render(&format!(
        ".a {{ display: grid; grid-template-areas: {rows} }}"
    ));
    assert!(start.elapsed().as_secs() < 5);
}

#[test]
fn a_very_deep_document_does_not_overflow_the_stack() {
    let mut doc = Document::new();
    let mut parent = doc.root();
    for _ in 0..20_000 {
        parent = doc.append(parent, Element::new("div").class("a"));
    }
    doc.append_text(parent, "leaf");
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(
        ".a { padding-left: calc(1% + 1px); position: relative; background: red; opacity: 0.9 }",
    ));
    let frame =
        latticeui::render(&doc, &stylist, (320.0, 200.0), &mut FixedAdvance).expect("render");
    assert!(frame.layout.get(parent).is_none());
    assert!(
        frame.warnings.iter().any(|w| w.contains("deeper than 128")),
        "{:?}",
        frame.warnings
    );
    let mut ok = Document::new();
    let mut shallow = ok.root();
    for _ in 0..latticeui::layout::MAX_BOX_DEPTH {
        shallow = ok.append(shallow, Element::new("div").class("a"));
    }
    let frame =
        latticeui::render(&ok, &stylist, (320.0, 200.0), &mut FixedAdvance).expect("render");
    assert!(frame.layout.get(shallow).is_some());
    assert!(frame.warnings.iter().all(|w| !w.contains("deeper")));
}

#[test]
fn huge_and_infinite_values_stay_finite() {
    let css = ".a { font-size: 1e38px; line-height: 1e38; flex-grow: 1e38; letter-spacing: 1e38px }
        .b { font-size: 1e38em; line-height: calc(1e38 * 1e38); width: calc(1px * 1e38 * 1e38) }
        .c { font: calc(3e38px * 10)/1 serif; padding: 1e39px; margin: -1e39px; gap: 1e38px }
        .d { font-size: calc(1px * 1e38 * 1e38); border: 1e38px solid red; outline: 1e38px solid red }";
    let mut doc = Document::new();
    let a = doc.append(doc.root(), Element::new("div").class("a"));
    let b = doc.append(a, Element::new("div").class("b"));
    let c = doc.append(b, Element::new("div").class("c"));
    let d = doc.append(c, Element::new("div").class("d"));
    doc.append_text(d, "text");
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(css));
    let frame =
        latticeui::render(&doc, &stylist, (320.0, 200.0), &mut FixedAdvance).expect("render");
    for node in [a, b, c, d] {
        let s = frame.styles.style(node).expect("style");
        assert!(
            s.font_size.is_finite() && s.line_height_px().is_finite(),
            "{node}"
        );
        let r = frame.layout.get(node).expect("box").border_box;
        assert!(
            [r.x, r.y, r.width, r.height].iter().all(|v| v.is_finite()),
            "{node} {r:?}"
        );
    }
    let mut canvas =
        latticeui::raster::Canvas::new(32, 32, 1.0, latticeui::style::value::Rgba::WHITE);
    canvas.draw(&frame.display_list);
}

#[test]
fn no_property_value_makes_layout_or_paint_non_finite() {
    let props = [
        "width",
        "height",
        "min-width",
        "min-height",
        "max-width",
        "max-height",
        "top",
        "left",
        "right",
        "bottom",
        "margin-left",
        "margin-top",
        "padding-left",
        "padding-top",
        "gap",
        "flex-basis",
        "flex-grow",
        "flex-shrink",
        "font-size",
        "line-height",
        "letter-spacing",
        "border-top-width",
        "border-top-left-radius",
        "outline-width",
        "outline-offset",
        "opacity",
        "aspect-ratio",
        "z-index",
        "order",
        "font-weight",
    ];
    let values = [
        "1e38px",
        "-1e38px",
        "1e38%",
        "-1e38%",
        "1e39",
        "1e38",
        "1e38em",
        "1e38rem",
        "calc(1e30 * 1e30)",
        "calc(1e30 * 1e30 - 1e30 * 1e30)",
        "calc(1e38%)",
        "calc(100% + 1e7px * 3e31)",
        "calc(1px * 1e38 * 1e38)",
        "1e-38 / 1e38",
        "1e38 / 1e-38",
        "min(1e38%, 1e38px)",
        "clamp(-1e38px, 1e38%, 1e38px)",
        "calc(100% + 2px)",
    ];
    let mut doc = Document::new();
    let outer = doc.append(doc.root(), Element::new("div").class("p"));
    let a = doc.append(outer, Element::new("div").class("a"));
    let b = doc.append(outer, Element::new("div").class("a"));
    let inner = doc.append(a, Element::new("div").class("a"));
    doc.append_text(inner, "some text");
    doc.append_text(b, "more");
    for prop in props {
        for value in values {
            for container in [
                "display: flex",
                "display: grid; grid-template-columns: 1fr auto",
                "display: block; position: relative",
            ] {
                let css = format!(
                    ".p {{ {container}; font-size: 1e7px }} .a {{ position: relative; border: 1px solid red; border-radius: 4px; box-shadow: 0 0 4px red; {prop}: {value} }}"
                );
                let mut stylist = Stylist::new(MediaEnv::default());
                stylist.add_stylesheet(Stylesheet::parse(&css));
                let frame = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    latticeui::render(&doc, &stylist, (320.0, 200.0), &mut FixedAdvance)
                }))
                .unwrap_or_else(|_| panic!("{prop}: {value} in {container} panicked"))
                .expect("render");
                for node in [outer, a, b, inner] {
                    let s = frame.styles.style(node).expect("style");
                    assert!(
                        s.font_size.is_finite()
                            && s.line_height_px().is_finite()
                            && !s.opacity.is_nan(),
                        "{prop}: {value} in {container}"
                    );
                    if let Some(l) = frame.layout.get(node) {
                        let r = l.border_box;
                        assert!(
                            [r.x, r.y, r.width, r.height].iter().all(|v| v.is_finite()),
                            "{prop}: {value} in {container} gives {r:?}"
                        );
                    }
                }
                let text = format!("{:?}", frame.display_list.items);
                assert!(
                    !text.contains("inf") && !text.contains("NaN"),
                    "{prop}: {value} in {container}"
                );
            }
        }
    }
}

fn lay_out(
    css: &str,
    build: impl FnOnce(&mut Document) -> Vec<latticeui::dom::NodeId>,
) -> Vec<[f32; 4]> {
    let mut doc = Document::new();
    let ids = build(&mut doc);
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(css));
    let frame =
        latticeui::render(&doc, &stylist, (800.0, 600.0), &mut FixedAdvance).expect("render");
    let text = format!("{:?}", frame.display_list.items);
    assert!(!text.contains("inf") && !text.contains("NaN"), "{css}");
    ids.iter()
        .map(|id| {
            let r = frame.layout.get(*id).expect("layout").border_box;
            [r.x, r.y, r.width, r.height]
        })
        .collect()
}

#[test]
fn unset_max_sizes_stay_indefinite() {
    let css = ".w { display: flex } .side { width: 200px; flex-shrink: 0 } .main { flex: 1 }
        .cards { display: grid; grid-template-columns: repeat(auto-fill, minmax(200px, 1fr)); gap: 16px }
        .c { height: 10px }
        .rows { display: grid; grid-template-rows: repeat(auto-fill, 50px); min-height: 120px }
        .sq { aspect-ratio: 1; max-height: 100px }";
    let r = lay_out(css, |d| {
        let w = d.append(d.root(), Element::new("div").class("w"));
        d.append(w, Element::new("div").class("side"));
        let main = d.append(w, Element::new("div").class("main"));
        let cards = d.append(main, Element::new("div").class("cards"));
        let first = d.append(cards, Element::new("div").class("c"));
        for _ in 0..4 {
            d.append(cards, Element::new("div").class("c"));
        }
        let rows = d.append(d.root(), Element::new("div").class("rows"));
        let sq = d.append(d.root(), Element::new("div").class("sq"));
        vec![main, first, rows, sq]
    });
    assert_eq!(r[0][2], 600.0);
    assert_eq!(r[1][2], 292.0);
    assert!((120.0..=150.0).contains(&r[2][3]), "{:?}", r[2]);
    assert_eq!((r[3][2], r[3][3]), (100.0, 100.0));
}

#[test]
fn percentages_cannot_compound_through_nested_boxes() {
    for decl in [
        "position: absolute; padding-left: 1000000%",
        "position: absolute; padding-left: calc(1000000%)",
        "position: absolute; margin-left: 1000000%",
        "position: absolute; left: 1000000%; width: 1000000%",
        "position: relative; width: 1000000%; padding-top: 1000000%",
        "display: flex; flex-basis: 1000000%; gap: 1000000%",
        "display: grid; grid-template-columns: 1000000% 1000000%; gap: 1000000%",
    ] {
        let css = format!(".a {{ {decl} }}");
        let r = lay_out(&css, |d| {
            let mut parent = d.root();
            let mut ids = Vec::new();
            for _ in 0..12 {
                parent = d.append(parent, Element::new("div").class("a"));
                d.append_text(parent, "x");
                ids.push(parent);
            }
            ids
        });
        for rect in r {
            assert!(rect.iter().all(|v| v.is_finite()), "{decl} gives {rect:?}");
        }
    }
}

#[test]
fn huge_angles_give_finite_colours_and_gradients() {
    for decl in [
        "background-color: hsl(1e39deg 50% 50%)",
        "background-color: hsl(1e38turn 50% 50%)",
        "color: hsl(1e39 50% 50%)",
        "background-image: linear-gradient(1e39deg, red, blue)",
        "background-image: linear-gradient(1e38turn, red, blue)",
        "background-image: linear-gradient(calc(1e30deg * 1e30), red, blue)",
    ] {
        let css = format!(".a {{ width: 10px; height: 10px; {decl} }}");
        lay_out(&css, |d| {
            let a = d.append(d.root(), Element::new("div").class("a"));
            d.append_text(a, "x");
            vec![a]
        });
    }
}

#[test]
fn chained_custom_properties_with_deep_math_stay_fast_and_shallow() {
    let depth = 70;
    let mut css = String::from(":root {");
    for i in 0..32 {
        let next = if i == 31 {
            "1px".to_string()
        } else {
            format!("var(--v{})", i + 1)
        };
        css.push_str(&format!(
            " --v{i}: {}{next}{};",
            "min(1%, ".repeat(depth),
            ")".repeat(depth)
        ));
    }
    css.push_str(&format!(
        " }} .a {{ width: 9px; width: var(--v0) }} .b {{ width: {}5px{} }}",
        "min(100px, ".repeat(depth),
        ")".repeat(depth)
    ));
    let start = std::time::Instant::now();
    let r = lay_out(&css, |d| {
        let a = d.append(d.root(), Element::new("div").class("a"));
        let b = d.append(d.root(), Element::new("div").class("b"));
        vec![a, b]
    });
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
    assert_eq!(r[0][2], 800.0);
    assert_eq!(r[1][2], 5.0);
}

#[test]
fn hostile_modern_css_nesting_and_conditions_stay_bounded() {
    let mut nested = String::new();
    for i in 0..30 {
        nested.push_str(&format!(".a{i}, .b{i} {{ "));
    }
    nested.push_str("color: red;");
    for _ in 0..30 {
        nested.push_str(" }");
    }
    render(&nested);

    let deep_supports = format!(
        "@supports {}(display: block){} {{ .a {{ color: red }} }}",
        "(".repeat(200),
        ")".repeat(200)
    );
    render(&deep_supports);

    let deep_container = format!(
        "@container {}(min-width: 1px){} {{ .a {{ color: red }} }}",
        "(".repeat(200),
        ")".repeat(200)
    );
    render(&deep_container);

    let deep_layers = format!(
        "{} .a {{ color: red }} {}",
        "@layer a { ".repeat(200),
        " }".repeat(200)
    );
    render(&deep_layers);
}
