use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element};
use latticeui::paint::Item;
use latticeui::style::cascade::Stylist;
use latticeui::text::{MAX_FONT_BYTES, SystemText};
use latticeui::{Frame, render};
use std::cell::RefCell;

fn draw(text: &mut SystemText, family: &str) -> Frame {
    let mut doc = Document::new();
    let p = doc.append(doc.root(), Element::new("p"));
    doc.append_text(p, "Ab");
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse(&format!(
        "p {{ font-family: {family}; font-size: 20px }}"
    )));
    render(&doc, &stylist, (400.0, 200.0), text).expect("render")
}

fn run_fonts(f: &Frame) -> Vec<Vec<u8>> {
    f.display_list
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Glyphs { runs, .. } => Some(runs),
            _ => None,
        })
        .flatten()
        .map(|r| r.font.data.as_ref().to_vec())
        .collect()
}

fn system_font(generic: &str) -> Vec<u8> {
    let mut text = SystemText::new();
    run_fonts(&draw(&mut text, generic))
        .into_iter()
        .next()
        .expect("a system font for the test")
}

#[test]
fn a_font_registered_under_an_alias_answers_to_that_family() {
    let bytes = system_font("monospace");
    let mut text = SystemText::new();
    let unknown = run_fonts(&draw(&mut text, "\"Lattice Alias Probe\""));
    assert!(unknown.iter().all(|f| *f != bytes));
    assert!(!text.has_family("Lattice Alias Probe"));
    assert!(text.register_font_as(bytes.clone(), "Lattice Alias Probe") > 0);
    assert!(text.has_family("Lattice Alias Probe"));
    let fonts = run_fonts(&draw(&mut text, "\"Lattice Alias Probe\""));
    assert!(!fonts.is_empty());
    assert!(fonts.iter().all(|f| *f == bytes));
}

#[test]
fn empty_oversized_and_broken_fonts_register_nothing() {
    let bytes = system_font("sans-serif");
    assert!(
        bytes.len() < MAX_FONT_BYTES,
        "the system sans-serif font is too large for this test"
    );
    let mut text = SystemText::new();
    assert_eq!(text.register_font_as(bytes.clone(), "  "), 0);
    assert!(!text.has_family("  "));
    let mut fits = bytes.clone();
    fits.resize(MAX_FONT_BYTES, 0);
    assert!(text.register_font_as(fits, "Lattice Fits Probe") > 0);
    let mut huge = bytes;
    huge.resize(MAX_FONT_BYTES + 1, 0);
    assert_eq!(text.register_font_as(huge, "Lattice Huge Probe"), 0);
    assert_eq!(
        text.register_font_as(vec![0, 1, 0, 0, 9, 9], "Lattice Broken Probe"),
        0
    );
    assert!(!text.has_family("Lattice Huge Probe"));
    assert!(!text.has_family("Lattice Broken Probe"));
}

#[test]
fn font_faces_load_from_the_first_readable_source_and_report_the_rest() {
    let bytes = system_font("sans-serif");
    let sheet = Stylesheet::parse(
        "@font-face { font-family: \"Lattice Face Probe\"; src: url(a.woff2) format(\"woff2\"), url(b.ttf) format(truetype), url(c.ttf) }
         @font-face { font-family: \"Lattice Missing Probe\"; src: url(gone.ttf), url(huge.ttf), url(junk.otf) }",
    );
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    let asked = RefCell::new(Vec::new());
    let mut text = SystemText::new();
    let warnings = text.load_font_faces(&sheet.font_faces, |source| {
        asked.borrow_mut().push(source.url.clone());
        match source.url.as_str() {
            "b.ttf" => Some(b"wOF2 pretending to be TrueType".to_vec()),
            "c.ttf" => Some(bytes.clone()),
            "huge.ttf" => {
                let mut huge = bytes.clone();
                huge.resize(MAX_FONT_BYTES + 1, 0);
                Some(huge)
            }
            "junk.otf" => Some(b"OTTO and nothing else".to_vec()),
            _ => None,
        }
    });
    assert_eq!(
        asked.into_inner(),
        vec!["b.ttf", "c.ttf", "gone.ttf", "huge.ttf", "junk.otf"]
    );
    assert!(text.has_family("Lattice Face Probe"));
    assert!(!text.has_family("Lattice Missing Probe"));
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("Lattice Missing Probe"));
}
