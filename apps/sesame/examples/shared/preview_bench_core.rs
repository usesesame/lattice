#![allow(dead_code)]

use crate::sesame::{self, Desktop, Loaded};
use latticeui::dom::{Document, NodeId};
use latticeui::platform::{App, Button, Event, Key, KeyEvent, Modifiers};
use latticeui::raster::Canvas;
use latticeui::secret::Secret;
use latticeui::style::value::Rgba;
use latticeui::text::SystemText;
use latticeui::ui::Runtime;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const DEFAULT_WIDTH: u32 = 1360;
pub const DEFAULT_HEIGHT: u32 = 860;
pub const DEFAULT_SCALE: f32 = 1.0;
pub const MIN_SCALE: f32 = 0.25;
pub const MAX_SCALE: f32 = 4.0;
pub const MAX_BENCH_PIXELS: u64 = 8192 * 4096;
pub const DEFAULT_WARMUPS: usize = 2;
pub const DEFAULT_SAMPLES: usize = 5;
pub const DEFAULT_SCROLL_STEP: f32 = 180.0;
pub const DEFAULT_SEARCH_QUERY: &str = "nor";
pub const DEFAULT_SIZES: [usize; 3] = [100, 2_000, 10_000];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BenchTarget {
    #[default]
    Cpu,
    Gpu,
    Compare,
}

impl BenchTarget {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "cpu" => Ok(BenchTarget::Cpu),
            "gpu" => Ok(BenchTarget::Gpu),
            "compare" => Ok(BenchTarget::Compare),
            other => Err(format!(
                "unknown target {other:?}; expected cpu, gpu, or compare"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            BenchTarget::Cpu => "cpu",
            BenchTarget::Gpu => "gpu",
            BenchTarget::Compare => "compare",
        }
    }
}

pub fn scaled_dimensions(width: u32, height: u32, scale: f32) -> Result<(usize, usize), String> {
    if width == 0 || height == 0 {
        return Err("viewport width and height must be positive".into());
    }
    if !scale.is_finite() || !(MIN_SCALE..=MAX_SCALE).contains(&scale) {
        return Err(format!(
            "scale {scale} must be finite and within {MIN_SCALE}..={MAX_SCALE}"
        ));
    }
    let phys_w = (f64::from(width) * f64::from(scale)).round() as u64;
    let phys_h = (f64::from(height) * f64::from(scale)).round() as u64;
    if phys_w == 0 || phys_h == 0 {
        return Err("scaled viewport dimensions must be positive".into());
    }
    let pixels = phys_w
        .checked_mul(phys_h)
        .ok_or_else(|| "scaled viewport pixel count overflow".to_string())?;
    if pixels > MAX_BENCH_PIXELS {
        return Err(format!(
            "scaled viewport {phys_w}x{phys_h} ({pixels} px) exceeds {MAX_BENCH_PIXELS} px limit"
        ));
    }
    Ok((phys_w as usize, phys_h as usize))
}

#[derive(Clone, Debug)]
pub struct BenchConfig {
    pub assets_dir: PathBuf,
    pub sizes: Vec<usize>,
    pub warmups: usize,
    pub samples: usize,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub target: BenchTarget,
    pub dark: bool,
    pub scroll_step: f32,
    pub search_query: String,
}

impl BenchConfig {
    pub fn with_assets(assets_dir: PathBuf) -> Self {
        BenchConfig {
            assets_dir,
            sizes: DEFAULT_SIZES.to_vec(),
            warmups: DEFAULT_WARMUPS,
            samples: DEFAULT_SAMPLES,
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            scale: DEFAULT_SCALE,
            target: BenchTarget::Cpu,
            dark: false,
            scroll_step: DEFAULT_SCROLL_STEP,
            search_query: DEFAULT_SEARCH_QUERY.to_string(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.samples == 0 {
            return Err("samples must be at least 1".into());
        }
        if self.sizes.is_empty() {
            return Err("at least one entry size is required".into());
        }
        for &size in &self.sizes {
            if size < 2 {
                return Err(format!(
                    "entry size {size} is too small; at least 2 entries are required"
                ));
            }
        }
        let _ = scaled_dimensions(self.width, self.height, self.scale)?;
        if !self.scroll_step.is_finite() || self.scroll_step <= 0.0 {
            return Err("scroll step must be a finite positive number".into());
        }
        if self.search_query.trim().is_empty() {
            return Err("search query must not be empty".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct AssetMetadata {
    pub tokens_bytes: usize,
    pub app_css_bytes: usize,
    pub font_face_count: usize,
    pub font_files_verified: usize,
    pub fingerprint_hex: String,
    pub css_warnings: usize,
}

fn fnv1a_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    hash
}

pub fn load_verified_assets(dir: &Path) -> Result<(Loaded, AssetMetadata), String> {
    if !dir.exists() || !dir.is_dir() {
        return Err(format!(
            "asset directory does not exist or is not a directory: {}",
            dir.display()
        ));
    }
    let tokens_path = dir.join("design/tokens.css");
    let app_css_path = dir.join("src/app.css");
    let tokens_bytes = std::fs::read(&tokens_path)
        .map_err(|e| format!("missing desktop asset design/tokens.css: {e}"))?;
    let app_css_bytes = std::fs::read(&app_css_path)
        .map_err(|e| format!("missing desktop asset src/app.css: {e}"))?;
    if tokens_bytes.is_empty() {
        return Err("desktop asset design/tokens.css is empty".into());
    }
    if app_css_bytes.is_empty() {
        return Err("desktop asset src/app.css is empty".into());
    }
    let loaded = sesame::load(dir)?;
    if loaded.sheet.font_faces.is_empty() {
        return Err("no @font-face declarations found in desktop assets".into());
    }
    if !loaded.font_warnings.is_empty() {
        return Err(format!(
            "desktop font loading failed: {}",
            loaded.font_warnings.join("; ")
        ));
    }
    let design_root = dir
        .join("design")
        .canonicalize()
        .map_err(|e| format!("could not resolve design directory: {e}"))?;
    let mut font_urls: Vec<String> = loaded
        .sheet
        .font_faces
        .iter()
        .flat_map(|face| face.sources.iter().map(|s| s.url.clone()))
        .collect();
    font_urls.sort();
    font_urls.dedup();
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    hash = fnv1a_update(hash, &tokens_bytes);
    hash = fnv1a_update(hash, &app_css_bytes);
    for url in &font_urls {
        let rel = url.strip_prefix("./").unwrap_or(url);
        let full = design_root
            .join(rel)
            .canonicalize()
            .map_err(|e| format!("missing font asset {url}: {e}"))?;
        if !full.starts_with(&design_root) {
            return Err(format!("font asset escapes design directory: {url}"));
        }
        let bytes =
            std::fs::read(&full).map_err(|e| format!("could not read font asset {url}: {e}"))?;
        if bytes.is_empty() {
            return Err(format!("font asset is empty: {url}"));
        }
        hash = fnv1a_update(hash, url.as_bytes());
        hash = fnv1a_update(hash, &bytes);
    }
    let meta = AssetMetadata {
        tokens_bytes: tokens_bytes.len(),
        app_css_bytes: app_css_bytes.len(),
        font_face_count: loaded.sheet.font_faces.len(),
        font_files_verified: font_urls.len(),
        fingerprint_hex: format!("{hash:016x}"),
        css_warnings: loaded.sheet.warnings.len(),
    };
    Ok((loaded, meta))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SummaryStats {
    pub count: usize,
    pub median_ms: f64,
    pub p95_ms: f64,
    pub min_ms: f64,
    pub max_ms: f64,
}

pub fn summarize_ms(samples: &[f64]) -> Result<SummaryStats, String> {
    if samples.is_empty() {
        return Err("cannot summarize empty sample set".into());
    }
    if samples.iter().any(|v| !v.is_finite() || *v < 0.0) {
        return Err("sample set contains a non-finite or negative timing".into());
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    let median_ms = if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) * 0.5
    };
    let p95_index = (95 * n).div_ceil(100).saturating_sub(1);
    Ok(SummaryStats {
        count: n,
        median_ms,
        p95_ms: sorted[p95_index],
        min_ms: sorted[0],
        max_ms: sorted[n - 1],
    })
}

fn dur_ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

#[derive(Clone, Debug, Default)]
pub struct SampleRecord {
    pub total_ms: f64,
    pub damage_areas: usize,
    pub damage_pixels: usize,
    #[cfg(feature = "bench-metrics")]
    pub dispatch: latticeui::metrics::DispatchMetrics,
    #[cfg(feature = "bench-metrics")]
    pub draw: latticeui::metrics::DrawMetrics,
    #[cfg(feature = "bench-metrics")]
    pub list_changes: latticeui::metrics::PatchMetrics,
}

#[derive(Clone, Debug)]
pub struct ActionReport {
    pub name: String,
    pub steps_per_sample: usize,
    pub total: SummaryStats,
    pub damage_areas_last: usize,
    pub damage_pixels_last: usize,
    #[cfg(feature = "bench-metrics")]
    pub dispatch_total: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub handle: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub handle_render_style: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub handle_render_layout: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub handle_render_paint: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub update_messages: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub view_build: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub patch: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub post_focus_render: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub total_style: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub total_motion: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub total_layout: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub total_paint: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub draw_total: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub draw_style: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub draw_motion: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub draw_layout: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub draw_paint: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub draw_damage: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub draw_raster: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub draw_render: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub last_patch_counts: latticeui::metrics::PatchMetrics,
    #[cfg(feature = "bench-metrics")]
    pub last_list_changes: latticeui::metrics::PatchMetrics,
    #[cfg(feature = "bench-metrics")]
    pub last_render_counts: RenderCountSummary,
    #[cfg(feature = "bench-metrics")]
    pub view_rebuilt: bool,
}

#[cfg(feature = "bench-metrics")]
#[derive(Clone, Debug, Default)]
pub struct RenderCountSummary {
    pub total_passes: usize,
    pub full_cascades: usize,
    pub incremental_restyles: usize,
    pub style_cache_hits: usize,
    pub nodes_restyled: usize,
    pub layout_passes: usize,
    pub layout_reused: usize,
    pub display_items: usize,
}

#[derive(Clone, Debug)]
pub struct SizeReport {
    pub entry_count: usize,
    pub dom_nodes_initial: usize,
    pub search_match_count: usize,
    pub actions: Vec<ActionReport>,
}

#[derive(Clone, Debug)]
pub struct BenchReport {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub dark: bool,
    pub warmups: usize,
    pub samples: usize,
    pub scroll_step: f32,
    pub search_query: String,
    pub assets: AssetMetadata,
    pub sizes: Vec<SizeReport>,
}

fn find_by_id(doc: &Document, id: &str) -> Option<NodeId> {
    doc.descendants(doc.root())
        .into_iter()
        .find(|&n| doc.element(n).and_then(|e| e.id.as_deref()) == Some(id))
}

fn find_first_with_class(doc: &Document, class: &str) -> Option<NodeId> {
    doc.descendants(doc.root())
        .into_iter()
        .find(|&n| doc.element(n).is_some_and(|e| e.has_class(class)))
}

fn find_entry_rows(doc: &Document) -> Vec<NodeId> {
    let Some(list) = find_first_with_class(doc, "entry-list") else {
        return Vec::new();
    };
    doc.children(list)
        .iter()
        .copied()
        .filter(|&n| doc.element(n).is_some_and(|e| e.has_class("entry-row")))
        .collect()
}

fn validate_window(doc: &Document, preview: &Desktop) -> Result<(), String> {
    let list = find_first_with_class(doc, "entry-list").ok_or("missing entry list")?;
    let window = doc.virtual_window(list).ok_or("missing virtual window")?;
    let rows = find_entry_rows(doc);
    let shown = preview.shown_indices();
    if window.count != shown.len()
        || rows.is_empty()
        || window.range.len() != rows.len()
        || window.range.end > shown.len()
    {
        return Err("logical and mounted entry counts disagree".into());
    }
    for (row, &i) in rows.into_iter().zip(&shown[window.range.clone()]) {
        let title = doc
            .descendants(row)
            .into_iter()
            .find(|&n| {
                doc.element(n).is_some_and(|el| el.tag == "bdi")
                    && doc
                        .parent(n)
                        .and_then(|p| doc.element(p))
                        .is_some_and(|el| el.tag == "strong")
            })
            .ok_or("missing mounted entry title")?;
        if node_text(doc, title) != preview.entry_title(i).ok_or("missing title")? {
            return Err("mounted entry does not match the filtered model".into());
        }
    }
    Ok(())
}

fn selected_entry_rows(doc: &Document) -> Vec<NodeId> {
    find_entry_rows(doc)
        .into_iter()
        .filter(|&n| doc.element(n).is_some_and(|e| e.has_class("selected")))
        .collect()
}

fn node_text(doc: &Document, root: NodeId) -> String {
    let mut out = String::new();
    for n in doc.descendants(root) {
        if let Some(t) = doc.text(n) {
            out.push_str(t);
        }
    }
    out
}

fn detail_heading_text(doc: &Document) -> Option<String> {
    let title_row = find_first_with_class(doc, "login-title-row")?;
    let h2 = doc
        .descendants(title_row)
        .into_iter()
        .find(|&n| doc.element(n).is_some_and(|e| e.tag == "h2"))?;
    Some(node_text(doc, h2))
}

fn panel_count_text(doc: &Document) -> Option<String> {
    let heading = find_first_with_class(doc, "panel-heading")?;
    let p = doc
        .descendants(heading)
        .into_iter()
        .find(|&n| doc.element(n).is_some_and(|e| e.tag == "p"))?;
    Some(node_text(doc, p))
}

fn expected_count_label(n: usize) -> String {
    if n == 1 {
        "1 item".to_string()
    } else {
        format!("{n} items")
    }
}

pub struct BenchSession {
    pub runtime: Runtime<Desktop, SystemText>,
    pub canvas: Canvas,
    clock_ms: u64,
}

impl BenchSession {
    pub fn new(
        loaded: Loaded,
        width: u32,
        height: u32,
        dark: bool,
        count: usize,
    ) -> Result<Self, String> {
        Self::new_with_scale(loaded, width, height, DEFAULT_SCALE, dark, count)
    }

    pub fn new_with_scale(
        loaded: Loaded,
        width: u32,
        height: u32,
        scale: f32,
        dark: bool,
        count: usize,
    ) -> Result<Self, String> {
        if count < 2 {
            return Err(format!("entry count {count} must be at least 2"));
        }
        let (phys_w, phys_h) = scaled_dimensions(width, height, scale)?;
        let stylist = sesame::stylist(loaded.sheet, width as f32, height as f32, dark);
        let program = Desktop::with_count(dark, width > 960, count);
        let mut runtime = Runtime::new(program, stylist, loaded.text);
        #[cfg(feature = "bench-metrics")]
        runtime.track_element_class("entry-row");
        sesame::start(&mut runtime);
        if (scale - 1.0).abs() > f32::EPSILON {
            let _ = runtime.dispatch(&Event::Resized {
                width: width as f32,
                height: height as f32,
                scale,
            });
        }
        let canvas = Canvas::new(phys_w, phys_h, scale, Rgba::WHITE);
        let mut session = BenchSession {
            runtime,
            canvas,
            clock_ms: 0,
        };
        session.settle_initial()?;
        Ok(session)
    }

    fn advance_clock(&mut self, delta_ms: u64) {
        self.clock_ms = self.clock_ms.saturating_add(delta_ms);
        let now = self.runtime.view().origin() + Duration::from_millis(self.clock_ms);
        self.runtime.tick(now);
    }

    fn settle_initial(&mut self) -> Result<(), String> {
        for _ in 0..4 {
            let _ = self.runtime.draw(&mut self.canvas);
            if !self
                .runtime
                .view()
                .frame()
                .is_some_and(|f| f.display_list.items.is_empty())
                && self.runtime.view().wake().is_none()
            {
                break;
            }
            self.advance_clock(16);
        }
        if !self.runtime.warnings().is_empty() {
            return Err(format!(
                "unexpected tree warnings during initial build: {}",
                self.runtime.warnings().join("; ")
            ));
        }
        if self.runtime.view().frame().is_none() {
            return Err("initial draw produced no frame".into());
        }
        Ok(())
    }

    fn node_center(&self, node: NodeId) -> Result<(f32, f32), String> {
        let frame = self
            .runtime
            .view()
            .frame()
            .ok_or_else(|| "missing frame".to_string())?;
        let layout_box = frame
            .layout
            .get(node)
            .ok_or_else(|| format!("node {node} has no layout box"))?;
        let rect = layout_box.border_box;
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return Err(format!("node {node} has empty bounds"));
        }
        Ok((rect.x + rect.width * 0.5, rect.y + rect.height * 0.5))
    }

    pub fn visible_row_target(
        &self,
        row_pos: usize,
    ) -> Result<(usize, String, (f32, f32)), String> {
        let shown = self.runtime.program.shown_indices();
        let entry_index = *shown
            .get(row_pos)
            .ok_or_else(|| format!("row position {row_pos} out of range"))?;
        let title = self
            .runtime
            .program
            .entry_title(entry_index)
            .ok_or_else(|| format!("missing entry title for index {entry_index}"))?
            .to_string();
        let doc = &self.runtime.view().doc;
        let rows = find_entry_rows(doc);
        let row_node = *rows
            .get(row_pos)
            .ok_or_else(|| format!("DOM entry row {row_pos} not found"))?;
        let button_node = doc
            .children(row_node)
            .iter()
            .copied()
            .find(|&n| {
                doc.element(n)
                    .is_some_and(|e| e.has_class("entry-row-main"))
            })
            .ok_or_else(|| format!("row {row_pos} missing .entry-row-main button"))?;
        let point = self.node_center(button_node)?;
        let hit = self
            .runtime
            .view()
            .hit_test(point.0, point.1)
            .ok_or_else(|| format!("row {row_pos} center does not hit any element"))?;
        let hits_button = hit == button_node || doc.ancestors(hit).any(|a| a == button_node);
        if !hits_button {
            return Err(format!(
                "row {row_pos} center hit node {hit} instead of button {button_node}"
            ));
        }
        Ok((entry_index, title, point))
    }

    pub fn select_change_at(
        &mut self,
        point: (f32, f32),
        expected_index: usize,
        expected_title: &str,
        prepare_hover: bool,
    ) -> Result<SampleRecord, String> {
        let before_index = self.runtime.program.selected_index();
        if before_index == Some(expected_index) {
            return Err(format!(
                "no-op selection: entry {expected_index} is already selected"
            ));
        }
        if !self.runtime.program.detail_open() {
            return Err("detail pane must be open before select_change".into());
        }
        if prepare_hover {
            let _ = self.runtime.dispatch(&Event::PointerMoved {
                x: point.0,
                y: point.1,
            });
            let _ = self.runtime.draw(&mut self.canvas);
        }
        self.advance_clock(1_000);
        #[cfg(feature = "bench-metrics")]
        let _ = self.runtime.view_mut().take_work();
        let started = Instant::now();
        #[cfg(feature = "bench-metrics")]
        let mut dispatch_metrics = latticeui::metrics::DispatchMetrics::default();
        let _ = self.runtime.dispatch(&Event::PointerButton {
            button: Button::Left,
            pressed: true,
        });
        #[cfg(feature = "bench-metrics")]
        dispatch_metrics.accumulate(self.runtime.last_dispatch_metrics());
        let _ = self.runtime.dispatch(&Event::PointerButton {
            button: Button::Left,
            pressed: false,
        });
        #[cfg(feature = "bench-metrics")]
        dispatch_metrics.accumulate(self.runtime.last_dispatch_metrics());
        let areas = self.runtime.draw(&mut self.canvas);
        let total = started.elapsed();
        #[cfg(feature = "bench-metrics")]
        let draw_metrics = self.runtime.last_draw_metrics().clone();

        if self.runtime.program.selected_index() != Some(expected_index) {
            return Err(format!(
                "selection did not change to {expected_index}: got {:?}",
                self.runtime.program.selected_index()
            ));
        }
        if self.runtime.program.selected_title() != Some(expected_title) {
            return Err(format!(
                "selected title mismatch: expected {expected_title:?}, got {:?}",
                self.runtime.program.selected_title()
            ));
        }
        if !self.runtime.program.detail_open() {
            return Err("detail pane closed unexpectedly after selection".into());
        }
        let doc = &self.runtime.view().doc;
        let heading = detail_heading_text(doc);
        if heading.as_deref() != Some(expected_title) {
            return Err(format!(
                "detail heading mismatch: expected {expected_title:?}, got {heading:?}"
            ));
        }
        let selected_rows = selected_entry_rows(doc);
        if selected_rows.len() != 1 {
            return Err(format!(
                "expected 1 selected DOM row, found {}",
                selected_rows.len()
            ));
        }
        let row_text = node_text(doc, selected_rows[0]);
        if !row_text.contains(expected_title) {
            return Err(format!(
                "selected DOM row text did not include {expected_title:?}"
            ));
        }
        if areas.is_empty() {
            return Err("select_change produced empty draw damage".into());
        }
        if !self.runtime.warnings().is_empty() {
            return Err(format!(
                "tree warnings after select_change: {}",
                self.runtime.warnings().join("; ")
            ));
        }
        let damage_pixels: usize = areas.iter().map(|a| a.width * a.height).sum();
        Ok(SampleRecord {
            total_ms: dur_ms(total),
            damage_areas: areas.len(),
            damage_pixels,
            #[cfg(feature = "bench-metrics")]
            dispatch: dispatch_metrics,
            #[cfg(feature = "bench-metrics")]
            draw: draw_metrics,
            #[cfg(feature = "bench-metrics")]
            list_changes: self.runtime.view_mut().take_work().lists,
        })
    }

    pub fn focus_search(&mut self) -> Result<(), String> {
        let search_node = find_by_id(&self.runtime.view().doc, "vault-search")
            .ok_or_else(|| "search input #vault-search not found".to_string())?;
        let point = self.node_center(search_node)?;
        let _ = self.runtime.dispatch(&Event::PointerMoved {
            x: point.0,
            y: point.1,
        });
        let _ = self.runtime.dispatch(&Event::PointerButton {
            button: Button::Left,
            pressed: true,
        });
        let _ = self.runtime.dispatch(&Event::PointerButton {
            button: Button::Left,
            pressed: false,
        });
        let _ = self.runtime.draw(&mut self.canvas);
        if self.runtime.view().focused() != Some(search_node) {
            return Err("clicking #vault-search did not focus the search input".into());
        }
        Ok(())
    }

    pub fn search_type_query(&mut self, query: &str) -> Result<SampleRecord, String> {
        if query.is_empty() {
            return Err("search query cannot be empty".into());
        }
        let before_query = self.runtime.program.query().to_string();
        let before_shown = self.runtime.program.shown_count();
        self.advance_clock(1_000);
        #[cfg(feature = "bench-metrics")]
        let _ = self.runtime.view_mut().take_work();
        let started = Instant::now();
        #[cfg(feature = "bench-metrics")]
        let mut dispatch_metrics = latticeui::metrics::DispatchMetrics::default();
        #[cfg(feature = "bench-metrics")]
        let mut draw_metrics = latticeui::metrics::DrawMetrics::default();
        let mut total_areas = 0usize;
        let mut total_pixels = 0usize;
        let mut expected_so_far = before_query.clone();

        for ch in query.chars() {
            let mut buf = [0u8; 4];
            let s: &str = ch.encode_utf8(&mut buf);
            expected_so_far.push(ch);
            let _ = self.runtime.dispatch(&Event::Key(KeyEvent {
                key: Key::Char(ch),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::default(),
                text: Some(Secret::from(s)),
            }));
            #[cfg(feature = "bench-metrics")]
            dispatch_metrics.accumulate(self.runtime.last_dispatch_metrics());
            let _ = self.runtime.dispatch(&Event::Key(KeyEvent {
                key: Key::Char(ch),
                pressed: false,
                repeat: false,
                modifiers: Modifiers::default(),
                text: None,
            }));
            #[cfg(feature = "bench-metrics")]
            dispatch_metrics.accumulate(self.runtime.last_dispatch_metrics());
            let areas = self.runtime.draw(&mut self.canvas);
            #[cfg(feature = "bench-metrics")]
            draw_metrics.accumulate(self.runtime.last_draw_metrics());
            total_areas += areas.len();
            total_pixels += areas.iter().map(|a| a.width * a.height).sum::<usize>();
        }
        let total = started.elapsed();

        if self.runtime.program.query() != expected_so_far {
            return Err(format!(
                "search query mismatch: expected {expected_so_far:?}, got {:?}",
                self.runtime.program.query()
            ));
        }
        let after_shown = self.runtime.program.shown_count();
        if after_shown >= before_shown {
            return Err(format!(
                "no-op search: shown count did not decrease (before {before_shown}, after {after_shown})"
            ));
        }
        if after_shown == 0 {
            return Err("search produced 0 matching rows; expected a non-empty subset".into());
        }
        let doc = &self.runtime.view().doc;
        validate_window(doc, &self.runtime.program)?;
        let expected_label = expected_count_label(after_shown);
        let label = panel_count_text(doc);
        if label.as_deref() != Some(expected_label.as_str()) {
            return Err(format!(
                "panel count label mismatch after search: expected {expected_label:?}, got {label:?}"
            ));
        }
        if total_areas == 0 {
            return Err("search_type produced empty draw damage".into());
        }
        if !self.runtime.warnings().is_empty() {
            return Err(format!(
                "tree warnings after search_type: {}",
                self.runtime.warnings().join("; ")
            ));
        }
        Ok(SampleRecord {
            total_ms: dur_ms(total),
            damage_areas: total_areas,
            damage_pixels: total_pixels,
            #[cfg(feature = "bench-metrics")]
            dispatch: dispatch_metrics,
            #[cfg(feature = "bench-metrics")]
            draw: draw_metrics,
            #[cfg(feature = "bench-metrics")]
            list_changes: self.runtime.view_mut().take_work().lists,
        })
    }

    pub fn search_clear_active(&mut self) -> Result<SampleRecord, String> {
        if self.runtime.program.query().is_empty() {
            return Err("no-op search clear: search query is already empty".into());
        }
        let before_shown = self.runtime.program.shown_count();
        let full_count = self.runtime.program.entry_count();
        self.advance_clock(1_000);
        #[cfg(feature = "bench-metrics")]
        let _ = self.runtime.view_mut().take_work();
        let started = Instant::now();
        #[cfg(feature = "bench-metrics")]
        let mut dispatch_metrics = latticeui::metrics::DispatchMetrics::default();
        let _ = self.runtime.dispatch(&Event::Key(KeyEvent {
            key: Key::Escape,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
            text: None,
        }));
        #[cfg(feature = "bench-metrics")]
        dispatch_metrics.accumulate(self.runtime.last_dispatch_metrics());
        let _ = self.runtime.dispatch(&Event::Key(KeyEvent {
            key: Key::Escape,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::default(),
            text: None,
        }));
        #[cfg(feature = "bench-metrics")]
        dispatch_metrics.accumulate(self.runtime.last_dispatch_metrics());
        let areas = self.runtime.draw(&mut self.canvas);
        let total = started.elapsed();
        #[cfg(feature = "bench-metrics")]
        let draw_metrics = self.runtime.last_draw_metrics().clone();

        if !self.runtime.program.query().is_empty() {
            return Err(format!(
                "search did not clear: query is still {:?}",
                self.runtime.program.query()
            ));
        }
        let after_shown = self.runtime.program.shown_count();
        if after_shown != full_count || after_shown <= before_shown {
            return Err(format!(
                "no-op search clear: expected {full_count} rows (above {before_shown}), got {after_shown}"
            ));
        }
        let doc = &self.runtime.view().doc;
        validate_window(doc, &self.runtime.program)?;
        let expected_label = expected_count_label(full_count);
        let label = panel_count_text(doc);
        if label.as_deref() != Some(expected_label.as_str()) {
            return Err(format!(
                "panel count label mismatch after clear: expected {expected_label:?}, got {label:?}"
            ));
        }
        if areas.is_empty() {
            return Err("search_clear produced empty draw damage".into());
        }
        if !self.runtime.warnings().is_empty() {
            return Err(format!(
                "tree warnings after search_clear: {}",
                self.runtime.warnings().join("; ")
            ));
        }
        let damage_pixels: usize = areas.iter().map(|a| a.width * a.height).sum();
        Ok(SampleRecord {
            total_ms: dur_ms(total),
            damage_areas: areas.len(),
            damage_pixels,
            #[cfg(feature = "bench-metrics")]
            dispatch: dispatch_metrics,
            #[cfg(feature = "bench-metrics")]
            draw: draw_metrics,
            #[cfg(feature = "bench-metrics")]
            list_changes: self.runtime.view_mut().take_work().lists,
        })
    }

    pub fn list_scroller_info(&self) -> Result<(NodeId, (f32, f32), f32), String> {
        let list_node = find_first_with_class(&self.runtime.view().doc, "entry-list")
            .ok_or_else(|| "missing .entry-list container".to_string())?;
        let scroller = self
            .runtime
            .view()
            .scrollers()
            .iter()
            .find(|s| s.node == list_node)
            .copied()
            .ok_or_else(|| ".entry-list is not a scrollable container".to_string())?;
        let center = (
            scroller.port.x + scroller.port.width * 0.5,
            scroller.port.y + scroller.port.height * 0.5,
        );
        Ok((list_node, center, scroller.max.1))
    }

    pub fn reset_list_scroll(&mut self) -> Result<(), String> {
        let (list_node, _, _) = self.list_scroller_info()?;
        let _ = self.runtime.view_mut().scroll_to(list_node, 0.0, 0.0);
        let _ = self.runtime.draw(&mut self.canvas);
        Ok(())
    }

    pub fn scroll_fixed_at(&mut self, point: (f32, f32), dy: f32) -> Result<SampleRecord, String> {
        if !dy.is_finite() || dy <= 0.0 {
            return Err("scroll distance must be finite and positive".into());
        }
        let (list_node, _, max_y) = self.list_scroller_info()?;
        if max_y < dy {
            return Err(format!(
                "no-op scroll: list max scroll {max_y:.1} px is smaller than requested {dy:.1} px"
            ));
        }
        let _ = self.runtime.dispatch(&Event::PointerMoved {
            x: point.0,
            y: point.1,
        });
        let _ = self.runtime.draw(&mut self.canvas);
        let before_y = self.runtime.view().scroll_offset(list_node).1;
        self.advance_clock(1_000);
        #[cfg(feature = "bench-metrics")]
        let _ = self.runtime.view_mut().take_work();
        let started = Instant::now();
        let _ = self.runtime.dispatch(&Event::Scroll { dx: 0.0, dy });
        #[cfg(feature = "bench-metrics")]
        let dispatch_metrics = self.runtime.last_dispatch_metrics().clone();
        let areas = self.runtime.draw(&mut self.canvas);
        let total = started.elapsed();
        #[cfg(feature = "bench-metrics")]
        let draw_metrics = self.runtime.last_draw_metrics().clone();

        validate_window(&self.runtime.view().doc, &self.runtime.program)?;
        let after_y = self.runtime.view().scroll_offset(list_node).1;
        let moved = after_y - before_y;
        let min_expected = (dy - 10.0).max(1.0);
        if moved < min_expected {
            return Err(format!(
                "no-op scroll: vertical offset moved by {moved:.2} px (before {before_y:.2}, after {after_y:.2}, expected at least {min_expected:.2})"
            ));
        }
        if areas.is_empty() {
            return Err("scroll_fixed produced empty draw damage".into());
        }
        if !self.runtime.warnings().is_empty() {
            return Err(format!(
                "tree warnings after scroll_fixed: {}",
                self.runtime.warnings().join("; ")
            ));
        }
        let damage_pixels: usize = areas.iter().map(|a| a.width * a.height).sum();
        Ok(SampleRecord {
            total_ms: dur_ms(total),
            damage_areas: areas.len(),
            damage_pixels,
            #[cfg(feature = "bench-metrics")]
            dispatch: dispatch_metrics,
            #[cfg(feature = "bench-metrics")]
            draw: draw_metrics,
            #[cfg(feature = "bench-metrics")]
            list_changes: self.runtime.view_mut().take_work().lists,
        })
    }
}

pub fn summarize_action(
    name: &str,
    steps_per_sample: usize,
    samples: &[SampleRecord],
) -> Result<ActionReport, String> {
    if samples.is_empty() {
        return Err(format!("no samples collected for action {name}"));
    }
    let totals: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
    let last = samples.last().ok_or_else(|| "empty samples".to_string())?;
    #[cfg(feature = "bench-metrics")]
    let collect = |f: fn(&SampleRecord) -> f64| -> Result<SummaryStats, String> {
        let vals: Vec<f64> = samples.iter().map(f).collect();
        summarize_ms(&vals)
    };
    #[cfg(feature = "bench-metrics")]
    let last_render_counts = {
        let mut combined = last.dispatch.handle_render.clone();
        combined.accumulate(&last.dispatch.post_focus_render);
        combined.accumulate(&last.draw.render);
        RenderCountSummary {
            total_passes: combined.passes,
            full_cascades: combined.style_full_cascades,
            incremental_restyles: combined.style_incremental,
            style_cache_hits: combined.style_cache_hits,
            nodes_restyled: combined.nodes_restyled,
            layout_passes: combined.layout_passes,
            layout_reused: combined.layout_reused,
            display_items: combined.display_items,
        }
    };
    Ok(ActionReport {
        name: name.to_string(),
        steps_per_sample,
        total: summarize_ms(&totals)?,
        damage_areas_last: last.damage_areas,
        damage_pixels_last: last.damage_pixels,
        #[cfg(feature = "bench-metrics")]
        dispatch_total: collect(|s| dur_ms(s.dispatch.total))?,
        #[cfg(feature = "bench-metrics")]
        handle: collect(|s| dur_ms(s.dispatch.handle))?,
        #[cfg(feature = "bench-metrics")]
        handle_render_style: collect(|s| dur_ms(s.dispatch.handle_render.style))?,
        #[cfg(feature = "bench-metrics")]
        handle_render_layout: collect(|s| dur_ms(s.dispatch.handle_render.layout))?,
        #[cfg(feature = "bench-metrics")]
        handle_render_paint: collect(|s| dur_ms(s.dispatch.handle_render.paint))?,
        #[cfg(feature = "bench-metrics")]
        update_messages: collect(|s| dur_ms(s.dispatch.update_messages))?,
        #[cfg(feature = "bench-metrics")]
        view_build: collect(|s| dur_ms(s.dispatch.view_build))?,
        #[cfg(feature = "bench-metrics")]
        patch: collect(|s| dur_ms(s.dispatch.patch))?,
        #[cfg(feature = "bench-metrics")]
        post_focus_render: collect(|s| {
            dur_ms(
                s.dispatch.post_focus_render.style
                    + s.dispatch.post_focus_render.motion
                    + s.dispatch.post_focus_render.layout
                    + s.dispatch.post_focus_render.paint,
            )
        })?,
        #[cfg(feature = "bench-metrics")]
        total_style: collect(|s| {
            dur_ms(
                s.dispatch.handle_render.style
                    + s.dispatch.post_focus_render.style
                    + s.draw.render.style,
            )
        })?,
        #[cfg(feature = "bench-metrics")]
        total_motion: collect(|s| {
            dur_ms(
                s.dispatch.handle_render.motion
                    + s.dispatch.post_focus_render.motion
                    + s.draw.render.motion,
            )
        })?,
        #[cfg(feature = "bench-metrics")]
        total_layout: collect(|s| {
            dur_ms(
                s.dispatch.handle_render.layout
                    + s.dispatch.post_focus_render.layout
                    + s.draw.render.layout,
            )
        })?,
        #[cfg(feature = "bench-metrics")]
        total_paint: collect(|s| {
            dur_ms(
                s.dispatch.handle_render.paint
                    + s.dispatch.post_focus_render.paint
                    + s.draw.render.paint,
            )
        })?,
        #[cfg(feature = "bench-metrics")]
        draw_total: collect(|s| dur_ms(s.draw.total))?,
        #[cfg(feature = "bench-metrics")]
        draw_style: collect(|s| dur_ms(s.draw.render.style))?,
        #[cfg(feature = "bench-metrics")]
        draw_motion: collect(|s| dur_ms(s.draw.render.motion))?,
        #[cfg(feature = "bench-metrics")]
        draw_layout: collect(|s| dur_ms(s.draw.render.layout))?,
        #[cfg(feature = "bench-metrics")]
        draw_paint: collect(|s| dur_ms(s.draw.render.paint))?,
        #[cfg(feature = "bench-metrics")]
        draw_damage: collect(|s| dur_ms(s.draw.damage))?,
        #[cfg(feature = "bench-metrics")]
        draw_raster: collect(|s| dur_ms(s.draw.raster))?,
        #[cfg(feature = "bench-metrics")]
        draw_render: collect(|s| dur_ms(s.draw.damage + s.draw.raster))?,
        #[cfg(feature = "bench-metrics")]
        last_patch_counts: last.dispatch.patch_counts.clone(),
        #[cfg(feature = "bench-metrics")]
        last_list_changes: last.list_changes.clone(),
        #[cfg(feature = "bench-metrics")]
        last_render_counts,
        #[cfg(feature = "bench-metrics")]
        view_rebuilt: last.dispatch.view_rebuilt,
    })
}

pub fn run_size(config: &BenchConfig, entry_count: usize) -> Result<SizeReport, String> {
    config.validate()?;
    let (loaded, _) = load_verified_assets(&config.assets_dir)?;
    let mut session = BenchSession::new_with_scale(
        loaded,
        config.width,
        config.height,
        config.scale,
        config.dark,
        entry_count,
    )?;
    let dom_nodes_initial = session.runtime.view().doc.len();

    let (row_a_idx, row_a_title, row_a_pt) = session.visible_row_target(0)?;
    let (row_b_idx, row_b_title, row_b_pt) = session.visible_row_target(1)?;
    if row_a_idx == row_b_idx {
        return Err("first two visible rows share the same entry index".into());
    }

    let mut select_samples = Vec::with_capacity(config.samples);
    for iter in 0..(config.warmups + config.samples) {
        let (target_idx, target_title, target_pt) =
            if session.runtime.program.selected_index() == Some(row_a_idx) {
                (row_b_idx, row_b_title.as_str(), row_b_pt)
            } else {
                (row_a_idx, row_a_title.as_str(), row_a_pt)
            };
        let record = session.select_change_at(target_pt, target_idx, target_title, true)?;
        if iter >= config.warmups {
            select_samples.push(record);
        }
    }

    session.focus_search()?;
    let mut search_type_samples = Vec::with_capacity(config.samples);
    let mut search_clear_samples = Vec::with_capacity(config.samples);
    let mut search_match_count = 0usize;
    for iter in 0..(config.warmups + config.samples) {
        let type_rec = session.search_type_query(&config.search_query)?;
        search_match_count = session.runtime.program.shown_count();
        let clear_rec = session.search_clear_active()?;
        if iter >= config.warmups {
            search_type_samples.push(type_rec);
            search_clear_samples.push(clear_rec);
        }
    }

    session.reset_list_scroll()?;
    let mut scroll_samples = Vec::with_capacity(config.samples);
    for iter in 0..(config.warmups + config.samples) {
        let (list_node, center, max_y) = session.list_scroller_info()?;
        let current_y = session.runtime.view().scroll_offset(list_node).1;
        if current_y + config.scroll_step > max_y {
            session.reset_list_scroll()?;
        }
        let scroll_rec = session.scroll_fixed_at(center, config.scroll_step)?;
        if iter >= config.warmups {
            scroll_samples.push(scroll_rec);
        }
    }

    let actions = vec![
        summarize_action("select_change", 1, &select_samples)?,
        summarize_action(
            "search_type",
            config.search_query.chars().count(),
            &search_type_samples,
        )?,
        summarize_action("search_clear", 1, &search_clear_samples)?,
        summarize_action("scroll_fixed", 1, &scroll_samples)?,
    ];

    Ok(SizeReport {
        entry_count,
        dom_nodes_initial,
        search_match_count,
        actions,
    })
}

pub fn run_suite(config: &BenchConfig) -> Result<BenchReport, String> {
    config.validate()?;
    let (_, assets) = load_verified_assets(&config.assets_dir)?;
    let mut sizes = Vec::with_capacity(config.sizes.len());
    for &entry_count in &config.sizes {
        sizes.push(run_size(config, entry_count)?);
    }
    Ok(BenchReport {
        width: config.width,
        height: config.height,
        scale: config.scale,
        dark: config.dark,
        warmups: config.warmups,
        samples: config.samples,
        scroll_step: config.scroll_step,
        search_query: config.search_query.clone(),
        assets,
        sizes,
    })
}

pub fn format_header(config: &BenchConfig, assets: &AssetMetadata) -> String {
    let mut out = String::new();
    let theme = if config.dark { "dark" } else { "light" };
    let (phys_w, phys_h) = scaled_dimensions(config.width, config.height, config.scale)
        .unwrap_or((config.width as usize, config.height as usize));
    let _ = writeln!(out, "Lattice Sesame preview benchmark");
    let scale_label = if (config.scale * 10.0).fract().abs() < 1e-4 {
        format!("{:.1}", config.scale)
    } else {
        format!("{:.2}", config.scale)
    };
    let _ = writeln!(
        out,
        "target: {}, viewport: {}x{} scale {scale_label} (buffer {}x{}), theme: {theme}, warmups: {}, samples: {}, scroll_step: {:.0} px, search_query: {:?}",
        config.target.as_str(),
        config.width,
        config.height,
        phys_w,
        phys_h,
        config.warmups,
        config.samples,
        config.scroll_step,
        config.search_query
    );
    let _ = writeln!(
        out,
        "assets: tokens.css {} B, app.css {} B, {} font faces, {} font files, fingerprint {}, css warnings {}",
        assets.tokens_bytes,
        assets.app_css_bytes,
        assets.font_face_count,
        assets.font_files_verified,
        assets.fingerprint_hex,
        assets.css_warnings
    );
    match config.target {
        BenchTarget::Cpu => {
            let _ = writeln!(
                out,
                "scope: timings cover event dispatch through completed CPU draw into Canvas and do not include Wayland upload, compositing or screen presentation"
            );
        }
        BenchTarget::Gpu => {
            let _ = writeln!(
                out,
                "scope: timings cover event dispatch, View::prepare, headless GPU command encode/submit, and GPU completion wait (readback reported separately) and do not include Wayland swapchain present or compositing"
            );
        }
        BenchTarget::Compare => {
            let _ = writeln!(
                out,
                "scope: paired CPU Canvas draw versus headless GPU offscreen render on identical inputs (GPU readback reported separately); neither includes Wayland upload/swapchain present or compositing"
            );
        }
    }
    out
}

#[cfg(feature = "bench-metrics")]
fn format_list_changes(
    updates: &latticeui::metrics::PatchMetrics,
    lists: &latticeui::metrics::PatchMetrics,
) -> String {
    let mut all = updates.clone();
    all.accumulate(lists);
    let mut out = String::new();
    for (name, counts) in [("list sync", lists), ("both together", &all)] {
        let _ = writeln!(
            out,
            "  rows by {name}: constructed={}, reused={}, created={}, removed={}, mutated={}",
            counts.tracked_elements_built,
            counts.tracked_elements_reused,
            counts.tracked_elements_created,
            counts.tracked_elements_removed,
            counts.tracked_elements_mutated,
        );
    }
    out
}

pub fn format_size_report(size: &SizeReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "=== entries: {} (initial DOM nodes: {}, search matches: {}) ===",
        size.entry_count, size.dom_nodes_initial, size.search_match_count
    );
    for action in &size.actions {
        let _ = writeln!(
            out,
            "action {} (steps/sample: {}, n={}): total median {:.2} ms, p95 {:.2} ms (min {:.2}, max {:.2}), damage {} areas / {} px",
            action.name,
            action.steps_per_sample,
            action.total.count,
            action.total.median_ms,
            action.total.p95_ms,
            action.total.min_ms,
            action.total.max_ms,
            action.damage_areas_last,
            action.damage_pixels_last
        );
        #[cfg(feature = "bench-metrics")]
        {
            let _ = writeln!(
                out,
                "  dispatch median {:.2} ms (p95 {:.2}): handle {:.2} [style {:.2}, layout {:.2}, paint {:.2}], update {:.2}, view {:.2}, patch {:.2}, focus_render {:.2}",
                action.dispatch_total.median_ms,
                action.dispatch_total.p95_ms,
                action.handle.median_ms,
                action.handle_render_style.median_ms,
                action.handle_render_layout.median_ms,
                action.handle_render_paint.median_ms,
                action.update_messages.median_ms,
                action.view_build.median_ms,
                action.patch.median_ms,
                action.post_focus_render.median_ms,
            );
            let _ = writeln!(
                out,
                "  draw median {:.2} ms (p95 {:.2}): style {:.2}, motion {:.2}, layout {:.2}, paint {:.2}, damage {:.2}, raster {:.2}",
                action.draw_total.median_ms,
                action.draw_total.p95_ms,
                action.draw_style.median_ms,
                action.draw_motion.median_ms,
                action.draw_layout.median_ms,
                action.draw_paint.median_ms,
                action.draw_damage.median_ms,
                action.draw_raster.median_ms,
            );
            let _ = writeln!(
                out,
                "  all-pass stage medians: view {:.2}, patch {:.2}, style {:.2}, motion {:.2}, layout {:.2}, paint {:.2}, damage {:.2}, raster {:.2}",
                action.view_build.median_ms,
                action.patch.median_ms,
                action.total_style.median_ms,
                action.total_motion.median_ms,
                action.total_layout.median_ms,
                action.total_paint.median_ms,
                action.draw_damage.median_ms,
                action.draw_raster.median_ms,
            );
            let pc = &action.last_patch_counts;
            let rc = &action.last_render_counts;
            let _ = writeln!(
                out,
                "  rows: view_rebuilt={}, constructed={}, reused={}, created={}, removed={}, mutated={} | dom nodes: built={}, reused={}, created={}, removed={}, mutated={}",
                action.view_rebuilt,
                pc.tracked_elements_built,
                pc.tracked_elements_reused,
                pc.tracked_elements_created,
                pc.tracked_elements_removed,
                pc.tracked_elements_mutated,
                pc.view_nodes_built,
                pc.dom_nodes_reused,
                pc.dom_nodes_created,
                pc.dom_nodes_removed,
                pc.dom_nodes_mutated,
            );
            out.push_str(&format_list_changes(pc, &action.last_list_changes));
            let _ = writeln!(
                out,
                "  render counts: passes={}, full_cascades={}, incremental_restyles={}, style_cache_hits={}, nodes_restyled={}, layout_passes={}, layout_reused={}, display_items={}",
                rc.total_passes,
                rc.full_cascades,
                rc.incremental_restyles,
                rc.style_cache_hits,
                rc.nodes_restyled,
                rc.layout_passes,
                rc.layout_reused,
                rc.display_items,
            );
        }
    }
    out
}

pub fn format_report(report: &BenchReport) -> String {
    let cfg = BenchConfig {
        assets_dir: PathBuf::new(),
        sizes: report.sizes.iter().map(|s| s.entry_count).collect(),
        warmups: report.warmups,
        samples: report.samples,
        width: report.width,
        height: report.height,
        scale: report.scale,
        target: BenchTarget::Cpu,
        dark: report.dark,
        scroll_step: report.scroll_step,
        search_query: report.search_query.clone(),
    };
    let mut out = format_header(&cfg, &report.assets);
    for size in &report.sizes {
        out.push_str(&format_size_report(size));
    }
    out
}

#[cfg(feature = "gpu")]
#[derive(Clone, Debug, Default)]
pub struct GpuSampleRecord {
    pub total_ms: f64,
    pub total_with_readback_ms: f64,
    pub dispatch_ms: f64,
    pub render_prep_ms: f64,
    pub gpu_encode_submit_ms: f64,
    pub gpu_wait_ms: f64,
    pub gpu_readback_ms: f64,
    pub frames_rendered: usize,
    pub atlas_entries: usize,
    pub atlas_evictions: u64,
    pub layer_vram_bytes: u64,
    #[cfg(feature = "bench-metrics")]
    pub dispatch: latticeui::metrics::DispatchMetrics,
    #[cfg(feature = "bench-metrics")]
    pub prep_render: latticeui::metrics::RenderMetrics,
    #[cfg(feature = "bench-metrics")]
    pub list_changes: latticeui::metrics::PatchMetrics,
}

#[cfg(feature = "gpu")]
#[derive(Clone, Debug)]
pub struct GpuActionReport {
    pub name: String,
    pub steps_per_sample: usize,
    pub total: SummaryStats,
    pub total_with_readback: SummaryStats,
    pub dispatch: SummaryStats,
    pub render_prep: SummaryStats,
    pub gpu_encode_submit: SummaryStats,
    pub gpu_wait: SummaryStats,
    pub gpu_render: SummaryStats,
    pub gpu_readback: SummaryStats,
    pub frames_rendered_last: usize,
    pub atlas_entries_last: usize,
    pub atlas_evictions_last: u64,
    pub layer_vram_bytes_last: u64,
    #[cfg(feature = "bench-metrics")]
    pub total_style: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub total_motion: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub total_layout: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub total_paint: SummaryStats,
    #[cfg(feature = "bench-metrics")]
    pub last_patch_counts: latticeui::metrics::PatchMetrics,
    #[cfg(feature = "bench-metrics")]
    pub last_list_changes: latticeui::metrics::PatchMetrics,
    #[cfg(feature = "bench-metrics")]
    pub last_render_counts: RenderCountSummary,
    #[cfg(feature = "bench-metrics")]
    pub view_rebuilt: bool,
}

#[cfg(feature = "gpu")]
#[derive(Clone, Debug)]
pub struct GpuSizeReport {
    pub entry_count: usize,
    pub dom_nodes_initial: usize,
    pub search_match_count: usize,
    pub adapter_name: String,
    pub actions: Vec<GpuActionReport>,
}

#[cfg(feature = "gpu")]
#[derive(Clone, Debug)]
pub struct GpuBenchReport {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub dark: bool,
    pub warmups: usize,
    pub samples: usize,
    pub scroll_step: f32,
    pub search_query: String,
    pub adapter_name: String,
    pub assets: AssetMetadata,
    pub sizes: Vec<GpuSizeReport>,
}

#[cfg(feature = "gpu")]
#[derive(Clone, Debug)]
pub struct CompareSizeReport {
    pub cpu: SizeReport,
    pub gpu: GpuSizeReport,
}

#[cfg(feature = "gpu")]
#[derive(Clone, Debug)]
pub struct CompareBenchReport {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub dark: bool,
    pub warmups: usize,
    pub samples: usize,
    pub scroll_step: f32,
    pub search_query: String,
    pub assets: AssetMetadata,
    pub sizes: Vec<CompareSizeReport>,
}

#[cfg(feature = "gpu")]
pub struct GpuBenchSession {
    pub runtime: Runtime<Desktop, SystemText>,
    pub renderer: latticeui::gpu::GpuRenderer,
    pub surface: latticeui::raster::SurfaceInfo,
    clock_ms: u64,
}

#[cfg(feature = "gpu")]
struct GpuStepTiming {
    prep_ms: f64,
    encode_submit_ms: f64,
    gpu_wait_ms: f64,
    readback_ms: f64,
    rendered: bool,
    #[cfg(feature = "bench-metrics")]
    prep_render: latticeui::metrics::RenderMetrics,
}

#[cfg(feature = "gpu")]
impl GpuBenchSession {
    pub fn new_with_scale(
        loaded: Loaded,
        width: u32,
        height: u32,
        scale: f32,
        dark: bool,
        count: usize,
    ) -> Result<Self, String> {
        if count < 2 {
            return Err(format!("entry count {count} must be at least 2"));
        }
        let (phys_w, phys_h) = scaled_dimensions(width, height, scale)?;
        let renderer =
            latticeui::gpu::GpuRenderer::new_headless(latticeui::gpu::GpuFormat::Bgra8Unorm)
                .map_err(|e| format!("GPU renderer initialization failed: {e}"))?;
        let surface = latticeui::raster::SurfaceInfo::new(phys_w, phys_h, scale, Rgba::WHITE);
        let stylist = sesame::stylist(loaded.sheet, width as f32, height as f32, dark);
        let program = Desktop::with_count(dark, width > 960, count);
        let mut runtime = Runtime::new(program, stylist, loaded.text);
        #[cfg(feature = "bench-metrics")]
        runtime.track_element_class("entry-row");
        sesame::start(&mut runtime);
        if (scale - 1.0).abs() > f32::EPSILON {
            let _ = runtime.dispatch(&Event::Resized {
                width: width as f32,
                height: height as f32,
                scale,
            });
        }
        let mut session = GpuBenchSession {
            runtime,
            renderer,
            surface,
            clock_ms: 0,
        };
        session.settle_initial()?;
        Ok(session)
    }

    fn advance_clock(&mut self, delta_ms: u64) {
        self.clock_ms = self.clock_ms.saturating_add(delta_ms);
        let now = self.runtime.view().origin() + Duration::from_millis(self.clock_ms);
        self.runtime.tick(now);
    }

    fn render_step(&mut self, include_readback: bool) -> Result<GpuStepTiming, String> {
        let prep_started = Instant::now();
        let prepared = self.runtime.prepare(self.surface);
        let prep_ms = dur_ms(prep_started.elapsed());
        let (rendered, timings) = match prepared {
            Some(latticeui::view::PreparedFrame::Ready { display_list, .. }) => {
                let (frame, timings) = self
                    .renderer
                    .render_offscreen_profiled(display_list, self.surface, include_readback)
                    .map_err(|e| format!("GPU render failed: {e}"))?;
                if include_readback {
                    let expected = self.surface.width * self.surface.height * 4;
                    let frame =
                        frame.ok_or_else(|| "GPU readback returned no frame".to_string())?;
                    if frame.bytes.len() != expected {
                        return Err(format!(
                            "GPU readback byte count mismatch: expected {expected}, got {}",
                            frame.bytes.len()
                        ));
                    }
                }
                (true, timings)
            }
            Some(
                latticeui::view::PreparedFrame::Unchanged { .. }
                | latticeui::view::PreparedFrame::Empty,
            ) => (false, latticeui::gpu::GpuRenderTimings::default()),
            None => return Err("Runtime::prepare unexpectedly returned None".into()),
        };
        #[cfg(feature = "bench-metrics")]
        let prep_render = self.runtime.view_mut().take_render_metrics();
        Ok(GpuStepTiming {
            prep_ms,
            encode_submit_ms: dur_ms(timings.encode_submit),
            gpu_wait_ms: dur_ms(timings.gpu_wait),
            readback_ms: dur_ms(timings.readback),
            rendered,
            #[cfg(feature = "bench-metrics")]
            prep_render,
        })
    }

    fn settle_initial(&mut self) -> Result<(), String> {
        for _ in 0..4 {
            let _ = self.render_step(false)?;
            if !self
                .runtime
                .view()
                .frame()
                .is_some_and(|f| f.display_list.items.is_empty())
                && self.runtime.view().wake().is_none()
            {
                break;
            }
            self.advance_clock(16);
        }
        if !self.runtime.warnings().is_empty() {
            return Err(format!(
                "unexpected tree warnings during initial build: {}",
                self.runtime.warnings().join("; ")
            ));
        }
        if self.runtime.view().frame().is_none() {
            return Err("initial GPU prepare produced no frame".into());
        }
        Ok(())
    }

    fn node_center(&self, node: NodeId) -> Result<(f32, f32), String> {
        let frame = self
            .runtime
            .view()
            .frame()
            .ok_or_else(|| "missing frame".to_string())?;
        let layout_box = frame
            .layout
            .get(node)
            .ok_or_else(|| format!("node {node} has no layout box"))?;
        let rect = layout_box.border_box;
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return Err(format!("node {node} has empty bounds"));
        }
        Ok((rect.x + rect.width * 0.5, rect.y + rect.height * 0.5))
    }

    pub fn visible_row_target(
        &self,
        row_pos: usize,
    ) -> Result<(usize, String, (f32, f32)), String> {
        let shown = self.runtime.program.shown_indices();
        let entry_index = *shown
            .get(row_pos)
            .ok_or_else(|| format!("row position {row_pos} out of range"))?;
        let title = self
            .runtime
            .program
            .entry_title(entry_index)
            .ok_or_else(|| format!("missing entry title for index {entry_index}"))?
            .to_string();
        let doc = &self.runtime.view().doc;
        let rows = find_entry_rows(doc);
        let row_node = *rows
            .get(row_pos)
            .ok_or_else(|| format!("DOM entry row {row_pos} not found"))?;
        let button_node = doc
            .children(row_node)
            .iter()
            .copied()
            .find(|&n| {
                doc.element(n)
                    .is_some_and(|e| e.has_class("entry-row-main"))
            })
            .ok_or_else(|| format!("row {row_pos} missing .entry-row-main button"))?;
        let point = self.node_center(button_node)?;
        let hit = self
            .runtime
            .view()
            .hit_test(point.0, point.1)
            .ok_or_else(|| format!("row {row_pos} center does not hit any element"))?;
        let hits_button = hit == button_node || doc.ancestors(hit).any(|a| a == button_node);
        if !hits_button {
            return Err(format!(
                "row {row_pos} center hit node {hit} instead of button {button_node}"
            ));
        }
        Ok((entry_index, title, point))
    }

    pub fn select_change_at(
        &mut self,
        point: (f32, f32),
        expected_index: usize,
        expected_title: &str,
        prepare_hover: bool,
    ) -> Result<GpuSampleRecord, String> {
        let before_index = self.runtime.program.selected_index();
        if before_index == Some(expected_index) {
            return Err(format!(
                "no-op selection: entry {expected_index} is already selected"
            ));
        }
        if !self.runtime.program.detail_open() {
            return Err("detail pane must be open before select_change".into());
        }
        if prepare_hover {
            let _ = self.runtime.dispatch(&Event::PointerMoved {
                x: point.0,
                y: point.1,
            });
            let _ = self.render_step(false)?;
        }
        self.advance_clock(1_000);
        #[cfg(feature = "bench-metrics")]
        let _ = self.runtime.view_mut().take_work();
        let dispatch_started = Instant::now();
        #[cfg(feature = "bench-metrics")]
        let mut dispatch_metrics = latticeui::metrics::DispatchMetrics::default();
        let _ = self.runtime.dispatch(&Event::PointerButton {
            button: Button::Left,
            pressed: true,
        });
        #[cfg(feature = "bench-metrics")]
        dispatch_metrics.accumulate(self.runtime.last_dispatch_metrics());
        let _ = self.runtime.dispatch(&Event::PointerButton {
            button: Button::Left,
            pressed: false,
        });
        #[cfg(feature = "bench-metrics")]
        dispatch_metrics.accumulate(self.runtime.last_dispatch_metrics());
        let dispatch_ms = dur_ms(dispatch_started.elapsed());
        let step = self.render_step(true)?;

        if self.runtime.program.selected_index() != Some(expected_index) {
            return Err(format!(
                "selection did not change to {expected_index}: got {:?}",
                self.runtime.program.selected_index()
            ));
        }
        if self.runtime.program.selected_title() != Some(expected_title) {
            return Err(format!(
                "selected title mismatch: expected {expected_title:?}, got {:?}",
                self.runtime.program.selected_title()
            ));
        }
        if !self.runtime.program.detail_open() {
            return Err("detail pane closed unexpectedly after selection".into());
        }
        let doc = &self.runtime.view().doc;
        let heading = detail_heading_text(doc);
        if heading.as_deref() != Some(expected_title) {
            return Err(format!(
                "detail heading mismatch: expected {expected_title:?}, got {heading:?}"
            ));
        }
        let selected_rows = selected_entry_rows(doc);
        if selected_rows.len() != 1 {
            return Err(format!(
                "expected 1 selected DOM row, found {}",
                selected_rows.len()
            ));
        }
        let row_text = node_text(doc, selected_rows[0]);
        if !row_text.contains(expected_title) {
            return Err(format!(
                "selected DOM row text did not include {expected_title:?}"
            ));
        }
        if !step.rendered {
            return Err("select_change skipped GPU rendering unexpectedly".into());
        }
        if !self.runtime.warnings().is_empty() {
            return Err(format!(
                "tree warnings after select_change: {}",
                self.runtime.warnings().join("; ")
            ));
        }
        let total_ms = dispatch_ms + step.prep_ms + step.encode_submit_ms + step.gpu_wait_ms;
        Ok(GpuSampleRecord {
            total_ms,
            total_with_readback_ms: total_ms + step.readback_ms,
            dispatch_ms,
            render_prep_ms: step.prep_ms,
            gpu_encode_submit_ms: step.encode_submit_ms,
            gpu_wait_ms: step.gpu_wait_ms,
            gpu_readback_ms: step.readback_ms,
            frames_rendered: 1,
            atlas_entries: self.renderer.atlas_entry_count(),
            atlas_evictions: self.renderer.atlas_evictions(),
            layer_vram_bytes: self.renderer.layer_pool_vram_bytes(),
            #[cfg(feature = "bench-metrics")]
            dispatch: dispatch_metrics,
            #[cfg(feature = "bench-metrics")]
            prep_render: step.prep_render,
            #[cfg(feature = "bench-metrics")]
            list_changes: self.runtime.view_mut().take_work().lists,
        })
    }

    pub fn focus_search(&mut self) -> Result<(), String> {
        let search_node = find_by_id(&self.runtime.view().doc, "vault-search")
            .ok_or_else(|| "search input #vault-search not found".to_string())?;
        let point = self.node_center(search_node)?;
        let _ = self.runtime.dispatch(&Event::PointerMoved {
            x: point.0,
            y: point.1,
        });
        let _ = self.runtime.dispatch(&Event::PointerButton {
            button: Button::Left,
            pressed: true,
        });
        let _ = self.runtime.dispatch(&Event::PointerButton {
            button: Button::Left,
            pressed: false,
        });
        let _ = self.render_step(false)?;
        if self.runtime.view().focused() != Some(search_node) {
            return Err("clicking #vault-search did not focus the search input".into());
        }
        Ok(())
    }

    pub fn search_type_query(&mut self, query: &str) -> Result<GpuSampleRecord, String> {
        if query.is_empty() {
            return Err("search query cannot be empty".into());
        }
        let before_query = self.runtime.program.query().to_string();
        let before_shown = self.runtime.program.shown_count();
        self.advance_clock(1_000);
        #[cfg(feature = "bench-metrics")]
        let _ = self.runtime.view_mut().take_work();
        #[cfg(feature = "bench-metrics")]
        let mut dispatch_metrics = latticeui::metrics::DispatchMetrics::default();
        #[cfg(feature = "bench-metrics")]
        let mut prep_render = latticeui::metrics::RenderMetrics::default();
        let mut dispatch_ms = 0.0;
        let mut render_prep_ms = 0.0;
        let mut gpu_encode_submit_ms = 0.0;
        let mut gpu_wait_ms = 0.0;
        let mut gpu_readback_ms = 0.0;
        let mut frames_rendered = 0usize;
        let mut expected_so_far = before_query.clone();

        for ch in query.chars() {
            let mut buf = [0u8; 4];
            let s: &str = ch.encode_utf8(&mut buf);
            expected_so_far.push(ch);
            let dispatch_started = Instant::now();
            let _ = self.runtime.dispatch(&Event::Key(KeyEvent {
                key: Key::Char(ch),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::default(),
                text: Some(Secret::from(s)),
            }));
            #[cfg(feature = "bench-metrics")]
            dispatch_metrics.accumulate(self.runtime.last_dispatch_metrics());
            let _ = self.runtime.dispatch(&Event::Key(KeyEvent {
                key: Key::Char(ch),
                pressed: false,
                repeat: false,
                modifiers: Modifiers::default(),
                text: None,
            }));
            #[cfg(feature = "bench-metrics")]
            dispatch_metrics.accumulate(self.runtime.last_dispatch_metrics());
            dispatch_ms += dur_ms(dispatch_started.elapsed());
            let step = self.render_step(true)?;
            render_prep_ms += step.prep_ms;
            gpu_encode_submit_ms += step.encode_submit_ms;
            gpu_wait_ms += step.gpu_wait_ms;
            gpu_readback_ms += step.readback_ms;
            if step.rendered {
                frames_rendered += 1;
            }
            #[cfg(feature = "bench-metrics")]
            prep_render.accumulate(&step.prep_render);
        }

        if self.runtime.program.query() != expected_so_far {
            return Err(format!(
                "search query mismatch: expected {expected_so_far:?}, got {:?}",
                self.runtime.program.query()
            ));
        }
        let after_shown = self.runtime.program.shown_count();
        if after_shown >= before_shown || after_shown == 0 {
            return Err(format!(
                "invalid search result count: before {before_shown}, after {after_shown}"
            ));
        }
        let doc = &self.runtime.view().doc;
        validate_window(doc, &self.runtime.program)?;
        let expected_label = expected_count_label(after_shown);
        let label = panel_count_text(doc);
        if label.as_deref() != Some(expected_label.as_str()) {
            return Err(format!(
                "panel count label mismatch after search: expected {expected_label:?}, got {label:?}"
            ));
        }
        if frames_rendered == 0 {
            return Err("search_type rendered zero GPU frames".into());
        }
        if !self.runtime.warnings().is_empty() {
            return Err(format!(
                "tree warnings after search_type: {}",
                self.runtime.warnings().join("; ")
            ));
        }
        let total_ms = dispatch_ms + render_prep_ms + gpu_encode_submit_ms + gpu_wait_ms;
        Ok(GpuSampleRecord {
            total_ms,
            total_with_readback_ms: total_ms + gpu_readback_ms,
            dispatch_ms,
            render_prep_ms,
            gpu_encode_submit_ms,
            gpu_wait_ms,
            gpu_readback_ms,
            frames_rendered,
            atlas_entries: self.renderer.atlas_entry_count(),
            atlas_evictions: self.renderer.atlas_evictions(),
            layer_vram_bytes: self.renderer.layer_pool_vram_bytes(),
            #[cfg(feature = "bench-metrics")]
            dispatch: dispatch_metrics,
            #[cfg(feature = "bench-metrics")]
            prep_render,
            #[cfg(feature = "bench-metrics")]
            list_changes: self.runtime.view_mut().take_work().lists,
        })
    }

    pub fn search_clear_active(&mut self) -> Result<GpuSampleRecord, String> {
        if self.runtime.program.query().is_empty() {
            return Err("no-op search clear: search query is already empty".into());
        }
        let before_shown = self.runtime.program.shown_count();
        let full_count = self.runtime.program.entry_count();
        self.advance_clock(1_000);
        #[cfg(feature = "bench-metrics")]
        let _ = self.runtime.view_mut().take_work();
        let dispatch_started = Instant::now();
        #[cfg(feature = "bench-metrics")]
        let mut dispatch_metrics = latticeui::metrics::DispatchMetrics::default();
        let _ = self.runtime.dispatch(&Event::Key(KeyEvent {
            key: Key::Escape,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
            text: None,
        }));
        #[cfg(feature = "bench-metrics")]
        dispatch_metrics.accumulate(self.runtime.last_dispatch_metrics());
        let _ = self.runtime.dispatch(&Event::Key(KeyEvent {
            key: Key::Escape,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::default(),
            text: None,
        }));
        #[cfg(feature = "bench-metrics")]
        dispatch_metrics.accumulate(self.runtime.last_dispatch_metrics());
        let dispatch_ms = dur_ms(dispatch_started.elapsed());
        let step = self.render_step(true)?;

        if !self.runtime.program.query().is_empty() {
            return Err(format!(
                "search did not clear: query is still {:?}",
                self.runtime.program.query()
            ));
        }
        let after_shown = self.runtime.program.shown_count();
        if after_shown != full_count || after_shown <= before_shown {
            return Err(format!(
                "no-op search clear: expected {full_count} rows (above {before_shown}), got {after_shown}"
            ));
        }
        let doc = &self.runtime.view().doc;
        validate_window(doc, &self.runtime.program)?;
        let expected_label = expected_count_label(full_count);
        let label = panel_count_text(doc);
        if label.as_deref() != Some(expected_label.as_str()) {
            return Err(format!(
                "panel count label mismatch after clear: expected {expected_label:?}, got {label:?}"
            ));
        }
        if !step.rendered {
            return Err("search_clear skipped GPU rendering unexpectedly".into());
        }
        if !self.runtime.warnings().is_empty() {
            return Err(format!(
                "tree warnings after search_clear: {}",
                self.runtime.warnings().join("; ")
            ));
        }
        let total_ms = dispatch_ms + step.prep_ms + step.encode_submit_ms + step.gpu_wait_ms;
        Ok(GpuSampleRecord {
            total_ms,
            total_with_readback_ms: total_ms + step.readback_ms,
            dispatch_ms,
            render_prep_ms: step.prep_ms,
            gpu_encode_submit_ms: step.encode_submit_ms,
            gpu_wait_ms: step.gpu_wait_ms,
            gpu_readback_ms: step.readback_ms,
            frames_rendered: 1,
            atlas_entries: self.renderer.atlas_entry_count(),
            atlas_evictions: self.renderer.atlas_evictions(),
            layer_vram_bytes: self.renderer.layer_pool_vram_bytes(),
            #[cfg(feature = "bench-metrics")]
            dispatch: dispatch_metrics,
            #[cfg(feature = "bench-metrics")]
            prep_render: step.prep_render,
            #[cfg(feature = "bench-metrics")]
            list_changes: self.runtime.view_mut().take_work().lists,
        })
    }

    pub fn list_scroller_info(&self) -> Result<(NodeId, (f32, f32), f32), String> {
        let list_node = find_first_with_class(&self.runtime.view().doc, "entry-list")
            .ok_or_else(|| "missing .entry-list container".to_string())?;
        let scroller = self
            .runtime
            .view()
            .scrollers()
            .iter()
            .find(|s| s.node == list_node)
            .copied()
            .ok_or_else(|| ".entry-list is not a scrollable container".to_string())?;
        let center = (
            scroller.port.x + scroller.port.width * 0.5,
            scroller.port.y + scroller.port.height * 0.5,
        );
        Ok((list_node, center, scroller.max.1))
    }

    pub fn reset_list_scroll(&mut self) -> Result<(), String> {
        let (list_node, _, _) = self.list_scroller_info()?;
        let _ = self.runtime.view_mut().scroll_to(list_node, 0.0, 0.0);
        let _ = self.render_step(false)?;
        Ok(())
    }

    pub fn scroll_fixed_at(
        &mut self,
        point: (f32, f32),
        dy: f32,
    ) -> Result<GpuSampleRecord, String> {
        if !dy.is_finite() || dy <= 0.0 {
            return Err("scroll distance must be finite and positive".into());
        }
        let (list_node, _, max_y) = self.list_scroller_info()?;
        if max_y < dy {
            return Err(format!(
                "no-op scroll: list max scroll {max_y:.1} px is smaller than requested {dy:.1} px"
            ));
        }
        let _ = self.runtime.dispatch(&Event::PointerMoved {
            x: point.0,
            y: point.1,
        });
        let _ = self.render_step(false)?;
        let before_y = self.runtime.view().scroll_offset(list_node).1;
        self.advance_clock(1_000);
        #[cfg(feature = "bench-metrics")]
        let _ = self.runtime.view_mut().take_work();
        let dispatch_started = Instant::now();
        let _ = self.runtime.dispatch(&Event::Scroll { dx: 0.0, dy });
        #[cfg(feature = "bench-metrics")]
        let dispatch_metrics = self.runtime.last_dispatch_metrics().clone();
        let dispatch_ms = dur_ms(dispatch_started.elapsed());
        let step = self.render_step(true)?;

        validate_window(&self.runtime.view().doc, &self.runtime.program)?;
        let after_y = self.runtime.view().scroll_offset(list_node).1;
        let moved = after_y - before_y;
        let min_expected = (dy - 10.0).max(1.0);
        if moved < min_expected {
            return Err(format!(
                "no-op scroll: vertical offset moved by {moved:.2} px (before {before_y:.2}, after {after_y:.2}, expected at least {min_expected:.2})"
            ));
        }
        if !step.rendered {
            return Err("scroll_fixed skipped GPU rendering unexpectedly".into());
        }
        if !self.runtime.warnings().is_empty() {
            return Err(format!(
                "tree warnings after scroll_fixed: {}",
                self.runtime.warnings().join("; ")
            ));
        }
        let total_ms = dispatch_ms + step.prep_ms + step.encode_submit_ms + step.gpu_wait_ms;
        Ok(GpuSampleRecord {
            total_ms,
            total_with_readback_ms: total_ms + step.readback_ms,
            dispatch_ms,
            render_prep_ms: step.prep_ms,
            gpu_encode_submit_ms: step.encode_submit_ms,
            gpu_wait_ms: step.gpu_wait_ms,
            gpu_readback_ms: step.readback_ms,
            frames_rendered: 1,
            atlas_entries: self.renderer.atlas_entry_count(),
            atlas_evictions: self.renderer.atlas_evictions(),
            layer_vram_bytes: self.renderer.layer_pool_vram_bytes(),
            #[cfg(feature = "bench-metrics")]
            dispatch: dispatch_metrics,
            #[cfg(feature = "bench-metrics")]
            prep_render: step.prep_render,
            #[cfg(feature = "bench-metrics")]
            list_changes: self.runtime.view_mut().take_work().lists,
        })
    }
}

#[cfg(feature = "gpu")]
pub fn summarize_gpu_action(
    name: &str,
    steps_per_sample: usize,
    samples: &[GpuSampleRecord],
) -> Result<GpuActionReport, String> {
    if samples.is_empty() {
        return Err(format!("no GPU samples collected for action {name}"));
    }
    let collect = |f: fn(&GpuSampleRecord) -> f64| -> Result<SummaryStats, String> {
        let vals: Vec<f64> = samples.iter().map(f).collect();
        summarize_ms(&vals)
    };
    let last = samples
        .last()
        .ok_or_else(|| "empty GPU samples".to_string())?;
    #[cfg(feature = "bench-metrics")]
    let last_render_counts = {
        let mut combined = last.dispatch.handle_render.clone();
        combined.accumulate(&last.dispatch.post_focus_render);
        combined.accumulate(&last.prep_render);
        RenderCountSummary {
            total_passes: combined.passes,
            full_cascades: combined.style_full_cascades,
            incremental_restyles: combined.style_incremental,
            style_cache_hits: combined.style_cache_hits,
            nodes_restyled: combined.nodes_restyled,
            layout_passes: combined.layout_passes,
            layout_reused: combined.layout_reused,
            display_items: combined.display_items,
        }
    };
    Ok(GpuActionReport {
        name: name.to_string(),
        steps_per_sample,
        total: collect(|s| s.total_ms)?,
        total_with_readback: collect(|s| s.total_with_readback_ms)?,
        dispatch: collect(|s| s.dispatch_ms)?,
        render_prep: collect(|s| s.render_prep_ms)?,
        gpu_encode_submit: collect(|s| s.gpu_encode_submit_ms)?,
        gpu_wait: collect(|s| s.gpu_wait_ms)?,
        gpu_render: collect(|s| s.gpu_encode_submit_ms + s.gpu_wait_ms)?,
        gpu_readback: collect(|s| s.gpu_readback_ms)?,
        frames_rendered_last: last.frames_rendered,
        atlas_entries_last: last.atlas_entries,
        atlas_evictions_last: last.atlas_evictions,
        layer_vram_bytes_last: last.layer_vram_bytes,
        #[cfg(feature = "bench-metrics")]
        total_style: collect(|s| {
            dur_ms(
                s.dispatch.handle_render.style
                    + s.dispatch.post_focus_render.style
                    + s.prep_render.style,
            )
        })?,
        #[cfg(feature = "bench-metrics")]
        total_motion: collect(|s| {
            dur_ms(
                s.dispatch.handle_render.motion
                    + s.dispatch.post_focus_render.motion
                    + s.prep_render.motion,
            )
        })?,
        #[cfg(feature = "bench-metrics")]
        total_layout: collect(|s| {
            dur_ms(
                s.dispatch.handle_render.layout
                    + s.dispatch.post_focus_render.layout
                    + s.prep_render.layout,
            )
        })?,
        #[cfg(feature = "bench-metrics")]
        total_paint: collect(|s| {
            dur_ms(
                s.dispatch.handle_render.paint
                    + s.dispatch.post_focus_render.paint
                    + s.prep_render.paint,
            )
        })?,
        #[cfg(feature = "bench-metrics")]
        last_patch_counts: last.dispatch.patch_counts.clone(),
        #[cfg(feature = "bench-metrics")]
        last_list_changes: last.list_changes.clone(),
        #[cfg(feature = "bench-metrics")]
        last_render_counts,
        #[cfg(feature = "bench-metrics")]
        view_rebuilt: last.dispatch.view_rebuilt,
    })
}

#[cfg(feature = "gpu")]
pub fn run_gpu_size(config: &BenchConfig, entry_count: usize) -> Result<GpuSizeReport, String> {
    config.validate()?;
    let (loaded, _) = load_verified_assets(&config.assets_dir)?;
    let mut session = GpuBenchSession::new_with_scale(
        loaded,
        config.width,
        config.height,
        config.scale,
        config.dark,
        entry_count,
    )?;
    let dom_nodes_initial = session.runtime.view().doc.len();
    let adapter_name = session.renderer.adapter_name().to_string();

    let (row_a_idx, row_a_title, row_a_pt) = session.visible_row_target(0)?;
    let (row_b_idx, row_b_title, row_b_pt) = session.visible_row_target(1)?;
    if row_a_idx == row_b_idx {
        return Err("first two visible rows share the same entry index".into());
    }

    let mut select_samples = Vec::with_capacity(config.samples);
    for iter in 0..(config.warmups + config.samples) {
        let (target_idx, target_title, target_pt) =
            if session.runtime.program.selected_index() == Some(row_a_idx) {
                (row_b_idx, row_b_title.as_str(), row_b_pt)
            } else {
                (row_a_idx, row_a_title.as_str(), row_a_pt)
            };
        let record = session.select_change_at(target_pt, target_idx, target_title, true)?;
        if iter >= config.warmups {
            select_samples.push(record);
        }
    }

    session.focus_search()?;
    let mut search_type_samples = Vec::with_capacity(config.samples);
    let mut search_clear_samples = Vec::with_capacity(config.samples);
    let mut search_match_count = 0usize;
    for iter in 0..(config.warmups + config.samples) {
        let type_rec = session.search_type_query(&config.search_query)?;
        search_match_count = session.runtime.program.shown_count();
        let clear_rec = session.search_clear_active()?;
        if iter >= config.warmups {
            search_type_samples.push(type_rec);
            search_clear_samples.push(clear_rec);
        }
    }

    session.reset_list_scroll()?;
    let mut scroll_samples = Vec::with_capacity(config.samples);
    for iter in 0..(config.warmups + config.samples) {
        let (list_node, center, max_y) = session.list_scroller_info()?;
        let current_y = session.runtime.view().scroll_offset(list_node).1;
        if current_y + config.scroll_step > max_y {
            session.reset_list_scroll()?;
        }
        let scroll_rec = session.scroll_fixed_at(center, config.scroll_step)?;
        if iter >= config.warmups {
            scroll_samples.push(scroll_rec);
        }
    }

    let actions = vec![
        summarize_gpu_action("select_change", 1, &select_samples)?,
        summarize_gpu_action(
            "search_type",
            config.search_query.chars().count(),
            &search_type_samples,
        )?,
        summarize_gpu_action("search_clear", 1, &search_clear_samples)?,
        summarize_gpu_action("scroll_fixed", 1, &scroll_samples)?,
    ];

    Ok(GpuSizeReport {
        entry_count,
        dom_nodes_initial,
        search_match_count,
        adapter_name,
        actions,
    })
}

#[cfg(feature = "gpu")]
pub fn run_gpu_suite(config: &BenchConfig) -> Result<GpuBenchReport, String> {
    config.validate()?;
    let (_, assets) = load_verified_assets(&config.assets_dir)?;
    let mut sizes = Vec::with_capacity(config.sizes.len());
    for &entry_count in &config.sizes {
        sizes.push(run_gpu_size(config, entry_count)?);
    }
    let adapter_name = sizes
        .first()
        .map(|s| s.adapter_name.clone())
        .unwrap_or_default();
    Ok(GpuBenchReport {
        width: config.width,
        height: config.height,
        scale: config.scale,
        dark: config.dark,
        warmups: config.warmups,
        samples: config.samples,
        scroll_step: config.scroll_step,
        search_query: config.search_query.clone(),
        adapter_name,
        assets,
        sizes,
    })
}

#[cfg(feature = "gpu")]
pub fn run_compare_size(
    config: &BenchConfig,
    entry_count: usize,
) -> Result<CompareSizeReport, String> {
    let cpu = run_size(config, entry_count)?;
    let gpu = run_gpu_size(config, entry_count)?;
    Ok(CompareSizeReport { cpu, gpu })
}

#[cfg(feature = "gpu")]
pub fn run_compare_suite(config: &BenchConfig) -> Result<CompareBenchReport, String> {
    config.validate()?;
    let (_, assets) = load_verified_assets(&config.assets_dir)?;
    let mut sizes = Vec::with_capacity(config.sizes.len());
    for &entry_count in &config.sizes {
        sizes.push(run_compare_size(config, entry_count)?);
    }
    Ok(CompareBenchReport {
        width: config.width,
        height: config.height,
        scale: config.scale,
        dark: config.dark,
        warmups: config.warmups,
        samples: config.samples,
        scroll_step: config.scroll_step,
        search_query: config.search_query.clone(),
        assets,
        sizes,
    })
}

#[cfg(feature = "gpu")]
pub fn format_gpu_size_report(size: &GpuSizeReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "=== GPU entries: {} (adapter: {}, initial DOM nodes: {}, search matches: {}) ===",
        size.entry_count, size.adapter_name, size.dom_nodes_initial, size.search_match_count
    );
    for action in &size.actions {
        let _ = writeln!(
            out,
            "action {} (steps/sample: {}, n={}): gpu_frame median {:.2} ms, p95 {:.2} ms | with_readback median {:.2} ms, p95 {:.2} ms | frames {}, atlas {} entries ({} evictions), layer_vram {} B",
            action.name,
            action.steps_per_sample,
            action.total.count,
            action.total.median_ms,
            action.total.p95_ms,
            action.total_with_readback.median_ms,
            action.total_with_readback.p95_ms,
            action.frames_rendered_last,
            action.atlas_entries_last,
            action.atlas_evictions_last,
            action.layer_vram_bytes_last
        );
        let _ = writeln!(
            out,
            "  stages median (p95): dispatch {:.2} ({:.2}), render_prep {:.2} ({:.2}), gpu_encode_submit {:.2} ({:.2}), gpu_wait {:.2} ({:.2}), readback {:.2} ({:.2})",
            action.dispatch.median_ms,
            action.dispatch.p95_ms,
            action.render_prep.median_ms,
            action.render_prep.p95_ms,
            action.gpu_encode_submit.median_ms,
            action.gpu_encode_submit.p95_ms,
            action.gpu_wait.median_ms,
            action.gpu_wait.p95_ms,
            action.gpu_readback.median_ms,
            action.gpu_readback.p95_ms,
        );
        #[cfg(feature = "bench-metrics")]
        {
            let _ = writeln!(
                out,
                "  all-pass cpu prep medians: style {:.2}, motion {:.2}, layout {:.2}, paint {:.2}",
                action.total_style.median_ms,
                action.total_motion.median_ms,
                action.total_layout.median_ms,
                action.total_paint.median_ms,
            );
            let _ = writeln!(
                out,
                "  rows by application updates: constructed={}, reused={}, created={}, removed={}, mutated={}",
                action.last_patch_counts.tracked_elements_built,
                action.last_patch_counts.tracked_elements_reused,
                action.last_patch_counts.tracked_elements_created,
                action.last_patch_counts.tracked_elements_removed,
                action.last_patch_counts.tracked_elements_mutated,
            );
            out.push_str(&format_list_changes(
                &action.last_patch_counts,
                &action.last_list_changes,
            ));
        }
    }
    out
}

#[cfg(feature = "gpu")]
pub fn format_compare_size_report(pair: &CompareSizeReport) -> String {
    let mut out = String::new();
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "=== COMPARE entries: {} (adapter: {}, initial DOM nodes: {}, search matches: {}) ===",
        pair.cpu.entry_count,
        pair.gpu.adapter_name,
        pair.cpu.dom_nodes_initial,
        pair.cpu.search_match_count
    );
    for (cpu, gpu) in pair.cpu.actions.iter().zip(pair.gpu.actions.iter()) {
        let speedup = if gpu.total.median_ms > 0.0 {
            cpu.total.median_ms / gpu.total.median_ms
        } else {
            0.0
        };
        let _ = writeln!(
            out,
            "action {} (n={}): CPU median {:.2} ms (p95 {:.2}) vs GPU median {:.2} ms (p95 {:.2}) [{:.2}x] | GPU+readback {:.2} ms (p95 {:.2})",
            cpu.name,
            cpu.total.count,
            cpu.total.median_ms,
            cpu.total.p95_ms,
            gpu.total.median_ms,
            gpu.total.p95_ms,
            speedup,
            gpu.total_with_readback.median_ms,
            gpu.total_with_readback.p95_ms,
        );
        #[cfg(feature = "bench-metrics")]
        {
            let cpu_render_ms = cpu.draw_render.median_ms;
            let gpu_render_ms = gpu.gpu_render.median_ms;
            let render_speedup = if gpu_render_ms > 0.0 {
                cpu_render_ms / gpu_render_ms
            } else {
                0.0
            };
            let _ = writeln!(
                out,
                "  render path: CPU damage+raster {:.2} ms (stage medians {:.2} + {:.2}) vs GPU encode+wait {:.2} ms (stage medians {:.2} + {:.2}) [{:.2}x], readback {:.2} ms",
                cpu_render_ms,
                cpu.draw_damage.median_ms,
                cpu.draw_raster.median_ms,
                gpu_render_ms,
                gpu.gpu_encode_submit.median_ms,
                gpu.gpu_wait.median_ms,
                render_speedup,
                gpu.gpu_readback.median_ms,
            );
        }
        #[cfg(not(feature = "bench-metrics"))]
        {
            let _ = writeln!(
                out,
                "  gpu stages median: dispatch {:.2}, render_prep {:.2}, encode_submit {:.2}, gpu_wait {:.2}, readback {:.2}",
                gpu.dispatch.median_ms,
                gpu.render_prep.median_ms,
                gpu.gpu_encode_submit.median_ms,
                gpu.gpu_wait.median_ms,
                gpu.gpu_readback.median_ms,
            );
        }
    }
    out
}

#[cfg(feature = "gpu")]
pub fn format_compare_report(report: &CompareBenchReport) -> String {
    let cfg = BenchConfig {
        assets_dir: PathBuf::new(),
        sizes: report.sizes.iter().map(|s| s.cpu.entry_count).collect(),
        warmups: report.warmups,
        samples: report.samples,
        width: report.width,
        height: report.height,
        scale: report.scale,
        target: BenchTarget::Compare,
        dark: report.dark,
        scroll_step: report.scroll_step,
        search_query: report.search_query.clone(),
    };
    let mut out = format_header(&cfg, &report.assets);
    for pair in &report.sizes {
        out.push_str(&format_compare_size_report(pair));
    }
    out
}

pub fn run_target_report(config: &BenchConfig) -> Result<String, String> {
    config.validate()?;
    match config.target {
        BenchTarget::Cpu => {
            let report = run_suite(config)?;
            Ok(format_report(&report))
        }
        BenchTarget::Gpu => {
            #[cfg(feature = "gpu")]
            {
                let report = run_gpu_suite(config)?;
                let mut out = format_header(config, &report.assets);
                for size in &report.sizes {
                    out.push_str(&format_gpu_size_report(size));
                }
                Ok(out)
            }
            #[cfg(not(feature = "gpu"))]
            {
                Err("GPU benchmark target requires the `gpu` Cargo feature".into())
            }
        }
        BenchTarget::Compare => {
            #[cfg(feature = "gpu")]
            {
                let report = run_compare_suite(config)?;
                Ok(format_compare_report(&report))
            }
            #[cfg(not(feature = "gpu"))]
            {
                Err("GPU benchmark target requires the `gpu` Cargo feature".into())
            }
        }
    }
}
