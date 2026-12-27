#![deny(unsafe_code)]

mod atlas;
mod cover;
mod layers;
pub(crate) mod surface;

pub use atlas::{ATLAS_SIZE, MAX_ATLAS_BYTES};
pub use layers::{MAX_LAYER_DEPTH, MAX_LAYER_VRAM_BYTES};

use crate::glyph::{
    FontCoords, GlyphCache, MAX_GLYPH_PPEM, Moved, SUBPIXEL_STEPS, canonical_f32_bits,
};
use crate::layout::Rect;
use crate::paint::{DisplayList, GradientStop, Item, Radii};
use crate::raster::{InkMetrics, SurfaceInfo};
use crate::style::value::Rgba;
use crate::svg::{Ink, LineCap, LineJoin};
use crate::transform::Matrix;
use atlas::{AtlasEntry, AtlasKey, MaskAtlas};
use layers::{LayerPool, LayerTexture};
use std::future::Future;
use std::ops::Range;
use std::pin::pin;
use std::sync::{Arc, Mutex, mpsc};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;
use std::time::{Duration, Instant};
use zeroize::Zeroize;

pub const MAX_BUFFER_PIXELS: u64 = 8192 * 4096;
pub const MAX_PRIMITIVES_PER_FRAME: usize = 65_536;
pub const MAX_GRADIENT_STOPS_PER_FRAME: usize = 131_072;
pub const MAX_GRADIENT_STOPS_PER_ITEM: usize = 1_024;
pub const MAX_CLIPS_PER_FRAME: usize = 65_536;
pub const MAX_CLIP_DEPTH: usize = 64;
const MAX_EFFECT_STOPS: usize = 16;
const MAX_BLUR_WEIGHTS: usize = 100;

const KIND_FILL: u32 = 0;
const KIND_LINEAR_GRADIENT: u32 = 1;
const KIND_BORDER: u32 = 2;
const KIND_SHADOW: u32 = 3;
const KIND_MASK: u32 = 4;
const KIND_PICTURE: u32 = 5;

const FLAG_IDENTITY: u32 = 1;
const FLAG_SHADOW_INSET: u32 = 2;
const FLAG_BORDER_UNIFORM: u32 = 4;

const PRIMITIVE_STRIDE: usize = 224;
const STOP_STRIDE: usize = 32;
const CLIP_STRIDE: usize = 64;
const VIEWPORT_BYTES: usize = 16;
const BLIT_BYTES: usize = 336 + 400 + MAX_CLIP_DEPTH * CLIP_STRIDE;

type BufferKind = (&'static str, wgpu::BufferUsages);
const VIEWPORTS: BufferKind = ("lattice-viewport-uniform", wgpu::BufferUsages::UNIFORM);
const BLITS: BufferKind = ("lattice-blit-uniform", wgpu::BufferUsages::UNIFORM);
const PRIMITIVES: BufferKind = ("lattice-primitives", wgpu::BufferUsages::STORAGE);
const STOPS: BufferKind = ("lattice-gradient-stops", wgpu::BufferUsages::STORAGE);
const CLIPS: BufferKind = ("lattice-clip-shapes", wgpu::BufferUsages::STORAGE);

enum Blit<'a> {
    Copy,
    Layer(f32, Option<&'a crate::paint::Effect>),
    Horizontal((u32, u32), &'a [f32]),
    Vertical(&'a [ClipShapeGpu], &'a [f32]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuFormat {
    Rgba8Unorm,
    Bgra8Unorm,
}

impl GpuFormat {
    pub fn texture_format(self) -> wgpu::TextureFormat {
        match self {
            GpuFormat::Rgba8Unorm => wgpu::TextureFormat::Rgba8Unorm,
            GpuFormat::Bgra8Unorm => wgpu::TextureFormat::Bgra8Unorm,
        }
    }

    pub fn is_srgb(self) -> bool {
        matches!(
            self.texture_format(),
            wgpu::TextureFormat::Rgba8UnormSrgb | wgpu::TextureFormat::Bgra8UnormSrgb
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GpuError {
    NoAdapter,
    DeviceInit(String),
    InvalidSurface(&'static str),
    Validation(String),
    OutOfMemory(String),
    Internal(String),
    ReadbackFailed(&'static str),
}

impl std::fmt::Display for GpuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GpuError::NoAdapter => f.write_str("no compatible GPU adapter found"),
            GpuError::DeviceInit(msg) => write!(f, "GPU device initialization failed: {msg}"),
            GpuError::InvalidSurface(msg) => write!(f, "invalid GPU surface: {msg}"),
            GpuError::Validation(msg) => write!(f, "GPU validation error: {msg}"),
            GpuError::OutOfMemory(msg) => write!(f, "GPU out of memory: {msg}"),
            GpuError::Internal(msg) => write!(f, "GPU internal error: {msg}"),
            GpuError::ReadbackFailed(msg) => write!(f, "GPU readback failed: {msg}"),
        }
    }
}

impl std::error::Error for GpuError {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuRenderTimings {
    pub encode_submit: Duration,
    pub gpu_wait: Duration,
    pub readback: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuFrame {
    pub width: u32,
    pub height: u32,
    pub format: GpuFormat,
    pub bytes: Vec<u8>,
}

impl GpuFrame {
    pub fn premul_bgra(&self) -> Vec<u8> {
        match self.format {
            GpuFormat::Bgra8Unorm => self.bytes.clone(),
            GpuFormat::Rgba8Unorm => {
                let mut out = Vec::with_capacity(self.bytes.len());
                for px in self.bytes.as_chunks::<4>().0 {
                    out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
                out
            }
        }
    }

    pub fn premul_rgba(&self) -> Vec<u8> {
        match self.format {
            GpuFormat::Rgba8Unorm => self.bytes.clone(),
            GpuFormat::Bgra8Unorm => {
                let mut out = Vec::with_capacity(self.bytes.len());
                for px in self.bytes.as_chunks::<4>().0 {
                    out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
                out
            }
        }
    }

    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        if x >= self.width as usize || y >= self.height as usize {
            return [0, 0, 0, 0];
        }
        let Some(idx) = y
            .checked_mul(self.width as usize)
            .and_then(|row| row.checked_add(x))
            .and_then(|px| px.checked_mul(4))
        else {
            return [0, 0, 0, 0];
        };
        let Some(px) = self.bytes.get(idx..idx + 4) else {
            return [0, 0, 0, 0];
        };
        let (r, g, b, a) = match self.format {
            GpuFormat::Rgba8Unorm => (px[0], px[1], px[2], px[3]),
            GpuFormat::Bgra8Unorm => (px[2], px[1], px[0], px[3]),
        };
        if a == 0 {
            return [0, 0, 0, 0];
        }
        let af = f32::from(a) / 255.0;
        let unpremul = |c: u8| ((f32::from(c) / 255.0 / af).clamp(0.0, 1.0) * 255.0).round() as u8;
        [unpremul(r), unpremul(g), unpremul(b), a]
    }
}

#[derive(Clone, Copy, Debug)]
struct GradientStopGpu {
    premul_color: [f32; 4],
    meta: [f32; 4],
}

impl GradientStopGpu {
    fn dummy() -> Self {
        Self {
            premul_color: [0.0; 4],
            meta: [0.0; 4],
        }
    }

    fn write_bytes(&self, out: &mut Vec<u8>) {
        write_f32s(out, &self.premul_color);
        write_f32s(out, &self.meta);
    }
}

#[derive(Clone, Copy, Debug)]
struct ClipShapeGpu {
    rect: [f32; 4],
    radii: [f32; 4],
    inv0: [f32; 4],
    inv1: [f32; 4],
}

impl ClipShapeGpu {
    fn dummy() -> Self {
        Self {
            rect: [0.0; 4],
            radii: [0.0; 4],
            inv0: [1.0, 0.0, 0.0, 1.0],
            inv1: [0.0, 1.0, 0.0, 0.0],
        }
    }

    fn write_bytes(&self, out: &mut Vec<u8>) {
        write_f32s(out, &self.rect);
        write_f32s(out, &self.radii);
        write_f32s(out, &self.inv0);
        write_f32s(out, &self.inv1);
    }
}

#[derive(Clone, Copy, Debug)]
struct PrimitiveGpu {
    meta0: [u32; 4],
    meta1: [u32; 4],
    quad: [f32; 4],
    rect: [f32; 4],
    radii: [f32; 4],
    aux_rect: [f32; 4],
    aux_radii: [f32; 4],
    extra: [f32; 4],
    inv0: [f32; 4],
    inv1: [f32; 4],
    color0: [f32; 4],
    color1: [f32; 4],
    color2: [f32; 4],
    color3: [f32; 4],
}

impl PrimitiveGpu {
    fn dummy() -> Self {
        Self {
            meta0: [0; 4],
            meta1: [0; 4],
            quad: [0.0; 4],
            rect: [0.0; 4],
            radii: [0.0; 4],
            aux_rect: [0.0; 4],
            aux_radii: [0.0; 4],
            extra: [0.0; 4],
            inv0: [1.0, 0.0, 0.0, 0.0],
            inv1: [0.0, 1.0, 0.0, 0.0],
            color0: [0.0; 4],
            color1: [0.0; 4],
            color2: [0.0; 4],
            color3: [0.0; 4],
        }
    }

    fn write_bytes(&self, out: &mut Vec<u8>) {
        write_u32s(out, &self.meta0);
        write_u32s(out, &self.meta1);
        write_f32s(out, &self.quad);
        write_f32s(out, &self.rect);
        write_f32s(out, &self.radii);
        write_f32s(out, &self.aux_rect);
        write_f32s(out, &self.aux_radii);
        write_f32s(out, &self.extra);
        write_f32s(out, &self.inv0);
        write_f32s(out, &self.inv1);
        write_f32s(out, &self.color0);
        write_f32s(out, &self.color1);
        write_f32s(out, &self.color2);
        write_f32s(out, &self.color3);
    }
}

#[derive(Clone, Debug)]
struct ClipEntry {
    scissor: [u32; 4],
    shapes: Vec<ClipShapeGpu>,
    encoded: Option<(u32, u32)>,
}

struct ActiveLayer {
    effect: Option<Box<crate::paint::Effect>>,
    texture: Option<LayerTexture>,
    origin: (u32, u32),
    size: (u32, u32),
    opacity: f32,
    cleared: bool,
    clip_depth: usize,
}

enum Draw {
    Nothing,
    Shapes {
        instances: Range<u32>,
        viewport: u32,
    },
    Blit {
        source: wgpu::TextureView,
        params: u32,
        blend: bool,
    },
}

struct Step {
    target: wgpu::TextureView,
    clear: Option<[f64; 4]>,
    scissor: [u32; 4],
    draw: Draw,
}

#[derive(Default)]
struct PassBuffer {
    primitives: Vec<PrimitiveGpu>,
    stops: Vec<GradientStopGpu>,
    clips: Vec<ClipShapeGpu>,
    recorded: usize,
}

impl PassBuffer {
    fn clear(&mut self) {
        self.primitives.clear();
        self.stops.clear();
        self.clips.clear();
        self.recorded = 0;
    }

    fn is_empty(&self) -> bool {
        self.primitives.len() == self.recorded
    }

    fn take(&mut self) -> Range<u32> {
        let start = std::mem::replace(&mut self.recorded, self.primitives.len());
        start as u32..self.recorded as u32
    }

    fn push_ring(
        &mut self,
        primitive: PrimitiveGpu,
        hole: Option<[f32; 4]>,
        max_primitives: usize,
    ) {
        let (pieces, count) = cover::around(primitive.quad, hole);
        if self.primitives.len() + count > max_primitives {
            self.primitives.push(primitive);
            return;
        }
        for quad in pieces.into_iter().take(count) {
            self.primitives.push(PrimitiveGpu { quad, ..primitive });
        }
    }

    fn encode_into(
        &self,
        prim_bytes: &mut Vec<u8>,
        stop_bytes: &mut Vec<u8>,
        clip_bytes: &mut Vec<u8>,
    ) {
        prim_bytes.clear();
        let prim_need = self.primitives.len().max(1) * PRIMITIVE_STRIDE;
        if prim_bytes.capacity() < prim_need {
            prim_bytes.reserve(prim_need - prim_bytes.capacity());
        }
        if self.primitives.is_empty() {
            PrimitiveGpu::dummy().write_bytes(prim_bytes);
        } else {
            for p in &self.primitives {
                p.write_bytes(prim_bytes);
            }
        }

        stop_bytes.clear();
        let stop_need = self.stops.len().max(1) * STOP_STRIDE;
        if stop_bytes.capacity() < stop_need {
            stop_bytes.reserve(stop_need - stop_bytes.capacity());
        }
        if self.stops.is_empty() {
            GradientStopGpu::dummy().write_bytes(stop_bytes);
        } else {
            for s in &self.stops {
                s.write_bytes(stop_bytes);
            }
        }

        clip_bytes.clear();
        let clip_need = self.clips.len().max(1) * CLIP_STRIDE;
        if clip_bytes.capacity() < clip_need {
            clip_bytes.reserve(clip_need - clip_bytes.capacity());
        }
        if self.clips.is_empty() {
            ClipShapeGpu::dummy().write_bytes(clip_bytes);
        } else {
            for c in &self.clips {
                c.write_bytes(clip_bytes);
            }
        }
    }

    fn encode_buffers(&self) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let mut prim_bytes = Vec::new();
        let mut stop_bytes = Vec::new();
        let mut clip_bytes = Vec::new();
        self.encode_into(&mut prim_bytes, &mut stop_bytes, &mut clip_bytes);
        (prim_bytes, stop_bytes, clip_bytes)
    }
}

pub struct PreparedScene {
    width: u32,
    height: u32,
    clear_color: [f64; 4],
    pass: PassBuffer,
}

impl PreparedScene {
    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn clear_color(&self) -> [f64; 4] {
        self.clear_color
    }

    pub fn primitive_count(&self) -> usize {
        self.pass.primitives.len()
    }

    pub fn stop_count(&self) -> usize {
        self.pass.stops.len()
    }

    pub fn clip_count(&self) -> usize {
        self.pass.clips.len()
    }

    pub fn encode_buffers(&self) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        self.pass.encode_buffers()
    }
}

struct OffscreenTarget {
    width: u32,
    height: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    staging: Option<wgpu::Buffer>,
    staging_bytes: u64,
    bytes_per_row: u32,
}

impl Drop for OffscreenTarget {
    fn drop(&mut self) {
        self.texture.destroy();
        if let Some(staging) = &self.staging {
            staging.destroy();
        }
    }
}

pub struct GpuRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: GpuFormat,
    adapter_name: String,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sdf_bind_group: Option<wgpu::BindGroup>,
    sdf_bind_group_rebuilds: u64,
    blit_pipeline: wgpu::RenderPipeline,
    replace_pipeline: wgpu::RenderPipeline,
    blit_bind_group_layout: wgpu::BindGroupLayout,
    uniform_step: usize,
    viewport_buffer: wgpu::Buffer,
    viewport_cap: u64,
    viewport_written: u64,
    blit_uniform_buffer: wgpu::Buffer,
    blit_uniform_cap: u64,
    blit_uniform_written: u64,
    primitive_buffer: wgpu::Buffer,
    primitive_cap: u64,
    primitive_written: u64,
    stop_buffer: wgpu::Buffer,
    stop_cap: u64,
    stop_written: u64,
    clip_buffer: wgpu::Buffer,
    clip_cap: u64,
    clip_written: u64,
    prim_scratch: Vec<u8>,
    stop_scratch: Vec<u8>,
    clip_scratch: Vec<u8>,
    viewport_scratch: Vec<u8>,
    blit_scratch: Vec<u8>,
    steps: Vec<Step>,
    submissions: u64,
    atlas: MaskAtlas,
    glyphs: GlyphCache,
    layer_pool: LayerPool,
    target: Option<OffscreenTarget>,
    last_submission: Option<wgpu::SubmissionIndex>,
    uncaptured_error: Arc<Mutex<Option<GpuError>>>,
}

impl Drop for GpuRenderer {
    fn drop(&mut self) {
        self.prim_scratch.zeroize();
        self.stop_scratch.zeroize();
        self.clip_scratch.zeroize();
        self.viewport_scratch.zeroize();
        self.blit_scratch.zeroize();
        self.steps.clear();
        self.sdf_bind_group = None;
        self.target = None;
        self.layer_pool.clear();
        self.viewport_buffer.destroy();
        self.blit_uniform_buffer.destroy();
        self.primitive_buffer.destroy();
        self.stop_buffer.destroy();
        self.clip_buffer.destroy();
    }
}

impl GpuRenderer {
    pub fn new_headless(format: GpuFormat) -> Result<GpuRenderer, GpuError> {
        Self::with_limits(format, ATLAS_SIZE, MAX_LAYER_VRAM_BYTES)
    }

    pub fn with_limits(
        format: GpuFormat,
        atlas_size: u32,
        layer_vram_cap: u64,
    ) -> Result<GpuRenderer, GpuError> {
        match Self::new_headless_with_limits(format, false, atlas_size, layer_vram_cap) {
            Ok(renderer) => Ok(renderer),
            Err(GpuError::NoAdapter) => {
                Self::new_headless_with_limits(format, true, atlas_size, layer_vram_cap)
            }
            Err(err) => Err(err),
        }
    }

    pub fn new_headless_with_fallback(
        format: GpuFormat,
        force_fallback_adapter: bool,
    ) -> Result<GpuRenderer, GpuError> {
        Self::new_headless_with_limits(
            format,
            force_fallback_adapter,
            ATLAS_SIZE,
            MAX_LAYER_VRAM_BYTES,
        )
    }

    fn new_headless_with_limits(
        format: GpuFormat,
        force_fallback_adapter: bool,
        atlas_size: u32,
        layer_vram_cap: u64,
    ) -> Result<GpuRenderer, GpuError> {
        let backends = platform_backends();
        if backends.is_empty() {
            return Err(GpuError::NoAdapter);
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter,
            apply_limit_buckets: false,
        }))
        .map_err(|_| GpuError::NoAdapter)?;
        Self::from_adapter(adapter, format, atlas_size, layer_vram_cap)
    }

    pub(crate) fn from_adapter(
        adapter: wgpu::Adapter,
        format: GpuFormat,
        atlas_size: u32,
        layer_vram_cap: u64,
    ) -> Result<GpuRenderer, GpuError> {
        let finish = Self::prepare_device(adapter, format, atlas_size, layer_vram_cap)?;
        Ok(finish())
    }

    fn prepare_device(
        adapter: wgpu::Adapter,
        format: GpuFormat,
        atlas_size: u32,
        layer_vram_cap: u64,
    ) -> Result<impl FnOnce() -> GpuRenderer + Send, GpuError> {
        let adapter_name = adapter.get_info().name;
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("lattice-gpu-device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: wgpu::Trace::Off,
            ..Default::default()
        }))
        .map_err(|e| GpuError::DeviceInit(e.to_string()))?;

        let uncaptured_error: Arc<Mutex<Option<GpuError>>> = Arc::new(Mutex::new(None));
        let error_sink = Arc::clone(&uncaptured_error);
        device.on_uncaptured_error(Arc::new(move |err| {
            let mapped = match err {
                wgpu::Error::OutOfMemory { .. } => GpuError::OutOfMemory(err.to_string()),
                wgpu::Error::Validation { .. } => GpuError::Validation(err.to_string()),
                wgpu::Error::Internal { .. } => GpuError::Internal(err.to_string()),
            };
            let mut guard = error_sink
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if guard.is_none() {
                *guard = Some(mapped);
            }
        }));
        let lost_sink = Arc::clone(&uncaptured_error);
        device.set_device_lost_callback(move |reason, message| {
            record_device_lost(&lost_sink, reason, message);
        });

        let validation_guard = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let oom_guard = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal_guard = device.push_error_scope(wgpu::ErrorFilter::Internal);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lattice-sdf-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("sdf.wgsl").into()),
        });
        let info = block_on(shader.get_compilation_info());
        if let Some(msg) = info
            .messages
            .iter()
            .find(|m| m.message_type == wgpu::CompilationMessageType::Error)
        {
            let _ = pop_error_scopes(internal_guard, oom_guard, validation_guard);
            return Err(GpuError::Validation(msg.message.clone()));
        }

        let blit_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lattice-blit-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("blit.wgsl").into()),
        });
        let blit_info = block_on(blit_shader.get_compilation_info());
        if let Some(msg) = blit_info
            .messages
            .iter()
            .find(|m| m.message_type == wgpu::CompilationMessageType::Error)
        {
            let _ = pop_error_scopes(internal_guard, oom_guard, validation_guard);
            return Err(GpuError::Validation(msg.message.clone()));
        }

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("lattice-sdf-bind-group-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: std::num::NonZeroU64::new(VIEWPORT_BYTES as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(PRIMITIVE_STRIDE as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(STOP_STRIDE as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(CLIP_STRIDE as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("lattice-sdf-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lattice-sdf-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: format.texture_format(),
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let blit_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("lattice-blit-bind-group-layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: true,
                            min_binding_size: std::num::NonZeroU64::new(BLIT_BYTES as u64),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });

        let blit_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("lattice-blit-pipeline-layout"),
            bind_group_layouts: &[Some(&blit_bind_group_layout)],
            immediate_size: 0,
        });

        let make_blit = |mode| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("lattice-blit-pipeline"),
                layout: Some(&blit_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &blit_shader,
                    entry_point: Some("vs_blit"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    strip_index_format: None,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    unclipped_depth: false,
                    polygon_mode: wgpu::PolygonMode::Fill,
                    conservative: false,
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &blit_shader,
                    entry_point: Some("fs_blit"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: format.texture_format(),
                        blend: mode,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };

        let blit_pipeline = make_blit(Some(blend));
        let replace_pipeline = make_blit(None);
        let uniform_step = device.limits().min_uniform_buffer_offset_alignment.max(1) as usize;
        let viewport_cap = VIEWPORT_BYTES.next_multiple_of(uniform_step) as u64 * 16;
        let viewport_buffer = create_buffer(&device, VIEWPORTS, viewport_cap);
        let blit_uniform_cap = BLIT_BYTES.next_multiple_of(uniform_step) as u64 * 4;
        let blit_uniform_buffer = create_buffer(&device, BLITS, blit_uniform_cap);

        let primitive_cap = (PRIMITIVE_STRIDE * 64) as u64;
        let primitive_buffer = create_buffer(&device, PRIMITIVES, primitive_cap);
        let stop_cap = (STOP_STRIDE * 64) as u64;
        let stop_buffer = create_buffer(&device, STOPS, stop_cap);
        let clip_cap = (CLIP_STRIDE * 64) as u64;
        let clip_buffer = create_buffer(&device, CLIPS, clip_cap);
        let atlas = MaskAtlas::new(&device, atlas_size);

        pop_error_scopes(internal_guard, oom_guard, validation_guard)?;
        if let Some(err) = uncaptured_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            return Err(err);
        }

        Ok(move || GpuRenderer {
            device,
            queue,
            format,
            adapter_name,
            pipeline,
            bind_group_layout,
            sdf_bind_group: None,
            sdf_bind_group_rebuilds: 0,
            blit_pipeline,
            replace_pipeline,
            blit_bind_group_layout,
            uniform_step,
            viewport_buffer,
            viewport_cap,
            viewport_written: 0,
            blit_uniform_buffer,
            blit_uniform_cap,
            blit_uniform_written: 0,
            primitive_buffer,
            primitive_cap,
            primitive_written: 0,
            stop_buffer,
            stop_cap,
            stop_written: 0,
            clip_buffer,
            clip_cap,
            clip_written: 0,
            prim_scratch: Vec::new(),
            stop_scratch: Vec::new(),
            clip_scratch: Vec::new(),
            viewport_scratch: Vec::new(),
            blit_scratch: Vec::new(),
            steps: Vec::new(),
            submissions: 0,
            atlas,
            glyphs: GlyphCache::default(),
            layer_pool: LayerPool::new(layer_vram_cap),
            target: None,
            last_submission: None,
            uncaptured_error,
        })
    }

    pub(crate) fn take_uncaptured_error(&self) -> Result<(), GpuError> {
        let mut guard = self
            .uncaptured_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match guard.take() {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    pub fn scrub_session(&mut self) {
        self.prim_scratch.zeroize();
        self.prim_scratch.clear();
        self.stop_scratch.zeroize();
        self.stop_scratch.clear();
        self.clip_scratch.zeroize();
        self.clip_scratch.clear();
        self.viewport_scratch.zeroize();
        self.blit_scratch.zeroize();
        self.forget_steps();

        let validation_guard = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let oom_guard = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal_guard = self.device.push_error_scope(wgpu::ErrorFilter::Internal);

        zero_gpu_buffer(
            &self.queue,
            &self.viewport_buffer,
            self.viewport_written.min(self.viewport_cap),
        );
        zero_gpu_buffer(
            &self.queue,
            &self.blit_uniform_buffer,
            self.blit_uniform_written.min(self.blit_uniform_cap),
        );
        zero_gpu_buffer(
            &self.queue,
            &self.primitive_buffer,
            self.primitive_written.min(self.primitive_cap),
        );
        zero_gpu_buffer(
            &self.queue,
            &self.stop_buffer,
            self.stop_written.min(self.stop_cap),
        );
        zero_gpu_buffer(
            &self.queue,
            &self.clip_buffer,
            self.clip_written.min(self.clip_cap),
        );
        self.viewport_written = 0;
        self.blit_uniform_written = 0;
        self.primitive_written = 0;
        self.stop_written = 0;
        self.clip_written = 0;

        self.target = None;
        self.layer_pool.clear();
        self.atlas.reset_and_scrub(&self.device);
        self.glyphs.clear();
        self.sdf_bind_group = None;
        self.last_submission = self.queue.submit(std::iter::empty());

        let _ = pop_error_scopes(internal_guard, oom_guard, validation_guard);
    }

    pub fn sdf_bind_group_rebuilds(&self) -> u64 {
        self.sdf_bind_group_rebuilds
    }

    pub fn submissions(&self) -> u64 {
        self.submissions
    }

    pub fn offscreen_staging_bytes(&self) -> u64 {
        self.target.as_ref().map_or(0, |t| t.staging_bytes)
    }

    pub(crate) fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub(crate) fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub fn format(&self) -> GpuFormat {
        self.format
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    pub fn max_texture_dimension_2d(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }

    pub fn atlas_size(&self) -> u32 {
        self.atlas.size()
    }

    pub fn atlas_vram_bytes(&self) -> usize {
        self.atlas.vram_bytes()
    }

    pub fn atlas_evictions(&self) -> u64 {
        self.atlas.evictions()
    }

    pub fn atlas_entry_count(&self) -> usize {
        self.atlas.entry_count()
    }

    pub fn layer_pool_vram_bytes(&self) -> u64 {
        self.layer_pool.allocated_bytes()
    }

    pub fn layer_pool_cap_bytes(&self) -> u64 {
        self.layer_pool.cap_bytes()
    }

    pub fn validate_surface(&self, surface: SurfaceInfo) -> Result<(u32, u32, f32), GpuError> {
        validate_surface_limits(surface, self.device.limits().max_texture_dimension_2d)
    }

    fn buffer_item_limits(&self) -> (usize, usize, usize) {
        let limits = self.device.limits();
        let max_binding = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        let max_primitives =
            ((max_binding / PRIMITIVE_STRIDE as u64) as usize).min(MAX_PRIMITIVES_PER_FRAME);
        let max_stops =
            ((max_binding / STOP_STRIDE as u64) as usize).min(MAX_GRADIENT_STOPS_PER_FRAME);
        let max_clips = ((max_binding / CLIP_STRIDE as u64) as usize).min(MAX_CLIPS_PER_FRAME);
        (max_primitives, max_stops, max_clips)
    }

    pub fn prepare_scene(
        &self,
        list: &DisplayList,
        surface: SurfaceInfo,
    ) -> Result<PreparedScene, GpuError> {
        let (max_primitives, max_stops, max_clips) = self.buffer_item_limits();
        prepare_scene_with_limits(
            list,
            surface,
            self.device.limits().max_texture_dimension_2d,
            max_primitives,
            max_stops,
            max_clips,
        )
    }

    pub fn render_offscreen(
        &mut self,
        list: &DisplayList,
        surface: SurfaceInfo,
    ) -> Result<GpuFrame, GpuError> {
        let (frame, _) = self.render_offscreen_profiled(list, surface, true)?;
        frame.ok_or(GpuError::ReadbackFailed("missing offscreen frame"))
    }

    pub fn render_offscreen_profiled(
        &mut self,
        list: &DisplayList,
        surface: SurfaceInfo,
        include_readback: bool,
    ) -> Result<(Option<GpuFrame>, GpuRenderTimings), GpuError> {
        let (width, height, _) = self.validate_surface(surface)?;
        let validation_guard = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let oom_guard = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal_guard = self.device.push_error_scope(wgpu::ErrorFilter::Internal);

        let encode_started = Instant::now();
        if let Err(err) = self.ensure_target(width, height, include_readback) {
            self.target = None;
            let _ = pop_error_scopes(internal_guard, oom_guard, validation_guard);
            let _ = self.take_uncaptured_error();
            return Err(err);
        }
        let target = match self.target.take() {
            Some(t) => t,
            None => {
                let _ = pop_error_scopes(internal_guard, oom_guard, validation_guard);
                let _ = self.take_uncaptured_error();
                return Err(GpuError::ReadbackFailed("missing offscreen target"));
            }
        };

        self.last_submission = None;
        let render_result = self.render_to_view_inner(list, surface, &target.view);
        if let Err(err) = render_result {
            drop(target);
            self.layer_pool.clear();
            let _ = pop_error_scopes(internal_guard, oom_guard, validation_guard);
            let _ = self.take_uncaptured_error();
            return Err(err);
        }
        let encode_submit = encode_started.elapsed();

        let wait_started = Instant::now();
        if self
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: self.last_submission.take(),
                timeout: None,
            })
            .is_err()
        {
            drop(target);
            self.layer_pool.clear();
            pop_error_scopes(internal_guard, oom_guard, validation_guard)?;
            self.take_uncaptured_error()?;
            return Err(GpuError::ReadbackFailed("device poll failed"));
        }
        let gpu_wait = wait_started.elapsed();

        let (frame, readback) = if include_readback {
            let Some(staging) = target.staging.as_ref() else {
                drop(target);
                self.layer_pool.clear();
                let _ = pop_error_scopes(internal_guard, oom_guard, validation_guard);
                let _ = self.take_uncaptured_error();
                return Err(GpuError::ReadbackFailed("missing readback staging buffer"));
            };
            let readback_started = Instant::now();
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("lattice-readback-encoder"),
                });
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &target.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: staging,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(target.bytes_per_row),
                        rows_per_image: Some(target.height),
                    },
                },
                wgpu::Extent3d {
                    width: target.width,
                    height: target.height,
                    depth_or_array_layers: 1,
                },
            );
            let submission = self.queue.submit(std::iter::once(encoder.finish()));

            let slice = staging.slice(..);
            let (tx, rx) = mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |res| {
                let _ = tx.send(res);
            });
            if self
                .device
                .poll(wgpu::PollType::Wait {
                    submission_index: submission,
                    timeout: None,
                })
                .is_err()
            {
                drop(target);
                self.layer_pool.clear();
                pop_error_scopes(internal_guard, oom_guard, validation_guard)?;
                self.take_uncaptured_error()?;
                return Err(GpuError::ReadbackFailed("device poll failed"));
            }
            let map_res = rx
                .recv()
                .map_err(|_| GpuError::ReadbackFailed("readback callback dropped"));
            let map_ok = match map_res {
                Ok(Ok(())) => true,
                Ok(Err(_)) | Err(_) => false,
            };
            if !map_ok {
                drop(target);
                self.layer_pool.clear();
                pop_error_scopes(internal_guard, oom_guard, validation_guard)?;
                self.take_uncaptured_error()?;
                return Err(GpuError::ReadbackFailed("buffer map failed"));
            }

            let mapped = match slice.get_mapped_range() {
                Ok(m) => m,
                Err(_) => {
                    staging.unmap();
                    drop(target);
                    self.layer_pool.clear();
                    pop_error_scopes(internal_guard, oom_guard, validation_guard)?;
                    self.take_uncaptured_error()?;
                    return Err(GpuError::ReadbackFailed("mapped range failed"));
                }
            };
            let row_bytes = target.width as usize * 4;
            let stride = target.bytes_per_row as usize;
            let mut bytes = Vec::with_capacity(row_bytes * target.height as usize);
            for y in 0..target.height as usize {
                let start = y * stride;
                bytes.extend_from_slice(&mapped[start..start + row_bytes]);
            }
            drop(mapped);
            staging.unmap();
            let frame = GpuFrame {
                width: target.width,
                height: target.height,
                format: self.format,
                bytes,
            };
            (Some(frame), readback_started.elapsed())
        } else {
            (None, Duration::ZERO)
        };

        let scope_res = pop_error_scopes(internal_guard, oom_guard, validation_guard);
        let uncaptured_res = self.take_uncaptured_error();
        if let Err(err) = scope_res.and(uncaptured_res) {
            drop(target);
            self.layer_pool.clear();
            return Err(err);
        }
        self.target = Some(target);
        Ok((
            frame,
            GpuRenderTimings {
                encode_submit,
                gpu_wait,
                readback,
            },
        ))
    }

    pub fn render_to_view(
        &mut self,
        list: &DisplayList,
        surface: SurfaceInfo,
        target_view: &wgpu::TextureView,
    ) -> Result<(), GpuError> {
        let validation_guard = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let oom_guard = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal_guard = self.device.push_error_scope(wgpu::ErrorFilter::Internal);
        let res = self.render_to_view_inner(list, surface, target_view);
        let scope_res = pop_error_scopes(internal_guard, oom_guard, validation_guard);
        let uncaptured_res = self.take_uncaptured_error();
        if res.is_err() || scope_res.is_err() || uncaptured_res.is_err() {
            self.layer_pool.clear();
        }
        res?;
        scope_res?;
        uncaptured_res
    }

    pub fn render_prepared(&mut self, scene: &PreparedScene) -> Result<GpuFrame, GpuError> {
        let validation_guard = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let oom_guard = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let internal_guard = self.device.push_error_scope(wgpu::ErrorFilter::Internal);

        if let Err(err) = self.ensure_target(scene.width, scene.height, true) {
            self.target = None;
            let _ = pop_error_scopes(internal_guard, oom_guard, validation_guard);
            let _ = self.take_uncaptured_error();
            return Err(err);
        }
        let target = match self.target.take() {
            Some(t) => t,
            None => {
                let _ = pop_error_scopes(internal_guard, oom_guard, validation_guard);
                let _ = self.take_uncaptured_error();
                return Err(GpuError::ReadbackFailed("missing offscreen target"));
            }
        };
        let Some(staging) = target.staging.as_ref() else {
            drop(target);
            let _ = pop_error_scopes(internal_guard, oom_guard, validation_guard);
            let _ = self.take_uncaptured_error();
            return Err(GpuError::ReadbackFailed("missing readback staging buffer"));
        };

        self.record_shapes(
            0..scene.pass.primitives.len() as u32,
            &target.view,
            (scene.width, scene.height),
            (0, 0),
            (scene.width, scene.height),
            Some(scene.clear_color),
        );
        if let Err(err) = self.submit_steps(&scene.pass) {
            self.forget_steps();
            drop(target);
            let _ = pop_error_scopes(internal_guard, oom_guard, validation_guard);
            let _ = self.take_uncaptured_error();
            return Err(err);
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lattice-prepared-readback"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(target.bytes_per_row),
                    rows_per_image: Some(target.height),
                },
            },
            wgpu::Extent3d {
                width: target.width,
                height: target.height,
                depth_or_array_layers: 1,
            },
        );
        let submission = self.queue.submit(std::iter::once(encoder.finish()));

        let slice = staging.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        if self
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: submission,
                timeout: None,
            })
            .is_err()
        {
            drop(target);
            pop_error_scopes(internal_guard, oom_guard, validation_guard)?;
            self.take_uncaptured_error()?;
            return Err(GpuError::ReadbackFailed("device poll failed"));
        }
        let map_ok = matches!(rx.recv(), Ok(Ok(())));
        if !map_ok {
            drop(target);
            pop_error_scopes(internal_guard, oom_guard, validation_guard)?;
            self.take_uncaptured_error()?;
            return Err(GpuError::ReadbackFailed("buffer map failed"));
        }
        let mapped = match slice.get_mapped_range() {
            Ok(m) => m,
            Err(_) => {
                staging.unmap();
                drop(target);
                pop_error_scopes(internal_guard, oom_guard, validation_guard)?;
                self.take_uncaptured_error()?;
                return Err(GpuError::ReadbackFailed("mapped range failed"));
            }
        };
        let row_bytes = target.width as usize * 4;
        let stride = target.bytes_per_row as usize;
        let mut bytes = Vec::with_capacity(row_bytes * target.height as usize);
        for y in 0..target.height as usize {
            let start = y * stride;
            bytes.extend_from_slice(&mapped[start..start + row_bytes]);
        }
        drop(mapped);
        staging.unmap();
        let frame = GpuFrame {
            width: target.width,
            height: target.height,
            format: self.format,
            bytes,
        };
        let scope_res = pop_error_scopes(internal_guard, oom_guard, validation_guard);
        let uncaptured_res = self.take_uncaptured_error();
        if let Err(err) = scope_res.and(uncaptured_res) {
            drop(target);
            return Err(err);
        }
        self.target = Some(target);
        Ok(frame)
    }

    pub(crate) fn clear_layer_pool(&mut self) {
        self.layer_pool.clear();
    }

    pub(crate) fn render_to_view_inner(
        &mut self,
        list: &DisplayList,
        surface: SurfaceInfo,
        view: &wgpu::TextureView,
    ) -> Result<(), GpuError> {
        let result = self.render_frame(list, surface, view);
        self.forget_steps();
        result
    }

    fn render_frame(
        &mut self,
        list: &DisplayList,
        surface: SurfaceInfo,
        view: &wgpu::TextureView,
    ) -> Result<(), GpuError> {
        if !list
            .items
            .iter()
            .any(|i| matches!(i, Item::Backdrop { .. }))
        {
            let pass = self.record_passes(list, surface, view)?;
            return self.submit_steps(&pass);
        }
        let (w, h, _) = self.validate_surface(surface)?;
        let texture = self
            .layer_pool
            .acquire(&self.device, self.format.texture_format(), w, h, true)
            .ok_or_else(|| GpuError::OutOfMemory("backdrop target exceeds layer pool".into()))?;
        let result = self
            .record_passes(list, surface, &texture.view)
            .and_then(|pass| {
                self.record_blit(
                    &texture.view,
                    (0, 0),
                    (w, h),
                    Blit::Copy,
                    view,
                    (w, h),
                    (0, 0),
                    (w, h),
                );
                self.submit_steps(&pass)
            });
        self.layer_pool.release(texture);
        result
    }

    fn record_passes(
        &mut self,
        list: &DisplayList,
        surface: SurfaceInfo,
        main_view: &wgpu::TextureView,
    ) -> Result<PassBuffer, GpuError> {
        let (width, height, scale) = self.validate_surface(surface)?;
        if self.glyphs.forget_moved(list.forgotten) {
            self.atlas.forget_moved();
        }
        let hidden = cover::hidden(&list.items, scale, width, height);
        let bg = sanitize_color(hidden.clear.unwrap_or(surface.background))
            .expect("validated background");
        let main_clear = [
            f64::from(bg[0] * bg[3]),
            f64::from(bg[1] * bg[3]),
            f64::from(bg[2] * bg[3]),
            f64::from(bg[3]),
        ];
        let (max_primitives, max_stops, max_clips) = self.buffer_item_limits();

        let full_scissor = [0u32, 0u32, width, height];
        let mut matrix = Matrix::ID;
        let mut clip_stack: Vec<ClipEntry> = Vec::new();
        let mut active_layers: Vec<ActiveLayer> = Vec::new();
        let mut main_cleared = false;
        let mut pass = PassBuffer::default();

        let result = (|| -> Result<(), GpuError> {
            let mut i = 0;
            while i < list.items.len() {
                if hidden.items[i] {
                    i += 1;
                    continue;
                }
                match &list.items[i] {
                    Item::SetTransform(m) => {
                        matrix = *m;
                    }
                    Item::Backdrop {
                        rect,
                        radii,
                        sigma,
                        own_layer,
                    } => {
                        self.flush_current_target(
                            &mut pass,
                            &mut active_layers,
                            main_view,
                            (width, height),
                            main_clear,
                            &mut main_cleared,
                            true,
                        );
                        let mut layers = active_layers
                            .iter()
                            .rev()
                            .filter(|l| l.texture.is_some())
                            .map(|layer| {
                                let t = layer.texture.as_ref().unwrap();
                                (&t.view, layer.origin, layer.size, (t.width, t.height))
                            });
                        let root = (main_view, (0, 0), (width, height), (width, height));
                        let dst = layers.next().unwrap_or(root);
                        let src = if *own_layer {
                            layers.next().unwrap_or(root)
                        } else {
                            dst
                        };
                        let mut scissor = clip_stack.last().map_or(full_scissor, |c| c.scissor);
                        for (_, origin, size, _) in [src, dst] {
                            scissor[0] = scissor[0].max(origin.0);
                            scissor[1] = scissor[1].max(origin.1);
                            scissor[2] = scissor[2].min(origin.0 + size.0);
                            scissor[3] = scissor[3].min(origin.1 + size.1);
                        }
                        let shapes = clip_stack.last().map_or(&[][..], |c| c.shapes.as_slice());
                        let clip = push_clip(scissor, shapes, *rect, *radii, scale, matrix);
                        let [x, y, right, bottom] = clip.scissor;
                        if right > x && bottom > y {
                            let size = (right - x, bottom - y);
                            if (size.0 as usize).saturating_mul(size.1 as usize)
                                > crate::paint::MAX_BLUR_PIXELS
                            {
                                return Err(GpuError::OutOfMemory(
                                    "backdrop exceeds pixel limit".into(),
                                ));
                            }
                            if self.layer_pool.evicts_for(size.0, size.1) {
                                self.submit_recorded(&mut pass, &mut clip_stack)?;
                            }
                            let tmp = self
                                .layer_pool
                                .acquire(
                                    &self.device,
                                    self.format.texture_format(),
                                    size.0,
                                    size.1,
                                    false,
                                )
                                .ok_or_else(|| {
                                    GpuError::OutOfMemory("blur exceeds layer pool".into())
                                })?;
                            let weights = crate::paint::blur_weights(sigma * scale);
                            self.record_blit(
                                src.0,
                                (x, y),
                                size,
                                Blit::Horizontal((x - src.1.0, y - src.1.1), &weights),
                                &tmp.view,
                                (tmp.width, tmp.height),
                                (x, y),
                                size,
                            );
                            self.record_blit(
                                &tmp.view,
                                (x, y),
                                size,
                                Blit::Vertical(&clip.shapes, &weights),
                                dst.0,
                                dst.3,
                                dst.1,
                                dst.2,
                            );
                            self.layer_pool.release(tmp);
                        }
                    }
                    Item::PushClip { rect, radii } => {
                        let parent_scissor = clip_stack.last().map_or(full_scissor, |c| c.scissor);
                        let parent_shapes = clip_stack
                            .last()
                            .map(|c| c.shapes.as_slice())
                            .unwrap_or(&[]);
                        let next =
                            push_clip(parent_scissor, parent_shapes, *rect, *radii, scale, matrix);
                        clip_stack.push(next);
                    }
                    Item::PopClip => {
                        let floor = active_layers.last().map_or(0, |l| l.clip_depth);
                        if clip_stack.len() > floor {
                            clip_stack.pop();
                        }
                    }
                    Item::PushLayer { opacity } | Item::PushEffect { opacity, .. } => {
                        let effect = if let Item::PushEffect { effect, .. } = &list.items[i] {
                            let mut e = effect.clone();
                            for row in [&mut e.u, &mut e.v] {
                                row[0] /= scale;
                                row[1] /= scale;
                            }
                            Some(e)
                        } else {
                            None
                        };
                        let end = find_matching_pop_layer(&list.items, i + 1);
                        let slice = match end {
                            Some(e) => &list.items[i + 1..e],
                            None => &list.items[i + 1..],
                        };
                        if !opacity.is_finite() || *opacity <= 0.0 {
                            for item in slice {
                                if let Item::SetTransform(m) = item {
                                    matrix = *m;
                                }
                            }
                            i = end.map_or(list.items.len(), |e| e + 1);
                            continue;
                        }
                        let op = opacity.clamp(0.0, 1.0);
                        if op >= 1.0 && effect.is_none() {
                            active_layers.push(ActiveLayer {
                                effect,
                                texture: None,
                                origin: (0, 0),
                                size: (0, 0),
                                opacity: 1.0,
                                cleared: true,
                                clip_depth: clip_stack.len(),
                            });
                            i += 1;
                            continue;
                        }
                        let active_scissor = clip_stack.last().map_or(full_scissor, |c| c.scissor);
                        let (lx0, ly0, lx1, ly1, end_matrix) =
                            self.layer_pixel_bounds(slice, matrix, scale, active_scissor);
                        if lx0 >= lx1 || ly0 >= ly1 {
                            matrix = end_matrix;
                            i = end.map_or(list.items.len(), |e| e + 1);
                            continue;
                        }
                        let real_depth =
                            active_layers.iter().filter(|l| l.texture.is_some()).count();
                        let lw = lx1 - lx0;
                        let lh = ly1 - ly0;
                        let acquired = if real_depth < MAX_LAYER_DEPTH {
                            if self.layer_pool.evicts_for(lw, lh) {
                                self.submit_so_far(
                                    &mut pass,
                                    &mut clip_stack,
                                    &mut active_layers,
                                    main_view,
                                    (width, height),
                                    main_clear,
                                    &mut main_cleared,
                                )?;
                            }
                            self.layer_pool.acquire(
                                &self.device,
                                self.format.texture_format(),
                                lw,
                                lh,
                                false,
                            )
                        } else {
                            None
                        };
                        if let Some(tex) = acquired {
                            self.flush_current_target(
                                &mut pass,
                                &mut active_layers,
                                main_view,
                                (width, height),
                                main_clear,
                                &mut main_cleared,
                                slice
                                    .iter()
                                    .find(|i| {
                                        !matches!(i, Item::PushClip { .. } | Item::SetTransform(_))
                                    })
                                    .is_some_and(|i| {
                                        matches!(
                                            i,
                                            Item::Backdrop {
                                                own_layer: true,
                                                ..
                                            }
                                        )
                                    }),
                            );
                            active_layers.push(ActiveLayer {
                                effect,
                                texture: Some(tex),
                                origin: (lx0, ly0),
                                size: (lw, lh),
                                opacity: op,
                                cleared: false,
                                clip_depth: clip_stack.len(),
                            });
                        } else if effect.is_some() {
                            return Err(GpuError::OutOfMemory(
                                "effect exceeds layer pool or depth limit".into(),
                            ));
                        } else {
                            active_layers.push(ActiveLayer {
                                effect,
                                texture: None,
                                origin: (lx0, ly0),
                                size: (lw, lh),
                                opacity: op,
                                cleared: true,
                                clip_depth: clip_stack.len(),
                            });
                        }
                    }
                    Item::PopLayer => {
                        self.pop_layer(
                            &mut pass,
                            &mut clip_stack,
                            &mut active_layers,
                            main_view,
                            (width, height),
                            main_clear,
                            &mut main_cleared,
                        );
                    }
                    Item::Fill { rect, radii, color } => {
                        if needs_pass_flush(
                            &pass,
                            &clip_stack,
                            max_primitives,
                            max_stops,
                            max_clips,
                            0,
                        ) {
                            self.submit_so_far(
                                &mut pass,
                                &mut clip_stack,
                                &mut active_layers,
                                main_view,
                                (width, height),
                                main_clear,
                                &mut main_cleared,
                            )?;
                        }
                        encode_fill(
                            &mut pass,
                            &mut clip_stack,
                            full_scissor,
                            matrix,
                            scale,
                            *rect,
                            *radii,
                            *color,
                            max_primitives,
                            max_clips,
                        );
                    }
                    Item::ConicGradient {
                        rect,
                        radii,
                        angle_deg,
                        stops,
                    }
                    | Item::LinearGradient {
                        rect,
                        radii,
                        angle_deg,
                        stops,
                    } => {
                        if needs_pass_flush(
                            &pass,
                            &clip_stack,
                            max_primitives,
                            max_stops,
                            max_clips,
                            stops.len().min(MAX_GRADIENT_STOPS_PER_ITEM),
                        ) {
                            self.submit_so_far(
                                &mut pass,
                                &mut clip_stack,
                                &mut active_layers,
                                main_view,
                                (width, height),
                                main_clear,
                                &mut main_cleared,
                            )?;
                        }
                        encode_gradient(
                            &mut pass,
                            &mut clip_stack,
                            full_scissor,
                            matrix,
                            scale,
                            *rect,
                            *radii,
                            *angle_deg,
                            matches!(list.items[i], Item::ConicGradient { .. }),
                            stops,
                            max_primitives,
                            max_stops,
                            max_clips,
                        );
                    }
                    Item::Border {
                        rect,
                        radii,
                        widths,
                        colors,
                    } => {
                        if needs_pass_flush(
                            &pass,
                            &clip_stack,
                            max_primitives,
                            max_stops,
                            max_clips,
                            0,
                        ) {
                            self.submit_so_far(
                                &mut pass,
                                &mut clip_stack,
                                &mut active_layers,
                                main_view,
                                (width, height),
                                main_clear,
                                &mut main_cleared,
                            )?;
                        }
                        encode_border(
                            &mut pass,
                            &mut clip_stack,
                            full_scissor,
                            matrix,
                            scale,
                            *rect,
                            *radii,
                            *widths,
                            *colors,
                            max_primitives,
                            max_clips,
                        );
                    }
                    Item::Shadow {
                        rect,
                        radii,
                        blur,
                        color,
                        inset,
                        clip,
                        clip_radii,
                    } => {
                        if needs_pass_flush(
                            &pass,
                            &clip_stack,
                            max_primitives,
                            max_stops,
                            max_clips,
                            0,
                        ) {
                            self.submit_so_far(
                                &mut pass,
                                &mut clip_stack,
                                &mut active_layers,
                                main_view,
                                (width, height),
                                main_clear,
                                &mut main_cleared,
                            )?;
                        }
                        encode_shadow(
                            &mut pass,
                            &mut clip_stack,
                            full_scissor,
                            matrix,
                            scale,
                            *rect,
                            *radii,
                            *blur,
                            *color,
                            *inset,
                            *clip,
                            *clip_radii,
                            max_primitives,
                            max_clips,
                        );
                    }
                    Item::Decoration { rect, color, ink } => {
                        let gaps = match ink {
                            Some(ink) if matrix == Matrix::ID => InkMetrics::new(&mut self.glyphs)
                                .ink_gaps(scale, matrix, *rect, ink),
                            _ => Vec::new(),
                        };
                        for piece in crate::decoration::segments(*rect, gaps) {
                            if needs_pass_flush(
                                &pass,
                                &clip_stack,
                                max_primitives,
                                max_stops,
                                max_clips,
                                0,
                            ) {
                                self.submit_so_far(
                                    &mut pass,
                                    &mut clip_stack,
                                    &mut active_layers,
                                    main_view,
                                    (width, height),
                                    main_clear,
                                    &mut main_cleared,
                                )?;
                            }
                            encode_fill(
                                &mut pass,
                                &mut clip_stack,
                                full_scissor,
                                matrix,
                                scale,
                                piece,
                                Radii::default(),
                                *color,
                                max_primitives,
                                max_clips,
                            );
                        }
                    }
                    Item::Glyphs { x, y, color, runs } => {
                        let Some(rgba) = sanitize_color(*color) else {
                            i += 1;
                            continue;
                        };
                        if rgba[3] <= 0.0 {
                            i += 1;
                            continue;
                        }
                        let scissor = clip_stack.last().map_or(full_scissor, |c| c.scissor);
                        if scissor[2] <= scissor[0] || scissor[3] <= scissor[1] {
                            i += 1;
                            continue;
                        }
                        for run in runs {
                            let ppem = run.size * scale;
                            if !ppem.is_finite() || ppem <= 0.0 || ppem > MAX_GLYPH_PPEM {
                                continue;
                            }
                            for g in &run.glyphs {
                                let gx = (*x + g.x) * scale;
                                let gy = (*y + g.y) * scale;
                                if !gx.is_finite()
                                    || !gy.is_finite()
                                    || gx.abs() > 1.0e7
                                    || gy.abs() > 1.0e7
                                {
                                    continue;
                                }
                                let placed = if matrix != Matrix::ID {
                                    let device = matrix.device(scale);
                                    if device.inverse().is_none() {
                                        continue;
                                    }
                                    let Some(moved) = Moved::new(device, gx, gy) else {
                                        continue;
                                    };
                                    let (base_x, base_y) = moved.base;
                                    let key = AtlasKey::TransformedGlyph {
                                        font: run.font.data.id(),
                                        index: run.font.index,
                                        glyph: g.id,
                                        ppem: canonical_f32_bits(ppem),
                                        coords: FontCoords::from_slice(&run.coords),
                                        skew: canonical_f32_bits(run.skew.unwrap_or(0.0)),
                                        embolden: run.embolden,
                                        linear: moved.linear,
                                        step: moved.step,
                                    };
                                    let entry = if let Some(entry) = self.atlas.get(&key) {
                                        Some(entry)
                                    } else if let Some(mask) =
                                        self.glyphs.moved_mask(run, g.id, ppem, &moved)
                                    {
                                        self.insert_atlas_entry(
                                            key,
                                            mask.width as u32,
                                            mask.height as u32,
                                            mask.left,
                                            mask.top,
                                            &mask.coverage,
                                            &mut pass,
                                            &mut clip_stack,
                                            &mut active_layers,
                                            main_view,
                                            (width, height),
                                            main_clear,
                                            &mut main_cleared,
                                        )?
                                    } else {
                                        None
                                    };
                                    entry
                                        .map(|e| (base_x + e.left as f32, base_y + e.top as f32, e))
                                } else {
                                    let base_x = gx.floor();
                                    let step = ((gx - base_x) * SUBPIXEL_STEPS)
                                        .floor()
                                        .clamp(0.0, SUBPIXEL_STEPS - 1.0)
                                        as u8;
                                    let base_y = gy.round();
                                    let key = AtlasKey::Glyph {
                                        font: run.font.data.id(),
                                        index: run.font.index,
                                        glyph: g.id,
                                        ppem: canonical_f32_bits(ppem),
                                        coords: FontCoords::from_slice(&run.coords),
                                        skew: canonical_f32_bits(run.skew.unwrap_or(0.0)),
                                        embolden: run.embolden,
                                        step,
                                    };
                                    let entry = if let Some(entry) = self.atlas.get(&key) {
                                        Some(entry)
                                    } else if let Some(mask) =
                                        self.glyphs.mask(run, g.id, ppem, step)
                                    {
                                        self.insert_atlas_entry(
                                            key,
                                            mask.width as u32,
                                            mask.height as u32,
                                            mask.left,
                                            mask.top,
                                            &mask.coverage,
                                            &mut pass,
                                            &mut clip_stack,
                                            &mut active_layers,
                                            main_view,
                                            (width, height),
                                            main_clear,
                                            &mut main_cleared,
                                        )?
                                    } else {
                                        None
                                    };
                                    entry
                                        .map(|e| (base_x + e.left as f32, base_y + e.top as f32, e))
                                };
                                let Some((x0, y0, entry)) = placed else {
                                    continue;
                                };
                                if needs_pass_flush(
                                    &pass,
                                    &clip_stack,
                                    max_primitives,
                                    max_stops,
                                    max_clips,
                                    0,
                                ) {
                                    self.submit_so_far(
                                        &mut pass,
                                        &mut clip_stack,
                                        &mut active_layers,
                                        main_view,
                                        (width, height),
                                        main_clear,
                                        &mut main_cleared,
                                    )?;
                                }
                                encode_atlas_quad(
                                    KIND_MASK,
                                    &mut pass,
                                    &mut clip_stack,
                                    full_scissor,
                                    x0,
                                    y0,
                                    entry,
                                    rgba,
                                    max_primitives,
                                    max_clips,
                                );
                            }
                        }
                    }
                    Item::Graphic(d) => {
                        let scissor = clip_stack.last().map_or(full_scissor, |c| c.scissor);
                        if scissor[2] <= scissor[0] || scissor[3] <= scissor[1] {
                            i += 1;
                            continue;
                        }
                        let device = InkMetrics::graphic_device(scale, matrix, d);
                        let linear = [
                            canonical_f32_bits(device.0[0] as f32),
                            canonical_f32_bits(device.0[1] as f32),
                            canonical_f32_bits(device.0[2] as f32),
                            canonical_f32_bits(device.0[3] as f32),
                        ];
                        let fingerprint = d.graphic.fingerprint();
                        if let Some((picture, placed)) = d.placed_picture(device)
                            && compute_quad(placed.bounds(), Matrix::ID, true, scissor).is_some()
                        {
                            let key = AtlasKey::Picture {
                                fingerprint,
                                linear,
                                step: placed.step,
                            };
                            let (w, h) = (placed.width as u32, placed.height as u32);
                            let entry = match self.atlas.get(&key) {
                                Some(entry) => Some(entry),
                                None if self.atlas.fits_max_entry(w * 2, h * 2) => {
                                    let planes = picture_planes(
                                        &picture.draw(&placed),
                                        placed.width,
                                        placed.height,
                                    );
                                    self.insert_atlas_entry(
                                        key,
                                        w * 2,
                                        h * 2,
                                        0,
                                        0,
                                        &planes,
                                        &mut pass,
                                        &mut clip_stack,
                                        &mut active_layers,
                                        main_view,
                                        (width, height),
                                        main_clear,
                                        &mut main_cleared,
                                    )?
                                }
                                None => None,
                            };
                            if let Some(entry) = entry {
                                if needs_pass_flush(
                                    &pass,
                                    &clip_stack,
                                    max_primitives,
                                    max_stops,
                                    max_clips,
                                    0,
                                ) {
                                    self.submit_so_far(
                                        &mut pass,
                                        &mut clip_stack,
                                        &mut active_layers,
                                        main_view,
                                        (width, height),
                                        main_clear,
                                        &mut main_cleared,
                                    )?;
                                }
                                encode_atlas_quad(
                                    KIND_PICTURE,
                                    &mut pass,
                                    &mut clip_stack,
                                    full_scissor,
                                    placed.origin.0,
                                    placed.origin.1,
                                    AtlasEntry {
                                        width: entry.width / 2,
                                        height: entry.height / 2,
                                        ..entry
                                    },
                                    [1.0; 4],
                                    max_primitives,
                                    max_clips,
                                );
                            }
                        }
                        let Some((base_x, step_x)) = quantize_256(device.0[4]) else {
                            i += 1;
                            continue;
                        };
                        let Some((base_y, step_y)) = quantize_256(device.0[5]) else {
                            i += 1;
                            continue;
                        };
                        if base_x.abs() > 1_000_000.0 || base_y.abs() > 1_000_000.0 {
                            i += 1;
                            continue;
                        }
                        let frac = [step_x, step_y];
                        let local_device = Matrix([
                            device.0[0],
                            device.0[1],
                            device.0[2],
                            device.0[3],
                            f64::from(step_x) / 256.0,
                            f64::from(step_y) / 256.0,
                        ]);
                        for (shape_index, shape, kind, color) in crate::svg::indexed_inks(d) {
                            let Some(rgba) = sanitize_color(color) else {
                                continue;
                            };
                            if rgba[3] <= 0.0 {
                                continue;
                            }
                            let stroke_key = match kind {
                                Ink::Fill => None,
                                Ink::Stroke(s) => Some((
                                    canonical_f32_bits(s.width),
                                    line_cap_code(s.cap),
                                    line_join_code(s.join),
                                )),
                            };
                            let key = AtlasKey::Svg {
                                fingerprint,
                                shape_index,
                                stroke_key,
                                linear,
                                frac,
                            };
                            let entry = if let Some(entry) = self.atlas.get(&key) {
                                let x0 = base_x + entry.left as f32;
                                let y0 = base_y + entry.top as f32;
                                if compute_quad(
                                    (x0, y0, x0 + entry.width as f32, y0 + entry.height as f32),
                                    Matrix::ID,
                                    true,
                                    scissor,
                                )
                                .is_none()
                                {
                                    continue;
                                }
                                Some((x0, y0, entry))
                            } else {
                                let Some(prepared) = crate::svg::prepare(shape, kind, local_device)
                                else {
                                    continue;
                                };
                                let Some(local_bounds) = prepared.bounds() else {
                                    continue;
                                };
                                let x0 = base_x + local_bounds.0;
                                let y0 = base_y + local_bounds.1;
                                let x1 = base_x + local_bounds.2;
                                let y1 = base_y + local_bounds.3;
                                if x0.abs() > 1_000_000.0
                                    || y0.abs() > 1_000_000.0
                                    || x1.abs() > 1_000_000.0
                                    || y1.abs() > 1_000_000.0
                                {
                                    continue;
                                }
                                if compute_quad((x0, y0, x1, y1), Matrix::ID, true, scissor)
                                    .is_none()
                                {
                                    continue;
                                }
                                let mw = (local_bounds.2 - local_bounds.0) as u32;
                                let mh = (local_bounds.3 - local_bounds.1) as u32;
                                if !self.atlas.fits_max_entry(mw, mh) {
                                    continue;
                                }
                                let mask = prepared.mask(local_bounds);
                                self.insert_atlas_entry(
                                    key,
                                    mask.width as u32,
                                    mask.height as u32,
                                    mask.left,
                                    mask.top,
                                    &mask.coverage,
                                    &mut pass,
                                    &mut clip_stack,
                                    &mut active_layers,
                                    main_view,
                                    (width, height),
                                    main_clear,
                                    &mut main_cleared,
                                )?
                                .map(|entry| (x0, y0, entry))
                            };
                            let Some((x0, y0, entry)) = entry else {
                                continue;
                            };
                            if needs_pass_flush(
                                &pass,
                                &clip_stack,
                                max_primitives,
                                max_stops,
                                max_clips,
                                0,
                            ) {
                                self.submit_so_far(
                                    &mut pass,
                                    &mut clip_stack,
                                    &mut active_layers,
                                    main_view,
                                    (width, height),
                                    main_clear,
                                    &mut main_cleared,
                                )?;
                            }
                            encode_atlas_quad(
                                KIND_MASK,
                                &mut pass,
                                &mut clip_stack,
                                full_scissor,
                                x0,
                                y0,
                                entry,
                                rgba,
                                max_primitives,
                                max_clips,
                            );
                        }
                    }
                    Item::Text { .. } => {}
                }
                i += 1;
            }

            while !active_layers.is_empty() {
                self.pop_layer(
                    &mut pass,
                    &mut clip_stack,
                    &mut active_layers,
                    main_view,
                    (width, height),
                    main_clear,
                    &mut main_cleared,
                );
            }

            self.flush_current_target(
                &mut pass,
                &mut active_layers,
                main_view,
                (width, height),
                main_clear,
                &mut main_cleared,
                true,
            );
            Ok(())
        })();

        for layer in active_layers {
            if let Some(tex) = layer.texture {
                self.layer_pool.release(tex);
            }
        }
        result.map(|()| pass)
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_atlas_entry(
        &mut self,
        key: AtlasKey,
        w: u32,
        h: u32,
        left: i32,
        top: i32,
        coverage: &[u8],
        pass: &mut PassBuffer,
        clip_stack: &mut [ClipEntry],
        active_layers: &mut [ActiveLayer],
        main_view: &wgpu::TextureView,
        main_size: (u32, u32),
        main_clear: [f64; 4],
        main_cleared: &mut bool,
    ) -> Result<Option<AtlasEntry>, GpuError> {
        if !self.atlas.fits_max_entry(w, h) {
            return Ok(None);
        }
        if let Some(entry) = self.atlas.insert(key.clone(), w, h, left, top, coverage) {
            return Ok(Some(entry));
        }
        self.submit_so_far(
            pass,
            clip_stack,
            active_layers,
            main_view,
            main_size,
            main_clear,
            main_cleared,
        )?;
        self.atlas.clear();
        Ok(self.atlas.insert(key, w, h, left, top, coverage))
    }

    #[allow(clippy::too_many_arguments)]
    fn pop_layer(
        &mut self,
        pass: &mut PassBuffer,
        clip_stack: &mut Vec<ClipEntry>,
        active_layers: &mut Vec<ActiveLayer>,
        main_view: &wgpu::TextureView,
        main_size: (u32, u32),
        main_clear: [f64; 4],
        main_cleared: &mut bool,
    ) {
        let Some(mut layer) = active_layers.pop() else {
            return;
        };
        clip_stack.truncate(layer.clip_depth);
        let Some(tex) = layer.texture.take() else {
            return;
        };
        if !pass.is_empty() {
            let clear = (!layer.cleared).then_some([0.0, 0.0, 0.0, 0.0]);
            self.record_shapes(
                pass.take(),
                &tex.view,
                (tex.width, tex.height),
                layer.origin,
                layer.size,
                clear,
            );
            layer.cleared = true;
        }
        if layer.cleared {
            let parent_idx = active_layers.iter().rposition(|l| l.texture.is_some());
            if let Some(idx) = parent_idx {
                if !active_layers[idx].cleared {
                    let (pw, ph, porigin, psize) = {
                        let p = &active_layers[idx];
                        let pt = p.texture.as_ref().expect("real layer");
                        (pt.width, pt.height, p.origin, p.size)
                    };
                    let pview = &active_layers[idx]
                        .texture
                        .as_ref()
                        .expect("real layer")
                        .view;
                    self.record_shapes(
                        0..0,
                        pview,
                        (pw, ph),
                        porigin,
                        psize,
                        Some([0.0, 0.0, 0.0, 0.0]),
                    );
                    active_layers[idx].cleared = true;
                }
                let p = &active_layers[idx];
                let pt = p.texture.as_ref().expect("real layer");
                self.record_blit(
                    &tex.view,
                    layer.origin,
                    layer.size,
                    Blit::Layer(layer.opacity, layer.effect.as_deref()),
                    &pt.view,
                    (pt.width, pt.height),
                    p.origin,
                    p.size,
                );
            } else {
                if !*main_cleared {
                    self.record_shapes(
                        0..0,
                        main_view,
                        main_size,
                        (0, 0),
                        main_size,
                        Some(main_clear),
                    );
                    *main_cleared = true;
                }
                self.record_blit(
                    &tex.view,
                    layer.origin,
                    layer.size,
                    Blit::Layer(layer.opacity, layer.effect.as_deref()),
                    main_view,
                    main_size,
                    (0, 0),
                    main_size,
                );
            }
        }
        self.layer_pool.release(tex);
    }

    #[allow(clippy::too_many_arguments)]
    fn flush_current_target(
        &mut self,
        pass: &mut PassBuffer,
        active_layers: &mut [ActiveLayer],
        main_view: &wgpu::TextureView,
        main_size: (u32, u32),
        main_clear: [f64; 4],
        main_cleared: &mut bool,
        force_clear: bool,
    ) {
        let top_real = active_layers.iter().rposition(|l| l.texture.is_some());
        if pass.is_empty() {
            if !force_clear {
                return;
            }
            if let Some(idx) = top_real {
                if active_layers[idx].cleared {
                    return;
                }
            } else if *main_cleared {
                return;
            }
        }
        if let Some(idx) = top_real {
            let clear = (!active_layers[idx].cleared).then_some([0.0, 0.0, 0.0, 0.0]);
            let (tw, th, origin, size) = {
                let l = &active_layers[idx];
                let t = l.texture.as_ref().expect("real layer");
                (t.width, t.height, l.origin, l.size)
            };
            let view = &active_layers[idx]
                .texture
                .as_ref()
                .expect("real layer")
                .view;
            self.record_shapes(pass.take(), view, (tw, th), origin, size, clear);
            active_layers[idx].cleared = true;
        } else {
            let clear = (!*main_cleared).then_some(main_clear);
            self.record_shapes(pass.take(), main_view, main_size, (0, 0), main_size, clear);
            *main_cleared = true;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn submit_so_far(
        &mut self,
        pass: &mut PassBuffer,
        clip_stack: &mut [ClipEntry],
        active_layers: &mut [ActiveLayer],
        main_view: &wgpu::TextureView,
        main_size: (u32, u32),
        main_clear: [f64; 4],
        main_cleared: &mut bool,
    ) -> Result<(), GpuError> {
        self.flush_current_target(
            pass,
            active_layers,
            main_view,
            main_size,
            main_clear,
            main_cleared,
            false,
        );
        self.submit_recorded(pass, clip_stack)
    }

    fn submit_recorded(
        &mut self,
        pass: &mut PassBuffer,
        clip_stack: &mut [ClipEntry],
    ) -> Result<(), GpuError> {
        self.submit_steps(pass)?;
        pass.clear();
        for entry in clip_stack.iter_mut() {
            if !entry.shapes.is_empty() {
                entry.encoded = None;
            }
        }
        Ok(())
    }

    fn forget_steps(&mut self) {
        self.steps.clear();
        self.viewport_scratch.clear();
        self.blit_scratch.clear();
    }

    fn ensure_pass_buffers(
        &mut self,
        prim_bytes: u64,
        stop_bytes: u64,
        clip_bytes: u64,
    ) -> Result<(), GpuError> {
        if ensure_buffer(
            &self.device,
            &mut self.primitive_buffer,
            &mut self.primitive_cap,
            prim_bytes,
            PRIMITIVES,
        )? {
            self.sdf_bind_group = None;
        }
        if ensure_buffer(
            &self.device,
            &mut self.stop_buffer,
            &mut self.stop_cap,
            stop_bytes,
            STOPS,
        )? {
            self.sdf_bind_group = None;
        }
        if ensure_buffer(
            &self.device,
            &mut self.clip_buffer,
            &mut self.clip_cap,
            clip_bytes,
            CLIPS,
        )? {
            self.sdf_bind_group = None;
        }
        Ok(())
    }

    fn ensure_uniform_buffers(
        &mut self,
        viewport_bytes: u64,
        blit_bytes: u64,
    ) -> Result<(), GpuError> {
        if ensure_buffer(
            &self.device,
            &mut self.viewport_buffer,
            &mut self.viewport_cap,
            viewport_bytes,
            VIEWPORTS,
        )? {
            self.sdf_bind_group = None;
        }
        ensure_buffer(
            &self.device,
            &mut self.blit_uniform_buffer,
            &mut self.blit_uniform_cap,
            blit_bytes,
            BLITS,
        )?;
        Ok(())
    }

    fn record_shapes(
        &mut self,
        instances: Range<u32>,
        target_view: &wgpu::TextureView,
        target_tex_size: (u32, u32),
        target_origin: (u32, u32),
        target_logical_size: (u32, u32),
        clear: Option<[f64; 4]>,
    ) {
        let draw = if instances.is_empty() {
            Draw::Nothing
        } else {
            let viewport = self.viewport_scratch.len();
            write_f32s(
                &mut self.viewport_scratch,
                &[
                    target_tex_size.0 as f32,
                    target_tex_size.1 as f32,
                    target_origin.0 as f32,
                    target_origin.1 as f32,
                ],
            );
            self.viewport_scratch.resize(
                (viewport + VIEWPORT_BYTES).next_multiple_of(self.uniform_step),
                0,
            );
            Draw::Shapes {
                instances,
                viewport: viewport as u32,
            }
        };
        self.steps.push(Step {
            target: target_view.clone(),
            clear,
            scissor: [0, 0, target_logical_size.0, target_logical_size.1],
            draw,
        });
    }

    fn submit_steps(&mut self, pass: &PassBuffer) -> Result<(), GpuError> {
        if self.steps.is_empty() {
            return Ok(());
        }
        self.atlas.flush_uploads(&self.queue);
        pass.encode_into(
            &mut self.prim_scratch,
            &mut self.stop_scratch,
            &mut self.clip_scratch,
        );
        self.ensure_pass_buffers(
            self.prim_scratch.len() as u64,
            self.stop_scratch.len() as u64,
            self.clip_scratch.len() as u64,
        )?;
        self.ensure_uniform_buffers(
            self.viewport_scratch.len() as u64,
            (self.blit_scratch.len() + BLIT_BYTES) as u64,
        )?;

        let sdf_bind_group = self.sdf_bind_group.get_or_insert_with(|| {
            self.sdf_bind_group_rebuilds = self.sdf_bind_group_rebuilds.saturating_add(1);
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("lattice-sdf-bind-group"),
                layout: &self.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform_binding(&self.viewport_buffer, VIEWPORT_BYTES),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.primitive_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.stop_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.clip_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(self.atlas.view()),
                    },
                ],
            })
        });

        for (buffer, bytes, written) in [
            (
                &self.viewport_buffer,
                &self.viewport_scratch,
                &mut self.viewport_written,
            ),
            (
                &self.blit_uniform_buffer,
                &self.blit_scratch,
                &mut self.blit_uniform_written,
            ),
            (
                &self.primitive_buffer,
                &self.prim_scratch,
                &mut self.primitive_written,
            ),
            (
                &self.stop_buffer,
                &self.stop_scratch,
                &mut self.stop_written,
            ),
            (
                &self.clip_buffer,
                &self.clip_scratch,
                &mut self.clip_written,
            ),
        ] {
            if !bytes.is_empty() {
                self.queue.write_buffer(buffer, 0, bytes);
                *written = (*written).max(bytes.len() as u64);
            }
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lattice-frame-encoder"),
            });
        let mut steps = self.steps.iter().peekable();
        while let Some(first) = steps.next() {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("lattice-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &first.target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: match first.clear {
                            Some([r, g, b, a]) => wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                            None => wgpu::LoadOp::Load,
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut current = Some(first);
            while let Some(step) = current {
                let [x, y, width, height] = step.scissor;
                match &step.draw {
                    Draw::Nothing => {}
                    Draw::Shapes {
                        instances,
                        viewport,
                    } => {
                        rpass.set_pipeline(&self.pipeline);
                        rpass.set_bind_group(0, &*sdf_bind_group, &[*viewport]);
                        rpass.set_scissor_rect(x, y, width, height);
                        rpass.draw(0..6, instances.clone());
                    }
                    Draw::Blit {
                        source,
                        params,
                        blend,
                    } => {
                        let bind_group =
                            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                                label: Some("lattice-blit-bind-group"),
                                layout: &self.blit_bind_group_layout,
                                entries: &[
                                    wgpu::BindGroupEntry {
                                        binding: 0,
                                        resource: uniform_binding(
                                            &self.blit_uniform_buffer,
                                            BLIT_BYTES,
                                        ),
                                    },
                                    wgpu::BindGroupEntry {
                                        binding: 1,
                                        resource: wgpu::BindingResource::TextureView(source),
                                    },
                                ],
                            });
                        rpass.set_pipeline(if *blend {
                            &self.blit_pipeline
                        } else {
                            &self.replace_pipeline
                        });
                        rpass.set_bind_group(0, &bind_group, &[*params]);
                        rpass.set_scissor_rect(x, y, width, height);
                        rpass.draw(0..6, 0..1);
                    }
                }
                current = steps.next_if(|next| next.clear.is_none() && next.target == first.target);
            }
        }
        self.last_submission = self.queue.submit(std::iter::once(encoder.finish()));
        self.submissions = self.submissions.saturating_add(1);
        self.forget_steps();
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn record_blit(
        &mut self,
        src_view: &wgpu::TextureView,
        src_origin: (u32, u32),
        src_size: (u32, u32),
        mode: Blit<'_>,
        dst_view: &wgpu::TextureView,
        dst_tex_size: (u32, u32),
        dst_origin: (u32, u32),
        dst_logical_size: (u32, u32),
    ) {
        let sx0 = src_origin
            .0
            .saturating_sub(dst_origin.0)
            .min(dst_logical_size.0);
        let sy0 = src_origin
            .1
            .saturating_sub(dst_origin.1)
            .min(dst_logical_size.1);
        let sx1 = src_origin
            .0
            .saturating_add(src_size.0)
            .saturating_sub(dst_origin.0)
            .min(dst_logical_size.0);
        let sy1 = src_origin
            .1
            .saturating_add(src_size.1)
            .saturating_sub(dst_origin.1)
            .min(dst_logical_size.1);
        if sx1 <= sx0 || sy1 <= sy0 {
            return;
        }
        let start = self.blit_scratch.len();
        let (opacity, effect, kind) = match mode {
            Blit::Layer(op, e) => (op, e, 0.),
            Blit::Copy => (1., None, 0.),
            Blit::Horizontal(..) => (1., None, 1.),
            Blit::Vertical(..) => (1., None, 2.),
        };
        let clamped_stops = effect.map_or(0, |e| e.stops.len().min(MAX_EFFECT_STOPS));
        write_f32s(
            &mut self.blit_scratch,
            &[
                dst_tex_size.0 as f32,
                dst_tex_size.1 as f32,
                dst_origin.0 as f32,
                dst_origin.1 as f32,
                src_origin.0 as f32,
                src_origin.1 as f32,
                src_size.0 as f32,
                src_size.1 as f32,
                opacity,
                effect.map_or(1., |e| e.brightness),
                clamped_stops as f32,
                kind,
            ],
        );
        if let Some(e) = effect {
            write_f32s(&mut self.blit_scratch, &e.u);
            write_f32s(&mut self.blit_scratch, &[e.axis[0]]);
            write_f32s(&mut self.blit_scratch, &e.v);
            write_f32s(&mut self.blit_scratch, &[e.axis[1]]);
            for &[pos, a] in e.stops.iter().take(MAX_EFFECT_STOPS) {
                write_f32s(&mut self.blit_scratch, &[pos, a, 0., 0.]);
            }
        }
        if let Blit::Horizontal(_, weights) | Blit::Vertical(_, weights) = mode {
            let (offset, clips) = match mode {
                Blit::Horizontal(offset, _) => (offset, &[][..]),
                Blit::Vertical(clips, _) => ((0, 0), clips),
                _ => unreachable!(),
            };
            let weights = &weights[..weights.len().min(MAX_BLUR_WEIGHTS)];
            let clips = &clips[..clips.len().min(MAX_CLIP_DEPTH)];
            write_f32s(
                &mut self.blit_scratch,
                &[
                    offset.0 as f32,
                    offset.1 as f32,
                    weights.len() as f32,
                    clips.len() as f32,
                ],
            );
            self.blit_scratch.resize(start + 336, 0);
            write_f32s(&mut self.blit_scratch, weights);
            self.blit_scratch.resize(start + 736, 0);
            for shape in clips {
                shape.write_bytes(&mut self.blit_scratch);
            }
        }
        self.blit_scratch.resize(
            self.blit_scratch.len().next_multiple_of(self.uniform_step),
            0,
        );
        self.steps.push(Step {
            target: dst_view.clone(),
            clear: None,
            scissor: [sx0, sy0, sx1 - sx0, sy1 - sy0],
            draw: Draw::Blit {
                source: src_view.clone(),
                params: start as u32,
                blend: matches!(mode, Blit::Layer(..)),
            },
        });
    }

    fn layer_pixel_bounds(
        &mut self,
        items: &[Item],
        start_matrix: Matrix,
        scale: f32,
        scissor: [u32; 4],
    ) -> (u32, u32, u32, u32, Matrix) {
        let mut local_matrix = start_matrix;
        let mut x0 = u32::MAX;
        let mut y0 = u32::MAX;
        let mut x1 = 0u32;
        let mut y1 = 0u32;
        let mut add = |q: [f32; 4]| {
            let a = (q[0].floor().max(0.0) as u32).max(scissor[0]);
            let b = (q[1].floor().max(0.0) as u32).max(scissor[1]);
            let c = (q[2].ceil().max(0.0) as u32).min(scissor[2]);
            let d = (q[3].ceil().max(0.0) as u32).min(scissor[3]);
            if a < c && b < d {
                x0 = x0.min(a);
                y0 = y0.min(b);
                x1 = x1.max(c);
                y1 = y1.max(d);
            }
        };
        for item in items {
            match item {
                Item::SetTransform(m) => local_matrix = *m,
                Item::Backdrop { rect, radii, .. }
                | Item::Fill { rect, radii, .. }
                | Item::LinearGradient { rect, radii, .. }
                | Item::ConicGradient { rect, radii, .. }
                | Item::Border { rect, radii, .. } => {
                    if let Some((sr, _)) = sanitize_shape(*rect, *radii, scale)
                        && let Some((m, _, _, is_id)) = device_inverse(local_matrix, scale)
                        && let Some(q) = compute_quad(bounds_pad(sr, 1.0), m, is_id, scissor)
                    {
                        add(q);
                    }
                }
                Item::Shadow {
                    rect,
                    radii,
                    blur,
                    inset,
                    clip,
                    clip_radii,
                    ..
                } => {
                    if !blur.is_finite() {
                        continue;
                    }
                    let Some((sr, _)) = sanitize_shape_allow_empty(*rect, *radii, scale) else {
                        continue;
                    };
                    let Some((cr, _)) = sanitize_shape_allow_empty(*clip, *clip_radii, scale)
                    else {
                        continue;
                    };
                    let sigma = (blur * scale * 0.5).clamp(0.0, 1.0e15);
                    let local = if *inset {
                        bounds_pad(cr, 1.0)
                    } else {
                        bounds_pad(sr, 3.0 * sigma + 1.0)
                    };
                    if let Some((m, _, _, is_id)) = device_inverse(local_matrix, scale)
                        && let Some(q) = compute_quad(local, m, is_id, scissor)
                    {
                        add(q);
                    }
                }
                Item::Decoration { rect, .. } => {
                    if let Some((sr, _)) = sanitize_shape(*rect, Radii::default(), scale)
                        && let Some((m, _, _, is_id)) = device_inverse(local_matrix, scale)
                        && let Some(q) = compute_quad(bounds_pad(sr, 1.0), m, is_id, scissor)
                    {
                        add(q);
                    }
                }
                Item::Glyphs { x, y, runs, .. } => {
                    let mut metrics = InkMetrics::new(&mut self.glyphs);
                    for run in runs {
                        for g in &run.glyphs {
                            if let Some((gx0, gy0, mask)) =
                                metrics.place_glyph(scale, local_matrix, *x, *y, run, g)
                                && let Some(q) = compute_quad(
                                    (gx0, gy0, gx0 + mask.width as f32, gy0 + mask.height as f32),
                                    Matrix::ID,
                                    true,
                                    scissor,
                                )
                            {
                                add(q);
                            }
                        }
                    }
                }
                Item::Graphic(d) => {
                    let device = InkMetrics::graphic_device(scale, local_matrix, d);
                    if let Some((_, placed)) = d.placed_picture(device)
                        && let Some(q) = compute_quad(placed.bounds(), Matrix::ID, true, scissor)
                    {
                        add(q);
                    }
                    for (shape, kind, _) in crate::svg::inks(d) {
                        if let Some(bounds) =
                            crate::svg::prepare(shape, kind, device).and_then(|p| p.bounds())
                            && let Some(q) = compute_quad(bounds, Matrix::ID, true, scissor)
                        {
                            add(q);
                        }
                    }
                }
                Item::PushClip { .. }
                | Item::PopClip
                | Item::PushLayer { .. }
                | Item::PushEffect { .. }
                | Item::PopLayer
                | Item::Text { .. } => {}
            }
        }
        if x0 >= x1 || y0 >= y1 {
            (0, 0, 0, 0, local_matrix)
        } else {
            (x0, y0, x1, y1, local_matrix)
        }
    }

    fn ensure_target(
        &mut self,
        width: u32,
        height: u32,
        need_staging: bool,
    ) -> Result<(), GpuError> {
        let max_dim = self.device.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 {
            return Err(GpuError::InvalidSurface(
                "target dimensions must be positive",
            ));
        }
        if width > max_dim || height > max_dim {
            return Err(GpuError::InvalidSurface(
                "target dimension exceeds device max_texture_dimension_2d",
            ));
        }
        let pixels = u64::from(width)
            .checked_mul(u64::from(height))
            .ok_or(GpuError::InvalidSurface("target pixel count overflow"))?;
        if pixels > MAX_BUFFER_PIXELS {
            return Err(GpuError::InvalidSurface(
                "target pixel count exceeds MAX_BUFFER_PIXELS",
            ));
        }
        let bytes_per_row = align_bytes_per_row(width)?;
        let staging_size = u64::from(bytes_per_row)
            .checked_mul(u64::from(height))
            .ok_or(GpuError::InvalidSurface("readback buffer size overflow"))?;
        if need_staging && staging_size > self.device.limits().max_buffer_size {
            return Err(GpuError::InvalidSurface(
                "readback buffer exceeds device limit",
            ));
        }
        if let Some(target) = self
            .target
            .as_mut()
            .filter(|t| t.width == width && t.height == height)
        {
            if need_staging && target.staging.is_none() {
                target.staging = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("lattice-readback-staging"),
                    size: staging_size,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }));
                target.staging_bytes = staging_size;
            }
            return Ok(());
        }
        self.target = None;
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lattice-offscreen-target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format.texture_format(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let (staging, staging_bytes) = if need_staging {
            (
                Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("lattice-readback-staging"),
                    size: staging_size,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                })),
                staging_size,
            )
        } else {
            (None, 0)
        };
        self.target = Some(OffscreenTarget {
            width,
            height,
            texture,
            view,
            staging,
            staging_bytes,
            bytes_per_row,
        });
        Ok(())
    }
}

pub fn prepare_scene(
    list: &DisplayList,
    surface: SurfaceInfo,
    max_texture_dimension_2d: u32,
) -> Result<PreparedScene, GpuError> {
    prepare_scene_with_limits(
        list,
        surface,
        max_texture_dimension_2d,
        MAX_PRIMITIVES_PER_FRAME,
        MAX_GRADIENT_STOPS_PER_FRAME,
        MAX_CLIPS_PER_FRAME,
    )
}

fn validate_surface_limits(
    surface: SurfaceInfo,
    max_texture_dimension_2d: u32,
) -> Result<(u32, u32, f32), GpuError> {
    if surface.width == 0 || surface.height == 0 {
        return Err(GpuError::InvalidSurface(
            "target dimensions must be positive",
        ));
    }
    let width = u32::try_from(surface.width)
        .map_err(|_| GpuError::InvalidSurface("target width exceeds u32"))?;
    let height = u32::try_from(surface.height)
        .map_err(|_| GpuError::InvalidSurface("target height exceeds u32"))?;
    if width > max_texture_dimension_2d || height > max_texture_dimension_2d {
        return Err(GpuError::InvalidSurface(
            "target dimension exceeds device max_texture_dimension_2d",
        ));
    }
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or(GpuError::InvalidSurface("target pixel count overflow"))?;
    if pixels > MAX_BUFFER_PIXELS {
        return Err(GpuError::InvalidSurface(
            "target pixel count exceeds MAX_BUFFER_PIXELS",
        ));
    }
    if !surface.scale.is_finite() || surface.scale <= 0.0 {
        return Err(GpuError::InvalidSurface(
            "scale must be finite and positive",
        ));
    }
    if sanitize_color(surface.background).is_none() {
        return Err(GpuError::InvalidSurface(
            "background color contains non-finite channels",
        ));
    }
    Ok((width, height, surface.scale))
}

fn prepare_scene_with_limits(
    list: &DisplayList,
    surface: SurfaceInfo,
    max_texture_dimension_2d: u32,
    max_primitives: usize,
    max_stops: usize,
    max_clips: usize,
) -> Result<PreparedScene, GpuError> {
    let (width, height, scale) = validate_surface_limits(surface, max_texture_dimension_2d)?;
    let bg = sanitize_color(surface.background).expect("validated background");
    let clear_color = [
        f64::from(bg[0] * bg[3]),
        f64::from(bg[1] * bg[3]),
        f64::from(bg[2] * bg[3]),
        f64::from(bg[3]),
    ];

    let mut pass = PassBuffer::default();
    let full_scissor = [0u32, 0u32, width, height];
    let mut matrix = Matrix::ID;
    let mut clip_stack: Vec<ClipEntry> = Vec::new();
    let mut layer_clip_floors: Vec<usize> = Vec::new();

    for item in &list.items {
        match item {
            Item::SetTransform(m) => {
                matrix = *m;
            }
            Item::Backdrop { .. } => {}
            Item::PushLayer { .. } | Item::PushEffect { .. } => {
                layer_clip_floors.push(clip_stack.len());
            }
            Item::PopLayer => {
                layer_clip_floors.pop();
            }
            Item::PushClip { rect, radii } => {
                let parent_scissor = clip_stack.last().map_or(full_scissor, |c| c.scissor);
                let parent_shapes = clip_stack
                    .last()
                    .map(|c| c.shapes.as_slice())
                    .unwrap_or(&[]);
                let next = push_clip(parent_scissor, parent_shapes, *rect, *radii, scale, matrix);
                clip_stack.push(next);
            }
            Item::PopClip => {
                let floor = layer_clip_floors.last().copied().unwrap_or(0);
                if clip_stack.len() > floor {
                    clip_stack.pop();
                }
            }
            Item::Fill { rect, radii, color } => {
                encode_fill(
                    &mut pass,
                    &mut clip_stack,
                    full_scissor,
                    matrix,
                    scale,
                    *rect,
                    *radii,
                    *color,
                    max_primitives,
                    max_clips,
                );
            }
            Item::ConicGradient {
                rect,
                radii,
                angle_deg,
                stops,
            }
            | Item::LinearGradient {
                rect,
                radii,
                angle_deg,
                stops,
            } => {
                encode_gradient(
                    &mut pass,
                    &mut clip_stack,
                    full_scissor,
                    matrix,
                    scale,
                    *rect,
                    *radii,
                    *angle_deg,
                    matches!(item, Item::ConicGradient { .. }),
                    stops,
                    max_primitives,
                    max_stops,
                    max_clips,
                );
            }
            Item::Border {
                rect,
                radii,
                widths,
                colors,
            } => {
                encode_border(
                    &mut pass,
                    &mut clip_stack,
                    full_scissor,
                    matrix,
                    scale,
                    *rect,
                    *radii,
                    *widths,
                    *colors,
                    max_primitives,
                    max_clips,
                );
            }
            Item::Shadow {
                rect,
                radii,
                blur,
                color,
                inset,
                clip,
                clip_radii,
            } => {
                encode_shadow(
                    &mut pass,
                    &mut clip_stack,
                    full_scissor,
                    matrix,
                    scale,
                    *rect,
                    *radii,
                    *blur,
                    *color,
                    *inset,
                    *clip,
                    *clip_radii,
                    max_primitives,
                    max_clips,
                );
            }
            Item::Glyphs { .. }
            | Item::Decoration { .. }
            | Item::Graphic(_)
            | Item::Text { .. } => {}
        }
    }

    Ok(PreparedScene {
        width,
        height,
        clear_color,
        pass,
    })
}

#[allow(clippy::too_many_arguments)]
fn encode_fill(
    pass: &mut PassBuffer,
    clip_stack: &mut [ClipEntry],
    full_scissor: [u32; 4],
    matrix: Matrix,
    scale: f32,
    rect: Rect,
    radii: Radii,
    color: Rgba,
    max_primitives: usize,
    max_clips: usize,
) {
    if pass.primitives.len() >= max_primitives {
        return;
    }
    let Some(color) = sanitize_color(color) else {
        return;
    };
    if color[3] <= 0.0 {
        return;
    }
    let Some((scaled_rect, scaled_radii)) = sanitize_shape(rect, radii, scale) else {
        return;
    };
    let Some((m, inv0, inv1, is_id)) = device_inverse(matrix, scale) else {
        return;
    };
    let scissor = clip_stack.last().map_or(full_scissor, |c| c.scissor);
    let Some(quad) = compute_quad(bounds_pad(scaled_rect, 1.0), m, is_id, scissor) else {
        return;
    };
    let Some((clip_offset, clip_count)) =
        materialize_clips(clip_stack.last_mut(), &mut pass.clips, max_clips)
    else {
        return;
    };
    let flags = if is_id { FLAG_IDENTITY } else { 0 };
    pass.primitives.push(PrimitiveGpu {
        meta0: [KIND_FILL, flags, clip_offset, clip_count],
        meta1: [0, 0, 0, 0],
        quad,
        rect: scaled_rect,
        radii: scaled_radii,
        aux_rect: [0.0; 4],
        aux_radii: [0.0; 4],
        extra: [0.0; 4],
        inv0,
        inv1,
        color0: color,
        color1: [0.0; 4],
        color2: [0.0; 4],
        color3: [0.0; 4],
    });
}

#[allow(clippy::too_many_arguments)]
fn encode_gradient(
    pass: &mut PassBuffer,
    clip_stack: &mut [ClipEntry],
    full_scissor: [u32; 4],
    matrix: Matrix,
    scale: f32,
    rect: Rect,
    radii: Radii,
    angle_deg: f32,
    conic: bool,
    stops: &[GradientStop],
    max_primitives: usize,
    max_stops: usize,
    max_clips: usize,
) {
    if pass.primitives.len() >= max_primitives || stops.is_empty() || !angle_deg.is_finite() {
        return;
    }
    let Some((scaled_rect, scaled_radii)) = sanitize_shape(rect, radii, scale) else {
        return;
    };
    let Some((m, inv0, inv1, is_id)) = device_inverse(matrix, scale) else {
        return;
    };
    let scissor = clip_stack.last().map_or(full_scissor, |c| c.scissor);
    let Some(quad) = compute_quad(bounds_pad(scaled_rect, 1.0), m, is_id, scissor) else {
        return;
    };
    let rad = angle_deg.to_radians();
    let (dx, dy) = (rad.sin(), -rad.cos());
    let len = (scaled_rect[2] * rad.sin()).abs() + (scaled_rect[3] * rad.cos()).abs();
    let cx = scaled_rect[0] + scaled_rect[2] * 0.5;
    let cy = scaled_rect[1] + scaled_rect[3] * 0.5;
    if !dx.is_finite() || !dy.is_finite() || !len.is_finite() || !cx.is_finite() || !cy.is_finite()
    {
        return;
    }
    let Some((stop_offset, stop_count)) = encode_gradient_stops(stops, &mut pass.stops, max_stops)
    else {
        return;
    };
    let Some((clip_offset, clip_count)) =
        materialize_clips(clip_stack.last_mut(), &mut pass.clips, max_clips)
    else {
        return;
    };
    let flags = if is_id { FLAG_IDENTITY } else { 0 };
    pass.primitives.push(PrimitiveGpu {
        meta0: [KIND_LINEAR_GRADIENT, flags, clip_offset, clip_count],
        meta1: [stop_offset, stop_count, 0, 0],
        quad,
        rect: scaled_rect,
        radii: scaled_radii,
        aux_rect: [cx, cy, dx, dy],
        aux_radii: [len, if conic { 1. } else { 0. }, angle_deg / 360., 0.0],
        extra: [0.0; 4],
        inv0,
        inv1,
        color0: [0.0; 4],
        color1: [0.0; 4],
        color2: [0.0; 4],
        color3: [0.0; 4],
    });
}

#[allow(clippy::too_many_arguments)]
fn encode_border(
    pass: &mut PassBuffer,
    clip_stack: &mut [ClipEntry],
    full_scissor: [u32; 4],
    matrix: Matrix,
    scale: f32,
    rect: Rect,
    radii: Radii,
    widths: [f32; 4],
    colors: [Rgba; 4],
    max_primitives: usize,
    max_clips: usize,
) {
    if pass.primitives.len() >= max_primitives {
        return;
    }
    if !widths.iter().all(|v| v.is_finite()) {
        return;
    }
    let clean_widths = widths.map(|v| v.max(0.0));
    if clean_widths.iter().all(|w| *w <= 0.0) {
        return;
    }
    let Some(c0) = sanitize_color(colors[0]) else {
        return;
    };
    let Some(c1) = sanitize_color(colors[1]) else {
        return;
    };
    let Some(c2) = sanitize_color(colors[2]) else {
        return;
    };
    let Some(c3) = sanitize_color(colors[3]) else {
        return;
    };
    if [c0, c1, c2, c3].iter().all(|c| c[3] <= 0.0) {
        return;
    }
    let Some((outer_rect, outer_radii)) = sanitize_shape(rect, radii, scale) else {
        return;
    };
    let scaled_widths = clean_widths.map(|v| v * scale);
    if !scaled_widths.iter().all(|v| v.is_finite()) {
        return;
    }
    let Some((m, inv0, inv1, is_id)) = device_inverse(matrix, scale) else {
        return;
    };
    let scissor = clip_stack.last().map_or(full_scissor, |c| c.scissor);
    let Some(quad) = compute_quad(bounds_pad(outer_rect, 1.0), m, is_id, scissor) else {
        return;
    };
    let clean_radii = Radii(radii.0.map(|v| v.max(0.0)));
    let inner_rect = [
        outer_rect[0] + scaled_widths[3],
        outer_rect[1] + scaled_widths[0],
        outer_rect[2] - scaled_widths[1] - scaled_widths[3],
        outer_rect[3] - scaled_widths[0] - scaled_widths[2],
    ];
    let inner_radii = clean_radii
        .shrink(
            clean_widths[0],
            clean_widths[1],
            clean_widths[2],
            clean_widths[3],
        )
        .0
        .map(|v| v * scale);
    if !inner_rect.iter().all(|v| v.is_finite()) || !inner_radii.iter().all(|v| v.is_finite()) {
        return;
    }
    let Some((clip_offset, clip_count)) =
        materialize_clips(clip_stack.last_mut(), &mut pass.clips, max_clips)
    else {
        return;
    };
    let uniform = c0 == c1 && c0 == c2 && c0 == c3;
    let mut flags = if is_id { FLAG_IDENTITY } else { 0 };
    if uniform {
        flags |= FLAG_BORDER_UNIFORM;
    }
    pass.push_ring(
        PrimitiveGpu {
            meta0: [KIND_BORDER, flags, clip_offset, clip_count],
            meta1: [0, 0, 0, 0],
            quad,
            rect: outer_rect,
            radii: outer_radii,
            aux_rect: inner_rect,
            aux_radii: inner_radii,
            extra: scaled_widths,
            inv0,
            inv1,
            color0: c0,
            color1: c1,
            color2: c2,
            color3: c3,
        },
        cover::solid_area(inner_rect, inner_radii, m),
        max_primitives,
    );
}

#[allow(clippy::too_many_arguments)]
fn encode_shadow(
    pass: &mut PassBuffer,
    clip_stack: &mut [ClipEntry],
    full_scissor: [u32; 4],
    matrix: Matrix,
    scale: f32,
    rect: Rect,
    radii: Radii,
    blur: f32,
    color: Rgba,
    inset: bool,
    clip: Rect,
    clip_radii: Radii,
    max_primitives: usize,
    max_clips: usize,
) {
    if pass.primitives.len() >= max_primitives || !blur.is_finite() {
        return;
    }
    let Some(color) = sanitize_color(color) else {
        return;
    };
    if color[3] <= 0.0 {
        return;
    }
    let Some((shape_rect, shape_radii)) = sanitize_shape_allow_empty(rect, radii, scale) else {
        return;
    };
    let Some((clip_rect, clip_radii_scaled)) = sanitize_shape_allow_empty(clip, clip_radii, scale)
    else {
        return;
    };
    if inset {
        if clip_rect[2] <= 0.0 || clip_rect[3] <= 0.0 {
            return;
        }
    } else if shape_rect[2] <= 0.0 || shape_rect[3] <= 0.0 {
        return;
    }
    let sigma = (blur * scale * 0.5).clamp(0.0, 1.0e15);
    let Some((m, inv0, inv1, is_id)) = device_inverse(matrix, scale) else {
        return;
    };
    let scissor = clip_stack.last().map_or(full_scissor, |c| c.scissor);
    let local_bounds = if inset {
        bounds_pad(clip_rect, 1.0)
    } else {
        bounds_pad(shape_rect, 3.0 * sigma + 1.0)
    };
    let Some(quad) = compute_quad(local_bounds, m, is_id, scissor) else {
        return;
    };
    let Some((clip_offset, clip_count)) =
        materialize_clips(clip_stack.last_mut(), &mut pass.clips, max_clips)
    else {
        return;
    };
    let mut flags = if is_id { FLAG_IDENTITY } else { 0 };
    if inset {
        flags |= FLAG_SHADOW_INSET;
    }
    let hole = (!inset).then(|| cover::solid_area(clip_rect, clip_radii_scaled, m));
    pass.push_ring(
        PrimitiveGpu {
            meta0: [KIND_SHADOW, flags, clip_offset, clip_count],
            meta1: [0, 0, 0, 0],
            quad,
            rect: shape_rect,
            radii: shape_radii,
            aux_rect: clip_rect,
            aux_radii: clip_radii_scaled,
            extra: [sigma, 0.0, 0.0, 0.0],
            inv0,
            inv1,
            color0: color,
            color1: [0.0; 4],
            color2: [0.0; 4],
            color3: [0.0; 4],
        },
        hole.flatten(),
        max_primitives,
    );
}

#[allow(clippy::too_many_arguments)]
fn encode_atlas_quad(
    kind: u32,
    pass: &mut PassBuffer,
    clip_stack: &mut [ClipEntry],
    full_scissor: [u32; 4],
    x0: f32,
    y0: f32,
    entry: AtlasEntry,
    color: [f32; 4],
    max_primitives: usize,
    max_clips: usize,
) {
    if pass.primitives.len() >= max_primitives {
        return;
    }
    let w = entry.width as f32;
    let h = entry.height as f32;
    let scissor = clip_stack.last().map_or(full_scissor, |c| c.scissor);
    let Some(quad) = compute_quad((x0, y0, x0 + w, y0 + h), Matrix::ID, true, scissor) else {
        return;
    };
    let Some((clip_offset, clip_count)) =
        materialize_clips(clip_stack.last_mut(), &mut pass.clips, max_clips)
    else {
        return;
    };
    pass.primitives.push(PrimitiveGpu {
        meta0: [kind, FLAG_IDENTITY, clip_offset, clip_count],
        meta1: [0, 0, 0, 0],
        quad,
        rect: [x0, y0, w, h],
        radii: [0.0; 4],
        aux_rect: [entry.x as f32, entry.y as f32, 0.0, 0.0],
        aux_radii: [0.0; 4],
        extra: [0.0; 4],
        inv0: [1.0, 0.0, 0.0, 0.0],
        inv1: [0.0, 1.0, 0.0, 0.0],
        color0: color,
        color1: [0.0; 4],
        color2: [0.0; 4],
        color3: [0.0; 4],
    });
}

fn picture_planes(pixels: &[[u8; 4]], width: usize, height: usize) -> Vec<u8> {
    let mut planes = vec![0; width * height * 4];
    for (i, pixel) in pixels.iter().enumerate() {
        let (x, y) = (i % width, i / width);
        for (n, value) in pixel.iter().enumerate() {
            let (left, top) = (n % 2 * width, n / 2 * height);
            planes[(top + y) * width * 2 + left + x] = *value;
        }
    }
    planes
}

fn find_matching_pop_layer(items: &[Item], start: usize) -> Option<usize> {
    let mut depth = 1usize;
    for (idx, item) in items.iter().enumerate().skip(start) {
        match item {
            Item::PushLayer { .. } | Item::PushEffect { .. } => depth += 1,
            Item::PopLayer => {
                depth -= 1;
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}

fn line_cap_code(cap: LineCap) -> u8 {
    match cap {
        LineCap::Butt => 0,
        LineCap::Round => 1,
        LineCap::Square => 2,
    }
}

fn line_join_code(join: LineJoin) -> u8 {
    match join {
        LineJoin::Miter => 0,
        LineJoin::Round => 1,
        LineJoin::Bevel => 2,
    }
}

fn push_clip(
    parent_scissor: [u32; 4],
    parent_shapes: &[ClipShapeGpu],
    rect: Rect,
    radii: Radii,
    scale: f32,
    matrix: Matrix,
) -> ClipEntry {
    let empty = ClipEntry {
        scissor: [0, 0, 0, 0],
        shapes: Vec::new(),
        encoded: Some((0, 0)),
    };
    if parent_scissor[2] <= parent_scissor[0] || parent_scissor[3] <= parent_scissor[1] {
        return empty;
    }
    let Some((scaled_rect, scaled_radii)) = sanitize_shape(rect, radii, scale) else {
        return empty;
    };
    let Some((m, mut inv0, inv1, is_id)) = device_inverse(matrix, scale) else {
        return empty;
    };
    let bounds = if is_id {
        (
            scaled_rect[0],
            scaled_rect[1],
            scaled_rect[0] + scaled_rect[2],
            scaled_rect[1] + scaled_rect[3],
        )
    } else {
        let r = m.bounds(Rect {
            x: scaled_rect[0],
            y: scaled_rect[1],
            width: scaled_rect[2],
            height: scaled_rect[3],
        });
        if ![r.x, r.y, r.width, r.height].iter().all(|v| v.is_finite()) {
            return empty;
        }
        (r.x, r.y, r.x + r.width, r.y + r.height)
    };
    let x0 = (bounds.0.floor().max(0.0) as u32).max(parent_scissor[0]);
    let y0 = (bounds.1.floor().max(0.0) as u32).max(parent_scissor[1]);
    let x1 = (bounds.2.ceil().max(0.0) as u32).min(parent_scissor[2]);
    let y1 = (bounds.3.ceil().max(0.0) as u32).min(parent_scissor[3]);
    if x1 <= x0 || y1 <= y0 {
        return empty;
    }
    let mut shapes = parent_shapes.to_vec();
    let aligned_rect = is_id
        && scaled_radii.iter().all(|r| *r <= 0.0)
        && scaled_rect.iter().all(|v| (*v - v.round()).abs() < 1e-4);
    if !aligned_rect && shapes.len() < MAX_CLIP_DEPTH {
        inv0[3] = if is_id { 1.0 } else { 0.0 };
        shapes.push(ClipShapeGpu {
            rect: scaled_rect,
            radii: scaled_radii,
            inv0,
            inv1,
        });
    }
    let encoded = if shapes.is_empty() {
        Some((0, 0))
    } else {
        None
    };
    ClipEntry {
        scissor: [x0, y0, x1, y1],
        shapes,
        encoded,
    }
}

fn materialize_clips(
    active: Option<&mut ClipEntry>,
    clips: &mut Vec<ClipShapeGpu>,
    max_clips: usize,
) -> Option<(u32, u32)> {
    let Some(entry) = active else {
        return Some((0, 0));
    };
    if let Some(encoded) = entry.encoded {
        return Some(encoded);
    }
    if clips.len().saturating_add(entry.shapes.len()) > max_clips {
        return None;
    }
    let offset = clips.len() as u32;
    let count = entry.shapes.len() as u32;
    clips.extend_from_slice(&entry.shapes);
    entry.encoded = Some((offset, count));
    Some((offset, count))
}

fn encode_gradient_stops(
    stops: &[GradientStop],
    out: &mut Vec<GradientStopGpu>,
    max_stops: usize,
) -> Option<(u32, u32)> {
    if stops.is_empty() {
        return None;
    }
    let count = stops.len().min(MAX_GRADIENT_STOPS_PER_ITEM);
    if out.len().saturating_add(count) > max_stops {
        return None;
    }
    let mut encoded = Vec::with_capacity(count);
    for stop in &stops[..count] {
        if !stop.at.is_finite() {
            return None;
        }
        let color = sanitize_color(stop.color)?;
        let a = color[3];
        encoded.push(GradientStopGpu {
            premul_color: [color[0] * a, color[1] * a, color[2] * a, a],
            meta: [stop.at, 0.0, 0.0, 0.0],
        });
    }
    let offset = out.len() as u32;
    out.extend(encoded);
    Some((offset, count as u32))
}

fn sanitize_color(c: Rgba) -> Option<[f32; 4]> {
    if ![c.r, c.g, c.b, c.a].iter().all(|v| v.is_finite()) {
        return None;
    }
    Some([
        c.r.clamp(0.0, 1.0),
        c.g.clamp(0.0, 1.0),
        c.b.clamp(0.0, 1.0),
        c.a.clamp(0.0, 1.0),
    ])
}

fn sanitize_shape_allow_empty(
    rect: Rect,
    radii: Radii,
    scale: f32,
) -> Option<([f32; 4], [f32; 4])> {
    if ![rect.x, rect.y, rect.width, rect.height]
        .iter()
        .all(|v| v.is_finite())
        || !radii.0.iter().all(|v| v.is_finite())
    {
        return None;
    }
    let scaled_rect = [
        rect.x * scale,
        rect.y * scale,
        rect.width * scale,
        rect.height * scale,
    ];
    let scaled_radii = radii.0.map(|v| v.max(0.0) * scale);
    if !scaled_rect.iter().all(|v| v.is_finite())
        || !scaled_radii.iter().all(|v| v.is_finite())
        || !(scaled_rect[0] + scaled_rect[2]).is_finite()
        || !(scaled_rect[1] + scaled_rect[3]).is_finite()
    {
        return None;
    }
    Some((scaled_rect, scaled_radii))
}

fn sanitize_shape(rect: Rect, radii: Radii, scale: f32) -> Option<([f32; 4], [f32; 4])> {
    let (scaled_rect, scaled_radii) = sanitize_shape_allow_empty(rect, radii, scale)?;
    if scaled_rect[2] <= 0.0 || scaled_rect[3] <= 0.0 {
        return None;
    }
    Some((scaled_rect, scaled_radii))
}

fn device_inverse(matrix: Matrix, scale: f32) -> Option<(Matrix, [f32; 4], [f32; 4], bool)> {
    let m = matrix.device(scale);
    if m == Matrix::ID {
        return Some((m, [1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], true));
    }
    let inv = m.inverse()?;
    let arr = inv.0.map(|v| v as f32);
    if !arr.iter().all(|v| v.is_finite()) {
        return None;
    }
    Some((
        m,
        [arr[0], arr[2], arr[4], 0.0],
        [arr[1], arr[3], arr[5], 0.0],
        false,
    ))
}

fn bounds_pad(rect: [f32; 4], pad: f32) -> (f32, f32, f32, f32) {
    (
        rect[0] - pad,
        rect[1] - pad,
        rect[0] + rect[2] + pad,
        rect[1] + rect[3] + pad,
    )
}

fn compute_quad(
    local: (f32, f32, f32, f32),
    m: Matrix,
    is_id: bool,
    scissor: [u32; 4],
) -> Option<[f32; 4]> {
    if scissor[2] <= scissor[0] || scissor[3] <= scissor[1] {
        return None;
    }
    let (sx0, sy0, sx1, sy1) = if is_id {
        local
    } else {
        let w = local.2 - local.0;
        let h = local.3 - local.1;
        if !w.is_finite() || !h.is_finite() {
            return None;
        }
        let r = m.bounds(Rect {
            x: local.0,
            y: local.1,
            width: w,
            height: h,
        });
        (
            r.x - 1.0,
            r.y - 1.0,
            r.x + r.width + 1.0,
            r.y + r.height + 1.0,
        )
    };
    if sx0.is_nan() || sy0.is_nan() || sx1.is_nan() || sy1.is_nan() {
        return None;
    }
    let qx0 = if sx0.is_finite() {
        sx0.floor().max(scissor[0] as f32)
    } else if sx0.is_sign_negative() {
        scissor[0] as f32
    } else {
        return None;
    };
    let qy0 = if sy0.is_finite() {
        sy0.floor().max(scissor[1] as f32)
    } else if sy0.is_sign_negative() {
        scissor[1] as f32
    } else {
        return None;
    };
    let qx1 = if sx1.is_finite() {
        sx1.ceil().min(scissor[2] as f32)
    } else if sx1.is_sign_positive() {
        scissor[2] as f32
    } else {
        return None;
    };
    let qy1 = if sy1.is_finite() {
        sy1.ceil().min(scissor[3] as f32)
    } else if sy1.is_sign_positive() {
        scissor[3] as f32
    } else {
        return None;
    };
    if qx1 <= qx0 || qy1 <= qy0 {
        return None;
    }
    Some([qx0, qy0, qx1, qy1])
}

fn align_bytes_per_row(width: u32) -> Result<u32, GpuError> {
    let raw = width
        .checked_mul(4)
        .ok_or(GpuError::InvalidSurface("row byte width overflow"))?;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let rem = raw % align;
    if rem == 0 {
        Ok(raw)
    } else {
        raw.checked_add(align - rem)
            .ok_or(GpuError::InvalidSurface("aligned row byte width overflow"))
    }
}

fn create_buffer(device: &wgpu::Device, (label, usage): BufferKind, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn uniform_binding(buffer: &wgpu::Buffer, size: usize) -> wgpu::BindingResource<'_> {
    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
        buffer,
        offset: 0,
        size: std::num::NonZeroU64::new(size as u64),
    })
}

fn quantize_256(v: f64) -> Option<(f32, u8)> {
    let q = (v * 256.0).round();
    if !q.is_finite() {
        return None;
    }
    let base = (q / 256.0).floor();
    let step = (q - base * 256.0).clamp(0.0, 255.0) as u8;
    Some((base as f32, step))
}

fn zero_gpu_buffer(queue: &wgpu::Queue, buffer: &wgpu::Buffer, len: u64) {
    let aligned = (len.saturating_add(3) & !3).min(buffer.size());
    if aligned == 0 {
        return;
    }
    let zeros = [0u8; 16_384];
    let mut offset = 0u64;
    while offset < aligned {
        let chunk = (aligned - offset).min(zeros.len() as u64) as usize;
        queue.write_buffer(buffer, offset, &zeros[..chunk]);
        offset += chunk as u64;
    }
}

fn record_device_lost(
    sink: &Mutex<Option<GpuError>>,
    reason: wgpu::DeviceLostReason,
    message: String,
) {
    if matches!(reason, wgpu::DeviceLostReason::Destroyed) {
        return;
    }
    let mut guard = sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if guard.is_none() {
        *guard = Some(GpuError::Internal(format!("GPU device lost: {message}")));
    }
}

fn ensure_buffer(
    device: &wgpu::Device,
    buffer: &mut wgpu::Buffer,
    capacity: &mut u64,
    needed: u64,
    kind: BufferKind,
) -> Result<bool, GpuError> {
    if needed <= *capacity {
        return Ok(false);
    }
    let limits = device.limits();
    let max_size = limits
        .max_storage_buffer_binding_size
        .min(limits.max_buffer_size);
    if needed > max_size {
        return Err(GpuError::OutOfMemory(
            "storage buffer exceeds device limit".into(),
        ));
    }
    let next = needed.next_power_of_two().min(max_size);
    let validation_guard = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let oom_guard = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let internal_guard = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let replacement = create_buffer(device, kind, next);
    if let Err(err) = pop_error_scopes(internal_guard, oom_guard, validation_guard) {
        replacement.destroy();
        return Err(err);
    }
    let old = std::mem::replace(buffer, replacement);
    old.destroy();
    *capacity = next;
    Ok(true)
}

fn needs_pass_flush(
    pass: &PassBuffer,
    clip_stack: &[ClipEntry],
    max_primitives: usize,
    max_stops: usize,
    max_clips: usize,
    extra_stops: usize,
) -> bool {
    if pass.primitives.is_empty() {
        return false;
    }
    let extra_clips = clip_stack.last().map_or(0, |entry| {
        if entry.encoded.is_some() {
            0
        } else {
            entry.shapes.len()
        }
    });
    pass.primitives.len() >= max_primitives
        || pass.stops.len().saturating_add(extra_stops) > max_stops
        || pass.clips.len().saturating_add(extra_clips) > max_clips
}

pub(crate) fn pop_error_scopes(
    internal: wgpu::ErrorScopeGuard,
    oom: wgpu::ErrorScopeGuard,
    validation: wgpu::ErrorScopeGuard,
) -> Result<(), GpuError> {
    let internal_err = block_on(internal.pop());
    let oom_err = block_on(oom.pop());
    let validation_err = block_on(validation.pop());
    if let Some(err) = validation_err {
        return Err(GpuError::Validation(err.to_string()));
    }
    if let Some(err) = oom_err {
        return Err(GpuError::OutOfMemory(err.to_string()));
    }
    if let Some(err) = internal_err {
        return Err(GpuError::Internal(err.to_string()));
    }
    Ok(())
}

pub(crate) fn platform_backends() -> wgpu::Backends {
    #[cfg(target_os = "linux")]
    {
        wgpu::Backends::VULKAN
    }
    #[cfg(target_os = "windows")]
    {
        wgpu::Backends::VULKAN | wgpu::Backends::DX12
    }
    #[cfg(target_os = "macos")]
    {
        wgpu::Backends::METAL
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        wgpu::Backends::empty()
    }
}

fn write_u32s(out: &mut Vec<u8>, values: &[u32]) {
    for &v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

fn write_f32s(out: &mut Vec<u8>, values: &[f32]) {
    for &v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

struct ThreadWaker(Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(out) => return out,
            Poll::Pending => std::thread::park(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uncaptured_device_error_is_captured_without_panicking() {
        let renderer = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU");
        assert!(renderer.take_uncaptured_error().is_ok());

        let _invalid = renderer.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("lattice-invalid-zero-texture"),
            size: wgpu::Extent3d {
                width: 0,
                height: 0,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });

        let captured = renderer.take_uncaptured_error();
        assert!(
            matches!(captured, Err(GpuError::Validation(_))),
            "expected captured validation error, got {captured:?}"
        );
        assert!(renderer.take_uncaptured_error().is_ok());
    }

    #[test]
    fn needs_pass_flush_triggers_on_primitive_stop_and_clip_limits() {
        let mut pass = PassBuffer::default();
        let clip_shape = ClipShapeGpu {
            rect: [0.0, 0.0, 10.0, 10.0],
            radii: [2.0; 4],
            inv0: [1.0, 0.0, 0.0, 0.0],
            inv1: [0.0, 1.0, 0.0, 0.0],
        };
        let mut clip_stack = vec![ClipEntry {
            scissor: [0, 0, 10, 10],
            shapes: vec![clip_shape, clip_shape],
            encoded: None,
        }];

        assert!(!needs_pass_flush(&pass, &clip_stack, 1, 1, 1, 2));

        pass.primitives.push(PrimitiveGpu {
            meta0: [KIND_FILL, FLAG_IDENTITY, 0, 0],
            meta1: [0; 4],
            quad: [0.0, 0.0, 10.0, 10.0],
            rect: [0.0, 0.0, 10.0, 10.0],
            radii: [0.0; 4],
            aux_rect: [0.0; 4],
            aux_radii: [0.0; 4],
            extra: [0.0; 4],
            inv0: [1.0, 0.0, 0.0, 0.0],
            inv1: [0.0, 1.0, 0.0, 0.0],
            color0: [1.0; 4],
            color1: [0.0; 4],
            color2: [0.0; 4],
            color3: [0.0; 4],
        });
        assert!(needs_pass_flush(&pass, &clip_stack, 1, 10, 10, 0));
        assert!(!needs_pass_flush(&pass, &clip_stack, 4, 10, 10, 0));

        pass.stops.push(GradientStopGpu {
            premul_color: [1.0; 4],
            meta: [0.0; 4],
        });
        assert!(needs_pass_flush(&pass, &clip_stack, 4, 2, 10, 2));
        assert!(!needs_pass_flush(&pass, &clip_stack, 4, 3, 10, 2));

        pass.clips.push(clip_shape);
        assert!(needs_pass_flush(&pass, &clip_stack, 4, 10, 2, 0));
        clip_stack[0].encoded = Some((0, 2));
        assert!(!needs_pass_flush(&pass, &clip_stack, 4, 10, 2, 0));
    }

    #[test]
    fn gpu_frame_pixel_out_of_bounds_returns_transparent_zero() {
        let frame = GpuFrame {
            width: 2,
            height: 2,
            format: GpuFormat::Bgra8Unorm,
            bytes: vec![255; 16],
        };
        assert_eq!(frame.pixel(2, 0), [0, 0, 0, 0]);
        assert_eq!(frame.pixel(0, 2), [0, 0, 0, 0]);
        assert_eq!(frame.pixel(usize::MAX, 0), [0, 0, 0, 0]);
        assert_eq!(frame.pixel(1, 1), [255, 255, 255, 255]);
    }

    #[test]
    fn device_lost_callback_records_non_destroyed_loss_without_panicking() {
        let sink = Mutex::new(None);
        record_device_lost(&sink, wgpu::DeviceLostReason::Destroyed, "shutdown".into());
        assert!(sink.lock().unwrap().is_none());

        record_device_lost(&sink, wgpu::DeviceLostReason::Unknown, "gpu reset".into());
        let recorded = sink.lock().unwrap().take();
        assert!(
            matches!(recorded, Some(GpuError::Internal(ref msg)) if msg.contains("gpu reset")),
            "expected device lost error, got {recorded:?}"
        );

        let renderer = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU");
        record_device_lost(
            &renderer.uncaptured_error,
            wgpu::DeviceLostReason::Unknown,
            "gpu reset".into(),
        );
        assert!(matches!(
            renderer.take_uncaptured_error(),
            Err(GpuError::Internal(ref msg)) if msg.contains("gpu reset")
        ));
        assert!(renderer.take_uncaptured_error().is_ok());
    }

    #[test]
    fn partial_storage_buffer_growth_failure_invalidates_cached_bind_group() {
        let mut renderer = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU");
        let dl = DisplayList {
            items: vec![Item::Fill {
                rect: Rect {
                    x: 2.0,
                    y: 2.0,
                    width: 12.0,
                    height: 12.0,
                },
                radii: Radii::default(),
                color: Rgba::new(0.2, 0.6, 0.3, 1.0),
            }],
            ..Default::default()
        };
        let surface = SurfaceInfo::new(24, 24, 1.0, Rgba::WHITE);
        renderer
            .render_offscreen(&dl, surface)
            .expect("initial render");
        let rebuilds_before = renderer.sdf_bind_group_rebuilds();
        let orig_prim_cap = renderer.primitive_cap;
        let limits = renderer.device().limits();
        let max_size = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);

        let err = renderer.ensure_pass_buffers(
            orig_prim_cap.saturating_add(1),
            max_size.saturating_add(1),
            0,
        );
        assert!(matches!(err, Err(GpuError::OutOfMemory(_))));
        assert!(renderer.primitive_cap > orig_prim_cap);
        assert!(renderer.sdf_bind_group.is_none());

        let frame = renderer
            .render_offscreen(&dl, surface)
            .expect("renderer must rebuild bind group after partial growth failure");
        assert_eq!(renderer.sdf_bind_group_rebuilds(), rebuilds_before + 1);
        assert!(frame.pixel(6, 6)[1] > 120);
    }

    #[test]
    fn storage_buffer_limit_failure_preserves_existing_buffer_and_capacity() {
        let mut renderer = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU");
        let limits = renderer.device().limits();
        let max_size = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        let original_cap = renderer.primitive_cap;
        let err = ensure_buffer(
            &renderer.device,
            &mut renderer.primitive_buffer,
            &mut renderer.primitive_cap,
            max_size.saturating_add(1),
            PRIMITIVES,
        );
        assert!(matches!(err, Err(GpuError::OutOfMemory(_))));
        assert_eq!(renderer.primitive_cap, original_cap);

        let dl = DisplayList {
            items: vec![Item::Fill {
                rect: Rect {
                    x: 2.0,
                    y: 2.0,
                    width: 12.0,
                    height: 12.0,
                },
                radii: Radii::default(),
                color: Rgba::new(0.2, 0.6, 0.3, 1.0),
            }],
            ..Default::default()
        };
        let frame = renderer
            .render_offscreen(&dl, SurfaceInfo::new(24, 24, 1.0, Rgba::WHITE))
            .expect("renderer must keep working after rejected buffer growth");
        assert!(frame.pixel(6, 6)[1] > 120);
    }

    #[test]
    fn blit_layer_clamps_oversized_effect_stops_and_blur_weights() {
        let mut renderer = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU");
        let stops: Vec<[f32; 2]> = (0..320)
            .map(|i| [i as f32 / 319.0, (i % 2) as f32])
            .collect();
        let effect = crate::paint::Effect {
            brightness: 1.0,
            u: [1.0 / 32.0, 0.0, 0.0],
            v: [0.0, 1.0 / 32.0, 0.0],
            axis: [1.0, 0.0],
            stops,
        };
        let dl = DisplayList {
            items: vec![
                Item::PushEffect {
                    opacity: 0.9,
                    effect: Box::new(effect.clone()),
                },
                Item::Fill {
                    rect: Rect {
                        x: 2.0,
                        y: 2.0,
                        width: 24.0,
                        height: 24.0,
                    },
                    radii: Radii::default(),
                    color: Rgba::new(0.8, 0.2, 0.2, 1.0),
                },
                Item::PopLayer,
                Item::Backdrop {
                    rect: Rect {
                        x: 4.0,
                        y: 4.0,
                        width: 20.0,
                        height: 20.0,
                    },
                    radii: Radii([4.0; 4]),
                    sigma: 250.0,
                    own_layer: false,
                },
            ],
            ..Default::default()
        };
        renderer
            .render_offscreen(&dl, SurfaceInfo::new(32, 32, 1.0, Rgba::WHITE))
            .expect("clamped blit uniform must succeed without validation error");

        let src = renderer
            .layer_pool
            .acquire(
                &renderer.device,
                renderer.format.texture_format(),
                16,
                16,
                false,
            )
            .expect("source layer");
        let dst = renderer
            .layer_pool
            .acquire(
                &renderer.device,
                renderer.format.texture_format(),
                16,
                16,
                false,
            )
            .expect("destination layer");

        let params = |renderer: &GpuRenderer| {
            let Some(Draw::Blit { params, .. }) = renderer.steps.last().map(|s| &s.draw) else {
                panic!("a blit is recorded");
            };
            renderer.blit_scratch[*params as usize..].to_vec()
        };
        renderer.record_blit(
            &src.view,
            (0, 0),
            (16, 16),
            Blit::Layer(0.9, Some(&effect)),
            &dst.view,
            (16, 16),
            (0, 0),
            (16, 16),
        );
        let first = params(&renderer);
        let most = BLIT_BYTES.next_multiple_of(renderer.uniform_step);
        assert!(first.len() <= most);
        let stop_count = f32::from_le_bytes(first[40..44].try_into().unwrap());
        assert_eq!(stop_count, MAX_EFFECT_STOPS as f32);

        let oversized_weights = vec![0.01f32; MAX_BLUR_WEIGHTS + 20];
        let clip_shape = ClipShapeGpu {
            rect: [0.0, 0.0, 16.0, 16.0],
            radii: [0.0; 4],
            inv0: [1.0, 0.0, 0.0, 0.0],
            inv1: [0.0, 1.0, 0.0, 0.0],
        };
        let oversized_clips = vec![clip_shape; MAX_CLIP_DEPTH + 10];
        renderer.record_blit(
            &src.view,
            (0, 0),
            (16, 16),
            Blit::Vertical(&oversized_clips, &oversized_weights),
            &dst.view,
            (16, 16),
            (0, 0),
            (16, 16),
        );
        let second = params(&renderer);
        assert!(second.len() <= most);
        let weight_count = f32::from_le_bytes(second[56..60].try_into().unwrap());
        let clip_count = f32::from_le_bytes(second[60..64].try_into().unwrap());
        assert_eq!(weight_count, MAX_BLUR_WEIGHTS as f32);
        assert_eq!(clip_count, MAX_CLIP_DEPTH as f32);
        renderer
            .submit_steps(&PassBuffer::default())
            .expect("both blits are drawn");

        renderer.layer_pool.release(dst);
        renderer.layer_pool.release(src);
        assert!(renderer.take_uncaptured_error().is_ok());
    }
}
