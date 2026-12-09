use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, State};
use latticeui::layout::FixedAdvance;
use latticeui::raster::Canvas;
use latticeui::style::cascade::Stylist;
use latticeui::style::value::Rgba;

const CSS: &str = r#"
:root {
  --bg: #f6f3ee; --surface: #ffffff; --line: #e4ddd2; --text: #2b2620; --accent: #3b6e5a;
  --space-2: 8px; --space-3: 12px; --space-6: 24px; --radius: 10px;
  background-color: var(--bg); color: var(--text); font-size: 14px;
}
@media (prefers-color-scheme: dark) {
  :root { --bg: #171512; --surface: #221f1b; --line: #36312a; --text: #ece6dc; --accent: #7fb59c; }
}
.shell {
  display: grid; grid-template-columns: 220px minmax(0, 1fr);
  grid-template-areas: "side main"; height: 100%;
}
.side { grid-area: side; border-right: 1px solid var(--line); padding: var(--space-6) var(--space-3);
  display: flex; flex-direction: column; gap: var(--space-2) }
.nav { height: 32px; border-radius: 8px }
.nav.active { background-color: color-mix(in srgb, var(--accent) 16%, transparent) }
.main { grid-area: main; padding: var(--space-6); display: grid;
  grid-template-columns: repeat(auto-fill, minmax(14rem, 1fr)); gap: 16px; align-content: start }
.card { background-color: var(--surface); border: 1px solid var(--line); border-radius: var(--radius);
  height: 120px; box-shadow: 0 1px 2px rgba(0, 0, 0, .08), 0 8px 24px rgba(0, 0, 0, .06);
  display: flex; flex-direction: column; justify-content: space-between; padding: var(--space-3) }
.card:hover { border-color: var(--accent) }
.badge { width: 36px; height: 36px; border-radius: 50%;
  background-image: linear-gradient(135deg, var(--accent), color-mix(in srgb, var(--accent) 40%, white)) }
.bar { height: 8px; border-radius: 4px; background-color: var(--line) }
.bar.short { width: 60% }
"#;

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().unwrap_or_else(|| "card.png".into());
    let dark = args.next().as_deref() == Some("dark");
    let mut doc = Document::new();
    let shell = doc.append(doc.root(), Element::new("div").class("shell"));
    let side = doc.append(shell, Element::new("nav").class("side"));
    for i in 0..5 {
        let class = if i == 1 { "nav active" } else { "nav" };
        doc.append(side, Element::new("div").class(class));
    }
    let main = doc.append(shell, Element::new("main").class("main"));
    let mut first = None;
    for _ in 0..6 {
        let card = doc.append(main, Element::new("article").class("card"));
        first.get_or_insert(card);
        doc.append(card, Element::new("div").class("badge"));
        doc.append(card, Element::new("div").class("bar"));
        doc.append(card, Element::new("div").class("bar short"));
    }
    if let Some(card) = first {
        doc.set_state(card, State::HOVER, true);
    }
    let env = MediaEnv {
        width: 960.0,
        height: 600.0,
        dark,
        ..MediaEnv::default()
    };
    let mut stylist = Stylist::new(env);
    stylist.add_stylesheet(Stylesheet::parse(CSS));
    let frame = match latticeui::render(&doc, &stylist, (env.width, env.height), &mut FixedAdvance)
    {
        Ok(f) => f,
        Err(e) => {
            eprintln!("layout failed: {}", e.0);
            std::process::exit(1);
        }
    };
    for w in &frame.warnings {
        eprintln!("warning: {w}");
    }
    let mut canvas = Canvas::new(960 * 2, 600 * 2, 2.0, Rgba::WHITE);
    canvas.draw(&frame.display_list);
    if let Err(e) = std::fs::write(&out, canvas.to_png()) {
        eprintln!("could not write {out}: {e}");
        std::process::exit(1);
    }
    println!(
        "wrote {out} with {} display items",
        frame.display_list.items.len()
    );
}
