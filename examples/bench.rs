use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, State};
use latticeui::layout::FixedAdvance;
use latticeui::raster::Canvas;
use latticeui::style::cascade::Stylist;
use latticeui::style::value::Rgba;
use std::time::{Duration, Instant};

const CSS: &str = r#"
:root { --bg: #f6f3ee; --surface: #fff; --line: #e4ddd2; --text: #2b2620; --accent: #3b6e5a;
  --space-2: 8px; --space-3: 12px; --radius: 10px; background-color: var(--bg); color: var(--text); font-size: 14px }
.shell { display: grid; grid-template-columns: 240px minmax(0, 1fr); height: 100% }
.side { border-right: 1px solid var(--line); padding: 24px 12px; display: flex; flex-direction: column; gap: var(--space-2) }
.nav { height: 32px; border-radius: 8px; padding: 0 var(--space-3) }
.list { overflow: hidden; display: flex; flex-direction: column }
.row { display: flex; align-items: center; gap: var(--space-3); padding: var(--space-2) var(--space-3);
  border-bottom: 1px solid var(--line); min-height: 48px; width: calc(100% - 24px) }
.row:nth-child(odd) { background-color: color-mix(in srgb, var(--surface) 60%, transparent) }
.icon { width: 32px; height: 32px; border-radius: var(--radius); background-image: linear-gradient(135deg, var(--accent), white) }
.text { display: flex; flex-direction: column; flex: 1; min-width: 0 }
.title { font-weight: 600 } .sub { color: color-mix(in srgb, var(--text) 60%, transparent); font-size: 12px }
.meta { width: min(30%, 160px); text-align: right }
.row:hover { background-color: color-mix(in srgb, var(--accent) 10%, transparent) }
"#;

fn main() {
    let rows: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(1000);
    let runs = 20;
    let mut doc = Document::new();
    let shell = doc.append(doc.root(), Element::new("div").class("shell"));
    let side = doc.append(shell, Element::new("nav").class("side"));
    for label in ["All items", "Logins", "Notes", "Cards", "Trash"] {
        let n = doc.append(side, Element::new("a").class("nav"));
        doc.append_text(n, label);
    }
    let list = doc.append(shell, Element::new("main").class("list"));
    for i in 0..rows {
        let row = doc.append(list, Element::new("div").class("row"));
        doc.append(row, Element::new("span").class("icon"));
        let text = doc.append(row, Element::new("div").class("text"));
        let t = doc.append(text, Element::new("span").class("title"));
        doc.append_text(t, &format!("Example site {i}"));
        let s = doc.append(text, Element::new("span").class("sub"));
        doc.append_text(s, &format!("user{i}@example.com"));
        let m = doc.append(row, Element::new("span").class("meta"));
        doc.append_text(m, "2 days ago");
    }
    let mut stylist = Stylist::new(MediaEnv::default());
    let t = Instant::now();
    stylist.add_stylesheet(Stylesheet::parse(CSS));
    let parse = t.elapsed();
    let (mut style, mut layout, mut paint, mut raster) = (
        Duration::ZERO,
        Duration::ZERO,
        Duration::ZERO,
        Duration::ZERO,
    );
    let mut items = 0;
    let mut hover = Duration::ZERO;
    let mut reused = 0;
    let mut frame =
        latticeui::render(&doc, &stylist, (1280.0, 800.0), &mut FixedAdvance).expect("render");
    let rows_start = list + 1;
    for i in 0..runs {
        let target = rows_start + (i % 10) * 9;
        doc.set_state(target, State::HOVER, true);
        let t = Instant::now();
        frame = latticeui::rerender(frame, &doc, &stylist, (1280.0, 800.0), &mut FixedAdvance)
            .expect("rerender");
        let mut canvas = Canvas::new(1280, 800, 1.0, Rgba::WHITE);
        canvas.draw(&frame.display_list);
        hover += t.elapsed();
        reused += frame.layout_reused as usize;
        doc.set_state(target, State::HOVER, false);
    }
    for _ in 0..runs {
        let t = Instant::now();
        let styles = stylist.compute(&doc);
        style += t.elapsed();
        let t = Instant::now();
        let l = latticeui::layout::layout(&doc, &styles, (1280.0, 800.0), &mut FixedAdvance)
            .expect("layout");
        layout += t.elapsed();
        let t = Instant::now();
        let dl = latticeui::paint::paint(&styles, &l, &mut FixedAdvance);
        paint += t.elapsed();
        items = dl.items.len();
        let t = Instant::now();
        let mut canvas = Canvas::new(1280, 800, 1.0, Rgba::WHITE);
        canvas.draw(&dl);
        raster += t.elapsed();
    }
    if std::env::var_os("LATTICE_BENCH_ITEMS").is_some() {
        let styles = stylist.compute(&doc);
        let l = latticeui::layout::layout(&doc, &styles, (1280.0, 800.0), &mut FixedAdvance)
            .expect("layout");
        let dl = latticeui::paint::paint(&styles, &l, &mut FixedAdvance);
        let mut canvas = Canvas::new(1280, 800, 1.0, Rgba::WHITE);
        let mut per: std::collections::BTreeMap<String, (usize, Duration)> = Default::default();
        for item in &dl.items {
            let name = format!("{item:?}")
                .split([' ', '{', '('])
                .next()
                .unwrap_or("")
                .to_string();
            let one = latticeui::paint::DisplayList {
                items: vec![item.clone()],
                hits: Vec::new(),
                warnings: Vec::new(),
            };
            let t = Instant::now();
            canvas.draw(&one);
            let e = per.entry(name).or_default();
            e.0 += 1;
            e.1 += t.elapsed();
        }
        for (k, (n, d)) in per {
            println!("{k}: {n} items, {:.2} ms", d.as_secs_f64() * 1000.0);
        }
    }
    let build = |selected: usize| -> latticeui::ui::El<()> {
        use latticeui::ui::el;
        el("div")
            .class("shell")
            .child(
                el("nav").class("side").children(
                    ["All items", "Logins", "Notes", "Cards", "Trash"]
                        .iter()
                        .map(|l| el("a").class("nav").text(*l)),
                ),
            )
            .child(el("main").class("list").children((0..rows).map(|i| {
                el("div")
                    .key(i)
                    .class("row")
                    .class_if("selected", i == selected)
                    .on_click(())
                    .child(el("span").class("icon"))
                    .child(
                        el("div")
                            .class("text")
                            .child(el("span").class("title").text(format!("Example site {i}")))
                            .child(el("span").class("sub").text(format!("user{i}@example.com"))),
                    )
                    .child(el("span").class("meta").text("2 days ago"))
            })))
    };
    let mut app_doc = Document::new();
    let mut tree = latticeui::ui::Tree::new(&app_doc, app_doc.root());
    let t = Instant::now();
    tree.patch(&mut app_doc, build(0));
    let first_patch = t.elapsed();
    let mut patch = Duration::ZERO;
    for i in 0..runs {
        let t = Instant::now();
        tree.patch(&mut app_doc, build(i + 1));
        patch += t.elapsed();
    }
    let ms = |d: Duration| d.as_secs_f64() * 1000.0 / runs as f64;
    println!(
        "app model: first build {:.2} ms, view and patch with one change {:.2} ms",
        first_patch.as_secs_f64() * 1000.0,
        ms(patch)
    );
    println!(
        "{} nodes, {rows} rows, {items} display items, mean of {runs} runs",
        doc.len()
    );
    println!("parse {:.2} ms once", parse.as_secs_f64() * 1000.0);
    println!(
        "hover frame with raster {:.2} ms, layout reused {reused} of {runs}",
        ms(hover)
    );
    println!(
        "style {:.2} ms, layout {:.2} ms, paint {:.2} ms, raster 1280x800 {:.2} ms",
        ms(style),
        ms(layout),
        ms(paint),
        ms(raster)
    );
}
