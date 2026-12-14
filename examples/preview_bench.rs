#[path = "shared/icons.rs"]
mod icons;
#[path = "shared/preview_bench_core.rs"]
mod preview_bench_core;
#[path = "shared/sesame.rs"]
mod sesame;

use preview_bench_core::{
    BenchConfig, BenchTarget, format_header, format_size_report, load_verified_assets, run_size,
};
#[cfg(feature = "gpu")]
use preview_bench_core::{
    format_compare_size_report, format_gpu_size_report, run_compare_size, run_gpu_size,
};
use std::io::Write as _;
use std::path::PathBuf;

fn fail(message: String) -> ! {
    eprintln!("preview_bench error: {message}");
    std::process::exit(1);
}

fn parse_args() -> Result<BenchConfig, String> {
    let mut assets: Option<PathBuf> = std::env::var_os("SESAME_UI").map(PathBuf::from);
    let mut sizes: Option<Vec<usize>> = None;
    let mut warmups: Option<usize> = None;
    let mut samples: Option<usize> = None;
    let mut scroll_step: Option<f32> = None;
    let mut scale: Option<f32> = None;
    let mut target: Option<BenchTarget> = None;
    let mut dark = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--assets" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--assets requires a directory path".to_string())?;
                assets = Some(PathBuf::from(value));
            }
            "--sizes" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--sizes requires comma-separated integers".to_string())?;
                let parsed: Result<Vec<usize>, String> = value
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(|part| {
                        part.trim()
                            .parse::<usize>()
                            .map_err(|e| format!("invalid size {part:?}: {e}"))
                    })
                    .collect();
                sizes = Some(parsed?);
            }
            "--warmups" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--warmups requires an integer".to_string())?;
                warmups = Some(
                    value
                        .parse::<usize>()
                        .map_err(|e| format!("invalid --warmups {value:?}: {e}"))?,
                );
            }
            "--samples" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--samples requires an integer".to_string())?;
                samples = Some(
                    value
                        .parse::<usize>()
                        .map_err(|e| format!("invalid --samples {value:?}: {e}"))?,
                );
            }
            "--scroll-step" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--scroll-step requires a number".to_string())?;
                scroll_step = Some(
                    value
                        .parse::<f32>()
                        .map_err(|e| format!("invalid --scroll-step {value:?}: {e}"))?,
                );
            }
            "--scale" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--scale requires a number".to_string())?;
                scale = Some(
                    value
                        .parse::<f32>()
                        .map_err(|e| format!("invalid --scale {value:?}: {e}"))?,
                );
            }
            "--target" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--target requires cpu, gpu, or compare".to_string())?;
                target = Some(BenchTarget::parse(&value)?);
            }
            "--dark" => dark = true,
            other => return Err(format!("unknown argument {other:?}")),
        }
    }

    let assets_dir = assets.ok_or_else(|| {
        "provide pinned Sesame desktop assets with --assets <dir> or SESAME_UI=<dir>".to_string()
    })?;
    let mut config = BenchConfig::with_assets(assets_dir);
    if let Some(s) = sizes {
        config.sizes = s;
    }
    if let Some(w) = warmups {
        config.warmups = w;
    }
    if let Some(s) = samples {
        config.samples = s;
    }
    if let Some(step) = scroll_step {
        config.scroll_step = step;
    }
    if let Some(sc) = scale {
        config.scale = sc;
    }
    if let Some(t) = target {
        config.target = t;
    }
    config.dark = dark;
    config.validate()?;
    Ok(config)
}

fn main() {
    let config = parse_args().unwrap_or_else(|e| fail(e));
    #[cfg(not(feature = "gpu"))]
    if config.target != BenchTarget::Cpu {
        fail("GPU benchmark target requires the `gpu` Cargo feature".into());
    }
    let (_, assets) = load_verified_assets(&config.assets_dir).unwrap_or_else(|e| fail(e));
    print!("{}", format_header(&config, &assets));
    let _ = std::io::stdout().flush();
    for &entry_count in &config.sizes {
        match config.target {
            BenchTarget::Cpu => {
                let size = run_size(&config, entry_count).unwrap_or_else(|e| fail(e));
                print!("{}", format_size_report(&size));
            }
            #[cfg(feature = "gpu")]
            BenchTarget::Gpu => {
                let size = run_gpu_size(&config, entry_count).unwrap_or_else(|e| fail(e));
                print!("{}", format_gpu_size_report(&size));
            }
            #[cfg(feature = "gpu")]
            BenchTarget::Compare => {
                let pair = run_compare_size(&config, entry_count).unwrap_or_else(|e| fail(e));
                print!("{}", format_compare_size_report(&pair));
            }
            #[cfg(not(feature = "gpu"))]
            BenchTarget::Gpu | BenchTarget::Compare => unreachable!(),
        }
        let _ = std::io::stdout().flush();
    }
}
