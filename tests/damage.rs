use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId, State};
use latticeui::layout::Rect;
use latticeui::paint::{DisplayList, Item, Radii};
use latticeui::raster::{Canvas, PixelRect};
use latticeui::style::cascade::Stylist;
use latticeui::style::value::Rgba;
use latticeui::text::SystemText;
use latticeui::view::View;

const CSS: &str = "
:root { background-color: #f4f1ea; font-size: 13px; color: #222 }
.page { display: flex; gap: 8px; padding: 8px }
.col { display: flex; flex-direction: column; gap: 6px; width: 140px }
.card { padding: 6px; border-radius: 8px; background-color: white; border: 1px solid #ccc;
  box-shadow: 0 2px 6px rgba(0, 0, 0, .25) }
.card.on { background-color: #dfe; box-shadow: 0 4px 12px rgba(0, 0, 0, .4); padding: 10px }
.card:hover { border-color: #3b6e5a }
.list { height: 120px; overflow-y: auto; border-radius: 10px; background-color: #fff }
.row { padding: 4px 8px; border-bottom: 1px solid #eee }
.row.on { background-image: linear-gradient(90deg, #fde, #def); font-style: italic; font-size: 18px }
.row:hover { background-color: #eef }
.fade { opacity: .5 }
.round { overflow: hidden; border-radius: 16px; height: 50px; background-color: #333; color: #fff }
button { border: 1px solid #999; border-radius: 4px; padding: 2px 6px; background-color: #eee }
button:focus-visible { outline: 2px solid #36c; outline-offset: 2px }
.on .label { color: #a00 }
";

struct Page {
    elements: Vec<NodeId>,
    texts: Vec<NodeId>,
    list: NodeId,
    rows: Vec<NodeId>,
    buttons: Vec<NodeId>,
}

fn build(doc: &mut Document) -> Page {
    let mut elements = Vec::new();
    let mut texts = Vec::new();
    let page = doc.append(doc.root(), Element::new("div").class("page"));
    let left = doc.append(page, Element::new("div").class("col"));
    let mut buttons = Vec::new();
    for i in 0..3 {
        let card = doc.append(left, Element::new("div").class("card"));
        let label = doc.append(card, Element::new("span").class("label"));
        texts.push(doc.append_text(label, &format!("Card number {i} Šiaurė")));
        let b = doc.append(card, Element::new("button"));
        texts.push(doc.append_text(b, "Open"));
        buttons.push(b);
        elements.push(card);
    }
    let round = doc.append(left, Element::new("div").class("round"));
    texts.push(doc.append_text(round, "Clipped by a rounded box with long text"));
    elements.push(round);
    let right = doc.append(page, Element::new("div").class("col"));
    let list = doc.append(right, Element::new("div").class("list"));
    let mut rows = Vec::new();
    for i in 0..14 {
        let row = doc.append(list, Element::new("div").class("row"));
        texts.push(doc.append_text(row, &format!("Row {i} with ąčęėįšųūž")));
        rows.push(row);
    }
    let fade = doc.append(right, Element::new("div").class("fade card"));
    texts.push(doc.append_text(fade, "Half visible"));
    elements.push(fade);
    elements.push(left);
    elements.extend(&rows);
    Page {
        elements,
        texts,
        list,
        rows,
        buttons,
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[(self.next() % v.len() as u64) as usize]
    }
}

fn pixels(c: &Canvas) -> Vec<u8> {
    let mut out = Vec::new();
    c.write_argb8888(&mut out);
    out
}

fn full(v: &View<SystemText>, w: usize, h: usize, scale: f32) -> Vec<u8> {
    let mut c = Canvas::new(w, h, scale, Rgba::WHITE);
    c.draw(&v.frame().expect("frame").display_list);
    pixels(&c)
}

fn toggle(doc: &mut Document, n: NodeId, class: &str) {
    let mut classes = doc.element(n).expect("element").classes.clone();
    if let Some(i) = classes.iter().position(|c| c == class) {
        classes.remove(i);
    } else {
        classes.push(class.to_string());
    }
    doc.set_classes(n, &classes);
}

fn run(scale: f32, seed: u64) {
    let (vw, vh) = (320.0, 220.0);
    let (w, h) = ((vw * scale) as usize, (vh * scale) as usize);
    let mut doc = Document::new();
    let mut page = build(&mut doc);
    let mut stylist = Stylist::new(MediaEnv {
        width: vw,
        height: vh,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(CSS));
    let mut v = View::new(doc, stylist, SystemText::new());
    let mut canvas = Canvas::new(w, h, scale, Rgba::WHITE);
    let first = v.draw(&mut canvas);
    assert_eq!(first, vec![canvas.full()]);
    let mut rng = Rng(seed);
    let mut partial_steps = 0;
    for step in 0..120 {
        let what = rng.next() % 8;
        match what {
            0 => {
                let n = rng.pick(&page.elements);
                let on = !v.doc.state(n).contains(State::HOVER);
                v.doc.set_state(n, State::HOVER, on);
            }
            1 => {
                let n = rng.pick(&page.elements);
                toggle(&mut v.doc, n, "on");
            }
            2 => {
                let t = rng.pick(&page.texts);
                let words = [
                    "Open",
                    "Žiema",
                    "a much longer label that wraps",
                    "",
                    "Ελληνικά",
                ];
                v.doc.set_text(t, rng.pick(&words));
            }
            3 => {
                let dy = rng.pick(&[-50.0, -7.5, 13.0, 40.0, 500.0]);
                v.scroll_by(page.list, 0.0, dy);
            }
            4 if page.rows.len() > 2 => {
                let r = rng.pick(&page.rows);
                v.doc.remove(r).expect("remove");
                page.rows.retain(|x| *x != r);
                page.elements.retain(|x| *x != r);
            }
            5 => {
                let row = v.doc.append(page.list, Element::new("div").class("row"));
                page.texts.push(v.doc.append_text(row, "New row"));
                page.rows.push(row);
                page.elements.push(row);
            }
            6 => {
                let n = rng.pick(&page.elements);
                toggle(&mut v.doc, n, "fade");
            }
            _ => {
                let b = rng.pick(&page.buttons);
                v.focus(Some(b), true);
            }
        }
        let areas = v.draw(&mut canvas);
        if areas != vec![canvas.full()] {
            partial_steps += 1;
        }
        assert!(areas.len() <= 16, "step {step}: {} areas", areas.len());
        let want = full(&v, w, h, scale);
        let got = pixels(&canvas);
        if got != want {
            let bad = got
                .chunks(4)
                .zip(want.chunks(4))
                .position(|(a, b)| a != b)
                .expect("a difference");
            panic!(
                "scale {scale}, seed {seed}, step {step} after change {what}: first wrong pixel at {},{} areas {areas:?}",
                bad % w,
                bad / w
            );
        }
        assert!(
            v.draw(&mut canvas).is_empty(),
            "step {step}: a second draw changed something"
        );
    }
    assert!(partial_steps > 40, "only {partial_steps} partial redraws");
}

#[test]
fn partial_redraws_match_a_full_redraw_at_scale_one() {
    run(1.0, 0x1234_5678_9abc_def1);
    run(1.0, 0x0fed_cba9_8765_4321);
}

#[test]
fn partial_redraws_match_a_full_redraw_at_fractional_scale() {
    run(1.5, 0x5555_aaaa_3333_cccc);
    run(1.25, 0x1357_9bdf_2468_ace0);
}

fn small_view() -> (View<SystemText>, NodeId) {
    let mut doc = Document::new();
    let page = build(&mut doc);
    let mut stylist = Stylist::new(MediaEnv {
        width: 320.0,
        height: 220.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(CSS));
    (View::new(doc, stylist, SystemText::new()), page.elements[0])
}

#[test]
fn a_canvas_that_changed_behind_the_view_gets_a_full_redraw() {
    let (mut v, card) = small_view();
    let mut canvas = Canvas::new(320, 220, 1.0, Rgba::WHITE);
    v.draw(&mut canvas);
    assert!(v.draw(&mut canvas).is_empty());
    let mut other = Canvas::new(320, 220, 1.0, Rgba::WHITE);
    assert_eq!(v.draw(&mut other), vec![other.full()]);
    canvas.draw(&DisplayList::default());
    assert_eq!(v.draw(&mut canvas), vec![canvas.full()]);
    canvas.reset(320, 220, 1.0, Rgba::WHITE);
    assert_eq!(v.draw(&mut canvas), vec![canvas.full()]);
    canvas.ensure(320, 220, 1.0, Rgba::WHITE);
    assert!(v.draw(&mut canvas).is_empty());
    canvas.ensure(320, 220, 2.0, Rgba::WHITE);
    assert_eq!(v.draw(&mut canvas).len(), 1);
    v.doc.set_state(card, State::HOVER, true);
    let areas = v.draw(&mut canvas);
    assert!(
        !areas.is_empty() && areas != vec![canvas.full()],
        "{areas:?}"
    );
}

#[test]
fn a_change_to_most_of_the_window_redraws_it_whole() {
    let (mut v, _) = small_view();
    let mut canvas = Canvas::new(320, 220, 1.0, Rgba::WHITE);
    v.draw(&mut canvas);
    let root = v.doc.root();
    v.doc.set_inline_style(root, Some("background-color: #123"));
    assert_eq!(v.draw(&mut canvas), vec![canvas.full()]);
}

#[test]
fn bad_bounds_cover_the_canvas_and_unbalanced_clips_stay_in_their_area() {
    let canvas = Canvas::new(100, 80, 1.0, Rgba::WHITE);
    let nan = Rect {
        x: f32::NAN,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    };
    assert_eq!(canvas.to_pixels(nan), Some(canvas.full()));
    let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
    let clip = Item::PushClip {
        rect: Rect {
            x: 50.0,
            y: 50.0,
            width: 20.0,
            height: 20.0,
        },
        radii: Radii::default(),
    };
    let fill = Item::Fill {
        rect: Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 80.0,
        },
        radii: Radii::default(),
        color: red,
    };
    let areas = [
        PixelRect {
            x: 0,
            y: 0,
            width: 20,
            height: 20,
        },
        PixelRect {
            x: 50,
            y: 50,
            width: 20,
            height: 20,
        },
    ];
    for items in [
        vec![clip.clone(), fill.clone()],
        vec![clip.clone(), Item::PushLayer { opacity: 1.0 }, fill.clone()],
    ] {
        let list = DisplayList {
            items,
            hits: Vec::new(),
            warnings: Vec::new(),
        };
        let mut c = Canvas::new(100, 80, 1.0, Rgba::WHITE);
        c.redraw(&list, &areas);
        assert_eq!(c.pixel(5, 5), [255, 255, 255, 255]);
        assert_eq!(c.pixel(60, 60), [255, 0, 0, 255]);
        assert_eq!(c.pixel(80, 75), [255, 255, 255, 255]);
        let mut whole = Canvas::new(100, 80, 1.0, Rgba::WHITE);
        whole.draw(&list);
        assert_eq!(whole.pixel(60, 60), [255, 0, 0, 255]);
        assert_eq!(whole.pixel(5, 5), [255, 255, 255, 255]);
    }
}

fn changed(
    css: &str,
    build: impl FnOnce(&mut Document) -> Vec<NodeId>,
    change: impl FnOnce(&mut View<SystemText>, &[NodeId]),
) -> Vec<PixelRect> {
    let (w, h) = (320, 220);
    let mut doc = Document::new();
    let nodes = build(&mut doc);
    let mut stylist = Stylist::new(MediaEnv {
        width: w as f32,
        height: h as f32,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut v = View::new(doc, stylist, SystemText::new());
    let mut canvas = Canvas::new(w, h, 1.0, Rgba::WHITE);
    v.draw(&mut canvas);
    change(&mut v, &nodes);
    let areas = v.draw(&mut canvas);
    assert!(
        pixels(&canvas) == full(&v, w, h, 1.0),
        "wrong pixels after {areas:?}"
    );
    areas
}

fn small(areas: &[PixelRect]) -> bool {
    !areas.is_empty() && areas.iter().map(|a| a.width * a.height).sum::<usize>() < 320 * 220 / 2
}

#[test]
fn glyphs_that_change_without_moving_and_ink_outside_the_advance_are_redrawn() {
    let areas = changed(
        ".m { font-family: monospace; font-size: 40px; margin: 40px }",
        |d| {
            let m = d.append(d.root(), Element::new("div").class("m"));
            vec![d.append_text(m, "ab")]
        },
        |v, n| v.doc.set_text(n[0], "ba"),
    );
    assert!(small(&areas), "{areas:?}");
    for (text, style) in [
        ("Ž", "font-family: sans-serif"),
        ("fjf", "font-family: serif; font-style: italic"),
    ] {
        let css = format!(
            ".t {{ {style}; font-size: 56px; line-height: 20px; margin: 50px; color: #000 }} .t.on {{ color: #c00 }}"
        );
        let areas = changed(
            &css,
            |d| {
                let t = d.append(d.root(), Element::new("div").class("t"));
                d.append_text(t, text);
                vec![t]
            },
            |v, n| toggle(&mut v.doc, n[0], "on"),
        );
        assert!(small(&areas), "{text}: {areas:?}");
    }
}

#[test]
fn an_opacity_change_redraws_the_whole_layer() {
    let areas = changed(
        ".l { opacity: .5; margin: 20px; width: 120px } .l.on { opacity: .8 } .b { height: 30px; background-color: #048 }",
        |d| {
            let l = d.append(d.root(), Element::new("div").class("l"));
            d.append(l, Element::new("div").class("b"));
            d.append(l, Element::new("div").class("b"));
            vec![l]
        },
        |v, n| toggle(&mut v.doc, n[0], "on"),
    );
    assert!(small(&areas), "{areas:?}");
}

#[test]
fn many_scattered_changes_are_all_redrawn_and_a_large_one_redraws_the_window() {
    for count in [24, 80] {
        let areas = changed(
            ".g { display: flex; flex-wrap: wrap; gap: 14px; padding: 4px } .c { width: 4px; height: 4px; background-color: #ddd } .c.on { background-color: #900 }",
            |d| {
                let g = d.append(d.root(), Element::new("div").class("g"));
                (0..count)
                    .map(|_| d.append(g, Element::new("div").class("c")))
                    .collect()
            },
            |v, n| {
                for c in n {
                    toggle(&mut v.doc, *c, "on");
                }
            },
        );
        assert!(areas.len() <= 16 && small(&areas), "{count}: {areas:?}");
    }
    let areas = changed(
        ".big { width: 300px; height: 150px; background-color: #ddd } .big.on { background-color: #900 }",
        |d| vec![d.append(d.root(), Element::new("div").class("big"))],
        |v, n| toggle(&mut v.doc, n[0], "on"),
    );
    assert_eq!(
        areas,
        vec![PixelRect {
            x: 0,
            y: 0,
            width: 320,
            height: 220
        }]
    );
}

#[test]
fn a_page_with_no_background_clears_what_it_redraws_and_blends_nothing_twice() {
    let css =
        ".a { margin: 10px; width: 60px; height: 40px; background-color: rgba(0, 0, 200, .4) }
        .s { margin: 10px; width: 60px; height: 40px; box-shadow: 0 4px 10px rgba(0, 0, 0, .5) }
        .a.on { background-color: rgba(200, 0, 0, .3) }";
    let areas = changed(
        css,
        |d| {
            let a = d.append(d.root(), Element::new("div").class("a"));
            d.append(d.root(), Element::new("div").class("s"));
            let b = d.append(d.root(), Element::new("div").class("a"));
            vec![a, b]
        },
        |v, n| {
            toggle(&mut v.doc, n[0], "on");
            v.doc.remove(n[1]).expect("remove");
        },
    );
    assert!(small(&areas), "{areas:?}");
}

#[test]
fn unshaped_text_that_changes_only_its_string_is_damaged() {
    let text = |s: &str| DisplayList {
        items: vec![Item::Text {
            rect: Rect {
                x: 10.0,
                y: 10.0,
                width: 40.0,
                height: 16.0,
            },
            text: s.into(),
            color: Rgba::new(0.0, 0.0, 0.0, 1.0),
            font_size: 13.0,
            font_weight: 400.0,
            font_family: Vec::new(),
        }],
        hits: Vec::new(),
        warnings: Vec::new(),
    };
    let view = (320.0, 220.0);
    let mut canvas = Canvas::new(320, 220, 1.0, Rgba::WHITE);
    let surface = canvas.surface_info();
    let a = latticeui::damage::summarize(&text("ab"), surface, &mut canvas.ink_metrics());
    let b = latticeui::damage::summarize(&text("ba"), surface, &mut canvas.ink_metrics());
    assert!(!latticeui::damage::diff(&a, &b, view).is_empty());
    assert!(latticeui::damage::diff(&a, &a, view).is_empty());
}

#[test]
fn a_canvas_larger_than_the_viewport_is_kept_in_step_outside_it() {
    let mut doc = Document::new();
    let far = doc.append(doc.root(), Element::new("div").class("far"));
    let mut stylist = Stylist::new(MediaEnv {
        width: 200.0,
        height: 150.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(
        ".far { margin-left: 250px; margin-top: 170px; width: 40px; height: 30px; background-color: #ccc } .far.on { background-color: #900 }",
    ));
    let mut v = View::new(doc, stylist, SystemText::new());
    let mut canvas = Canvas::new(320, 220, 1.0, Rgba::WHITE);
    v.draw(&mut canvas);
    toggle(&mut v.doc, far, "on");
    let areas = v.draw(&mut canvas);
    assert!(!areas.is_empty());
    assert!(pixels(&canvas) == full(&v, 320, 220, 1.0), "{areas:?}");
}

fn list(items: Vec<Item>) -> DisplayList {
    DisplayList {
        items,
        hits: Vec::new(),
        warnings: Vec::new(),
    }
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn fill(r: Rect, color: Rgba) -> Item {
    Item::Fill {
        rect: r,
        radii: Radii::default(),
        color,
    }
}

fn partial_after(
    old: &DisplayList,
    new: &DisplayList,
    w: usize,
    h: usize,
) -> (Canvas, Vec<PixelRect>) {
    let mut canvas = Canvas::new(w, h, 1.0, Rgba::WHITE);
    canvas.redraw(old, &[canvas.full()]);
    let view = (w as f32, h as f32);
    let surface = canvas.surface_info();
    let before = latticeui::damage::summarize(old, surface, &mut canvas.ink_metrics());
    let after = latticeui::damage::summarize(new, surface, &mut canvas.ink_metrics());
    let areas: Vec<PixelRect> = match latticeui::damage::diff(&before, &after, view) {
        latticeui::damage::Damage::Full => vec![canvas.full()],
        latticeui::damage::Damage::Rects(r) => {
            r.into_iter().filter_map(|r| canvas.to_pixels(r)).collect()
        }
    };
    canvas.redraw(new, &areas);
    (canvas, areas)
}

fn whole(list: &DisplayList, w: usize, h: usize) -> Vec<u8> {
    let mut c = Canvas::new(w, h, 1.0, Rgba::WHITE);
    c.draw(list);
    pixels(&c)
}

#[test]
fn an_item_whose_surrounding_clip_or_layer_changed_is_redrawn_at_the_same_index() {
    let clip = Item::PushClip {
        rect: rect(20.0, 20.0, 100.0, 100.0),
        radii: Radii([30.0; 4]),
    };
    let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
    let f = fill(rect(20.0, 20.0, 100.0, 100.0), red);
    let dot = |x: f32, c: Rgba| fill(rect(x, 150.0, 4.0, 4.0), c);
    let green = Rgba::new(0.0, 0.6, 0.0, 1.0);
    let blue = Rgba::new(0.0, 0.0, 1.0, 1.0);
    let old = list(vec![
        clip.clone(),
        dot(200.0, blue),
        f.clone(),
        Item::PopClip,
        dot(250.0, blue),
    ]);
    let new = list(vec![
        clip,
        Item::PopClip,
        f.clone(),
        dot(250.0, green),
        dot(260.0, green),
    ]);
    let (canvas, areas) = partial_after(&old, &new, 320, 220);
    assert!(pixels(&canvas) == whole(&new, 320, 220), "{areas:?}");

    let layer = Item::PushLayer { opacity: 0.4 };
    let old = list(vec![
        layer.clone(),
        dot(200.0, blue),
        f.clone(),
        Item::PopLayer,
        dot(250.0, blue),
    ]);
    let new = list(vec![
        layer.clone(),
        Item::PopLayer,
        f.clone(),
        dot(250.0, green),
        dot(260.0, green),
    ]);
    let (canvas, areas) = partial_after(&old, &new, 320, 220);
    assert!(pixels(&canvas) == whole(&new, 320, 220), "{areas:?}");

    let under = fill(rect(20.0, 20.0, 100.0, 100.0), blue);
    let old = list(vec![
        layer.clone(),
        under.clone(),
        f.clone(),
        Item::PopLayer,
    ]);
    let new = list(vec![layer, under, Item::PopLayer, f]);
    let (canvas, areas) = partial_after(&old, &new, 320, 220);
    assert!(pixels(&canvas) == whole(&new, 320, 220), "{areas:?}");
}

#[test]
fn extra_pops_never_free_a_redraw_from_its_area_or_a_layer_from_its_clip() {
    let glass = Rgba::new(0.0, 0.0, 1.0, 0.5);
    let area = [PixelRect {
        x: 10,
        y: 10,
        width: 10,
        height: 10,
    }];
    for items in [
        vec![Item::PopClip, fill(rect(0.0, 0.0, 100.0, 80.0), glass)],
        vec![
            Item::PushClip {
                rect: rect(0.0, 0.0, 30.0, 30.0),
                radii: Radii::default(),
            },
            Item::PushLayer { opacity: 0.5 },
            Item::PopClip,
            fill(rect(0.0, 0.0, 100.0, 80.0), glass),
            Item::PopLayer,
        ],
    ] {
        let items = list(items);
        let want = whole(&items, 100, 80);
        let mut part = Canvas::new(100, 80, 1.0, Rgba::WHITE);
        part.draw(&items);
        part.redraw(&items, &area);
        assert!(pixels(&part) == want);
        if items.items.len() > 2 {
            assert_eq!(part.pixel(50, 50), [255, 255, 255, 255]);
        }
    }
}

#[test]
fn a_layer_inside_a_clip_past_the_canvas_edge_draws_nothing_and_never_panics() {
    let glass = Rgba::new(0.0, 0.0, 1.0, 0.5);
    for clip in [
        rect(150.0, 60.0, 20.0, 30.0),
        rect(150.0, 90.0, 20.0, 30.0),
        rect(10.0, 95.0, 20.0, 30.0),
    ] {
        let items = list(vec![
            Item::PushClip {
                rect: clip,
                radii: Radii::default(),
            },
            Item::PushLayer { opacity: 0.5 },
            fill(rect(0.0, 0.0, 200.0, 200.0), glass),
            Item::PopLayer,
            Item::PopClip,
        ]);
        let mut canvas = Canvas::new(100, 80, 1.0, Rgba::WHITE);
        canvas.draw(&items);
        canvas.redraw(
            &items,
            &[PixelRect {
                x: 0,
                y: 0,
                width: 100,
                height: 80,
            }],
        );
        assert!(pixels(&canvas) == whole(&list(Vec::new()), 100, 80));
    }
}

#[test]
fn a_small_partial_redraw_under_opacity_layers_costs_less_than_a_full_one() {
    let (w, h) = (1600, 1000);
    let mut items = Vec::new();
    for i in 0..4 {
        items.push(Item::PushLayer { opacity: 0.5 });
        items.push(fill(
            rect(100.0 * i as f32, 100.0, 50.0, 50.0),
            Rgba::new(0.0, 0.0, 1.0, 1.0),
        ));
        items.push(Item::PopLayer);
    }
    let items = list(items);
    let areas: Vec<PixelRect> = (0..16)
        .map(|i| PixelRect {
            x: 90 * i + 5,
            y: 700,
            width: 8,
            height: 8,
        })
        .collect();
    let mut canvas = Canvas::new(w, h, 1.0, Rgba::WHITE);
    let start = std::time::Instant::now();
    canvas.redraw(&items, &[canvas.full()]);
    let full_time = start.elapsed();
    let start = std::time::Instant::now();
    canvas.redraw(&items, &areas);
    let part = start.elapsed();
    assert!(
        part < full_time,
        "16 small areas took {part:?}, the full canvas took {full_time:?}"
    );
}

#[test]
fn a_glyph_wider_than_its_neighbours_is_redrawn_in_full() {
    for (family, text) in [
        ("Noto Serif", "\u{2E3B}"),
        ("serif", "\u{FDFD}"),
        ("sans-serif", "W\u{2E3B}"),
    ] {
        let css = format!(
            ".t {{ font-family: \"{family}\"; font-size: 40px; margin: 20px; color: #000 }} .t.on {{ color: #c00 }}"
        );
        changed(
            &css,
            |d| {
                let t = d.append(d.root(), Element::new("div").class("t"));
                d.append_text(t, text);
                vec![t]
            },
            |v, n| toggle(&mut v.doc, n[0], "on"),
        );
    }
}

#[test]
fn a_clip_inside_a_changed_layer_damages_only_what_the_layer_paints() {
    let screen = rect(0.0, 0.0, 320.0, 220.0);
    let clip = |r: Rect| Item::PushClip {
        rect: r,
        radii: Radii::default(),
    };
    let blue = Rgba::new(0.0, 0.0, 1.0, 1.0);
    let page = |opacity: f32| {
        list(vec![
            fill(screen, Rgba::WHITE),
            Item::PushLayer { opacity },
            clip(screen),
            clip(rect(10.0, 10.0, 300.0, 200.0)),
            fill(rect(40.0, 50.0, 30.0, 20.0), blue),
            Item::PopClip,
            Item::PopClip,
            Item::PopLayer,
        ])
    };
    let (canvas, areas) = partial_after(&page(0.3), &page(0.6), 320, 220);
    assert!(pixels(&canvas) == whole(&page(0.6), 320, 220), "{areas:?}");
    assert_eq!(
        areas,
        vec![PixelRect {
            x: 40,
            y: 50,
            width: 30,
            height: 20
        }]
    );

    let moved = |clip_rect: Rect| {
        list(vec![
            fill(screen, Rgba::WHITE),
            clip(clip_rect),
            fill(rect(40.0, 50.0, 30.0, 20.0), blue),
            Item::PopClip,
        ])
    };
    let old = moved(rect(0.0, 0.0, 55.0, 220.0));
    let new = moved(rect(0.0, 0.0, 60.0, 220.0));
    let (canvas, areas) = partial_after(&old, &new, 320, 220);
    assert!(pixels(&canvas) == whole(&new, 320, 220), "{areas:?}");
    assert!(small(&areas), "{areas:?}");
}

#[test]
fn a_fading_menu_over_a_scroller_redraws_only_the_menu() {
    let areas = changed(
        ".app { height: 220px; overflow: hidden } .main { height: 200px; overflow-y: auto }
         .tools { position: relative; height: 30px }
         .menu { position: absolute; top: 30px; left: 10px; width: 80px; height: 60px; z-index: 4;
           overflow-y: auto; opacity: .3; background-color: #fff; box-shadow: 0 4px 10px rgba(0,0,0,.3) }
         .menu.on { opacity: .6 } .row { height: 20px; background-color: #ddd }",
        |d| {
            let app = d.append(d.root(), Element::new("div").class("app"));
            let main = d.append(app, Element::new("div").class("main"));
            let tools = d.append(main, Element::new("div").class("tools"));
            let menu = d.append(tools, Element::new("div").class("menu"));
            d.append(menu, Element::new("div").class("row"));
            for _ in 0..12 {
                d.append(main, Element::new("div").class("row"));
            }
            vec![menu]
        },
        |v, n| toggle(&mut v.doc, n[0], "on"),
    );
    let total: usize = areas.iter().map(|a| a.width * a.height).sum();
    assert!(total <= 110 * 100, "{areas:?}");
}

#[test]
fn an_inserted_item_and_a_distant_change_damage_only_themselves() {
    let blue = Rgba::new(0.0, 0.0, 1.0, 1.0);
    let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
    let rows = |extra: bool, last: Rgba| {
        let mut items = vec![fill(rect(0.0, 0.0, 320.0, 220.0), Rgba::WHITE)];
        for i in 0..20 {
            let c = if i == 19 { last } else { blue };
            items.push(fill(rect(4.0 + 15.0 * i as f32, 10.0, 10.0, 180.0), c));
            if extra && i == 2 {
                items.push(fill(rect(40.0, 195.0, 6.0, 6.0), red));
            }
        }
        list(items)
    };
    for (old, new) in [
        (rows(false, blue), rows(true, red)),
        (rows(true, red), rows(false, blue)),
    ] {
        let (canvas, areas) = partial_after(&old, &new, 320, 220);
        assert!(pixels(&canvas) == whole(&new, 320, 220), "{areas:?}");
        let total: usize = areas.iter().map(|a| a.width * a.height).sum();
        assert!(total < 14 * 184 + 10 * 10 + 10, "{areas:?}");
    }
}

#[test]
fn random_inserts_removals_and_changes_redraw_like_a_full_draw() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let colors = [
        Rgba::new(1.0, 0.0, 0.0, 1.0),
        Rgba::new(0.0, 0.5, 0.0, 0.6),
        Rgba::new(0.0, 0.0, 1.0, 0.3),
    ];
    let make = |rng: &mut Rng| {
        let x = (rng.next() % 300) as f32;
        let y = (rng.next() % 200) as f32;
        let w = 4.0 + (rng.next() % 60) as f32;
        let h = 4.0 + (rng.next() % 60) as f32;
        fill(rect(x, y, w, h), rng.pick(&colors))
    };
    for _ in 0..200 {
        let mut old: Vec<Item> = vec![fill(rect(0.0, 0.0, 320.0, 220.0), Rgba::WHITE)];
        for _ in 0..(rng.next() % 40) {
            old.push(make(&mut rng));
        }
        let mut new = old.clone();
        for _ in 0..(1 + rng.next() % 6) {
            let at = 1 + (rng.next() as usize) % new.len();
            match rng.next() % 3 {
                0 => new.insert(at.min(new.len()), make(&mut rng)),
                1 if at < new.len() => {
                    new.remove(at);
                }
                _ if at < new.len() => new[at] = make(&mut rng),
                _ => new.push(make(&mut rng)),
            }
        }
        let (old, new) = (list(old), list(new));
        let (canvas, areas) = partial_after(&old, &new, 320, 220);
        assert!(pixels(&canvas) == whole(&new, 320, 220), "{areas:?}");
    }
}

#[test]
fn more_edits_than_the_walk_allows_still_redraw_like_a_full_draw() {
    let blue = Rgba::new(0.0, 0.0, 1.0, 1.0);
    let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
    let dots = |n: usize, c: Rgba, shift: f32| {
        let mut items = vec![fill(rect(0.0, 0.0, 320.0, 220.0), Rgba::WHITE)];
        for i in 0..n {
            let (x, y) = ((i % 20) as f32 * 16.0, (i / 20) as f32 * 14.0);
            items.push(fill(rect(x + shift, y, 3.0, 3.0), c));
        }
        list(items)
    };
    let hidden = |c: Rgba, at: Rect| {
        let mut items = vec![fill(rect(0.0, 0.0, 320.0, 220.0), Rgba::WHITE)];
        for i in 0..300 {
            items.push(fill(rect(-50.0, i as f32, 3.0, 3.0), c));
        }
        items.push(fill(at, blue));
        list(items)
    };
    let (old, new) = (
        hidden(blue, rect(10.0, 10.0, 8.0, 8.0)),
        hidden(red, rect(200.0, 150.0, 8.0, 8.0)),
    );
    let (canvas, areas) = partial_after(&old, &new, 320, 220);
    assert!(pixels(&canvas) == whole(&new, 320, 220), "{areas:?}");
    assert!(small(&areas), "{areas:?}");
    for (old, new) in [
        (dots(300, blue, 0.0), dots(0, blue, 0.0)),
        (dots(0, blue, 0.0), dots(300, blue, 0.0)),
        (dots(300, blue, 0.0), dots(300, red, 5.0)),
        (dots(300, blue, 0.0), dots(150, red, 5.0)),
    ] {
        let (canvas, areas) = partial_after(&old, &new, 320, 220);
        assert!(pixels(&canvas) == whole(&new, 320, 220), "{areas:?}");
    }
}

fn with_empty_clips(l: &DisplayList) -> DisplayList {
    let mut items = Vec::new();
    for item in &l.items {
        items.push(Item::PushClip {
            rect: rect(5.0, 5.0, 40.0, 30.0),
            radii: Radii([4.0; 4]),
        });
        items.push(Item::PopClip);
        items.push(item.clone());
    }
    list(items)
}

#[test]
fn empty_clip_pairs_change_neither_pixels_nor_damage() {
    let (w, h) = (320, 220);
    let mut doc = Document::new();
    let page = build(&mut doc);
    let mut stylist = Stylist::new(MediaEnv {
        width: w as f32,
        height: h as f32,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(CSS));
    let mut v = View::new(doc, stylist, SystemText::new());
    let mut lists = Vec::new();
    v.update().expect("layout");
    lists.push(v.frame().expect("frame").display_list.items.clone());
    v.doc.set_state(page.rows[2], State::HOVER, true);
    v.update().expect("layout");
    lists.push(v.frame().expect("frame").display_list.items.clone());
    v.scroll_by(page.list, 0.0, 37.0);
    v.update().expect("layout");
    lists.push(v.frame().expect("frame").display_list.items.clone());
    toggle(&mut v.doc, page.elements[1], "on");
    v.update().expect("layout");
    lists.push(v.frame().expect("frame").display_list.items.clone());
    let lists: Vec<DisplayList> = lists.into_iter().map(list).collect();
    let mut canvas = Canvas::new(w, h, 1.0, Rgba::WHITE);
    let view = (w as f32, h as f32);
    for pair in lists.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let (pa, pb) = (with_empty_clips(a), with_empty_clips(b));
        assert!(whole(&pa, w, h) == whole(a, w, h));
        assert!(whole(&pb, w, h) == whole(b, w, h));
        let surface = canvas.surface_info();
        let plain = latticeui::damage::diff(
            &latticeui::damage::summarize(a, surface, &mut canvas.ink_metrics()),
            &latticeui::damage::summarize(b, surface, &mut canvas.ink_metrics()),
            view,
        );
        let padded = latticeui::damage::diff(
            &latticeui::damage::summarize(&pa, surface, &mut canvas.ink_metrics()),
            &latticeui::damage::summarize(&pb, surface, &mut canvas.ink_metrics()),
            view,
        );
        assert_eq!(plain, padded);
        assert!(!plain.is_empty());
    }
}

#[test]
fn more_than_64_changed_items_in_two_disjoint_regions_stay_two_rects() {
    let blue = Rgba::new(0.0, 0.0, 1.0, 1.0);
    let red = Rgba::new(1.0, 0.0, 0.0, 1.0);
    let green = Rgba::new(0.0, 0.7, 0.0, 1.0);
    let make = |left_color: Rgba, right_color: Rgba| {
        let mut items = vec![fill(rect(0.0, 0.0, 800.0, 400.0), Rgba::WHITE)];
        for i in 0..40 {
            let x = 10.0 + (i % 10) as f32 * 5.0;
            let y = 20.0 + (i / 10) as f32 * 5.0;
            items.push(fill(rect(x, y, 6.0, 6.0), left_color));
        }
        for i in 0..40 {
            let x = 600.0 + (i % 10) as f32 * 5.0;
            let y = 240.0 + (i / 10) as f32 * 5.0;
            items.push(fill(rect(x, y, 6.0, 6.0), right_color));
        }
        list(items)
    };
    let old = make(blue, blue);
    let new = make(red, green);
    let (canvas, areas) = partial_after(&old, &new, 800, 400);
    assert_eq!(areas.len(), 2, "{areas:?}");
    let total: usize = areas.iter().map(|a| a.width * a.height).sum();
    assert!(total < 10_000, "merged across gap: {areas:?}");
    assert!(pixels(&canvas) == whole(&new, 800, 400));
}

#[test]
fn zero_opacity_and_empty_layers_are_elided_while_preserving_hit_testing() {
    let css = "
    html, body { margin: 0 }
    .zero { position: absolute; left: 10px; top: 10px; width: 40px; height: 24px; opacity: 0; background-color: rgb(255, 0, 0) }
    .empty { position: absolute; left: 60px; top: 10px; width: 40px; height: 24px; opacity: 0.4 }
    .visible { position: absolute; left: 110px; top: 10px; width: 40px; height: 24px; opacity: 0.5; background-color: rgb(0, 0, 255) }
    ";
    let mut doc = Document::new();
    let zero = doc.append(doc.root(), Element::new("button").class("zero"));
    let _empty = doc.append(doc.root(), Element::new("div").class("empty"));
    let _visible = doc.append(doc.root(), Element::new("div").class("visible"));
    let mut stylist = Stylist::new(MediaEnv {
        width: 200.0,
        height: 80.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut view = View::new(doc, stylist, SystemText::new());
    view.update().expect("layout");
    let frame = view.frame().expect("frame");
    let layer_count = frame
        .display_list
        .items
        .iter()
        .filter(|i| matches!(i, Item::PushLayer { .. }))
        .count();
    assert_eq!(layer_count, 1);
    assert_eq!(frame.display_list.hit_test(20.0, 20.0), Some(zero));
    let mut canvas = Canvas::new(200, 80, 1.0, Rgba::WHITE);
    canvas.draw(&frame.display_list);
    assert_eq!(canvas.pixel(20, 20), [255, 255, 255, 255]);
    assert_eq!(canvas.pixel(125, 20), [128, 128, 255, 255]);
}

#[test]
fn surface_info_and_ink_metrics_summarize_matches_canvas_without_framebuffer() {
    let css = "
    html, body { margin: 0 }
    .card { width: 180px; padding: 8px; border-radius: 8px; overflow: hidden; background: #eee }
    .title { font-size: 16px; color: #111; transform: rotate(8deg) }
    .icon { width: 16px; height: 16px; color: #246 }
    .badge { opacity: 0.7; width: 32px; height: 12px; background: #369 }
    ";
    let graphic = std::sync::Arc::new(
        latticeui::svg::Graphic::new(
            latticeui::svg::ViewBox::new(0.0, 0.0, 16.0, 16.0).expect("view box"),
        )
        .path("M2 2 L14 8 L2 14 Z")
        .expect("svg path"),
    );
    let mut doc = Document::new();
    let card = doc.append(doc.root(), Element::new("div").class("card"));
    let title = doc.append(card, Element::new("div").class("title"));
    doc.append_text(title, "Metric parity");
    let mut icon = Element::new("span").class("icon");
    icon.graphic = Some(graphic);
    doc.append(card, icon);
    doc.append(card, Element::new("div").class("badge"));

    let mut stylist = Stylist::new(MediaEnv {
        width: 240.0,
        height: 120.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut view = View::new(doc, stylist, SystemText::new());
    view.update().expect("layout");
    let list_a = list(view.frame().expect("frame").display_list.items.clone());

    view.doc
        .set_text(view.doc.children(title)[0], "Updated ink");
    view.update().expect("layout");
    let list_b = list(view.frame().expect("frame").display_list.items.clone());

    let surface = latticeui::raster::SurfaceInfo::new(360, 180, 1.5, Rgba::WHITE);
    let mut glyphs = latticeui::glyph::GlyphCache::default();
    let mut standalone = latticeui::raster::InkMetrics::new(&mut glyphs);
    let sum_a_standalone = latticeui::damage::summarize(&list_a, surface, &mut standalone);
    let sum_b_standalone = latticeui::damage::summarize(&list_b, surface, &mut standalone);

    let mut canvas = Canvas::new(360, 180, 1.5, Rgba::WHITE);
    assert_eq!(canvas.surface_info(), surface);
    let sum_a_canvas = latticeui::damage::summarize(&list_a, surface, &mut canvas.ink_metrics());
    let sum_b_canvas = latticeui::damage::summarize(&list_b, surface, &mut canvas.ink_metrics());

    assert_eq!(sum_a_standalone, sum_a_canvas);
    assert_eq!(sum_b_standalone, sum_b_canvas);
    let area = latticeui::damage::area_of(surface);
    assert_eq!(
        latticeui::damage::diff(&sum_a_standalone, &sum_b_standalone, area),
        latticeui::damage::diff(&sum_a_canvas, &sum_b_canvas, area)
    );
    assert!(!latticeui::damage::diff(&sum_a_standalone, &sum_b_standalone, area).is_empty());
}

#[test]
fn shared_fractional_clip_edge_has_ink_on_both_sides() {
    for scale in [1., 1.25, 2.] {
        let edge = 25.5 / scale;
        let clip = Item::PushClip {
            rect: rect(0., 0., 40., edge),
            radii: Radii::default(),
        };
        let ink = list(vec![
            clip,
            fill(rect(5., edge, 30., 4.), Rgba::new(1., 0., 0., 1.)),
            Item::PopClip,
        ]);
        let blank = list(vec![]);
        for (old, new) in [(&blank, &ink), (&ink, &blank)] {
            let mut canvas = Canvas::new(100, 100, scale, Rgba::WHITE);
            canvas.draw(old);
            let surface = canvas.surface_info();
            let a = latticeui::damage::summarize(old, surface, &mut canvas.ink_metrics());
            let b = latticeui::damage::summarize(new, surface, &mut canvas.ink_metrics());
            let latticeui::damage::Damage::Rects(rects) =
                latticeui::damage::diff(&a, &b, surface.logical_size())
            else {
                panic!("full repaint")
            };
            let areas: Vec<_> = rects
                .into_iter()
                .filter_map(|r| canvas.to_pixels(r))
                .collect();
            let mut expected = Canvas::new(100, 100, scale, Rgba::WHITE);
            expected.draw(new);
            assert!(pixels(&canvas) != pixels(&expected));
            canvas.redraw(new, &areas);
            assert!(
                pixels(&canvas) == pixels(&expected),
                "scale {scale} damage {areas:?}"
            );
        }
    }
}

fn gallery(cards: usize, width: f32, height: f32) -> DisplayList {
    let css = "
    html, body { margin: 0 }
    body { display: flex; flex-wrap: wrap; gap: 6px; padding: 6px; background: #f4f1ea }
    .card { width: 90px; padding: 6px; border-radius: 9px; overflow: hidden; background: #fff;
      border: 1px solid #ccc; box-shadow: 0 3px 9px rgba(0, 0, 0, .3) }
    .title { font-size: 12px; color: #111; text-decoration: underline }
    .turned { transform: rotate(8deg) scale(.9) }
    .icon { display: block; width: 16px; height: 16px; fill: #246; stroke: #a32; stroke-width: 1 }
    .badge { opacity: .7; padding: 2px; background-image: linear-gradient(90deg, #369, #9c6) }
    .badge .title { opacity: .5; box-shadow: inset 0 1px 3px rgba(0, 0, 0, .5) }
    ";
    let graphic = std::sync::Arc::new(
        latticeui::svg::Graphic::new(
            latticeui::svg::ViewBox::new(0.0, 0.0, 16.0, 16.0).expect("view box"),
        )
        .path("M2 2 L14 8 L2 14 Z")
        .expect("svg path"),
    );
    let mut doc = Document::new();
    for i in 0..cards {
        let mut card = Element::new("div").class("card");
        if i % 3 == 0 {
            card = card.class("turned");
        }
        let card = doc.append(doc.root(), card);
        let title = doc.append(card, Element::new("div").class("title"));
        doc.append_text(title, &format!("Example {i}"));
        let mut icon = Element::new("svg").class("icon");
        icon.graphic = Some(graphic.clone());
        doc.append(card, icon);
        let badge = doc.append(card, Element::new("div").class("badge"));
        let label = doc.append(badge, Element::new("div").class("title"));
        doc.append_text(label, "Badge");
    }
    let mut stylist = Stylist::new(MediaEnv {
        width,
        height,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut view = View::new(doc, stylist, SystemText::new());
    view.update().expect("layout");
    list(view.frame().expect("frame").display_list.items.clone())
}

#[test]
fn a_picture_redrawn_in_many_pieces_is_the_whole_picture() {
    let list_of_cards = gallery(12, 320.0, 220.0);
    let layers = |i: &&Item| matches!(i, Item::PushLayer { .. });
    let turned = |i: &&Item| matches!(i, Item::SetTransform(_));
    let icons = |i: &&Item| matches!(i, Item::Graphic(_));
    let count = |of: fn(&&Item) -> bool| list_of_cards.items.iter().filter(of).count();
    let found = (count(layers), count(turned), count(icons));
    assert!(found.0 >= 12 && found.1 >= 4 && found.2 >= 6, "{found:?}");
    for scale in [1.0, 1.25, 1.5] {
        let (w, h) = ((320.0 * scale) as usize, (220.0 * scale) as usize);
        let mut want = Canvas::new(w, h, scale, Rgba::WHITE);
        want.draw(&list_of_cards);
        let mut canvas = Canvas::new(w, h, scale, Rgba::WHITE);
        canvas.draw(&list(vec![fill(
            rect(0.0, 0.0, 320.0, 220.0),
            Rgba::new(1.0, 0.0, 0.0, 1.0),
        )]));
        let pieces: Vec<PixelRect> = (0..h)
            .step_by(37)
            .flat_map(|y| (0..w).step_by(53).map(move |x| (x, y)))
            .map(|(x, y)| PixelRect {
                x,
                y,
                width: 53.min(w - x),
                height: 37.min(h - y),
            })
            .collect();
        canvas.redraw(&list_of_cards, &pieces);
        assert!(pixels(&canvas) == pixels(&want), "scale {scale}");
    }
}

#[test]
fn many_small_areas_do_not_each_pay_for_the_whole_picture() {
    let picture = gallery(240, 1200.0, 900.0);
    let areas: Vec<PixelRect> = (0..16)
        .map(|i| PixelRect {
            x: 70 * i + 20,
            y: 50 * i + 20,
            width: 4,
            height: 4,
        })
        .collect();
    let mut canvas = Canvas::new(1200, 900, 1.0, Rgba::WHITE);
    canvas.draw(&picture);
    let mut quickest = |areas: &[PixelRect]| {
        (0..7)
            .map(|_| {
                let start = std::time::Instant::now();
                canvas.redraw(&picture, areas);
                start.elapsed()
            })
            .min()
            .expect("measured")
    };
    let one = quickest(&areas[..1]);
    let all = quickest(&areas);
    assert!(all < one * 6, "one area took {one:?}, sixteen took {all:?}");
}
