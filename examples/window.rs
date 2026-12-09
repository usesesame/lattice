#[path = "shared/vault.rs"]
mod vault;

use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::platform::{self, App, Event, Key, Reply, WindowOptions};
use latticeui::raster::Canvas;
use latticeui::style::cascade::Stylist;
use latticeui::text::SystemText;
use latticeui::view::{Action, View};
use std::time::Instant;

struct VaultWindow {
    view: View<SystemText>,
    screen: vault::Screen,
    actions: Vec<Action>,
    frames: u32,
    slowest_ms: f64,
}

impl App for VaultWindow {
    fn event(&mut self, event: &Event) -> Reply {
        let mut reply = self.view.handle(event, &mut self.actions);
        for action in std::mem::take(&mut self.actions) {
            match action {
                Action::Click(node) => reply.redraw |= self.screen.click(&mut self.view.doc, node),
                Action::Key {
                    target: Some(t),
                    event,
                } if t == self.screen.search => {
                    if event.key == Key::Escape {
                        self.view.focus(None, false);
                        reply.redraw = true;
                    } else {
                        reply.redraw |= self.screen.type_key(&mut self.view.doc, &event);
                    }
                }
                Action::CloseRequested => reply.close = true,
                _ => {}
            }
        }
        reply
    }

    fn draw(&mut self, canvas: &mut Canvas) {
        let start = Instant::now();
        self.view.draw(canvas);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        self.frames += 1;
        self.slowest_ms = self.slowest_ms.max(ms);
        if std::env::var_os("LATTICE_FRAME_LOG").is_some() {
            eprintln!(
                "frame {} at {}x{}: {ms:.1} ms",
                self.frames, canvas.width, canvas.height
            );
        }
    }
}

fn main() {
    let dark = std::env::args().nth(1).as_deref() == Some("dark");
    let mut text = SystemText::new();
    vault::load_fonts(&mut text);
    let mut stylist = Stylist::new(MediaEnv {
        width: 960.0,
        height: 640.0,
        dark,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(vault::CSS));
    let mut doc = latticeui::dom::Document::new();
    let screen = vault::Screen::new(&mut doc);
    let mut app = VaultWindow {
        view: View::new(doc, stylist, text),
        screen,
        actions: Vec::new(),
        frames: 0,
        slowest_ms: 0.0,
    };
    let options = WindowOptions {
        title: "Lattice vault".into(),
        app_id: "dev.lattice.vault".into(),
        width: 960,
        height: 640,
    };
    if let Err(e) = platform::run(options, &mut app) {
        eprintln!("window failed: {e}");
        std::process::exit(1);
    }
    println!(
        "closed after {} frames, slowest {:.1} ms",
        app.frames, app.slowest_ms
    );
}
