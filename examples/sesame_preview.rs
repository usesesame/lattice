#[path = "shared/icons.rs"]
mod icons;
#[path = "shared/sesame.rs"]
mod sesame;

use latticeui::platform::{self, App, ClipboardRequest, Event, Key, Reply, WindowOptions};
use latticeui::raster::{Canvas, PixelRect};
use latticeui::text::SystemText;
use latticeui::ui::Runtime;
use std::path::PathBuf;

struct Window {
    runtime: Runtime<sesame::Preview, SystemText>,
    frame_log: bool,
}

impl App for Window {
    fn event(&mut self, event: &Event) -> Reply {
        if let Event::Key(key) = event
            && key.pressed
            && key.modifiers.ctrl
            && matches!(key.key, Key::Char('t' | 'T'))
        {
            self.runtime.program.dark = !self.runtime.program.dark;
            sesame::apply_theme(&mut self.runtime);
            return Reply {
                redraw: true,
                ..Reply::default()
            };
        }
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
        let started = std::time::Instant::now();
        let areas = self.runtime.draw(canvas);
        let spent = started.elapsed().as_secs_f64() * 1000.0;
        if self.frame_log {
            let pixels: usize = areas.iter().map(|a| a.width * a.height).sum();
            let wall = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |d| d.as_secs_f64());
            let view = self.runtime.view();
            eprintln!(
                "frame clock {:.4} wall {wall:.4} draw_ms {spent:.3} areas {} pixels {pixels} caret {:.3}",
                view.clock(),
                areas.len(),
                view.caret_alpha()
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

fn fail(message: String) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn main() {
    let dark = std::env::args().nth(1).as_deref() == Some("dark");
    let scene = std::env::args().nth(2);
    let (width, height) = match std::env::args()
        .nth(3)
        .as_deref()
        .map(|s| s.split_once('x'))
    {
        Some(Some((w, h))) => match (w.parse::<u32>(), h.parse::<u32>()) {
            (Ok(w), Ok(h)) if (1..=8192).contains(&w) && (1..=8192).contains(&h) => (w, h),
            _ => fail("the size is WIDTHxHEIGHT".into()),
        },
        Some(None) => fail("the size is WIDTHxHEIGHT".into()),
        None => (1180, 760),
    };
    let Some(checkout) = std::env::var_os("SESAME_UI").map(PathBuf::from) else {
        fail("set SESAME_UI to a Sesame desktop checkout".into());
    };
    let loaded = sesame::load(&checkout).unwrap_or_else(|e| fail(e));
    for w in &loaded.warnings {
        eprintln!("warning: {w}");
    }
    let stylist = sesame::stylist(loaded.sheet, width as f32, height as f32, dark);
    let mut window = Window {
        runtime: Runtime::new(
            match scene.as_deref() {
                Some(name) => sesame::Preview::scene(dark, width > 960, name),
                None => sesame::Preview::new(dark),
            },
            stylist,
            loaded.text,
        ),
        frame_log: std::env::var_os("LATTICE_FRAME_LOG").is_some(),
    };
    sesame::start(&mut window.runtime);
    for w in window.runtime.warnings().iter() {
        eprintln!("warning: {w}");
    }
    let view = window.runtime.view_mut();
    view.accessibility("Sesame preview", true);
    for w in view.accessibility_warnings() {
        eprintln!("warning: {w}");
    }
    let options = WindowOptions {
        title: "Sesame preview".into(),
        app_id: "dev.lattice.sesame-preview".into(),
        width,
        height,
    };
    if let Err(e) = platform::run(options, &mut window) {
        fail(format!("window failed: {e}"));
    }
}
