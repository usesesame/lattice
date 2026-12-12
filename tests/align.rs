use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element};
use latticeui::layout::FixedAdvance;
use latticeui::style::cascade::Stylist;
use latticeui::view::View;

const CSS: &str = "
.c { width: 100px; height: 100px; margin: 0 0 4px 0; position: relative }
.w { width: 99.921875px; height: 10px }
.h { height: 99.921875px; width: 10px }
.big { width: 100.078125px; height: 10px }
.ww { width: 99.84375px; height: 10px }
.s { width: 29.96875px; height: 10px }
#gc { display: grid; grid-template-columns: 99.921875px; justify-content: center }
#gi { display: grid; grid-template-columns: 100px; justify-items: center }
#g2 { display: grid; grid-template-columns: 99.921875px; justify-content: center; justify-items: center }
#gac { display: grid; grid-template-rows: 99.921875px; align-content: center }
#gai { display: grid; grid-template-rows: 100px; align-items: center }
#fj { display: flex; justify-content: center }
#fa { display: flex; align-items: center }
#fac { display: flex; flex-wrap: wrap; align-content: center }
#fsa { display: flex; justify-content: space-around }
#fse { display: flex; justify-content: space-evenly }
#fsb { display: flex; justify-content: space-between }
#fm { display: flex }
#fm > div { margin: 0 auto }
#fmv { display: flex }
#fmv > div { margin: auto 0 }
#bm > div { margin: 0 auto }
#ab > div { position: absolute; left: 0; right: 0; margin: 0 auto }
#abv > div { position: absolute; top: 0; bottom: 0; margin: auto 0 }
#gab { display: grid }
#gab > div { position: absolute; justify-self: center }
#go { display: grid; grid-template-columns: 100px; justify-items: center }
#gm { display: grid; grid-template-columns: 100px }
#gm > div { margin: 0 auto }
#fsb4 { display: flex; justify-content: space-between }
.q { width: 23.4375px; height: 10px }
#bj > div { justify-self: center }
";

type Case = (&'static str, &'static str, usize, &'static [(i64, i64)]);

#[test]
fn alignment_divides_space_in_64ths_like_webkitgtk() {
    let cases: [Case; 21] = [
        ("gc", "w", 1, &[(2, 0)]),
        ("gi", "w", 1, &[(2, 0)]),
        ("g2", "ww", 1, &[(4, 0)]),
        ("gac", "h", 1, &[(0, 2)]),
        ("gai", "h", 1, &[(0, 2)]),
        ("fj", "w", 1, &[(2, 0)]),
        ("fa", "h", 1, &[(0, 2)]),
        ("fac", "h", 1, &[(0, 2)]),
        ("fsa", "s", 3, &[(107, 0), (2240, 0), (4373, 0)]),
        ("fse", "s", 3, &[(161, 0), (2240, 0), (4319, 0)]),
        ("fsb", "s", 3, &[(0, 0), (2241, 0), (4482, 0)]),
        ("fm", "w", 1, &[(2, 0)]),
        ("fmv", "h", 1, &[(0, 2)]),
        ("bm", "w", 1, &[(2, 0)]),
        ("ab", "w", 1, &[(2, 0)]),
        ("abv", "h", 1, &[(0, 2)]),
        ("gab", "w", 1, &[(2, 0)]),
        ("go", "big", 1, &[(-2, 0)]),
        ("gm", "w", 1, &[(2, 0)]),
        ("fsb4", "q", 4, &[(0, 0), (1633, 0), (3266, 0), (4899, 0)]),
        ("bj", "w", 1, &[(2, 0)]),
    ];
    let mut css = CSS.to_string();
    let mut doc = Document::new();
    let mut built = Vec::new();
    for (id, class, n, want) in cases {
        let offsets: Vec<i64> = want
            .iter()
            .flat_map(|(x, y)| [*x, *y])
            .filter(|o| *o != 0)
            .collect();
        for (j, off) in offsets.into_iter().enumerate() {
            for (side, nudge) in [(0, -0.25), (1, 0.25)] {
                let pad = (32.0 - off as f64 + nudge).rem_euclid(64.0);
                let wrap = format!("w-{id}-{j}-{side}");
                css.push_str(&format!(
                    "#{wrap} {{ position: absolute; left: 0; top: {}px; padding: {}px 0 0 {}px }}\n",
                    built.len() * 120,
                    pad / 64.0,
                    pad / 64.0
                ));
                let w = doc.append(doc.root(), Element::new("div").id(&wrap));
                let c = doc.append(w, Element::new("div").class("c").id(id));
                let kids: Vec<_> = (0..n)
                    .map(|_| doc.append(c, Element::new("div").class(class)))
                    .collect();
                built.push((wrap, c, kids, want, pad));
            }
        }
    }
    let mut stylist = Stylist::new(MediaEnv {
        width: 400.0,
        height: 600.0,
        ..MediaEnv::default()
    });
    let sheet = Stylesheet::parse(&css);
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    stylist.add_stylesheet(sheet);
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    let f = v.frame().expect("frame");
    let at = |n| f.layout.get(n).expect("box").border_box;
    let snap = |pad: f64, off: i64| ((pad + off as f64) / 64.0).round() - (pad / 64.0).round();
    for (wrap, c, kids, want, pad) in built {
        let c = at(c);
        let got: Vec<(f64, f64)> = kids
            .iter()
            .map(|k| {
                let b = at(*k);
                (f64::from(b.x - c.x), f64::from(b.y - c.y))
            })
            .collect();
        let expected: Vec<(f64, f64)> = want
            .iter()
            .map(|(x, y)| (snap(pad, *x), snap(pad, *y)))
            .collect();
        assert_eq!(got, expected, "{wrap}");
    }
}

#[test]
fn text_widths_round_up_to_64ths_before_alignment_like_webkitgtk() {
    let css = "
.panel { display: grid; place-content: center; justify-items: center; width: 389px; height: 300px }
.icon { display: block; margin-inline: auto; width: 74px; height: 74px }
p { margin: 0; font-size: 12px; letter-spacing: 0.0252323px; line-height: 20px }
";
    let mut doc = Document::new();
    let mut icons = Vec::new();
    for inline in [false, true] {
        let panel = doc.append(doc.root(), Element::new("div").class("panel"));
        icons.push(doc.append(panel, Element::new("div").class("icon")));
        let p = doc.append(panel, Element::new("p"));
        let text = "abcdefghijklmnopqrstuvwxyzabcde";
        if inline {
            let span = doc.append(p, Element::new("span"));
            doc.append_text(span, text);
        } else {
            doc.append_text(p, text);
        }
    }
    let mut stylist = Stylist::new(MediaEnv {
        width: 800.0,
        height: 800.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    let f = v.frame().expect("frame");
    for icon in icons {
        assert_eq!(f.layout.get(icon).expect("icon").border_box.x, 157.0);
    }
}

#[test]
fn a_rounded_text_width_stays_inside_the_room_it_fits() {
    let css = "
.room { width: 100.005px }
p { margin: 0; width: fit-content; font-size: 10px; letter-spacing: 0.0002px; line-height: 20px }
";
    let mut doc = Document::new();
    let room = doc.append(doc.root(), Element::new("div").class("room"));
    let p = doc.append(room, Element::new("p"));
    doc.append_text(p, "abcdefghijklmnopqrst");
    let mut stylist = Stylist::new(MediaEnv {
        width: 800.0,
        height: 800.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    let w = v
        .frame()
        .expect("frame")
        .layout
        .exact_content_width(p)
        .expect("width");
    assert!((100.004..=100.005).contains(&w), "{w}");
}
