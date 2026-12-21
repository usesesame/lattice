#[path = "shared/launch.rs"]
mod launch;
#[cfg(test)]
use latticeui::{
    platform::{self, App, ClipboardRequest, Event},
    raster::Canvas,
    ui::Runtime,
};
#[cfg(test)]
use sesame_native_ui as sesame;
use std::path::PathBuf;

fn fail(message: String) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn main() {
    let theme = std::env::args().nth(1);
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
    if let Err(message) = launch::run(
        &checkout,
        theme.as_deref(),
        scene.as_deref(),
        (width, height),
        std::env::args().nth(4).as_deref(),
        std::env::var_os("LATTICE_WATCH_SESSION").is_some(),
    ) {
        fail(message);
    }
}

#[cfg(test)]
#[path = "shared/vault_tests.rs"]
mod vault_tests;
