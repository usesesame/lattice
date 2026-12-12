use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    dom::{Document, Element, NodeId},
    layout::FixedAdvance,
    paint::Item,
    platform::{
        Button, Event, Settings,
        ime::{ImeEvent, Preedit},
    },
    raster::{Canvas, PixelRect},
    secret::Secret,
    style::{cascade::Stylist, value::Rgba},
    text::SystemText,
    transform::Matrix,
    view::View,
};
use std::time::Duration;
type V = View<FixedAdvance>;
fn styles(css: &str) -> Stylist {
    let mut s = Stylist::new(MediaEnv {
        width: 320.,
        height: 240.,
        ..Default::default()
    });
    s.add_stylesheet(Stylesheet::parse("div,input{width:40px;height:20px}"));
    s.add_stylesheet(Stylesheet::parse(css));
    s
}
fn view(css: &str, tag: &str) -> (V, NodeId) {
    let mut doc = Document::new();
    let n = doc.append(doc.root(), Element::new(tag).class("box"));
    let mut v = View::new(doc, styles(css), FixedAdvance);
    at(&mut v, 0.);
    (v, n)
}
fn at(v: &mut V, t: f64) {
    v.tick(v.origin() + Duration::from_secs_f64(t));
    v.update().unwrap()
}
fn matrix(v: &V, n: NodeId) -> Matrix {
    v.frame().unwrap().layout.matrix(n)
}
fn near(x: f64, y: f64) {
    assert!((x - y).abs() < 0.0001, "{x} vs {y}")
}
fn canvas() -> Canvas {
    Canvas::new(320, 240, 1., Rgba::TRANSPARENT)
}
fn change(v: &mut V, n: NodeId, css: &str) {
    v.doc.set_inline_style(n, Some(css));
    v.update().unwrap()
}

#[test]
fn lengths_order_and_origins() {
    let (mut v, n) = view(
        "root{font-size:10px;transform:translateX(5px)}.box{font-size:20px;--dx:calc(50% + 1em);transform-origin:bottom right;transform:translate(var(--dx),calc(50% - 1rem)) scale(2)}",
        "div",
    );
    assert_eq!(matrix(&v, n).point(0., 0.), (5., -20.));
    for (origin, p) in [
        ("top", (20., 0.)),
        ("left", (0., 10.)),
        ("20% 5px", (8., 5.)),
        ("center bottom", (20., 20.)),
        ("1rem 1em", (10., 20.)),
    ] {
        change(
            &mut v,
            n,
            &format!("transform-origin:{origin};transform:scaleX(2) scaleY(3)"),
        );
        assert_eq!(matrix(&v, n).point(p.0, p.1), (p.0 + 5., p.1));
    }
    for (t, p) in [
        ("rotate(100grad)", (-2., 1.)),
        ("rotate(.25turn)", (-2., 1.)),
        ("rotate(1.57079633rad)", (-2., 1.)),
        ("skew(45deg,45deg)", (3., 3.)),
        ("skewX(45deg)", (3., 2.)),
        ("skewY(45deg)", (1., 3.)),
        ("matrix(1,2,3,4,5,6)", (12., 16.)),
    ] {
        change(&mut v, n, &format!("transform-origin:0 0;transform:{t}"));
        let (x, y) = matrix(&v, n).point(1., 2.);
        near((x - 5.) as f64, p.0);
        near(y as f64, p.1)
    }
    change(&mut v, n, "transform:rotate(1e9deg)");
    near(matrix(&v, n).0[0], 80f64.to_radians().cos());
}
#[test]
fn invalid_declarations_and_hostile_matrices() {
    for bad in [
        "perspective:1px",
        "transform-style:flat",
        "transform-box:border-box",
        "translate:2px",
        "rotate:0",
        "scale:2",
        "transform:rotateX(0)",
        "transform:perspective(10px)",
        "transform:translateZ(0)",
        "transform:scale3d(1,1,1)",
        "transform:matrix3d(1)",
        "transform:rotate(NaN)",
        "transform:scale(infinity)",
        "transform:scale(calc(infinity))",
        "transform:translateX(calc(NaN * 1px))",
        "transform:translate(1px,2px,3px)",
        "transform:rotate(1)",
        "transform:scale(1 2)",
        "transform-origin:left right",
        "transform-origin:center center 0px",
    ] {
        let (v, n) = view(&format!(".box{{transform:translateX(7px);{bad}}}"), "div");
        assert!(!v.frame().unwrap().warnings.is_empty(), "{bad}");
        near(matrix(&v, n).0[4], 7.);
    }
    for x in [f64::NAN, f64::INFINITY, 1e99] {
        assert!(Matrix([x, 0., 0., 1., 0., 0.]).inverse().is_none())
    }
    for t in [
        "scale(0)",
        "matrix(1,2,2,4,0,0)",
        "scale(1e30) scale(1e30)",
        "translate(1e30px)",
    ] {
        let (mut v, n) = view(&format!(".box{{background:red;transform:{t}}}"), "div");
        let mut c = canvas();
        v.draw(&mut c);
        assert_ne!(v.hit_test(20., 10.), Some(n));
        assert_eq!(c.pixel(20, 10)[3], 0);
    }
    let (mut v, _) = view(
        ".box{background:red;transform-origin:0 0;transform:scale(.0125,.025)}",
        "div",
    );
    let mut c = canvas();
    v.draw(&mut c);
    assert!((62..=65).contains(&c.pixel(0, 0)[3]));
}
#[test]
fn inline_and_containing_blocks() {
    let (v, n) = view(".box{transform:translateX(50px)}", "span");
    assert_eq!(matrix(&v, n), Matrix::ID);
    let (mut v, n) = view(
        ".box{margin-left:50px;transform:translateX(30px)}.pos{position:relative;margin-left:10px}.fix{position:fixed;left:2px;top:3px;background:red}.abs{position:absolute;left:4px}",
        "div",
    );
    let p = v.doc.append(n, Element::new("div").class("pos"));
    let f = v.doc.append(p, Element::new("div").class("fix"));
    let a = v.doc.append(n, Element::new("div").class("abs"));
    let below = v.doc.append(v.doc.root(), Element::new("div"));
    v.update().unwrap();
    let l = &v.frame().unwrap().layout;
    assert_eq!(l.containing_block(f), Some(n));
    assert_eq!(l.containing_block(a), Some(n));
    assert_eq!(l.get(f).unwrap().border_box.x, 52.);
    assert_eq!(v.hit_test(83., 4.), Some(f));
    let r = l.get(below).unwrap().border_box;
    change(&mut v, n, "transform:none");
    let l = &v.frame().unwrap().layout;
    assert_eq!(l.containing_block(f), Some(v.doc.root()));
    assert_eq!(l.containing_block(a), Some(v.doc.root()));
    assert_eq!(l.get(below).unwrap().border_box, r);
}
#[test]
fn transforms_isolate_stacking() {
    let (mut v, n) = view(
        ".box{transform:scale(1)}.top,.cover{position:absolute;inset:0;z-index:9}.cover{z-index:1}",
        "div",
    );
    let top = v.doc.append(n, Element::new("div").class("top"));
    let cover = v
        .doc
        .append(v.doc.root(), Element::new("div").class("cover"));
    v.update().unwrap();
    assert_eq!(v.hit_test(10., 10.), Some(cover));
    change(&mut v, n, "transform:none");
    assert_eq!(v.hit_test(10., 10.), Some(top));
}
#[test]
fn hit_hover_and_lifetime() {
    let (mut v, n) = view(
        "@keyframes move{to{transform:translateX(100px)}}.box{animation:move 1s linear infinite}.box:hover{background:red}",
        "div",
    );
    v.handle(&Event::PointerMoved { x: 60., y: 10. }, &mut vec![]);
    at(&mut v, 0.4);
    assert_eq!(v.hit_test(60., 10.), Some(n));
    assert_eq!(
        v.frame()
            .unwrap()
            .styles
            .style(n)
            .unwrap()
            .background_color
            .r,
        1.
    );
    at(&mut v, 0.8);
    assert_eq!(
        v.frame()
            .unwrap()
            .styles
            .style(n)
            .unwrap()
            .background_color
            .a,
        0.
    );
    change(&mut v, n, "display:none");
    assert_eq!(v.wake_time(), None);
    assert_eq!(v.motion().animation_count(), 0);
    change(&mut v, n, "display:block");
    near(matrix(&v, n).0[4], 0.);
    at(&mut v, 1.);
    v.doc.remove(n).unwrap();
    v.update().unwrap();
    assert_eq!(v.wake_time(), None);
    let (v, n) = view(
        ".box{transform:translate(40px,40px) rotate(45deg) scale(2)}",
        "div",
    );
    assert_eq!(v.hit_test(84., 74.), Some(n));
    assert_ne!(v.hit_test(84., 26.), Some(n));
}
#[test]
fn scrolling_and_clips() {
    let (mut v, n) = view(
        ".box{overflow:auto;transform:translate(30px,40px) scale(2);transform-origin:0 0;scrollbar-width:none}.kid{background:red;transform:translateX(30px)}",
        "div",
    );
    let k = v.doc.append(n, Element::new("div").class("kid"));
    v.update().unwrap();
    assert_eq!(
        v.scrollers().iter().find(|s| s.node == n).unwrap().max.0,
        30.
    );
    assert_eq!(v.hit_test(95., 50.), Some(k));
    assert_ne!(v.hit_test(115., 50.), Some(k));
    assert!(v.scroll_into_view(k));
    v.update().unwrap();
    assert_eq!(v.hit_test(31., 50.), Some(k));
    change(&mut v, k, "width:90px;transform:scale(.1)");
    assert_eq!(
        v.scrollers().iter().find(|s| s.node == n).unwrap().max.0,
        50.
    );
}
#[test]
fn transitions_and_decomposition() {
    let (mut v, n) = view(
        ".box{transition:transform 1s linear;transform-origin:0 0}",
        "div",
    );
    change(&mut v, n, "transform:translateX(100px) rotate(1turn)");
    at(&mut v, 0.25);
    near(matrix(&v, n).0[4], 25.);
    near(matrix(&v, n).0[1], 1.);
    change(&mut v, n, "transform:none");
    at(&mut v, 0.375);
    near(matrix(&v, n).0[4], 12.5);
    at(&mut v, 0.51);
    assert_eq!(v.wake_time(), None);
    change(&mut v, n, "transform:translateX(100%)");
    at(&mut v, 1.01);
    change(&mut v, n, "transform:rotate(90deg)");
    at(&mut v, 1.51);
    let m = matrix(&v, n);
    near(m.0[4], 10.);
    near(m.0[0], 0.5f64.sqrt());
    near(m.0[1], 0.5f64.sqrt());
    let (mut v, n) = view(
        "@keyframes flip{from{transform:matrix(-1,0,0,1,0,0)}to{transform:matrix(1,0,0,-1,0,0)}}.box{animation:flip 1s linear}",
        "div",
    );
    at(&mut v, 0.5);
    near(matrix(&v, n).0[0], 0.);
    near(matrix(&v, n).0[1].abs(), 1.);
}
#[test]
fn spinner_damage_and_sleep() {
    let (mut v, n) = view(
        "*{scrollbar-width:none}@keyframes spin{to{transform:rotate(360deg)}}.box{box-sizing:border-box;width:28px;height:28px;margin:40px;border-radius:50%;border:2px solid red;border-top-color:blue;animation:spin 1s linear infinite}@media(prefers-reduced-motion:reduce){*{animation-duration:.01ms!important;animation-iteration-count:1!important}}",
        "div",
    );
    let mut c = canvas();
    v.draw(&mut c);
    at(&mut v, 0.125);
    assert_eq!(
        v.draw(&mut c),
        [PixelRect {
            x: 40,
            y: 40,
            width: 28,
            height: 28
        }]
    );
    assert!(v.wake_time().is_some());
    v.set_settings(Settings {
        reduced_motion: true,
        blink: Default::default(),
    });
    at(&mut v, 0.15);
    assert_eq!(v.wake_time(), None);
    v.set_settings(Settings {
        reduced_motion: false,
        blink: Default::default(),
    });
    at(&mut v, 0.2);
    assert!(v.wake_time().is_some());
    change(&mut v, n, "margin-left:400px");
    assert_eq!(v.wake_time(), None);
    let root = v.doc.root();
    change(&mut v, root, "transform:translateX(-400px)");
    assert!(v.wake_time().is_some());
}
#[test]
fn scrolled_out_spinner_sleeps() {
    let (mut v, n) = view(
        "*{scrollbar-width:none}@keyframes spin{to{transform:rotate(360deg)}}.spacer{height:100px}.box{overflow:auto;transform:translateY(50px)}.spin{animation:spin 1s infinite}",
        "div",
    );
    v.doc.append(n, Element::new("div").class("spin"));
    v.doc.append(
        n,
        Element::new("div")
            .class("spacer")
            .attr("style", "height:100px"),
    );
    v.update().unwrap();
    assert!(v.wake_time().is_some());
    assert!(v.scroll_to(n, 0., 100.));
    v.update().unwrap();
    assert_eq!(v.wake_time(), None);
}
#[test]
fn nested_clip_gradient_shadow_and_damage() {
    let (mut v, n) = view(
        ".box{width:80px;height:70px;overflow:hidden;border-radius:20px;transform:translate(50px,40px);opacity:.5}.layer{width:80px;height:70px;opacity:.5}.inner{width:50px;height:40px;transform:translate(8px,8px);border:3px solid green;border-left-color:red;background:linear-gradient(to right,red,blue);box-shadow:6px 6px 0 black}",
        "div",
    );
    let layer = v.doc.append(n, Element::new("div").class("layer"));
    let inner = v.doc.append(layer, Element::new("div").class("inner"));
    let mut c = canvas();
    v.draw(&mut c);
    assert_eq!(c.pixel(51, 41)[3], 0);
    assert_eq!(c.pixel(59, 64), [255, 0, 0, 64]);
    assert!(c.pixel(66, 64)[0] > c.pixel(95, 64)[0]);
    assert_eq!(c.pixel(117, 70), [0, 0, 0, 64]);
    for (target, style) in [
        (inner, "transform:rotate(35deg) scale(1.7)"),
        (n, "width:56px;border-radius:26px"),
        (inner, "transform:scale(.7) translateY(3px)"),
        (n, "transform:translate(150px,110px)"),
    ] {
        change(&mut v, target, style);
        let areas = v.draw(&mut c);
        assert!(!areas.is_empty() && areas.iter().all(|a| a.width < 200));
        let mut full = canvas();
        full.draw(&v.frame().unwrap().display_list);
        assert!(c.to_png() == full.to_png(), "{style} {areas:?}");
    }
    assert_eq!(c.pixel(70, 60)[3], 0);
    assert!(c.pixel(175, 125)[3] > 0);
}
#[test]
fn field_geometry_and_composition() {
    let (mut v, n) = view(
        "input{padding:0;width:100px;height:20px;font-size:16px;line-height:20px;transform-origin:0 0;transform:translate(80px,20px) rotate(90deg) scale(2);caret-color:red;color:blue}",
        "input",
    );
    v.doc.set_attr(n, "value", Some("abcd"));
    v.update().unwrap();
    let send = |v: &mut V, e| {
        v.handle(&e, &mut vec![]);
        v.update().unwrap();
    };
    send(&mut v, Event::Focus(true));
    send(&mut v, Event::PointerMoved { x: 60., y: 36. });
    send(
        &mut v,
        Event::PointerButton {
            button: Button::Left,
            pressed: true,
        },
    );
    assert_eq!(v.field(n).unwrap().caret, 1);
    let r = v.text_input().unwrap().rect;
    assert_eq!((r.x, r.y, r.width, r.height), (40, 36, 40, 2));
    let mut c = canvas();
    v.draw(&mut c);
    assert_eq!(c.pixel(55, 36), [255, 0, 0, 255]);
    send(&mut v, Event::PointerMoved { x: 60., y: 68. });
    send(
        &mut v,
        Event::PointerButton {
            button: Button::Left,
            pressed: false,
        },
    );
    v.draw(&mut c);
    assert_eq!(v.field(n).unwrap().caret, 3);
    assert!(c.pixel(55, 45)[2] > 0);
    send(
        &mut v,
        Event::Ime(ImeEvent::Done {
            preedit: Some(Preedit {
                text: Secret::from("xy"),
                cursor: Some((1, 1)),
            }),
            commit: None,
            delete: (0, 0),
        }),
    );
    v.draw(&mut c);
    assert_eq!(c.pixel(45, 42), [0, 0, 255, 255]);
    assert_eq!(c.pixel(55, 52), [255, 0, 0, 255]);
    assert_eq!(v.text_input().unwrap().rect, r);
    let tree = v.accessibility("demo", true);
    for role in [
        latticeui::accesskit::Role::TextInput,
        latticeui::accesskit::Role::TextRun,
    ] {
        let bounds = tree
            .nodes
            .iter()
            .find(|(_, a)| a.role() == role)
            .unwrap()
            .1
            .bounds()
            .unwrap();
        assert_eq!(
            (bounds.x0, bounds.y0, bounds.x1, bounds.y1),
            (40., 20., 80., 220.)
        );
    }
}
#[test]
fn masked_frames_replace_immediately() {
    let (mut v, n) = view(
        "input{width:160px;transform:translateX(20px);transition:transform 1s linear}",
        "input",
    );
    v.doc.set_attr(n, "type", Some("password"));
    v.doc.set_secret(n, Some(Secret::from("fictional")));
    let mut c = canvas();
    v.draw(&mut c);
    for (t, s) in [(0., "fictional"), (0.25, "demo"), (0.5, "xy"), (1., "x")] {
        v.doc.set_secret(n, Some(Secret::from(s)));
        at(&mut v, t);
        v.draw(&mut c);
        let frame = v.frame().unwrap();
        let text = frame
            .display_list
            .items
            .iter()
            .find_map(|i| {
                if let Item::Text { text, .. } = i {
                    Some(text)
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!(*text, "•".repeat(s.len()));
        assert_eq!(matrix(&v, n).point(0., 0.).0, 20. + 40. * t as f32);
        assert!(v.text_input().is_none());
        if t == 0. {
            change(&mut v, n, "transform:translateX(60px)");
            v.draw(&mut c);
        }
    }
    v.doc.remove(n).unwrap();
    v.draw(&mut c);
    assert!(
        !v.frame()
            .unwrap()
            .display_list
            .items
            .iter()
            .any(|i| matches!(i, Item::Text { .. }))
    );
}
#[test]
fn fractional_glyphs_follow_the_outline() {
    let mut d = Document::new();
    let n = d.append(d.root(), Element::new("div"));
    d.append_text(n, "HH");
    let mut v = View::new(
        d,
        styles("div{font-size:24px;width:100px;height:40px;transform-origin:0 0}"),
        SystemText::new(),
    );
    let mut c = canvas();
    let mut ink = |transform: &str| {
        v.doc
            .set_inline_style(n, Some(&format!("transform:{transform}")));
        v.draw(&mut c);
        let mut full = canvas();
        full.draw(&v.frame().unwrap().display_list);
        assert!(c.to_png() == full.to_png());
        let mut total = 0.;
        let mut sum = [0.; 2];
        for y in 0..160 {
            for x in 0..240 {
                let a = c.pixel(x, y)[3] as f64;
                total += a;
                sum[0] += a * x as f64;
                sum[1] += a * y as f64
            }
        }
        assert!(total > 0.);
        (total, sum.map(|v| v / total))
    };
    let (a, p) = ink("translate(20px,20px)");
    let (_, q) = ink("translate(20.5px,20.5px)");
    for i in 0..2 {
        assert!((q[i] - p[i] - 0.5).abs() < 0.12, "{p:?} {q:?}")
    }
    assert!(ink("translate(20px,20px) scale(2)").0 > 3.5 * a);
    assert!(ink("translate(20px,20px) scale(.5)").0 < 0.35 * a);
    let (_, r) = ink("translate(100px,20px) rotate(90deg)");
    assert!(
        (r[0] - (119. - p[1])).abs() < 0.2 && (r[1] - p[0]).abs() < 0.2,
        "{p:?} {r:?}"
    );
}
#[test]
fn entering_from_outside_and_unsupported_keyframes() {
    let (mut v, n) = view(
        "@keyframes enter{from{transform:translateX(-100px)}to{transform:none}}.box{animation:enter 1s linear}",
        "div",
    );
    assert!(v.wake_time().is_some());
    at(&mut v, 0.8);
    assert_eq!(v.hit_test(4., 10.), Some(n));
    let (v, _) = view(
        "@keyframes bad{to{transform:rotateX(0)}}.box{animation:bad 1s infinite}",
        "div",
    );
    assert_eq!(v.wake_time(), None);
    assert!(
        v.frame()
            .unwrap()
            .warnings
            .iter()
            .any(|w| w.contains("transform"))
    );
}

#[test]
fn singular_products_and_large_scales() {
    for t in ["skew(45deg,45deg)", "rotate(20deg) scaleY(0) rotate(40deg)"] {
        let (v, n) = view(
            &format!(".box{{transform-origin:0 0;transform:{t}}}"),
            "div",
        );
        assert_ne!(v.hit_test(0., 0.), Some(n), "{t}");
    }
    let (mut v, n) = view(".box{background:red;transform:scale(1000000)}", "div");
    assert_eq!(v.hit_test(20., 10.), Some(n));
    let mut c = canvas();
    v.draw(&mut c);
    assert_eq!(c.pixel(20, 10), [255, 0, 0, 255]);
}

#[test]
fn compatible_prefix_keeps_full_turn() {
    for suffix in ["", " translateX(0px)"] {
        let (mut v, n) = view(
            &format!(
                "@keyframes t{{from{{transform:rotate(0deg){suffix}}}to{{transform:rotate(1turn) scale(2)}}}}.box{{animation:t 1s linear}}"
            ),
            "div",
        );
        at(&mut v, 0.25);
        near(matrix(&v, n).0[1], 1.25);
    }
}

#[test]
fn keyframes_validate_the_substituted_value() {
    for t in ["rotate(1)", "var(--bad)"] {
        let (v, _) = view(
            &format!(
                "@keyframes t{{to{{transform:{t}}}}}.box{{--bad:rotateX(0);animation:t 1s linear}}"
            ),
            "div",
        );
        assert!(
            v.frame()
                .unwrap()
                .warnings
                .iter()
                .any(|w| w.contains("transform")),
            "{t}"
        );
        assert_eq!(v.wake_time(), None);
    }
    let (v, _) = view(
        "@keyframes t{to{transform-origin:var(--origin)}}.box{--origin:rotateX(0);animation:t 1s linear}",
        "div",
    );
    assert!(
        v.frame()
            .unwrap()
            .warnings
            .iter()
            .any(|w| w.contains("transform-origin"))
    );
    assert_eq!(v.wake_time(), None);
    let (mut v, n) = view(
        "@keyframes t{to{transform:var(--t,rotateZ(0))}}.box{--t:translateX(100px);animation:t 1s linear}",
        "div",
    );
    at(&mut v, 0.5);
    near(matrix(&v, n).0[4], 50.);
    assert!(v.frame().unwrap().warnings.is_empty());
}

#[test]
fn rotation_crosses_the_view_between_keyframes() {
    let (mut v, n) = view(
        "@keyframes turn{to{transform:rotate(1turn)}}.box{position:absolute;left:340px;top:100px;transform-origin:-100px 0;animation:turn 1s linear infinite}",
        "div",
    );
    assert!(v.wake_time().is_some());
    at(&mut v, 0.5);
    assert_eq!(v.hit_test(120., 90.), Some(n));
}

#[test]
fn rotated_scrollport_clips_before_projection() {
    let (mut v, n) = view(
        "*{scrollbar-width:none}@keyframes pulse{to{opacity:.5}}.box{margin:100px;transform:rotate(45deg);overflow:auto}input{display:block;animation:pulse 1s linear infinite}.space{height:100px}",
        "div",
    );
    let f = v.doc.append(n, Element::new("input"));
    v.doc.append(n, Element::new("div").class("space"));
    v.update().unwrap();
    assert!(v.wake_time().is_some());
    assert!(v.scroll_to(n, 0., 25.));
    v.update().unwrap();
    assert_eq!(v.wake_time(), None);
    assert_ne!(v.hit_test(120., 110.), Some(f));
    let tree = v.accessibility("demo", true);
    let b = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == latticeui::accesskit::Role::TextInput)
        .unwrap()
        .1
        .bounds()
        .unwrap();
    assert_eq!(b.width() * b.height(), 0.);
}

#[test]
fn extreme_negative_extent_does_not_consume_the_far_edge() {
    let (mut v, n) = view(
        ".box{overflow:auto}.large{width:90px;transform-origin:0 0;transform:scaleX(1e6) translateX(-1000px)}",
        "div",
    );
    v.doc.append(n, Element::new("div").class("large"));
    v.update().unwrap();
    assert_eq!(
        v.scrollers().iter().find(|s| s.node == n).unwrap().max.0,
        50.
    );
}

#[test]
fn transformed_ancestor_can_hide_all_motion() {
    let (mut v, n) = view(
        "*{scrollbar-width:none}@keyframes pulse{to{opacity:.5}}.box{transform:translateX(500px)}.kid{animation:pulse 1s infinite}",
        "div",
    );
    v.doc.append(n, Element::new("div").class("kid"));
    v.update().unwrap();
    assert_eq!(v.wake_time(), None);
    change(&mut v, n, "transform:translateX(50px)");
    assert!(v.wake_time().is_some());
}
#[test]
fn translated_rotation_outside_the_view_stays_asleep() {
    let (v, _) = view(
        "*{scrollbar-width:none}@keyframes t{from{transform:translateX(500px) rotate(0)}to{transform:translateX(500px) rotate(1turn)}}.box{animation:t 1s linear infinite}",
        "div",
    );
    assert_eq!(v.wake_time(), None);
}

#[test]
fn transformed_scroller_contains_fixed_children() {
    let (mut v, n) = view(
        ".box{overflow:auto;transform:translateY(50px);scrollbar-width:none}.fix{position:fixed;top:15px;left:0;background:red}.space{height:100px}",
        "div",
    );
    let f = v.doc.append(n, Element::new("div").class("fix"));
    v.doc.append(n, Element::new("div").class("space"));
    v.update().unwrap();
    assert_eq!(v.hit_test(5., 68.), Some(f));
    assert_ne!(v.hit_test(5., 72.), Some(f));
    assert!(v.scroll_to(n, 0., 15.));
    v.update().unwrap();
    assert_eq!(v.hit_test(5., 51.), Some(f));
}

#[test]
fn transformed_scroll_thumb_tracks_the_pointer() {
    let (mut v, n) = view(
        ".box{width:80px;height:80px;overflow:auto;transform:translate(100px,20px) rotate(90deg);transform-origin:0 0}.tall{height:320px}",
        "div",
    );
    v.doc.append(n, Element::new("div").class("tall"));
    v.update().unwrap();
    let sc = v.scrollers().iter().find(|s| s.node == n).unwrap();
    let thumb = sc.thumb(true, 6.).unwrap();
    let expected = sc.offset_for_thumb(true, 6., thumb.y + 30.).unwrap();
    let (x, y) = matrix(&v, n).point(thumb.x + 3., thumb.y + 5.);
    for e in [
        Event::PointerMoved { x, y },
        Event::PointerButton {
            button: Button::Left,
            pressed: true,
        },
        Event::PointerMoved { x: x - 30., y },
    ] {
        v.handle(&e, &mut vec![]);
    }
    near(v.scroll_offset(n).1 as f64, expected as f64);
}

#[test]
fn singular_matrix_after_an_identity_prefix_is_discrete() {
    let (mut v, n) = view(
        "@keyframes t{to{transform:rotate(0) matrix(0,0,0,0,0,0)}}.box{animation:t 1s linear alternate infinite}",
        "div",
    );
    at(&mut v, 0.25);
    assert_eq!(v.hit_test(5., 10.), Some(n));
    at(&mut v, 0.75);
    assert_ne!(v.hit_test(5., 10.), Some(n));
    at(&mut v, 1.8);
    assert_eq!(v.hit_test(5., 10.), Some(n));
}

#[test]
fn unsupported_keyframe_property_warns_before_substitution() {
    for name in [
        "perspective",
        "transform-style",
        "transform-box",
        "translate",
        "rotate",
        "scale",
    ] {
        let (v, _) = view(
            &format!("@keyframes t{{to{{{name}:var(--missing)}}}}.box{{animation:t 1s infinite}}"),
            "div",
        );
        assert!(
            v.frame().unwrap().warnings.iter().any(|w| w.contains(name)),
            "{name}"
        );
        assert_eq!(v.wake_time(), None);
    }
}

#[test]
fn unused_keyframes_warn_for_literal_3d_functions() {
    let s = styles("@keyframes t{to{transform:rotateX(0)}}");
    assert!(s.sheet_warnings().any(|w| w.contains("transform")));
}

#[test]
fn small_offscreen_arcs_stay_asleep() {
    for (from, to) in [
        ("none", "rotate(5deg)"),
        ("rotate(-5deg)", "none"),
        ("rotate(365deg)", "rotate(355deg)"),
        (
            "translateX(10px) rotate(0)",
            "translateX(10px) rotate(-5deg)",
        ),
    ] {
        let (mut v, n) = view(
            &format!(
                "*{{scrollbar-width:none}}@keyframes t{{from{{transform:{from}}}to{{transform:{to}}}}}.box{{position:absolute;left:340px;top:100px;transform-origin:-100px 0;animation:t 1s linear infinite}}"
            ),
            "div",
        );
        for i in 0..=100 {
            at(&mut v, i as f64 / 100.);
            for x in [340., 380.] {
                for y in [100., 120.] {
                    assert!(matrix(&v, n).point(x, y).0 > 336.);
                }
            }
            assert_eq!(v.wake_time(), None, "{from} to {to} at {i}");
        }
    }
}

#[test]
fn partial_arc_can_enter_between_invisible_endpoints() {
    for (from, to) in [(120, 240), (240, 120)] {
        let (mut v, n) = view(
            &format!(
                "@keyframes t{{from{{transform:rotate({from}deg)}}to{{transform:rotate({to}deg)}}}}.box{{position:absolute;left:538px;top:120px;transform-origin:-100px 0;animation:t 1s linear infinite}}"
            ),
            "div",
        );
        assert!(v.wake_time().is_some());
        at(&mut v, 0.5);
        assert_eq!(v.hit_test(310., 110.), Some(n));
    }
}
