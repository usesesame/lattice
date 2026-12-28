use latticeui::platform::{self, WindowOptions};
use sesame_native_ui as sesame;
use std::path::Path;

pub fn run(
    checkout: &Path,
    theme: Option<&str>,
    scene: Option<&str>,
    (width, height): (u32, u32),
    count: Option<&str>,
    watch: bool,
) -> Result<(), String> {
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    if watch {
        return Err("Session monitoring requires Linux, macOS, or Windows".into());
    }
    let dark = theme == Some("dark");
    let loaded = sesame::load(checkout)?;
    for w in &loaded.warnings {
        eprintln!("warning: {w}");
    }
    let mut stylist = sesame::stylist(loaded.sheet, width as f32, height as f32, dark);
    let reduce_motion = std::env::var_os("LATTICE_PREVIEW_REDUCED_MOTION").is_some();
    stylist.env.reduced_motion = reduce_motion;
    if std::env::var_os("LATTICE_PREVIEW_LARGE_TEXT").is_some() {
        stylist.add_stylesheet(latticeui::css::sheet::Stylesheet::parse(
            ":root{font-size:20px!important}",
        ));
    }
    let model = match scene {
        Some("long-grid" | "long-list") if count.is_some() => {
            let count = match count {
                Some("100") => 100,
                Some("2000") => 2000,
                Some("10000") => 10000,
                _ => return Err("choose 100, 2000 or 10000 accounts".into()),
            };
            sesame::Desktop::collection(dark, width > 960, scene == Some("long-grid"), count)
        }
        Some(name) => sesame::Desktop::scene(dark, width > 960, name),
        None => sesame::Desktop::new(dark),
    };
    let app = sesame::Application::new(model);
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    let app = if watch {
        let monitor = platform::session::Monitor::system()
            .map_err(|error| format!("Session monitoring unavailable: {error}"))?;
        app.watch_session(monitor)
    } else {
        app
    };
    let mut window = app.window(stylist, loaded.text);
    window.follow_system = !matches!(theme, Some("light" | "dark"));
    window.frame_log = std::env::var_os("LATTICE_FRAME_LOG").is_some();
    for w in window.runtime.warnings().iter() {
        eprintln!("warning: {w}");
    }
    let view = window.runtime.view_mut();
    view.accessibility("Sesame preview", true);
    for w in view.accessibility_warnings() {
        eprintln!("warning: {w}");
    }
    let options = WindowOptions {
        start_minimized: platform::shell::launched_minimized(std::env::args_os().skip(1)),
        ..WindowOptions::new(
            "Sesame preview",
            "dev.lattice.sesame-preview",
            width,
            height,
        )
    };
    platform::run(options, &mut window).map_err(|e| format!("Window failed: {e}"))
}
