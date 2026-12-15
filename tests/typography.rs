use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    dom::{Document, Element},
    paint::Item,
    render,
    style::cascade::Stylist,
    text::{GlyphRun, SystemText},
};

fn font() -> SystemText {
    let mut font = SystemText::new();
    assert_eq!(
        font.register_font(include_bytes!("fonts/wrap.ttf").to_vec()),
        1
    );
    assert_eq!(
        font.register_font_as(
            include_bytes!("fonts/spline-sans-mono-latin-wght-normal.woff2").to_vec(),
            "Axes"
        ),
        1
    );
    font
}

fn runs(font: &mut SystemText, css: &str, nested: bool) -> Vec<GlyphRun> {
    let mut d = Document::new();
    let p = d.append(d.root(), Element::new("div"));
    d.append_text(p, "12");
    if nested {
        let n = d.append(p, Element::new("span"));
        d.append_text(n, "12");
    }
    let mut s = Stylist::new(MediaEnv::default());
    s.add_stylesheet(Stylesheet::parse(&format!(
        ":root{{font-family:'Wrap Fixture';font-size:20px;{css}}}"
    )));
    let f = render(&d, &s, (200., 80.), font).unwrap();
    f.display_list
        .items
        .into_iter()
        .filter_map(|i| {
            if let Item::Glyphs { runs, .. } = i {
                Some(runs)
            } else {
                None
            }
        })
        .flatten()
        .collect()
}

#[test]
fn tabular_variants_reach_direct_and_inline_layout() {
    let mut font = font();
    for nested in [false, true] {
        let plain = runs(&mut font, "", nested);
        let tab = runs(
            &mut font,
            "--num:tabular-nums;font-variant-numeric:var(--num);font-variant-numeric:broken",
            nested,
        );
        assert_eq!(
            tab.iter().map(|r| r.glyphs.len()).sum::<usize>(),
            if nested { 4 } else { 2 }
        );
        for r in &tab {
            assert_ne!(r.glyphs[0].id, plain[0].glyphs[0].id);
            assert_eq!(r.glyphs[1].x - r.glyphs[0].x, 16.);
        }
        assert_eq!(
            runs(
                &mut font,
                "font-variant-numeric:tabular-nums;font-feature-settings:'tnum' off",
                nested
            ),
            plain
        );
    }
}

#[test]
fn variation_coordinates_change_on_reused_shapers() {
    let mut font = font();
    for nested in [false, true] {
        let plain = runs(&mut font, "font-family:Axes", nested);
        let css = "font-family:Axes;--axes:'wght' 600;font-variation-settings:var(--axes);font-variation-settings:'bad' 200";
        let varied = runs(&mut font, css, nested);
        assert!(
            varied
                .iter()
                .all(|r| r.coords != plain[0].coords && r.coords.iter().any(|c| *c > 0)),
            "{:?}",
            varied[0].coords
        );
        assert_eq!(
            runs(
                &mut font,
                &format!(
                    "{css};font-variation-settings:{}",
                    vec!["'wght' 300"; 65].join(",")
                ),
                nested
            ),
            varied
        );
        assert_eq!(
            runs(
                &mut font,
                "font-family:Axes;font-variation-settings:normal",
                nested
            ),
            plain
        );
    }
}

#[test]
fn synthesis_none_suppresses_artificial_italic() {
    let mut font = font();
    for nested in [false, true] {
        let plain = runs(&mut font, "font-style:italic", nested);
        assert!(plain[0].skew.is_some());
        let no = runs(&mut font, "font-style:italic;font-synthesis:none", nested);
        assert!(no.iter().all(|r| r.skew.is_none() && !r.embolden));
    }
}
