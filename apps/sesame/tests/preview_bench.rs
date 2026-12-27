use sesame_native_ui as sesame;
#[path = "../examples/shared/preview_bench_core.rs"]
mod preview_bench_core;

use preview_bench_core::{
    BenchConfig, BenchSession, BenchTarget, format_report, load_verified_assets, run_suite,
    run_target_report, summarize_ms,
};
#[cfg(feature = "gpu")]
use preview_bench_core::{format_compare_report, run_compare_suite};
use sesame::Desktop;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("lattice-{prefix}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&path).expect("create temp dir");
        TempDir(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const TEST_TOKENS_CSS: &str = r#"
@font-face {
  font-family: "Test Mono";
  font-style: normal;
  font-weight: 400;
  src: url("./fonts/test-mono.woff2") format("woff2");
}
:root {
  font-family: "Test Mono", monospace;
  font-size: 14px;
  color: #1c1c1c;
  background-color: #ffffff;
}
"#;

const TEST_APP_CSS: &str = r#"
html, body { margin: 0; height: 100%; }
svg { width: 16px; height: 16px; flex: none; }
#app { display: grid; grid-template-rows: 36px minmax(0, 1fr); height: 100%; }
.app-chrome { display: flex; align-items: center; height: 36px; overflow: hidden; }
.app-shell { display: grid; grid-template-columns: 180px minmax(0, 1fr); min-height: 0; height: 100%; }
.sidebar { display: flex; flex-direction: column; min-height: 0; overflow: hidden; }
.workspace { display: flex; flex-direction: column; min-height: 0; height: 100%; }
.vault-view-header { display: flex; align-items: center; height: 40px; }
.vault-layout { display: grid; grid-template-columns: 340px auto minmax(0, 1fr); flex: 1; min-height: 0; }
.entry-list-panel { display: flex; flex-direction: column; min-height: 0; height: 700px; }
.panel-heading { display: flex; align-items: center; height: 40px; }
.search-box { display: flex; align-items: center; height: 36px; }
.search-box input { width: 220px; height: 28px; }
.vault-list-tools { display: flex; align-items: center; height: 32px; }
.entry-list { display: grid; grid-template-columns: minmax(0, 1fr); gap: 2px; min-height: 0; flex: 1; overflow-y: auto; align-content: start; }
.entry-row { display: flex; align-items: center; height: 58px; content-visibility: auto; contain-intrinsic-size: auto 58px; }
.entry-row.selected { background-color: #e4eefc; }
.entry-row-main { display: flex; flex: 1; height: 48px; align-items: center; }
.login-card-area { display: flex; flex-direction: column; min-height: 0; }
"#;

fn write_valid_fixture(dir: &Path) {
    let fonts_dir = dir.join("design/fonts");
    let src_dir = dir.join("src");
    std::fs::create_dir_all(&fonts_dir).expect("create design/fonts");
    std::fs::create_dir_all(&src_dir).expect("create src");
    std::fs::write(dir.join("design/tokens.css"), TEST_TOKENS_CSS).expect("write tokens.css");
    std::fs::write(dir.join("src/app.css"), TEST_APP_CSS).expect("write app.css");
    let test_font = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fonts/spline-sans-mono-latin-wght-normal.woff2");
    std::fs::copy(&test_font, fonts_dir.join("test-mono.woff2")).expect("copy test font");
}

#[test]
fn rejects_missing_or_incomplete_assets() {
    let missing = TempDir::new("missing-assets");
    let absent = missing.path().join("does-not-exist");
    assert!(load_verified_assets(&absent).is_err());

    let no_tokens = TempDir::new("no-tokens");
    std::fs::create_dir_all(no_tokens.path().join("src")).unwrap();
    std::fs::write(no_tokens.path().join("src/app.css"), TEST_APP_CSS).unwrap();
    assert!(load_verified_assets(no_tokens.path()).is_err());

    let no_app = TempDir::new("no-app");
    std::fs::create_dir_all(no_app.path().join("design")).unwrap();
    std::fs::write(no_app.path().join("design/tokens.css"), TEST_TOKENS_CSS).unwrap();
    assert!(load_verified_assets(no_app.path()).is_err());

    let no_font_face = TempDir::new("no-font-face");
    std::fs::create_dir_all(no_font_face.path().join("design")).unwrap();
    std::fs::create_dir_all(no_font_face.path().join("src")).unwrap();
    std::fs::write(
        no_font_face.path().join("design/tokens.css"),
        ":root { color: #111; }",
    )
    .unwrap();
    std::fs::write(no_font_face.path().join("src/app.css"), TEST_APP_CSS).unwrap();
    assert!(load_verified_assets(no_font_face.path()).is_err());

    let missing_font_file = TempDir::new("missing-font-file");
    write_valid_fixture(missing_font_file.path());
    std::fs::remove_file(
        missing_font_file
            .path()
            .join("design/fonts/test-mono.woff2"),
    )
    .unwrap();
    assert!(load_verified_assets(missing_font_file.path()).is_err());

    let valid = TempDir::new("valid-assets");
    write_valid_fixture(valid.path());
    let (_, meta) = load_verified_assets(valid.path()).expect("valid fixture loads");
    assert_eq!(meta.font_face_count, 1);
    assert_eq!(meta.font_files_verified, 1);
    assert_eq!(meta.fingerprint_hex.len(), 16);
}

#[test]
fn rejects_empty_samples_and_invalid_config() {
    let dir = TempDir::new("cfg");
    let mut cfg = BenchConfig::with_assets(dir.path().to_path_buf());
    cfg.samples = 0;
    assert!(cfg.validate().is_err());

    let mut cfg = BenchConfig::with_assets(dir.path().to_path_buf());
    cfg.sizes.clear();
    assert!(cfg.validate().is_err());

    let mut cfg = BenchConfig::with_assets(dir.path().to_path_buf());
    cfg.sizes = vec![1];
    assert!(cfg.validate().is_err());

    let mut cfg = BenchConfig::with_assets(dir.path().to_path_buf());
    cfg.scroll_step = 0.0;
    assert!(cfg.validate().is_err());

    let mut cfg = BenchConfig::with_assets(dir.path().to_path_buf());
    cfg.scroll_step = f32::NAN;
    assert!(cfg.validate().is_err());

    assert!(summarize_ms(&[]).is_err());
    assert!(summarize_ms(&[f64::NAN]).is_err());
    assert!(summarize_ms(&[-0.1]).is_err());
}

#[test]
fn summary_statistics_compute_exact_median_and_nearest_rank_p95() {
    let single = summarize_ms(&[4.2]).expect("single sample");
    assert_eq!(single.count, 1);
    assert_eq!(single.median_ms, 4.2);
    assert_eq!(single.p95_ms, 4.2);

    let odd = summarize_ms(&[9.0, 1.0, 5.0, 3.0, 7.0]).expect("odd samples");
    assert_eq!(odd.count, 5);
    assert_eq!(odd.median_ms, 5.0);
    assert_eq!(odd.p95_ms, 9.0);
    assert_eq!(odd.min_ms, 1.0);
    assert_eq!(odd.max_ms, 9.0);

    let even_input: Vec<f64> = (1..=20).rev().map(f64::from).collect();
    let even = summarize_ms(&even_input).expect("even samples");
    assert_eq!(even.count, 20);
    assert_eq!(even.median_ms, 10.5);
    assert_eq!(even.p95_ms, 19.0);
}

#[test]
fn rejects_noop_selection_search_and_scroll() {
    let fixture = TempDir::new("noop-checks");
    write_valid_fixture(fixture.path());

    let (loaded, _) = load_verified_assets(fixture.path()).unwrap();
    let mut session = BenchSession::new(loaded, 1360, 860, false, 40).unwrap();
    let (row_a_idx, row_a_title, row_a_pt) = session.visible_row_target(0).unwrap();
    let (row_b_idx, row_b_title, _) = session.visible_row_target(1).unwrap();

    assert!(
        session
            .select_change_at(row_a_pt, row_a_idx, &row_a_title, true)
            .is_err()
    );
    assert!(
        session
            .select_change_at((5.0, 5.0), row_b_idx, &row_b_title, true)
            .is_err()
    );

    assert!(session.search_type_query("nor").is_err());
    assert!(session.search_clear_active().is_err());

    session.focus_search().unwrap();
    assert!(session.search_type_query("zzzz").is_err());

    let (loaded2, _) = load_verified_assets(fixture.path()).unwrap();
    let mut session2 = BenchSession::new(loaded2, 1360, 860, false, 40).unwrap();
    session2.focus_search().unwrap();
    assert!(session2.search_type_query("e").is_err());

    let (loaded3, _) = load_verified_assets(fixture.path()).unwrap();
    let mut session3 = BenchSession::new(loaded3, 1360, 860, false, 40).unwrap();
    assert!(session3.scroll_fixed_at((5.0, 5.0), 180.0).is_err());

    let (loaded4, _) = load_verified_assets(fixture.path()).unwrap();
    let mut small = BenchSession::new(loaded4, 1360, 860, false, 4).unwrap();
    assert!(small.scroll_fixed_at((120.0, 200.0), 180.0).is_err());
}

#[test]
fn warmup_exclusion_correctness_and_output_hygiene() {
    let fixture = TempDir::new("suite-run");
    write_valid_fixture(fixture.path());
    let mut cfg = BenchConfig::with_assets(fixture.path().to_path_buf());
    cfg.sizes = vec![40];
    cfg.warmups = 2;
    cfg.samples = 3;
    cfg.scroll_step = 120.0;

    let report = run_suite(&cfg).expect("suite succeeds");
    assert_eq!(report.sizes.len(), 1);
    let size = &report.sizes[0];
    assert_eq!(size.entry_count, 40);
    assert_eq!(size.search_match_count, 2);
    assert_eq!(size.actions.len(), 4);
    for action in &size.actions {
        assert_eq!(action.total.count, 3, "warmups leaked into {}", action.name);
        assert!(action.damage_areas_last > 0);
        assert!(action.damage_pixels_last > 0);
    }

    let formatted = format_report(&report);
    assert!(
        formatted.contains("do not include Wayland upload, compositing or screen presentation")
    );
    assert!(!formatted.contains("demo-"));
    assert!(!formatted.contains("correct-horse"));
}

#[test]
fn fictional_list_has_unique_keys_at_100_2000_and_10000_entries() {
    for count in [100usize, 2_000, 10_000] {
        let preview = Desktop::with_count(false, true, count);
        assert_eq!(preview.entry_count(), count);
        assert_eq!(preview.shown_count(), count);
        assert!(preview.detail_open());
        let mut seen = HashSet::with_capacity(count);
        for i in 0..count {
            let title = preview.entry_title(i).expect("entry exists");
            assert!(
                seen.insert(title.to_string()),
                "duplicate title {title} at {count}"
            );
        }
    }
}

#[cfg(feature = "bench-metrics")]
#[test]
fn row_construction_reuse_and_stage_metrics_match_expected_counts() {
    let fixture = TempDir::new("metrics-counts");
    write_valid_fixture(fixture.path());
    let (loaded, _) = load_verified_assets(fixture.path()).unwrap();
    let mut session = BenchSession::new(loaded, 1360, 860, false, 40).unwrap();

    let (row_b_idx, row_b_title, row_b_pt) = session.visible_row_target(1).unwrap();
    let sel = session
        .select_change_at(row_b_pt, row_b_idx, &row_b_title, true)
        .expect("select_change succeeds");
    assert!(sel.dispatch.view_rebuilt);
    assert_eq!(sel.dispatch.patch_counts.tracked_elements_built, 2);
    assert_eq!(sel.dispatch.patch_counts.tracked_elements_reused, 14);
    assert_eq!(sel.dispatch.patch_counts.tracked_elements_created, 0);
    assert_eq!(sel.dispatch.patch_counts.tracked_elements_removed, 0);
    assert_eq!(sel.dispatch.patch_counts.tracked_elements_mutated, 2);
    assert_eq!(sel.draw.render.style_full_cascades, 0);
    assert!(sel.draw.render.style_incremental >= 1);
    assert!(sel.draw.render.nodes_restyled < 250);
    assert!(sel.draw.damage_areas >= 2, "{}", sel.draw.damage_areas);
    assert!(
        sel.draw.damage_pixels < 220_000,
        "{}",
        sel.draw.damage_pixels
    );

    session.focus_search().unwrap();
    let typed = session
        .search_type_query("nor")
        .expect("search_type succeeds");
    assert!(typed.dispatch.view_rebuilt);
    assert_eq!(
        typed.dispatch.patch_counts.tracked_elements_built,
        typed.dispatch.patch_counts.tracked_elements_created
    );
    assert_eq!(
        typed.dispatch.patch_counts.tracked_elements_removed,
        12 + typed.dispatch.patch_counts.tracked_elements_created
    );
    assert!(typed.dispatch.patch_counts.tracked_elements_reused > 0);

    let cleared = session
        .search_clear_active()
        .expect("search_clear succeeds");
    assert!(cleared.dispatch.view_rebuilt);
    assert_eq!(cleared.dispatch.patch_counts.tracked_elements_built, 14);
    assert_eq!(cleared.dispatch.patch_counts.tracked_elements_reused, 0);
    assert_eq!(cleared.dispatch.patch_counts.tracked_elements_created, 14);
    assert_eq!(cleared.dispatch.patch_counts.tracked_elements_removed, 2);

    let (_, center, _) = session.list_scroller_info().unwrap();
    let scrolled = session
        .scroll_fixed_at(center, 120.0)
        .expect("scroll_fixed succeeds");
    assert!(!scrolled.dispatch.view_rebuilt);
    assert_eq!(scrolled.dispatch.patch_counts.tracked_elements_built, 0);
    assert_eq!(scrolled.dispatch.patch_counts.tracked_elements_reused, 0);
    assert_eq!(scrolled.dispatch.patch_counts.tracked_elements_created, 0);
    assert_eq!(scrolled.dispatch.patch_counts.tracked_elements_removed, 0);
    assert_eq!(scrolled.draw.render.layout_passes, 0);
    assert!(scrolled.draw.damage_areas > 0);
}

#[cfg(feature = "bench-metrics")]
#[test]
fn rows_mounted_by_scrolling_are_counted_apart_from_application_updates() {
    use latticeui::metrics::PatchMetrics;
    use latticeui::platform::{App, Event};

    let fixture = TempDir::new("list-changes");
    write_valid_fixture(fixture.path());
    let (loaded, _) = load_verified_assets(fixture.path()).unwrap();
    let mut session = BenchSession::new(loaded, 1360, 860, false, 200).unwrap();
    let (list, (x, y), _) = session.list_scroller_info().unwrap();
    session.runtime.dispatch(&Event::PointerMoved { x, y });
    session.runtime.draw(&mut session.canvas);

    let mut scroll = |steps: &[f32]| {
        let rows = |session: &BenchSession| -> HashSet<_> {
            let doc = &session.runtime.view().doc;
            let rows = doc.children(list).iter();
            rows.map(|&n| doc.handle(n).unwrap()).collect()
        };
        let before = rows(&session);
        let from = session.runtime.view().scroll_offset(list).1;
        let _ = session.runtime.view_mut().take_work();
        for &dy in steps {
            session.runtime.dispatch(&Event::Scroll { dx: 0.0, dy });
            assert_eq!(
                session.runtime.last_dispatch_metrics().patch_counts,
                PatchMetrics::default()
            );
        }
        session.runtime.draw(&mut session.canvas);
        let changes = session.runtime.view_mut().take_work().lists;
        assert_eq!(
            session.runtime.view_mut().take_work().lists,
            PatchMetrics::default()
        );
        let moved = session.runtime.view().scroll_offset(list).1 - from;
        assert!((moved - steps.iter().sum::<f32>()).abs() < 0.01, "{moved}");
        let after = rows(&session);
        let new = after.difference(&before).count();
        let gone = before.difference(&after).count();
        (changes, new, gone)
    };

    let (inside, new, gone) = scroll(&[3.25]);
    assert_eq!((new, gone), (0, 0));
    assert_eq!(inside, PatchMetrics::default());

    for steps in [&[600.0][..], &[100.0; 6]] {
        let (crossed, new, gone) = scroll(steps);
        assert!(new > 0 && gone > 0, "{new} new, {gone} gone");
        assert_eq!(crossed.tracked_elements_built, new);
        assert_eq!(crossed.tracked_elements_created, new);
        assert_eq!(crossed.tracked_elements_removed, gone);
        assert!(crossed.dom_nodes_created > new);
    }
}

#[cfg(feature = "bench-metrics")]
#[test]
fn sesame_noop_draw_skips_render_and_damage() {
    let fixture = TempDir::new("noop-draw");
    write_valid_fixture(fixture.path());
    let (loaded, _) = load_verified_assets(fixture.path()).unwrap();
    let preview = Desktop::with_count(false, true, 40);
    let stylist = sesame::stylist(loaded.sheet, 1360.0, 860.0, false);
    let mut rt = latticeui::ui::Runtime::new(preview, stylist, loaded.text);
    sesame::start(&mut rt);
    let mut canvas =
        latticeui::raster::Canvas::new(1360, 860, 1.0, latticeui::style::value::Rgba::WHITE);
    let first = rt.view_mut().draw(&mut canvas);
    assert!(!first.is_empty());

    let second = rt.view_mut().draw(&mut canvas);
    assert!(second.is_empty());
    let m = rt.view().last_draw_metrics();
    assert_eq!(m.damage_areas, 0);
    assert_eq!(m.damage_pixels, 0);
    assert_eq!(m.render.passes, 0);
}

#[cfg(feature = "bench-metrics")]
#[test]
fn sesame_toggle_favourite_rebuilds_only_one_row() {
    let fixture = TempDir::new("fav-memo");
    write_valid_fixture(fixture.path());
    let (loaded, _) = load_verified_assets(fixture.path()).unwrap();
    let preview = Desktop::with_count(false, true, 40);
    let stylist = sesame::stylist(loaded.sheet, 1360.0, 860.0, false);
    let mut rt = latticeui::ui::Runtime::new(preview, stylist, loaded.text);
    rt.track_element_class("entry-row");
    sesame::start(&mut rt);
    let mut canvas =
        latticeui::raster::Canvas::new(1360, 860, 1.0, latticeui::style::value::Rgba::WHITE);
    rt.view_mut().draw(&mut canvas);

    let fav_node = rt
        .view()
        .doc
        .descendants(rt.view().doc.root())
        .into_iter()
        .find(|&n| {
            rt.view()
                .doc
                .element(n)
                .is_some_and(|e| e.has_class("entry-favourite"))
        })
        .expect("favourite button exists");
    let box_rect = rt
        .view()
        .frame()
        .expect("frame")
        .layout
        .get(fav_node)
        .expect("favourite layout box")
        .border_box;
    let pt = (
        box_rect.x + box_rect.width * 0.5,
        box_rect.y + box_rect.height * 0.5,
    );
    rt.dispatch(&latticeui::platform::Event::PointerMoved { x: pt.0, y: pt.1 });
    rt.dispatch(&latticeui::platform::Event::PointerButton {
        button: latticeui::platform::Button::Left,
        pressed: true,
    });
    rt.dispatch(&latticeui::platform::Event::PointerButton {
        button: latticeui::platform::Button::Left,
        pressed: false,
    });
    let counts = &rt.last_dispatch_metrics().patch_counts;
    assert_eq!(counts.tracked_elements_built, 1);
    assert_eq!(counts.tracked_elements_reused, 14);
    assert_eq!(counts.tracked_elements_mutated, 1);
}

#[test]
fn rejects_invalid_scale_and_target_config() {
    let dir = TempDir::new("scale-cfg");
    for bad_scale in [0.0, -1.0, 0.1, 5.0, f32::NAN, f32::INFINITY] {
        let mut cfg = BenchConfig::with_assets(dir.path().to_path_buf());
        cfg.scale = bad_scale;
        assert!(cfg.validate().is_err(), "scale {bad_scale} should fail");
    }

    let mut huge = BenchConfig::with_assets(dir.path().to_path_buf());
    huge.width = 4096;
    huge.height = 4096;
    huge.scale = 2.0;
    assert!(huge.validate().is_err());

    assert_eq!(BenchTarget::parse("cpu"), Ok(BenchTarget::Cpu));
    assert_eq!(BenchTarget::parse(" GPU "), Ok(BenchTarget::Gpu));
    assert_eq!(BenchTarget::parse("Compare"), Ok(BenchTarget::Compare));
    assert!(BenchTarget::parse("opengl").is_err());
    assert!(BenchTarget::parse("").is_err());
}

#[cfg(feature = "gpu")]
#[test]
fn gpu_and_compare_benchmark_suites_enforce_warmups_scale_and_output_hygiene() {
    let fixture = TempDir::new("gpu-compare");
    write_valid_fixture(fixture.path());

    for scale in [1.0_f32, 2.0_f32] {
        let mut cfg = BenchConfig::with_assets(fixture.path().to_path_buf());
        cfg.sizes = vec![40];
        cfg.warmups = 1;
        cfg.samples = 2;
        cfg.scroll_step = 120.0;
        cfg.scale = scale;
        cfg.target = BenchTarget::Compare;

        let report = run_compare_suite(&cfg).expect("compare suite succeeds");
        assert_eq!(report.scale, scale);
        assert_eq!(report.sizes.len(), 1);
        let pair = &report.sizes[0];
        assert_eq!(pair.cpu.entry_count, 40);
        assert_eq!(pair.gpu.entry_count, 40);
        assert_eq!(pair.cpu.search_match_count, pair.gpu.search_match_count);
        assert!(!pair.gpu.adapter_name.is_empty());
        assert_eq!(pair.cpu.actions.len(), 4);
        assert_eq!(pair.gpu.actions.len(), 4);

        for (cpu_action, gpu_action) in pair.cpu.actions.iter().zip(pair.gpu.actions.iter()) {
            assert_eq!(cpu_action.name, gpu_action.name);
            assert_eq!(cpu_action.total.count, 2);
            assert_eq!(gpu_action.total.count, 2);
            assert!(gpu_action.frames_rendered_last >= 1);
            assert!(gpu_action.total_with_readback.median_ms >= gpu_action.total.median_ms);
            assert!(gpu_action.total_with_readback.p95_ms >= gpu_action.total.p95_ms);
            #[cfg(feature = "bench-metrics")]
            {
                assert!(gpu_action.last_render_counts.display_items > 0);
                if gpu_action.name == "select_change" {
                    assert_eq!(gpu_action.last_render_counts.full_cascades, 0);
                }
                if gpu_action.name == "scroll_fixed" {
                    assert_eq!(gpu_action.last_render_counts.layout_passes, 1);
                }
            }
        }

        let formatted = format_compare_report(&report);
        assert!(formatted.contains("target: compare"));
        assert!(formatted.contains(&format!("scale {scale:.1}")));
        assert!(formatted.contains(&pair.gpu.adapter_name));
        assert!(formatted.contains("GPU+readback"));
        assert!(
            formatted.contains("neither includes Wayland upload/swapchain present or compositing")
        );
        assert!(!formatted.contains("demo-"));
        assert!(!formatted.contains("correct-horse"));
    }

    let mut gpu_only = BenchConfig::with_assets(fixture.path().to_path_buf());
    gpu_only.sizes = vec![40];
    gpu_only.warmups = 1;
    gpu_only.samples = 1;
    gpu_only.scroll_step = 120.0;
    gpu_only.target = BenchTarget::Gpu;
    let gpu_text = run_target_report(&gpu_only).expect("gpu-only report");
    assert!(gpu_text.contains("target: gpu"));
    assert!(gpu_text.contains("gpu_encode_submit"));
}

#[cfg(not(feature = "gpu"))]
#[test]
fn gpu_target_returns_error_without_gpu_feature() {
    let fixture = TempDir::new("cpu-only-gpu-err");
    write_valid_fixture(fixture.path());
    for target in [BenchTarget::Gpu, BenchTarget::Compare] {
        let mut cfg = BenchConfig::with_assets(fixture.path().to_path_buf());
        cfg.sizes = vec![40];
        cfg.warmups = 1;
        cfg.samples = 1;
        cfg.target = target;
        let err = run_target_report(&cfg).expect_err("gpu target must fail without gpu feature");
        assert!(err.contains("gpu"));
    }
}

#[cfg(feature = "gpu")]
#[test]
fn render_path_median_uses_per_sample_sums_not_sum_of_stage_medians() {
    use preview_bench_core::{GpuSampleRecord, summarize_gpu_action};

    let samples = vec![
        GpuSampleRecord {
            total_ms: 41.0,
            total_with_readback_ms: 42.0,
            gpu_encode_submit_ms: 1.0,
            gpu_wait_ms: 40.0,
            gpu_readback_ms: 1.0,
            frames_rendered: 1,
            ..Default::default()
        },
        GpuSampleRecord {
            total_ms: 4.0,
            total_with_readback_ms: 5.0,
            gpu_encode_submit_ms: 2.0,
            gpu_wait_ms: 2.0,
            gpu_readback_ms: 1.0,
            frames_rendered: 1,
            ..Default::default()
        },
        GpuSampleRecord {
            total_ms: 41.0,
            total_with_readback_ms: 42.0,
            gpu_encode_submit_ms: 40.0,
            gpu_wait_ms: 1.0,
            gpu_readback_ms: 1.0,
            frames_rendered: 1,
            ..Default::default()
        },
    ];
    let report = summarize_gpu_action("skewed", 1, &samples).expect("summary");
    assert_eq!(report.gpu_encode_submit.median_ms, 2.0);
    assert_eq!(report.gpu_wait.median_ms, 2.0);
    assert_eq!(report.gpu_render.median_ms, 41.0);
}

#[cfg(feature = "bench-metrics")]
#[test]
fn cpu_render_path_median_uses_per_sample_sums_not_sum_of_stage_medians() {
    use preview_bench_core::{SampleRecord, summarize_action};
    use std::time::Duration;

    let make = |damage_ms: u64, raster_ms: u64| {
        let mut rec = SampleRecord {
            total_ms: (damage_ms + raster_ms) as f64,
            damage_areas: 1,
            damage_pixels: 100,
            ..Default::default()
        };
        rec.draw.damage = Duration::from_millis(damage_ms);
        rec.draw.raster = Duration::from_millis(raster_ms);
        rec
    };
    let samples = vec![make(1, 40), make(2, 2), make(40, 1)];
    let report = summarize_action("skewed", 1, &samples).expect("summary");
    assert_eq!(report.draw_damage.median_ms, 2.0);
    assert_eq!(report.draw_raster.median_ms, 2.0);
    assert_eq!(report.draw_render.median_ms, 41.0);
}

#[test]
fn rejects_a_mounted_title_with_the_expected_prefix() {
    let fixture = TempDir::new("title-prefix");
    write_valid_fixture(fixture.path());
    let (loaded, _) = load_verified_assets(fixture.path()).unwrap();
    let mut session = BenchSession::new(loaded, 1360, 860, false, 40).unwrap();
    let (list, point, _) = session.list_scroller_info().unwrap();
    let doc = &mut session.runtime.view_mut().doc;
    let title = doc
        .descendants(list)
        .into_iter()
        .find(|&n| {
            doc.element(n).is_some_and(|el| el.tag == "bdi")
                && doc
                    .parent(n)
                    .and_then(|p| doc.element(p))
                    .is_some_and(|el| el.tag == "strong")
        })
        .unwrap();
    let text = doc.children(title)[0];
    doc.set_text(text, &format!("{}0", doc.text(text).unwrap()));
    assert!(matches!(session.scroll_fixed_at(point, 20.), Err(e) if e.contains("mounted entry")));
}
