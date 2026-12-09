#[path = "shared/vault.rs"]
mod vault;

use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, State};
use latticeui::raster::Canvas;
use latticeui::style::cascade::Stylist;
use latticeui::style::value::Rgba;
use latticeui::text::SystemText;
use latticeui::ui::{Program, Tree};

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().unwrap_or_else(|| "vault.png".into());
    let dark = args.next().as_deref() == Some("dark");
    let mut text = SystemText::new();
    vault::load_fonts(&mut text);
    let mut doc = Document::new();
    Tree::new(&doc, doc.root()).patch(&mut doc, vault::Vault::default().view());
    if let Some(card) = doc
        .descendants(doc.root())
        .into_iter()
        .find(|n| doc.element(*n).is_some_and(|e| e.has_class("card")))
    {
        doc.set_state(card, State::HOVER, true);
    }
    let env = MediaEnv {
        width: 960.0,
        height: 600.0,
        dark,
        ..MediaEnv::default()
    };
    let mut stylist = Stylist::new(env);
    stylist.add_stylesheet(Stylesheet::parse(vault::CSS));
    let start = std::time::Instant::now();
    let frame = match latticeui::render(&doc, &stylist, (env.width, env.height), &mut text) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("layout failed: {}", e.0);
            std::process::exit(1);
        }
    };
    let laid_out = start.elapsed();
    for w in &frame.warnings {
        eprintln!("warning: {w}");
    }
    let mut canvas = Canvas::new(960 * 2, 600 * 2, 2.0, Rgba::WHITE);
    canvas.draw(&frame.display_list);
    let drawn = start.elapsed();
    if let Err(e) = std::fs::write(&out, canvas.to_png()) {
        eprintln!("could not write {out}: {e}");
        std::process::exit(1);
    }
    println!(
        "wrote {out} with {} display items, style and layout and paint {:.1} ms, raster {:.1} ms",
        frame.display_list.items.len(),
        laid_out.as_secs_f64() * 1000.0,
        (drawn - laid_out).as_secs_f64() * 1000.0
    );
}
