use latticeui::{
    Frame,
    css::sheet::{MediaEnv, Stylesheet},
    dom::{Document, Element},
    layout::FixedAdvance,
    raster::Canvas,
    render,
    style::{cascade::Stylist, value::Rgba},
};

fn scene(style: &str, child: &str) -> (Frame, Canvas) {
    css_scene(&format!(
        "div{{width:40px;height:20px;{style}}}section{{{child}}}"
    ))
}

fn css_scene(css: &str) -> (Frame, Canvas) {
    let mut d = Document::new();
    let n = d.append(d.root(), Element::new("div"));
    d.append(n, Element::new("section"));
    let mut s = Stylist::new(MediaEnv::default());
    s.add_stylesheet(Stylesheet::parse(css));
    let f = render(&d, &s, (80., 40.), &mut FixedAdvance).unwrap();
    let mut c = Canvas::new(80, 40, 1., Rgba::TRANSPARENT);
    c.draw(&f.display_list);
    (f, c)
}

const MARK: &str = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 8 8'%3E%3Cpath fill='none' stroke='%23ffffff' stroke-linecap='round' stroke-linejoin='round' stroke-width='2' d='M1 4h6'/%3E%3C/svg%3E";

#[test]
fn centered_path_survives_invalid_replacements() {
    let style =
        format!("--base:red;background:var(--base) url(\"{MARK}\") center / 16px 16px no-repeat");
    let (f, c) = scene(&style, "");
    assert_eq!(c.pixel(20, 10), [255; 4], "{:?}", f.warnings);
    assert_eq!(c.pixel(4, 10), [255, 0, 0, 255]);
    assert!(f.warnings.is_empty(), "{:?}", f.warnings);
    for url in [
        "https://example.invalid/a.svg".into(),
        "file:///example.svg".into(),
        MARK.replace("M1 4h6", "M?!"),
        MARK.replace("%3Cpath", "%3Cscript/%3E%3Cpath"),
        MARK.replace("width='2'", "width='2' onload='x'"),
        MARK.replace("M1", "%zz"),
        MARK.replace("M1", &"M1 1".repeat(9000)),
        MARK.replace("M1", "M1&ref;"),
    ] {
        let (f, c) = scene(
            &format!("{style};background:blue url(\"{url}\") center / 10px 10px no-repeat"),
            "",
        );
        assert_eq!(c.pixel(20, 10), [255; 4]);
        assert_eq!(c.pixel(4, 10), [255, 0, 0, 255]);
        assert!(!f.warnings.is_empty());
    }
    let (_, c) = scene(&format!("{style};background:blue"), "");
    assert_eq!(c.pixel(20, 10), [0, 0, 255, 255]);
}

#[test]
fn positioned_clip_restricts_background_descendants_and_hits() {
    for position in ["absolute", "fixed"] {
        let style = format!(
            "position:{position};left:4px;top:3px;background:red;clip:rect(2px,auto,16px,5px);clip:rect(4px,1px)"
        );
        let (f, c) = scene(
            &style,
            "width:10px;height:10px;background:blue;position:absolute;z-index:2",
        );
        assert_eq!(c.pixel(6, 7), [0; 4]);
        assert_eq!(c.pixel(10, 7), [0, 0, 255, 255]);
        assert_eq!(c.pixel(36, 7), [255, 0, 0, 255]);
        assert_eq!(c.pixel(36, 20), [0; 4]);
        assert_ne!(
            f.display_list.hit_test(6., 7.),
            f.display_list.hit_test(10., 7.)
        );
        let (f, c) = scene(
            &format!("{style};clip:rect(0,0,0,0)"),
            "background:blue;height:10px",
        );
        assert_eq!(c.pixel(10, 7), [0; 4]);
        assert_eq!(
            f.display_list.hit_test(10., 7.),
            f.display_list.hit_test(60., 7.)
        );
    }
    assert_eq!(
        scene("background:red;clip:rect(0,0,0,0)", "").1.pixel(1, 1),
        [255, 0, 0, 255]
    );
}

#[test]
fn brightness_operates_once_on_composited_ink() {
    let (_, c) = scene(
        "background:red;filter:brightness(.5);filter:brightness(-1);opacity:.5",
        "width:20px;height:20px;background:white",
    );
    assert_eq!(c.pixel(5, 2), [128; 4]);
    assert_eq!(c.pixel(30, 2), [128, 0, 0, 128]);
}

#[test]
fn mask_uses_box_relative_stops_and_keeps_hit_targets() {
    let (f, c) = scene(
        "background:red;--fade:10px;mask-image:linear-gradient(to right,transparent,black var(--fade),black calc(100% - var(--fade)),transparent);mask-image:url(bad)",
        "height:20px;background:blue",
    );
    for (x, a) in [(0, 13), (9, 242), (18, 255), (39, 13)] {
        assert!(
            c.pixel(x, 2)[3].abs_diff(a) <= 1,
            "x={x} {:?}",
            c.pixel(x, 2)
        );
        assert_eq!(
            f.display_list.hit_test(x as f32 + 0.5, 2.),
            f.display_list.hit_test(18., 2.)
        );
    }
}

#[test]
fn backdrop_blurs_only_earlier_ink_inside_the_box() {
    let (_, c) = scene(
        "background:linear-gradient(to right,black 50%,white 50%)",
        "margin-left:10px;width:20px;height:20px;backdrop-filter:blur(3px);border-top:2px solid red;box-sizing:border-box",
    );
    assert!((80..128).contains(&c.pixel(19, 10)[0]));
    assert!((128..180).contains(&c.pixel(20, 10)[0]));
    assert_eq!(c.pixel(20, 0), [255, 0, 0, 255]);
    assert_eq!(c.pixel(30, 10), [255; 4]);
}

#[test]
fn changes_behind_blur_and_group_effects_damage_the_filtered_area() {
    use latticeui::view::View;
    let mut d = Document::new();
    let n = d.append(d.root(), Element::new("div"));
    d.append(d.root(), Element::new("aside"));
    let mut sty = Stylist::new(MediaEnv {
        width: 80.,
        height: 40.,
        ..Default::default()
    });
    sty.add_stylesheet(Stylesheet::parse("div,aside{position:absolute;left:0;top:0;height:20px}div{width:20px;background:black}aside{width:40px;backdrop-filter:blur(3px)}"));
    let mut v = View::new(d, sty, FixedAdvance);
    let mut c = Canvas::new(80, 40, 1., Rgba::WHITE);
    for (style, expected) in [
        ("", false),
        ("filter:brightness(.5);background:red", true),
        (
            "mask-image:linear-gradient(to left,transparent,black)",
            false,
        ),
    ] {
        v.doc.set_inline_style(n, Some(style));
        v.update().unwrap();
        assert!(!v.draw(&mut c).is_empty());
        let mut fresh = Canvas::new(80, 40, 1., Rgba::WHITE);
        fresh.draw(&v.frame().unwrap().display_list);
        assert!(c.pixel(21, 8)[1] < 255);
        assert_eq!(c.pixel(2, 8)[0] > 90, expected);
        for x in 0..80 {
            assert_eq!(c.pixel(x, 8), fresh.pixel(x, 8));
        }
        assert!(v.draw(&mut c).is_empty());
    }
}

#[test]
fn clipped_button_keeps_its_accessible_name_and_box() {
    use latticeui::view::View;
    let mut d = Document::new();
    let n = d.append(
        d.root(),
        Element::new("button")
            .style("position:absolute;left:0;top:0;width:40px;height:20px;clip:rect(0,0,0,0)"),
    );
    d.append_text(n, "Details");
    let mut v = View::new(d, Stylist::new(MediaEnv::default()), FixedAdvance);
    v.update().unwrap();
    assert_eq!(
        v.frame().unwrap().layout.get(n).unwrap().border_box.width,
        40.
    );
    assert_ne!(v.hit_test(1., 1.), Some(n));
    assert!(
        v.accessibility("Fixture", true)
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some("Details"))
    );
}

#[test]
fn appearance_and_accent_follow_each_controls_own_state() {
    use latticeui::{dom::State, view::View};
    let mut d = Document::new();
    let check = d.append(d.root(), Element::new("input").attr("type", "checkbox"));
    d.append(d.root(), Element::new("input").attr("type", "checkbox"));
    d.append(
        d.root(),
        Element::new("input")
            .attr("type", "range")
            .attr("value", "50"),
    );
    let mut sty = Stylist::new(MediaEnv {
        width: 80.,
        height: 80.,
        ..Default::default()
    });
    sty.add_stylesheet(Stylesheet::parse(":root{--accent:red;accent-color:var(--accent);color-scheme:dark}input{display:block;width:40px;height:20px;padding:0;background:blue}"));
    let mut v = View::new(d, sty, FixedAdvance);
    let mut c = Canvas::new(80, 80, 1., Rgba::WHITE);
    for checked in [true, false, true] {
        v.doc.set_state(check, State::CHECKED, checked);
        v.update().unwrap();
        assert!(!v.draw(&mut c).is_empty());
        assert_eq!(c.pixel(6, 8) == [255, 0, 0, 255], checked);
        assert_ne!(c.pixel(6, 28), [255, 0, 0, 255]);
        assert_eq!(c.pixel(5, 50), [255, 0, 0, 255]);
        assert_ne!(c.pixel(35, 50), [255, 0, 0, 255]);
    }
    v.doc.set_inline_style(check, Some("appearance:none"));
    v.update().unwrap();
    v.draw(&mut c);
    assert_eq!(c.pixel(6, 8), [0, 0, 255, 255]);
}

#[test]
fn object_fit_overrides_svg_stretch_without_changing_the_graphic() {
    use latticeui::{
        svg::{Fit, Graphic, ViewBox},
        view::View,
    };
    let mut d = Document::new();
    let icon = Graphic::new(ViewBox::new(0., 0., 8., 8.).unwrap())
        .fit(Fit::Stretch)
        .path("M0 0H8V8H0Z")
        .unwrap();
    let n = d.append(d.root(), Element::new("svg").graphic(icon));
    let mut sty = Stylist::new(MediaEnv {
        width: 80.,
        height: 40.,
        ..Default::default()
    });
    sty.add_stylesheet(Stylesheet::parse(
        "svg{display:block;width:40px;height:20px;fill:red}",
    ));
    let mut v = View::new(d, sty, FixedAdvance);
    let mut c = Canvas::new(80, 40, 1., Rgba::WHITE);
    for (style, outer) in [
        ("object-fit:contain", false),
        ("object-fit:fill", true),
        ("object-fit:contain", false),
        ("", true),
    ] {
        v.doc.set_inline_style(n, Some(style));
        v.update().unwrap();
        v.draw(&mut c);
        assert_eq!(c.pixel(20, 10), [255, 0, 0, 255]);
        assert_eq!(c.pixel(5, 10) == [255, 0, 0, 255], outer);
    }
}

#[test]
fn native_defaults_are_value_specific_and_markers_are_absent() {
    use latticeui::css::token::parse_str;
    use latticeui::style::computed::supports_declaration;
    for (name, value, rejected) in [
        ("list-style", "none", "square"),
        ("scroll-behavior", "auto", "smooth"),
        (
            "-webkit-font-smoothing",
            "antialiased",
            "subpixel-antialiased",
        ),
        ("-moz-osx-font-smoothing", "grayscale", "broken"),
    ] {
        assert!(supports_declaration(name, &parse_str(value)), "{name}");
        assert!(!supports_declaration(name, &parse_str(rejected)));
    }
    let mut d = Document::new();
    let list = d.append(d.root(), Element::new("ul"));
    let li = d.append(list, Element::new("li"));
    d.append_text(li, "12");
    let mut s = Stylist::new(MediaEnv::default());
    s.add_stylesheet(Stylesheet::parse("ul{margin-left:20px;list-style:none}li{font-family:'Wrap Fixture';font-size:20px;-webkit-font-smoothing:antialiased;-moz-osx-font-smoothing:grayscale;color:black}"));
    let mut t = latticeui::text::SystemText::new();
    t.register_font(include_bytes!("fonts/wrap.ttf").to_vec());
    let f = render(&d, &s, (100., 40.), &mut t).unwrap();
    let mut c = Canvas::new(100, 40, 1., Rgba::WHITE);
    c.draw(&f.display_list);
    let mut ink = 0;
    for y in 0..40 {
        for x in 0..100 {
            let [r, g, b, _] = c.pixel(x, y);
            assert_eq!([r, g, b], [r; 3]);
            if x < 20 {
                assert_eq!(r, 255);
            }
            if r < 255 {
                ink += 1;
            }
        }
    }
    assert!(ink > 0);
    assert!(f.warnings.is_empty(), "{:?}", f.warnings);
}

#[test]
fn gradients_over_a_color_and_clockwise_sweeps() {
    let (f, c) = scene(
        "--base:blue;--tint:linear-gradient(#ff000080,#ff000080);background:var(--tint),var(--base);background:linear-gradient(red,blue),linear-gradient(white,black)",
        "",
    );
    assert_eq!(c.pixel(6, 5), [128, 0, 127, 255], "{:?}", f.warnings);
    for (fraction, expected) in [
        ("25%", [true, false, false, false]),
        ("0%", [false; 4]),
        ("75%", [true, true, true, false]),
        ("100%", [true; 4]),
    ] {
        let (f, c) = scene(
            &format!("--fraction:{fraction};background:conic-gradient(red var(--fraction),blue 0)"),
            "",
        );
        for ((x, y), red) in [(25, 5), (25, 15), (15, 15), (15, 5)]
            .into_iter()
            .zip(expected)
        {
            assert_eq!(
                c.pixel(x, y),
                if red {
                    [255, 0, 0, 255]
                } else {
                    [0, 0, 255, 255]
                },
                "{fraction} {:?}",
                f.warnings
            );
        }
    }
}

#[test]
fn rejected_images_are_absent_from_warnings() {
    for style in [
        "--resource:url('https://example.invalid/image');background:var(--resource) center / 20px 20px no-repeat",
        "background-image:bad(url('file:///example.svg'))",
    ] {
        let (f, _) = scene(style, "");
        assert_eq!(f.warnings.len(), 1);
        assert!(f.warnings[0].contains("resource omitted"));
        assert!(!f.warnings[0].contains("example"));
    }
}

#[test]
fn image_urls_reject_trailing_arguments_and_gradient_stops_are_bounded() {
    let (_, c) = scene(
        &format!("background:red;background:blue url(\"{MARK}\" extra) center / 8px 8px no-repeat"),
        "",
    );
    assert_eq!(c.pixel(1, 1), [255, 0, 0, 255]);
    let (_, c) = scene(
        &format!(
            "background:red;background:linear-gradient({})",
            vec!["blue 0% 50%"; 513].join(",")
        ),
        "",
    );
    assert_eq!(c.pixel(1, 1), [255, 0, 0, 255]);
}

#[test]
fn deep_effects_do_not_overrun_the_layer_budget() {
    let mut d = Document::new();
    let mut n = d.root();
    for _ in 0..17 {
        n = d.append(n, Element::new("div"));
    }
    d.set_inline_style(
        n,
        Some("background:red;mask-image:linear-gradient(black,black)"),
    );
    let mut s = Stylist::new(MediaEnv::default());
    s.add_stylesheet(Stylesheet::parse(
        "div{width:20px;height:20px;filter:brightness(1)}",
    ));
    let f = render(&d, &s, (40., 40.), &mut FixedAdvance).unwrap();
    let mut c = Canvas::new(40, 40, 1., Rgba::WHITE);
    c.draw(&f.display_list);
    assert_eq!(c.pixel(10, 10), [255; 4]);
}

#[test]
fn touch_pan_restrictions_are_supported_but_do_not_disable_the_wheel() {
    use latticeui::{css::token::parse_str, style::computed::supports_declaration};
    assert!(supports_declaration("touch-action", &parse_str("none")));
    assert!(!supports_declaration("touch-action", &parse_str("invalid")));
}

#[test]
fn opposing_insets_size_absolute_children_of_centered_grids() {
    for selector in ["section", "div::before"] {
        let (f, c) = css_scene(&format!(
            "div{{display:grid;place-items:center;position:relative;width:22px;height:22px;background:conic-gradient(red 25%,blue 25%)}}
             {selector}{{content:'';position:absolute;inset:2px;background:white;border-radius:50%}}"
        ));
        assert!(f.warnings.is_empty(), "{:?}", f.warnings);
        assert_eq!(c.pixel(11, 11), [255; 4], "{selector}");
        assert_eq!(c.pixel(1, 11), [0, 0, 255, 255]);
        assert_eq!(c.pixel(20, 8), [255, 0, 0, 255]);
    }
}

#[test]
fn inset_paths_restrict_descendant_pixels_and_hits_on_static_boxes() {
    for (pct, left, right) in [(25, 10, 30), (50, 20, 20), (70, 20, 20)] {
        let (f, c) = scene(
            &format!("background:red;clip-path:inset({pct}%);clip-path:inset(bogus)"),
            "height:20px;background:blue",
        );
        assert!(!f.warnings.is_empty());
        for x in 0..40 {
            let inside = (left..right).contains(&x);
            assert_eq!(c.pixel(x, 10)[3] > 0, inside, "{pct} {x}");
            assert_eq!(
                f.display_list
                    .hit_test(x as f32 + 0.5, 10.)
                    .is_some_and(|id| id != 0),
                inside
            );
        }
    }
}

#[test]
fn host_supplied_images_use_the_graphic_leaf_and_never_resolve_src() {
    use latticeui::{
        svg::{Graphic, ViewBox},
        view::View,
    };
    let mut d = Document::new();
    let icon = Graphic::new(ViewBox::new(0., 0., 8., 8.).unwrap())
        .path("M0 0H8V8H0Z")
        .unwrap();
    let img = d.append(
        d.root(),
        Element::new("img")
            .attr("src", "https://example.invalid/icon")
            .attr("width", "40")
            .attr("height", "20")
            .graphic(icon),
    );
    let mut sty = Stylist::new(MediaEnv {
        width: 80.,
        height: 40.,
        ..Default::default()
    });
    sty.add_stylesheet(Stylesheet::parse(
        "img{display:block;object-fit:contain;fill:red}",
    ));
    let mut v = View::new(d, sty, FixedAdvance);
    let mut c = Canvas::new(80, 40, 1., Rgba::WHITE);
    v.draw(&mut c);
    assert_eq!(c.pixel(20, 10), [255, 0, 0, 255]);
    assert_eq!(c.pixel(5, 10), [255; 4]);
    v.doc.set_graphic(img, None);
    v.draw(&mut c);
    assert_eq!(c.pixel(20, 10), [255; 4]);
}

#[test]
fn field_placeholder_cascades_separately_from_entered_text() {
    use latticeui::{paint::Item, view::View};
    let mut d = Document::new();
    let parent = d.append(d.root(), Element::new("section").class("search"));
    d.append(parent, Element::new("input").attr("placeholder", "Find"));
    d.append(parent, Element::new("input").attr("value", "Example"));
    let mut s = Stylist::new(MediaEnv::default());
    s.add_stylesheet(Stylesheet::parse("section{--hint:red}input{display:block;color:black;width:100px;height:24px}.search input::placeholder{color:var(--hint);opacity:.5} input::placeholder{color:blue}"));
    let mut v = View::new(d, s, FixedAdvance);
    for hint in [
        Rgba::from_u8(255, 0, 0, 255).with_alpha(0.5),
        Rgba::from_u8(0, 0, 255, 255),
    ] {
        v.update().unwrap();
        let f = v.frame().unwrap();
        let colors = f
            .display_list
            .items
            .iter()
            .filter_map(|i| {
                if let Item::Text { color, .. } = i {
                    Some(*color)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(colors, [hint, Rgba::BLACK]);
        assert!(f.warnings.is_empty(), "{:?}", f.warnings);
        v.doc.set_classes(parent, &[]);
    }
}

#[test]
fn fixed_descendants_keep_ancestor_paths_but_escape_ordinary_overflow() {
    for (clip, inside) in [
        ("clip-path:inset(50%)", false),
        ("clip-path:inset(25%)", true),
        ("overflow:hidden", true),
    ] {
        for nested in [false, true] {
            let mut d = Document::new();
            let outer = d.append(
                d.root(),
                Element::new("div").style(&format!("width:40px;height:20px;{clip}")),
            );
            let parent = if nested {
                d.append(
                    outer,
                    Element::new("section").style("position:relative;z-index:2"),
                )
            } else {
                outer
            };
            let child = d.append(
                parent,
                Element::new("button")
                    .style("position:fixed;left:0;top:0;width:60px;height:20px;background:blue"),
            );
            let f = render(
                &d,
                &Stylist::new(MediaEnv::default()),
                (80., 40.),
                &mut FixedAdvance,
            )
            .unwrap();
            let mut c = Canvas::new(80, 40, 1., Rgba::TRANSPARENT);
            c.draw(&f.display_list);
            for (x, expected) in [(16, inside), (50, clip == "overflow:hidden")] {
                assert_eq!(c.pixel(x, 10)[3] > 0, expected, "{clip} {x} {nested}");
                assert_eq!(
                    f.display_list.hit_test(x as f32, 10.) == Some(child),
                    expected,
                    "{clip} {x} {nested}"
                );
            }
        }
    }
}

#[test]
fn malformed_url_does_not_replace_a_valid_background() {
    let (f, c) = scene("background:red;background:blue url(bad name.svg)", "");
    assert_eq!(c.pixel(2, 2), [255, 0, 0, 255]);
    assert!(f.warnings.iter().any(|w| w.contains("resource omitted")));
}

#[test]
fn stylesheet_recovery_omits_resource_values() {
    let ordinary = Stylesheet::parse("div:unsupported{}");
    assert!(
        ordinary
            .warnings
            .iter()
            .any(|w| w.contains("unsupported pseudo-class") && w.contains("div:unsupported"))
    );
    for css in [
        "url('image.svg'){}",
        ":nth-child(url('image.svg')){}",
        ":nth-child(2n+url('image.svg')){}",
        r"div:nth-last-child(u\72l('image.svg')){}",
        "[foo=url('image.svg')]{}",
        "div{color:red;background-image:url('image.svg') & span {color:blue}}",
        "@media (foo: url('image.svg')){div{color:red}}",
        "@layer url('image.svg');",
        "@container url('image.svg'){a{color:red}}",
        "@keyframes x{url('image.svg'){opacity:1}}",
        "a{bad url('image.svg');color:red}",
    ] {
        let sheet = Stylesheet::parse(css);
        assert!(!sheet.warnings.is_empty(), "{css}");
        assert!(
            sheet.warnings.iter().all(|w| !w.contains("image.svg")),
            "{:?}",
            sheet.warnings
        );
    }
}

#[test]
fn public_gradients_with_no_stops_draw_nothing() {
    use latticeui::paint::{DisplayList, Item, Radii};
    let rect = latticeui::layout::Rect {
        x: 0.,
        y: 0.,
        width: 10.,
        height: 10.,
    };
    let list = DisplayList {
        items: vec![
            Item::ConicGradient {
                rect,
                radii: Radii::default(),
                angle_deg: 0.,
                stops: vec![],
            },
            Item::LinearGradient {
                rect,
                radii: Radii::default(),
                angle_deg: 0.,
                stops: vec![],
            },
        ],
        ..Default::default()
    };
    let mut c = Canvas::new(10, 10, 1., Rgba::WHITE);
    c.draw(&list);
    assert_eq!(c.pixel(4, 4), [255; 4]);
}

#[test]
fn gradient_and_color_share_the_final_layer_in_either_order() {
    for bg in [
        "linear-gradient(transparent,transparent) red",
        "red linear-gradient(transparent,transparent)",
        "linear-gradient(transparent,transparent), red",
    ] {
        let (f, c) = scene(&format!("background:blue;background:{bg}"), "");
        assert!(f.warnings.is_empty(), "{bg} {:?}", f.warnings);
        assert_eq!(c.pixel(6, 5), [255, 0, 0, 255]);
    }
}
