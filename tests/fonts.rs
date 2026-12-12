use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element};
use latticeui::paint::Item;
use latticeui::style::cascade::Stylist;
use latticeui::text::{MAX_FONT_BYTES, SystemText};
use latticeui::{Frame, render};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};

struct Largest;

thread_local! {
    static LARGEST: Cell<usize> = const { Cell::new(0) };
}

fn note(size: usize) {
    let _ = LARGEST.try_with(|c| c.set(c.get().max(size)));
}

unsafe impl GlobalAlloc for Largest {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note(new_size);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOC: Largest = Largest;

fn declared_woff2(table_length: u32, compressed: usize) -> Vec<u8> {
    let mut length = Vec::new();
    let mut rest = table_length;
    loop {
        length.insert(0, (rest & 0x7f) as u8);
        rest >>= 7;
        if rest == 0 {
            break;
        }
    }
    let last = length.len() - 1;
    for byte in &mut length[..last] {
        *byte |= 0x80;
    }
    let directory = 1 + length.len();
    let total = (48 + directory + compressed).div_ceil(4) * 4;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"wOF2");
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&(total as u32).to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&(table_length + 12 + 16).to_be_bytes());
    out.extend_from_slice(&(compressed as u32).to_be_bytes());
    out.extend_from_slice(&[0; 24]);
    out.push(0);
    out.extend_from_slice(&length);
    out.resize(total, 0x5a);
    out
}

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
        vec![
            "a.woff2", "b.ttf", "c.ttf", "gone.ttf", "huge.ttf", "junk.otf"
        ]
    );
    assert!(text.has_family("Lattice Face Probe"));
    assert!(!text.has_family("Lattice Missing Probe"));
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("Lattice Missing Probe"));
}

const MONO_WOFF2: &[u8] = include_bytes!("fonts/spline-sans-mono-latin-wght-normal.woff2");

#[test]
fn a_woff2_font_decodes_to_a_font_that_draws_text() {
    let decoded = latticeui::text::decode_font(MONO_WOFF2.to_vec()).expect("decoded");
    assert!(decoded.len() > MONO_WOFF2.len());
    assert!(decoded.starts_with(&[0, 1, 0, 0]) || decoded.starts_with(b"true"));
    let font = skrifa::FontRef::new(&decoded).expect("font");
    use skrifa::raw::TableProvider;
    assert!(font.glyf().is_ok() && font.loca(None).is_ok() && font.fvar().is_ok());
    let mut text = SystemText::new();
    assert!(text.register_font_as(MONO_WOFF2.to_vec(), "Lattice Woff2 Probe") > 0);
    let drawn = run_fonts(&draw(&mut text, "\"Lattice Woff2 Probe\""));
    assert!(!drawn.is_empty());
    assert!(drawn.iter().all(|f| *f == decoded));
}

#[test]
fn damaged_woff2_input_fails_closed() {
    let mut text = SystemText::new();
    assert_eq!(text.register_font(b"wOF2".to_vec()), 0);
    assert_eq!(
        text.register_font(b"wOF2 and then nothing useful".to_vec()),
        0
    );
    for cut in (4..MONO_WOFF2.len()).step_by(97) {
        assert!(
            latticeui::text::decode_font(MONO_WOFF2[..cut].to_vec()).is_none(),
            "truncated at {cut}"
        );
    }
    let mut flipped = 0;
    for at in (0..MONO_WOFF2.len()).step_by(61) {
        let mut bytes = MONO_WOFF2.to_vec();
        bytes[at] ^= 0xa5;
        if let Some(out) = latticeui::text::decode_font(bytes) {
            assert!(out.len() <= MAX_FONT_BYTES);
        } else {
            flipped += 1;
        }
    }
    assert!(flipped > 0);
    for at in 4..48 {
        let mut bytes = MONO_WOFF2.to_vec();
        bytes[at] = 0xff;
        if let Some(out) = latticeui::text::decode_font(bytes) {
            assert!(out.len() <= MAX_FONT_BYTES, "header byte {at}");
        }
    }
}

#[test]
fn oversized_woff2_input_is_refused_before_decoding() {
    let mut huge = MONO_WOFF2.to_vec();
    huge.resize(MAX_FONT_BYTES + 1, 0);
    let started = std::time::Instant::now();
    assert!(latticeui::text::decode_font(huge.clone()).is_none());
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    let mut text = SystemText::new();
    assert_eq!(text.register_font(huge), 0);
    assert!(latticeui::text::decode_font(vec![0; 16]).is_some());
}

#[test]
fn a_woff2_font_face_loads_through_the_fetch_function() {
    let sheet = Stylesheet::parse(
        "@font-face { font-family: \"Lattice Woff2 Face\"; src: url(m.woff2) format(\"woff2-variations\") }
         @font-face { font-family: \"Lattice Woff1 Face\"; src: url(m.woff) format(\"woff\") }",
    );
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    let asked = RefCell::new(Vec::new());
    let mut text = SystemText::new();
    let warnings = text.load_font_faces(&sheet.font_faces, |source| {
        asked.borrow_mut().push(source.url.clone());
        Some(MONO_WOFF2.to_vec())
    });
    assert_eq!(asked.into_inner(), vec!["m.woff2"]);
    assert!(text.has_family("Lattice Woff2 Face"));
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("Lattice Woff1 Face"));
}

#[test]
fn a_woff2_that_declares_tables_over_the_cap_allocates_nothing_for_them() {
    let declared = MAX_FONT_BYTES as u32 + (8 << 20);
    for font in [
        declared_woff2(declared, 500_000),
        declared_woff2(declared, 410_000),
    ] {
        LARGEST.with(|c| c.set(0));
        assert!(latticeui::text::decode_font(font).is_none());
        let largest = LARGEST.with(Cell::get);
        assert!(largest < 1 << 20, "{largest}");
    }
}

#[test]
fn baselines_land_on_the_pixel_webkitgtk_picks() {
    let decoded = latticeui::text::decode_font(MONO_WOFF2.to_vec()).expect("decoded");
    let font = skrifa::FontRef::new(&decoded).expect("font");
    use skrifa::MetadataProvider;
    for size in [13.0f32, 14.5, 15.0] {
        let m = font.metrics(
            skrifa::instance::Size::new(size),
            skrifa::instance::LocationRef::default(),
        );
        let (ascent, descent) = (m.ascent.round(), (-m.descent).round());
        let line = size * 1.35;
        for pad in [10.0f32, 10.25, 10.45, 10.55, 10.8] {
            let mut text = SystemText::new();
            text.register_font_as(MONO_WOFF2.to_vec(), "Lattice Baseline Probe");
            let mut doc = Document::new();
            let body = doc.append(doc.root(), Element::new("body"));
            doc.append(body, Element::new("div"));
            let p = doc.append(body, Element::new("p"));
            doc.append_text(p, "Ab Ab Ab");
            let q = doc.append(body, Element::new("p"));
            let span = doc.append(q, Element::new("span"));
            doc.append_text(span, "Ab Ab Ab");
            let mut stylist = Stylist::new(MediaEnv::default());
            stylist.add_stylesheet(Stylesheet::parse(&format!(
                "body {{ margin: 0 }} div {{ height: {pad}px }} p {{ margin: 0; width: 1px; font-family: \"Lattice Baseline Probe\"; font-size: {size}px; line-height: 1.35 }}"
            )));
            let f = render(&doc, &stylist, (400.0, 400.0), &mut text).expect("render");
            let mut drawn: Vec<f32> = f
                .display_list
                .items
                .iter()
                .flat_map(|i| match i {
                    Item::Glyphs { y, runs, .. } => runs
                        .iter()
                        .flat_map(|r| r.glyphs.iter().map(|g| (y + g.y).round()))
                        .collect(),
                    _ => Vec::new(),
                })
                .collect();
            drawn.sort_by(f32::total_cmp);
            drawn.dedup();
            let expected: Vec<f32> = (0..6)
                .map(|k| (pad + k as f32 * line + (line - ascent - descent) / 2.0 + ascent).round())
                .collect();
            assert_eq!(drawn, expected, "size {size} pad {pad}");
        }
    }
}
