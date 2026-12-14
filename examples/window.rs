#[path = "shared/vault.rs"]
mod vault;

use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::platform::{self, App, ClipboardRequest, Event, Reply, WindowOptions};
use latticeui::raster::{Canvas, PixelRect};
use latticeui::style::cascade::Stylist;
use latticeui::text::SystemText;
use latticeui::ui::Runtime;
use std::time::Instant;

struct Timed {
    runtime: Runtime<vault::Vault, SystemText>,
    frames: u32,
    slowest_ms: f64,
}

impl App for Timed {
    fn event(&mut self, event: &Event) -> Reply {
        self.runtime.event(event)
    }

    fn clipboard(&mut self) -> Vec<ClipboardRequest> {
        self.runtime.clipboard()
    }

    fn accessibility(&mut self, title: &str, full: bool) -> latticeui::accesskit::TreeUpdate {
        self.runtime.accessibility(title, full)
    }

    fn text_input(&mut self) -> Option<platform::ime::TextInput> {
        self.runtime.text_input()
    }

    fn connect(&mut self, waker: platform::Waker) {
        self.runtime.connect(waker)
    }

    fn shutdown(&mut self) {
        self.runtime.shutdown()
    }

    fn frame_deadline(&mut self) -> Option<std::time::Instant> {
        self.runtime.frame_deadline()
    }
    fn task_deadline(&self) -> Option<std::time::Instant> {
        self.runtime.task_deadline()
    }

    fn tick(&mut self, now: std::time::Instant) -> Reply {
        self.runtime.tick(now)
    }

    fn wake(&mut self) -> Option<std::time::Instant> {
        self.runtime.wake()
    }

    fn draw(&mut self, canvas: &mut Canvas) -> Vec<PixelRect> {
        let start = Instant::now();
        let areas = self.runtime.draw(canvas);
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        self.frames += 1;
        self.slowest_ms = self.slowest_ms.max(ms);
        if std::env::var_os("LATTICE_FRAME_LOG").is_some() {
            let pixels: usize = areas.iter().map(|a| a.width * a.height).sum();
            eprintln!(
                "frame {} at {}x{}: {ms:.1} ms, {} areas, {pixels} pixels",
                self.frames,
                canvas.width,
                canvas.height,
                areas.len()
            );
        }
        areas
    }

    fn prepare(
        &mut self,
        surface: latticeui::raster::SurfaceInfo,
    ) -> Option<latticeui::view::PreparedFrame<'_>> {
        self.runtime.prepare(surface)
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
    let mut app = Timed {
        runtime: Runtime::new(vault::Vault::default(), stylist, text),
        frames: 0,
        slowest_ms: 0.0,
    };
    let view = app.runtime.view_mut();
    view.accessibility("Lattice vault", true);
    for w in view.accessibility_warnings() {
        eprintln!("warning: {w}");
    }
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
