use latticeui::{
    Frame,
    css::sheet::{MediaEnv, Stylesheet},
    dom::{Document, Element},
    layout::{Rect, TextMeasure},
    paint::Item,
    raster::Canvas,
    render,
    style::{cascade::Stylist, value::Rgba},
    text::SystemText,
    ui::{Tree, el, memo},
    view::View,
};
use std::collections::BTreeMap;

fn font() -> SystemText {
    let mut t = SystemText::new();
    assert_eq!(
        t.register_font(include_bytes!("fonts/wrap.ttf").to_vec()),
        1
    );
    t
}

fn stylist(css: &str) -> Stylist {
    let mut s = Stylist::new(MediaEnv::default());
    s.add_stylesheet(Stylesheet::parse(&format!(
        ":root {{font-family:'Wrap Fixture';font-size:20px;line-height:24px}} {css}"
    )));
    s
}

fn panel(css: &str, text: &str, nested: bool) -> (Frame, Rect) {
    let mut d = Document::new();
    let p = d.append(d.root(), Element::new("div"));
    if nested {
        let (a, b) = text.split_at(text.char_indices().nth(2).unwrap().0);
        d.append_text(p, a);
        let s = d.append(p, Element::new("span"));
        let i = d.append(s, Element::new("span"));
        d.append_text(i, b);
    } else {
        d.append_text(p, text);
    }
    let f = render(&d, &stylist(css), (360.0, 300.0), &mut font()).unwrap();
    let rect = f.layout.get(p).unwrap().border_box;
    (f, rect)
}

fn rows(f: &Frame) -> Vec<Vec<(i32, u32)>> {
    let mut lines = BTreeMap::<i32, Vec<_>>::new();
    for item in &f.display_list.items {
        if let Item::Glyphs { x, y, runs, .. } = item {
            assert!(
                runs.iter()
                    .all(|r| r.font.data.as_ref() == include_bytes!("fonts/wrap.ttf"))
            );
            for g in runs.iter().flat_map(|r| &r.glyphs) {
                assert_ne!(g.id, 0);
                lines
                    .entry((y + g.y).round() as i32)
                    .or_default()
                    .push(((x + g.x).round() as i32, g.id));
            }
        }
    }
    let ys = lines.keys().copied().collect::<Vec<_>>();
    assert!(ys.windows(2).all(|p| p[1] - p[0] == 24), "{ys:?}");
    lines.into_values().collect()
}

fn counts(f: &Frame) -> Vec<usize> {
    rows(f).iter().map(Vec::len).collect()
}

#[test]
fn emergency_breaks_prefer_spaces_and_break_all_fills_the_line() {
    for nested in [false, true] {
        for (style, split) in [
            ("overflow-wrap:anywhere", false),
            ("overflow-wrap:break-word", false),
            ("word-break:break-word;overflow-wrap:normal", false),
            ("word-break:break-all", true),
            ("overflow-wrap:normal;word-break:normal", false),
        ] {
            let css = format!("div{{width:61px;{style}}}");
            let (f, r) = panel(&css, "abcdefghij", nested);
            let expected = if style.starts_with("overflow-wrap:normal") {
                vec![10]
            } else {
                vec![5, 5]
            };
            assert_eq!(counts(&f), expected, "{css} {nested}");
            assert_eq!(r.height, 24.0 * expected.len() as f32);
            let (f, _) = panel(&css, "ab cdef", nested);
            let lines = rows(&f);
            assert_eq!(lines[1].len(), if split { 2 } else { 4 }, "{css} {nested}");
            assert_eq!(lines[1][0].0, 0);
        }
    }
    let (url, r) = panel(
        "div{width:121px;overflow-wrap:anywhere}",
        "https://example.test/abcdefghijklmnopqrstuvwxyz",
        false,
    );
    let lines = rows(&url);
    assert!(lines.len() >= 5 && lines.iter().flatten().all(|(x, _)| *x <= 109));
    assert_eq!(r.height, 24.0 * lines.len() as f32);
}

#[test]
fn cascade_and_queries_control_inherited_breaks() {
    for rule in [
        "div{word-wrap:ANYWHERE; overflow-wrap:oops;word-wrap:normal 0}",
        "@supports (word-wrap:anywhere) and (word-break:break-word) and (not (word-break:keep-all)){div{overflow-wrap:anywhere}}",
        "div{--mode:anywhere;overflow-wrap:var(--mode)}",
        "div{overflow-wrap:var(--missing,anywhere)}",
        "@layer a,b;@layer a{div{word-break:break-all}}@layer b{div{word-break:normal;word-break:revert-layer}}",
        ":root{overflow-wrap:anywhere}div{overflow-wrap:normal;overflow-wrap:var(--missing)}",
        ":root{overflow-wrap:anywhere}div{--bad:7px;overflow-wrap:normal;overflow-wrap:var(--bad)}",
        ":root{word-break:break-all}div{word-break:normal;word-break:unset}",
        ":root{word-break:break-word}div{word-break:inherit}",
        ":root{word-break:break-all}div{word-break:normal;word-break:revert}",
        "div{overflow-wrap:anywhere;word-break:break-word}span{word-break:initial}",
    ] {
        let (f, _) = panel(&format!("div{{width:61px}}{rule}"), "abcdefghij", true);
        assert_eq!(counts(&f), [5, 5], "{rule} {:?}", f.warnings);
    }
    let (f, _) = panel(
        "div{width:61px;word-break:break-all;word-break:initial;overflow-wrap:anywhere;word-wrap:normal}",
        "abcdefghij",
        false,
    );
    assert_eq!(counts(&f), [10]);
}

#[test]
fn white_space_and_hard_breaks_control_emergencies() {
    for (mode, lines) in [
        ("pre", vec![10, 2]),
        ("pre-wrap", vec![5, 5, 2]),
        ("nowrap", vec![13]),
        ("normal", vec![5, 5, 2]),
    ] {
        for nested in [false, true] {
            let (f, r) = panel(
                &format!("div{{width:61px;white-space:{mode};overflow-wrap:anywhere}}"),
                "abcdefghij\nkl",
                nested,
            );
            assert_eq!(r.height, 24.0 * lines.len() as f32, "{mode} {nested}");
            let actual = counts(&f);
            assert_eq!(actual.len(), lines.len());
            assert_eq!(actual.last(), lines.last());
        }
    }
    let (f, r) = panel(
        "div{width:61px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;word-break:break-all}",
        "abcdefghij",
        false,
    );
    assert_eq!(r.height, 24.0);
    assert_eq!(
        rows(&f)[0].last().unwrap().1,
        rows(&panel("", "…", false).0)[0][0].1
    );
}

#[test]
fn automatic_minimums_and_grid_tracks_use_intrinsic_breaks() {
    for nested in [false, true] {
        for display in ["flex", "grid", "grid;grid-template-columns:min-content"] {
            for (mode, small) in [
                ("overflow-wrap:anywhere", true),
                ("word-break:break-word", true),
                ("word-break:break-all", true),
                ("overflow-wrap:break-word", false),
                ("overflow-wrap:normal", false),
            ] {
                let css =
                    format!(":root{{display:{display};width:61px;align-items:start}}div{{{mode}}}");
                let (f, r) = panel(&css, "abcdefghij", nested);
                let width = if !small {
                    120.0
                } else if display.contains("min-content") {
                    12.0
                } else {
                    61.0
                };
                assert_eq!(r.width, width, "{css} {nested} {r:?} {:?}", f.warnings);
                assert_eq!(r.height, (120.0 / width).ceil() * 24.0, "{css} {nested}");
                assert_eq!(counts(&f).len(), (120.0 / width).ceil() as usize);
            }
        }
    }
}

#[test]
fn unicode_clusters_survive_tight_lines() {
    for (text, width, n) in [
        ("x\u{301}x\u{301}", 13, 2),
        ("👩‍💻👩‍💻", 13, 2),
        ("中日中日", 25, 2),
        ("abcאבג", 37, 2),
    ] {
        let (f, r) = panel(
            &format!("div{{width:{width}px;overflow-wrap:anywhere}}"),
            text,
            false,
        );
        let lines = rows(&f);
        assert_eq!(lines.len(), n, "{text} {lines:?}");
        assert_eq!(r.height, 48.0);
        let full = rows(&panel("", text, false).0);
        assert_eq!(
            lines.concat().iter().map(|g| g.1).collect::<Vec<_>>(),
            full[0].iter().map(|g| g.1).collect::<Vec<_>>()
        );
        if text == "abcאבג" {
            assert!(lines[1][0].1 > lines[1][2].1);
        }
    }
}

#[test]
fn hostile_widths_and_long_words_stay_finite() {
    let mut d = Document::new();
    let p = d.append(d.root(), Element::new("div"));
    let s = stylist("div{overflow-wrap:anywhere}").compute(&d);
    let style = s.style(p).unwrap();
    let mut t = font();
    for w in [0.0, -10.0, f32::NAN, f32::INFINITY, f32::MAX] {
        let out = t.shape("abcdef", style, w).unwrap();
        assert!(out.height.is_finite() && out.width.is_finite());
        assert_eq!(out.lines.len(), if w <= 0.0 { 6 } else { 1 });
    }
    let (w, h) = t.measure(&"a".repeat(16384), style, Some(48.0));
    assert_eq!((w, h), (48.0, 4096.0 * 24.0));
}

fn fresh() -> (View<SystemText>, Tree<()>, Canvas) {
    let d = Document::new();
    let tree = Tree::new(&d, d.root());
    (
        View::new(
            d,
            stylist(
                "section{overflow:hidden} .wrap{overflow-wrap:var(--mode)} button{display:block;width:100%;padding:0;text-align:left}",
            ),
            font(),
        ),
        tree,
        Canvas::new(200, 150, 1.0, Rgba::WHITE),
    )
}

fn patch(
    v: &mut View<SystemText>,
    tree: &mut Tree<()>,
    width: u32,
    class: &str,
    mode: &str,
    text: &'static str,
) {
    tree.patch(
        &mut v.doc,
        el("section")
            .class(class)
            .style(&format!("width:{width}px;--mode:{mode}"))
            .child(memo("value", text, move || el("button").text(text))),
    );
}

fn pixels(c: &Canvas) -> Vec<u8> {
    let mut b = vec![];
    c.write_argb8888(&mut b);
    b
}

#[test]
fn memoized_descendants_reflow_and_clear_old_ink() {
    let (mut v, mut tree, mut c) = fresh();
    let mut previous = None;
    for (width, class, mode, text, lines) in [
        (121, "", "anywhere", "abcdefghij", 1),
        (61, "", "anywhere", "abcdefghij", 1),
        (61, "wrap", "anywhere", "abcdefghij", 2),
        (61, "wrap", "normal", "abcdefghij", 1),
        (61, "wrap", "anywhere", "abcdefghij", 2),
        (61, "wrap", "anywhere", "abcdef", 2),
    ] {
        patch(&mut v, &mut tree, width, class, mode, text);
        assert!(!v.draw(&mut c).is_empty());
        let (mut other, mut t, mut canvas) = fresh();
        patch(&mut other, &mut t, width, class, mode, text);
        other.draw(&mut canvas);
        let button = v.doc.children(tree.root_node(&v.doc).unwrap())[0];
        if text.len() == 10 {
            let handle = v.doc.handle(button);
            if previous.is_some() {
                assert_eq!(previous, handle);
            }
            previous = handle;
        }
        let f = v.frame().unwrap();
        assert_eq!(rows(f).len(), lines);
        assert_eq!(rows(f), rows(other.frame().unwrap()));
        assert_eq!(
            f.layout.get(button).unwrap().border_box.height,
            lines as f32 * 24.0
        );
        assert_eq!(v.hit_test(3.0, 32.0) == Some(button), lines == 2);
        assert_ne!(v.hit_test(width as f32 + 2.0, 3.0), Some(button));
        assert!(pixels(&c) == pixels(&canvas));
        assert!((width as usize..200).all(|x| (0..150).all(|y| c.pixel(x, y)[0] == 255)));
        let a = v.accessibility("Fixture", true);
        assert!(a.nodes.iter().any(|(_, n)| n.label() == Some(text)));
        assert!(v.draw(&mut c).is_empty());
    }
}

#[test]
fn malformed_variables_do_not_discard_an_earlier_declaration() {
    for mode in [
        "overflow-wrap:anywhere;word-wrap:var(oops)",
        "word-break:break-all;word-break:var(--good,var(broken))",
    ] {
        let (f, _) = panel(&format!("div{{width:61px;{mode}}}"), "abcdefghij", false);
        assert_eq!(counts(&f), [5, 5]);
        assert!(f.warnings.iter().any(|w| w.contains("var")));
    }
}

#[test]
fn nested_spans_can_override_the_parent_break_policy() {
    let (f, _) = panel(
        "div{width:61px}span{overflow-wrap:anywhere}",
        "abcdefghij",
        true,
    );
    assert_eq!(counts(&f), [5, 5]);
    let (f, _) = panel(
        "div{width:61px;word-break:break-word}span{word-break:normal}",
        "abcdefghij",
        true,
    );
    assert!(counts(&f).iter().any(|n| *n >= 8));
}

#[test]
fn explicit_min_content_and_a_definite_zero_are_distinct() {
    for (mode, min) in [
        ("overflow-wrap:break-word", 120.0),
        ("overflow-wrap:anywhere", 12.0),
    ] {
        let (f, r) = panel(
            &format!("div{{width:min-content;{mode}}}"),
            "abcdefghij",
            false,
        );
        assert_eq!(r.width, min, "{mode} {:?}", f.warnings);
        let (f, _) = panel(&format!("div{{width:0;{mode}}}"), "abcdefghij", false);
        assert_eq!(counts(&f), [1; 10]);
    }
}

#[test]
fn missing_variable_does_not_hide_unrendered_diagnostic() {
    let (f, _) = panel("div{will-change:var(--missing)}", "ok", false);
    assert!(f.warnings.iter().any(|w| w.contains("no value")));
    assert!(
        f.warnings
            .iter()
            .any(|w| w.contains("will-change is parsed but not rendered"))
    );
}

#[test]
fn standalone_audit_fixture_paints_two_rows() {
    let (f, rect) = panel(include_str!("fixtures/wrapping.css"), "abcdefghij", true);
    assert!(f.warnings.is_empty());
    assert_eq!(rect.height, 48.0);
    assert_eq!(counts(&f), [5, 5]);
}
