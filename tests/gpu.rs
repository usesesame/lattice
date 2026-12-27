#![cfg(feature = "gpu")]

use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element};
use latticeui::gpu::{
    GpuError, GpuFormat, GpuFrame, GpuRenderer, MAX_BUFFER_PIXELS, MAX_GRADIENT_STOPS_PER_ITEM,
    prepare_scene,
};
use latticeui::layout::{FixedAdvance, Rect};
use latticeui::paint::{DisplayList, GradientStop, Item, Radii};
use latticeui::raster::{Canvas, SurfaceInfo};
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::style::value::Rgba;
use latticeui::transform::Matrix;
use latticeui::view::{PreparedFrame, View};

fn list(items: Vec<Item>) -> DisplayList {
    DisplayList {
        items,
        ..Default::default()
    }
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn render_cpu_bgra(dl: &DisplayList, surface: SurfaceInfo) -> Vec<u8> {
    let mut canvas = Canvas::new(
        surface.width,
        surface.height,
        surface.scale,
        surface.background,
    );
    canvas.draw(dl);
    let mut out = Vec::new();
    canvas.write_argb8888(&mut out);
    out
}

fn assert_parity(
    renderer: &mut GpuRenderer,
    dl: &DisplayList,
    surface: SurfaceInfo,
    max_channel_delta: u8,
    label: &str,
) -> GpuFrame {
    let cpu = render_cpu_bgra(dl, surface);
    let frame = renderer
        .render_offscreen(dl, surface)
        .unwrap_or_else(|e| panic!("{label}: gpu render failed: {e}"));
    let gpu = frame.premul_bgra();
    assert_eq!(gpu.len(), cpu.len(), "{label}: buffer length mismatch");
    let mut worst = 0u8;
    let mut worst_at = (0usize, 0usize, 0usize, 0u8, 0u8);
    let w = surface.width;
    for (i, (&g, &c)) in gpu.iter().zip(&cpu).enumerate() {
        let d = g.abs_diff(c);
        if d > worst {
            worst = d;
            let px = i / 4;
            worst_at = (px % w, px / w, i % 4, g, c);
        }
    }
    assert!(
        worst <= max_channel_delta,
        "{label}: max channel delta {worst} > {max_channel_delta} at pixel ({}, {}) ch {}: gpu={} cpu={}",
        worst_at.0,
        worst_at.1,
        worst_at.2,
        worst_at.3,
        worst_at.4
    );
    frame
}

#[test]
fn non_srgb_unorm_formats_match_cpu_premultiplied_blending() {
    assert!(!GpuFormat::Rgba8Unorm.is_srgb());
    assert!(!GpuFormat::Bgra8Unorm.is_srgb());

    let dl = list(vec![
        Item::Fill {
            rect: rect(4.0, 4.0, 56.0, 40.0),
            radii: Radii([6.0; 4]),
            color: Rgba::new(0.8, 0.2, 0.1, 0.5),
        },
        Item::Fill {
            rect: rect(20.0, 12.0, 40.0, 32.0),
            radii: Radii([8.0, 2.0, 8.0, 2.0]),
            color: Rgba::new(0.1, 0.45, 0.9, 0.55),
        },
        Item::Fill {
            rect: rect(12.0, 20.0, 36.0, 18.0),
            radii: Radii::default(),
            color: Rgba::new(0.2, 0.85, 0.3, 0.35),
        },
    ]);

    for format in [GpuFormat::Rgba8Unorm, GpuFormat::Bgra8Unorm] {
        let mut renderer = GpuRenderer::new_headless(format).expect("headless GPU adapter");
        assert_eq!(renderer.format(), format);
        for bg in [
            Rgba::WHITE,
            Rgba::TRANSPARENT,
            Rgba::new(0.9, 0.9, 0.92, 0.5),
        ] {
            let surface = SurfaceInfo::new(64, 48, 1.0, bg);
            let frame = assert_parity(&mut renderer, &dl, surface, 2, "unorm blending");
            let mut canvas = Canvas::new(64, 48, 1.0, bg);
            canvas.draw(&dl);
            let gpu_px = frame.pixel(28, 26);
            let cpu_px = canvas.pixel(28, 26);
            for ch in 0..4 {
                assert!(
                    gpu_px[ch].abs_diff(cpu_px[ch]) <= 3,
                    "format {format:?} bg {bg:?} ch {ch}: gpu={gpu_px:?} cpu={cpu_px:?}"
                );
            }
        }
    }
}

#[test]
fn fill_and_transforms_match_cpu_at_1x_and_2x() {
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let angle = 23.0_f64.to_radians();
    let (s, c) = angle.sin_cos();
    let rotate_around = |cx: f64, cy: f64| {
        Matrix([1.0, 0.0, 0.0, 1.0, cx, cy])
            .compose(Matrix([c, s, -s, c, 0.0, 0.0]))
            .compose(Matrix([1.0, 0.0, 0.0, 1.0, -cx, -cy]))
    };
    let dl = list(vec![
        Item::Fill {
            rect: rect(4.0, 4.0, 28.0, 20.0),
            radii: Radii::default(),
            color: Rgba::new(0.15, 0.35, 0.75, 1.0),
        },
        Item::Fill {
            rect: rect(38.25, 5.5, 34.5, 22.0),
            radii: Radii([6.0, 10.0, 4.0, 8.0]),
            color: Rgba::new(0.85, 0.25, 0.3, 0.85),
        },
        Item::Fill {
            rect: rect(80.0, 6.0, 36.0, 24.0),
            radii: Radii([18.0, 2.0, 18.0, 2.0]),
            color: Rgba::new(0.2, 0.7, 0.45, 0.9),
        },
        Item::SetTransform(rotate_around(36.0, 56.0)),
        Item::Fill {
            rect: rect(18.0, 44.0, 36.0, 24.0),
            radii: Radii([5.0; 4]),
            color: Rgba::new(0.7, 0.3, 0.8, 0.9),
        },
        Item::SetTransform(Matrix([1.25, 0.2, 0.15, 0.85, 62.0, 34.0])),
        Item::Fill {
            rect: rect(4.0, 4.0, 32.0, 20.0),
            radii: Radii([4.0, 0.0, 6.0, 2.0]),
            color: Rgba::new(0.95, 0.6, 0.1, 0.75),
        },
        Item::SetTransform(Matrix([1.5, 0.0, 0.0, 0.75, 10.0, 68.0])),
        Item::Fill {
            rect: rect(2.0, 2.0, 24.0, 14.0),
            radii: Radii::default(),
            color: Rgba::new(0.1, 0.55, 0.55, 0.8),
        },
    ]);

    for (w, h, scale) in [(128, 96, 1.0), (256, 192, 2.0)] {
        let surface = SurfaceInfo::new(w, h, scale, Rgba::WHITE);
        assert_parity(&mut renderer, &dl, surface, 2, "fill and transforms");
    }
}

#[test]
fn linear_gradients_including_100_stops_match_cpu() {
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Rgba8Unorm).expect("headless GPU adapter");
    let stops_100: Vec<GradientStop> = (0..100)
        .map(|i| {
            let t = i as f32 / 99.0;
            GradientStop {
                color: Rgba::new(
                    t,
                    (1.0 - t) * 0.8,
                    (t * std::f32::consts::TAU).sin().abs(),
                    0.4 + 0.6 * t,
                ),
                at: t,
            }
        })
        .collect();
    let dl = list(vec![
        Item::LinearGradient {
            rect: rect(4.0, 4.0, 56.0, 28.0),
            radii: Radii([6.0; 4]),
            angle_deg: 90.0,
            stops: vec![
                GradientStop {
                    color: Rgba::new(1.0, 0.0, 0.0, 1.0),
                    at: 0.0,
                },
                GradientStop {
                    color: Rgba::new(0.0, 0.0, 1.0, 0.0),
                    at: 1.0,
                },
            ],
        },
        Item::LinearGradient {
            rect: rect(66.0, 4.0, 58.0, 28.0),
            radii: Radii([4.0, 12.0, 4.0, 12.0]),
            angle_deg: 135.0,
            stops: vec![
                GradientStop {
                    color: Rgba::new(0.1, 0.2, 0.8, 1.0),
                    at: 0.1,
                },
                GradientStop {
                    color: Rgba::new(0.9, 0.8, 0.1, 0.8),
                    at: 0.5,
                },
                GradientStop {
                    color: Rgba::new(0.9, 0.2, 0.4, 0.9),
                    at: 0.5,
                },
                GradientStop {
                    color: Rgba::new(0.1, 0.8, 0.4, 1.0),
                    at: 0.9,
                },
            ],
        },
        Item::LinearGradient {
            rect: rect(4.0, 40.0, 120.0, 32.0),
            radii: Radii([8.0; 4]),
            angle_deg: 217.0,
            stops: stops_100,
        },
    ]);

    let surface = SurfaceInfo::new(128, 80, 1.0, Rgba::WHITE);
    let scene = renderer.prepare_scene(&dl, surface).expect("prepare scene");
    assert_eq!(scene.stop_count(), 106);
    assert_parity(&mut renderer, &dl, surface, 2, "linear gradients");
}

#[test]
fn borders_with_four_colors_and_rounded_rings_match_cpu() {
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let red = Rgba::new(0.9, 0.15, 0.15, 1.0);
    let green = Rgba::new(0.15, 0.75, 0.25, 0.85);
    let blue = Rgba::new(0.15, 0.25, 0.9, 1.0);
    let gold = Rgba::new(0.9, 0.7, 0.1, 0.75);
    let angle = 15.0_f64.to_radians();
    let (s, c) = angle.sin_cos();
    let rot = Matrix([1.0, 0.0, 0.0, 1.0, 96.0, 56.0])
        .compose(Matrix([c, s, -s, c, 0.0, 0.0]))
        .compose(Matrix([1.0, 0.0, 0.0, 1.0, -96.0, -56.0]));

    let dl = list(vec![
        Item::Border {
            rect: rect(6.0, 6.0, 48.0, 30.0),
            radii: Radii([8.0; 4]),
            widths: [3.0, 3.0, 3.0, 3.0],
            colors: [blue; 4],
        },
        Item::Border {
            rect: rect(62.0, 6.0, 56.0, 32.0),
            radii: Radii([10.0, 6.0, 12.0, 4.0]),
            widths: [4.0, 6.0, 2.0, 5.0],
            colors: [red, green, blue, gold],
        },
        Item::Border {
            rect: rect(6.0, 46.0, 48.0, 26.0),
            radii: Radii([4.0; 4]),
            widths: [3.0, 0.0, 2.0, 5.0],
            colors: [red, green, blue, gold],
        },
        Item::SetTransform(rot),
        Item::Border {
            rect: rect(72.0, 44.0, 48.0, 24.0),
            radii: Radii([6.0; 4]),
            widths: [2.5, 2.5, 2.5, 2.5],
            colors: [red, green, blue, gold],
        },
    ]);

    assert_parity(
        &mut renderer,
        &dl,
        SurfaceInfo::new(128, 84, 1.0, Rgba::WHITE),
        2,
        "borders",
    );
}

#[test]
fn outer_and_inset_shadows_match_cpu() {
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Rgba8Unorm).expect("headless GPU adapter");
    let outer_box = rect(14.0, 14.0, 36.0, 24.0);
    let sharp_box = rect(70.0, 14.0, 34.0, 24.0);
    let inset_box = rect(14.0, 52.0, 42.0, 26.0);
    let inset_sharp = rect(70.0, 52.0, 42.0, 26.0);
    let dl = list(vec![
        Item::Shadow {
            rect: rect(17.0, 18.0, 36.0, 24.0),
            radii: Radii([6.0; 4]),
            blur: 10.0,
            color: Rgba::new(0.05, 0.08, 0.15, 0.45),
            inset: false,
            clip: outer_box,
            clip_radii: Radii([6.0; 4]),
        },
        Item::Shadow {
            rect: rect(73.0, 17.0, 34.0, 24.0),
            radii: Radii([4.0; 4]),
            blur: 0.0,
            color: Rgba::new(0.1, 0.2, 0.3, 0.5),
            inset: false,
            clip: sharp_box,
            clip_radii: Radii([4.0; 4]),
        },
        Item::Shadow {
            rect: rect(17.0, 55.0, 36.0, 20.0),
            radii: Radii([6.0; 4]),
            blur: 8.0,
            color: Rgba::new(0.1, 0.15, 0.25, 0.6),
            inset: true,
            clip: inset_box,
            clip_radii: Radii([8.0; 4]),
        },
        Item::Shadow {
            rect: rect(73.0, 55.0, 36.0, 20.0),
            radii: Radii([4.0; 4]),
            blur: 0.0,
            color: Rgba::new(0.4, 0.1, 0.1, 0.55),
            inset: true,
            clip: inset_sharp,
            clip_radii: Radii([6.0; 4]),
        },
    ]);

    assert_parity(
        &mut renderer,
        &dl,
        SurfaceInfo::new(128, 92, 1.0, Rgba::WHITE),
        2,
        "shadows",
    );
}

#[test]
fn scissor_and_analytic_rounded_and_transformed_clips_match_cpu() {
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let angle = 18.0_f64.to_radians();
    let (s, c) = angle.sin_cos();
    let rot = Matrix([1.0, 0.0, 0.0, 1.0, 96.0, 44.0])
        .compose(Matrix([c, s, -s, c, 0.0, 0.0]))
        .compose(Matrix([1.0, 0.0, 0.0, 1.0, -96.0, -44.0]));

    let dl = list(vec![
        Item::PushClip {
            rect: rect(4.0, 4.0, 50.0, 40.0),
            radii: Radii::default(),
        },
        Item::Fill {
            rect: rect(0.0, 0.0, 64.0, 50.0),
            radii: Radii::default(),
            color: Rgba::new(0.2, 0.5, 0.85, 0.8),
        },
        Item::PushClip {
            rect: rect(10.0, 10.0, 38.0, 28.0),
            radii: Radii([10.0; 4]),
        },
        Item::PushClip {
            rect: rect(16.0, 14.0, 28.0, 24.0),
            radii: Radii([8.0; 4]),
        },
        Item::Fill {
            rect: rect(4.0, 4.0, 54.0, 44.0),
            radii: Radii::default(),
            color: Rgba::new(0.9, 0.25, 0.2, 0.85),
        },
        Item::PopClip,
        Item::PopClip,
        Item::PopClip,
        Item::PopClip,
        Item::PopClip,
        Item::SetTransform(rot),
        Item::PushClip {
            rect: rect(72.0, 20.0, 48.0, 48.0),
            radii: Radii([12.0; 4]),
        },
        Item::SetTransform(Matrix::ID),
        Item::Fill {
            rect: rect(64.0, 12.0, 64.0, 64.0),
            radii: Radii::default(),
            color: Rgba::new(0.15, 0.75, 0.35, 0.9),
        },
        Item::PopClip,
        Item::PushClip {
            rect: rect(10.0, 60.0, 0.0, 20.0),
            radii: Radii::default(),
        },
        Item::Fill {
            rect: rect(0.0, 50.0, 60.0, 40.0),
            radii: Radii::default(),
            color: Rgba::new(1.0, 0.0, 0.0, 1.0),
        },
        Item::PopClip,
        Item::SetTransform(Matrix([1.4, 0.0, 0.0, 0.75, 4.0, 52.0])),
        Item::PushClip {
            rect: rect(6.0, 6.0, 28.0, 32.0),
            radii: Radii([8.0; 4]),
        },
        Item::SetTransform(Matrix::ID),
        Item::Fill {
            rect: rect(0.0, 48.0, 64.0, 42.0),
            radii: Radii::default(),
            color: Rgba::new(0.65, 0.2, 0.75, 0.85),
        },
        Item::PopClip,
    ]);

    let surface = SurfaceInfo::new(136, 90, 1.0, Rgba::WHITE);
    let axis_only = list(vec![
        Item::PushClip {
            rect: rect(8.0, 8.0, 20.0, 20.0),
            radii: Radii::default(),
        },
        Item::Fill {
            rect: rect(0.0, 0.0, 40.0, 40.0),
            radii: Radii::default(),
            color: Rgba::BLACK,
        },
        Item::PopClip,
    ]);
    let axis_scene = renderer
        .prepare_scene(&axis_only, surface)
        .expect("axis clip scene");
    assert_eq!(axis_scene.clip_count(), 0);

    assert_parity(&mut renderer, &dl, surface, 2, "clips");
}

#[test]
fn hostile_surface_and_css_inputs_never_panic_or_emit_validation_errors() {
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Rgba8Unorm).expect("headless GPU adapter");
    let empty = list(Vec::new());
    let max_dim = renderer.max_texture_dimension_2d() as usize;

    for bad_surface in [
        SurfaceInfo::new(0, 16, 1.0, Rgba::WHITE),
        SurfaceInfo::new(16, 0, 1.0, Rgba::WHITE),
        SurfaceInfo::new(0, 0, 1.0, Rgba::WHITE),
        SurfaceInfo::new(8192, 4097, 1.0, Rgba::WHITE),
        SurfaceInfo::new(max_dim + 1, 1, 1.0, Rgba::WHITE),
        SurfaceInfo::new(16, 16, 0.0, Rgba::WHITE),
        SurfaceInfo::new(16, 16, -2.0, Rgba::WHITE),
        SurfaceInfo::new(16, 16, f32::NAN, Rgba::WHITE),
        SurfaceInfo::new(16, 16, f32::INFINITY, Rgba::WHITE),
        SurfaceInfo::new(16, 16, 1.0, Rgba::new(f32::NAN, 0.0, 0.0, 1.0)),
    ] {
        assert!(
            matches!(
                renderer.render_offscreen(&empty, bad_surface),
                Err(GpuError::InvalidSurface(_))
            ),
            "expected InvalidSurface for {bad_surface:?}"
        );
    }
    const {
        assert!(8192u64 * 4097u64 > MAX_BUFFER_PIXELS);
    }

    let oversized_scene = prepare_scene(
        &empty,
        SurfaceInfo::new(max_dim + 1, 1, 1.0, Rgba::WHITE),
        u32::MAX,
    )
    .expect("standalone prepare_scene with larger synthetic limit");
    assert!(matches!(
        renderer.render_prepared(&oversized_scene),
        Err(GpuError::InvalidSurface(_))
    ));

    let mut hostile_items = vec![
        Item::Fill {
            rect: rect(f32::NAN, 0.0, 20.0, 20.0),
            radii: Radii::default(),
            color: Rgba::BLACK,
        },
        Item::Fill {
            rect: rect(f32::INFINITY, f32::NEG_INFINITY, 20.0, 20.0),
            radii: Radii([-10.0; 4]),
            color: Rgba::BLACK,
        },
        Item::Fill {
            rect: rect(4.0, 4.0, 20.0, 20.0),
            radii: Radii([-25.0, -1.0, 9999.0, 4.0]),
            color: Rgba::new(0.2, 0.4, 0.6, 0.8),
        },
        Item::Fill {
            rect: rect(4.0, 4.0, -10.0, -5.0),
            radii: Radii::default(),
            color: Rgba::BLACK,
        },
        Item::LinearGradient {
            rect: rect(2.0, 2.0, 40.0, 20.0),
            radii: Radii([-5.0; 4]),
            angle_deg: f32::NAN,
            stops: Vec::new(),
        },
        Item::LinearGradient {
            rect: rect(2.0, 2.0, 40.0, 20.0),
            radii: Radii([4.0; 4]),
            angle_deg: 90.0,
            stops: (0..1500)
                .map(|i| GradientStop {
                    color: Rgba::new(0.1, 0.2, 0.9, 0.5),
                    at: i as f32 / 1499.0,
                })
                .collect(),
        },
        Item::Border {
            rect: rect(2.0, 2.0, 30.0, 30.0),
            radii: Radii([-4.0; 4]),
            widths: [-5.0, 2.0, f32::NAN, 1.0],
            colors: [Rgba::BLACK; 4],
        },
        Item::Border {
            rect: rect(2.0, 2.0, 30.0, 30.0),
            radii: Radii([-4.0; 4]),
            widths: [-5.0, 2.0, 3.0, 1.0],
            colors: [Rgba::BLACK; 4],
        },
        Item::Shadow {
            rect: rect(10.0, 10.0, 20.0, 20.0),
            radii: Radii([-3.0; 4]),
            blur: 100_000.0,
            color: Rgba::new(0.0, 0.0, 0.0, 0.5),
            inset: false,
            clip: rect(10.0, 10.0, 20.0, 20.0),
            clip_radii: Radii::default(),
        },
        Item::Shadow {
            rect: rect(10.0, 10.0, 20.0, 20.0),
            radii: Radii::default(),
            blur: f32::INFINITY,
            color: Rgba::BLACK,
            inset: false,
            clip: rect(10.0, 10.0, 20.0, 20.0),
            clip_radii: Radii::default(),
        },
        Item::Shadow {
            rect: rect(10.0, 10.0, 20.0, 20.0),
            radii: Radii::default(),
            blur: -12.0,
            color: Rgba::new(0.1, 0.2, 0.3, 0.5),
            inset: true,
            clip: rect(10.0, 10.0, 20.0, 20.0),
            clip_radii: Radii::default(),
        },
        Item::SetTransform(Matrix([0.0, 0.0, 0.0, 0.0, 0.0, 0.0])),
        Item::Fill {
            rect: rect(0.0, 0.0, 40.0, 40.0),
            radii: Radii::default(),
            color: Rgba::BLACK,
        },
        Item::SetTransform(Matrix([f64::NAN, 0.0, 0.0, 1.0, 0.0, 0.0])),
        Item::Fill {
            rect: rect(0.0, 0.0, 40.0, 40.0),
            radii: Radii::default(),
            color: Rgba::BLACK,
        },
        Item::SetTransform(Matrix::ID),
    ];
    for i in 0..80 {
        hostile_items.push(Item::PushClip {
            rect: rect(1.0 + i as f32 * 0.1, 1.0, 40.0, 40.0),
            radii: Radii([4.0; 4]),
        });
    }
    hostile_items.push(Item::Fill {
        rect: rect(0.0, 0.0, 64.0, 64.0),
        radii: Radii::default(),
        color: Rgba::new(0.3, 0.6, 0.2, 0.7),
    });
    for _ in 0..90 {
        hostile_items.push(Item::PopClip);
    }

    let hostile = list(hostile_items);
    let surface = SurfaceInfo::new(64, 64, 1.0, Rgba::WHITE);
    let scene = prepare_scene(&hostile, surface, 8192).expect("hostile prepare_scene");
    assert!(scene.stop_count() <= MAX_GRADIENT_STOPS_PER_ITEM);
    let frame = renderer
        .render_offscreen(&hostile, surface)
        .expect("hostile scene must render with zero validation errors");
    assert_eq!(frame.bytes.len(), 64 * 64 * 4);
}

#[test]
fn masked_password_secret_never_enters_gpu_buffers() {
    let secret_text = "FictionalVaultPass9988";
    let mut doc = Document::new();
    let input = doc.append(
        doc.root(),
        Element::new("input")
            .attr("type", "password")
            .secret_value(&Secret::from(secret_text)),
    );
    let mut stylist = Stylist::new(MediaEnv {
        width: 240.0,
        height: 80.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(
        "input { width: 200px; height: 32px; background: #fff; border: 1px solid #888; border-radius: 6px; color: #111 }",
    ));
    let mut view = View::new(doc, stylist, FixedAdvance);
    view.update().expect("initial layout");
    assert!(view.focus(Some(input), true));

    let surface = SurfaceInfo::new(240, 80, 1.0, Rgba::WHITE);
    let PreparedFrame::Ready { display_list, .. } = view.prepare(surface) else {
        panic!("expected Ready frame");
    };
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Rgba8Unorm).expect("headless GPU adapter");
    let scene = renderer
        .prepare_scene(display_list, surface)
        .expect("prepare password scene");
    let (prim_bytes, stop_bytes, clip_bytes) = scene.encode_buffers();

    for needle in [secret_text.as_bytes(), b"Fictional", b"VaultPass", b"9988"] {
        assert!(!prim_bytes.windows(needle.len()).any(|w| w == needle));
        assert!(!stop_bytes.windows(needle.len()).any(|w| w == needle));
        assert!(!clip_bytes.windows(needle.len()).any(|w| w == needle));
    }
    let debug_items = format!("{:?}", display_list.items);
    assert!(!debug_items.contains("Fictional"));
    assert!(!debug_items.contains("VaultPass"));

    let frame = renderer
        .render_prepared(&scene)
        .expect("render password scene");
    assert_eq!(frame.bytes.len(), 240 * 80 * 4);
}

#[test]
fn transformed_gradients_shadows_odd_widths_and_buffer_growth_match_cpu() {
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let angle = 20.0_f64.to_radians();
    let (s, c) = angle.sin_cos();
    let rot = |cx: f64, cy: f64| {
        Matrix([1.0, 0.0, 0.0, 1.0, cx, cy])
            .compose(Matrix([c, s, -s, c, 0.0, 0.0]))
            .compose(Matrix([1.0, 0.0, 0.0, 1.0, -cx, -cy]))
    };

    let transformed_dl = list(vec![
        Item::SetTransform(rot(36.0, 32.0)),
        Item::LinearGradient {
            rect: rect(12.0, 14.0, 48.0, 36.0),
            radii: Radii([6.0; 4]),
            angle_deg: 60.0,
            stops: vec![
                GradientStop {
                    color: Rgba::new(0.9, 0.2, 0.1, 0.9),
                    at: 0.0,
                },
                GradientStop {
                    color: Rgba::new(0.1, 0.3, 0.9, 0.7),
                    at: 1.0,
                },
            ],
        },
        Item::SetTransform(rot(92.0, 34.0)),
        Item::Shadow {
            rect: rect(74.0, 20.0, 36.0, 26.0),
            radii: Radii([5.0; 4]),
            blur: 8.0,
            color: Rgba::new(0.05, 0.1, 0.2, 0.55),
            inset: false,
            clip: rect(72.0, 18.0, 36.0, 26.0),
            clip_radii: Radii([5.0; 4]),
        },
    ]);

    for (w, h) in [(1, 1), (17, 13), (63, 47), (137, 73)] {
        assert_parity(
            &mut renderer,
            &transformed_dl,
            SurfaceInfo::new(w, h, 1.0, Rgba::WHITE),
            2,
            "transformed gradient/shadow and odd width",
        );
    }

    let mut many_items = Vec::new();
    for i in 0..90 {
        let x = (i % 15) as f32 * 8.0 + 2.0;
        let y = (i / 15) as f32 * 10.0 + 2.0;
        many_items.push(Item::PushClip {
            rect: rect(x, y, 7.0, 8.0),
            radii: Radii([2.0; 4]),
        });
        many_items.push(Item::Fill {
            rect: rect(x - 1.0, y - 1.0, 9.0, 10.0),
            radii: Radii::default(),
            color: Rgba::new(0.1 + (i % 5) as f32 * 0.18, 0.35, 0.75, 0.85),
        });
        many_items.push(Item::PopClip);
    }
    let many_dl = list(many_items);
    let surface = SurfaceInfo::new(128, 72, 1.0, Rgba::WHITE);
    let scene = renderer
        .prepare_scene(&many_dl, surface)
        .expect("many scene");
    assert_eq!(scene.primitive_count(), 90);
    assert_eq!(scene.clip_count(), 90);
    assert_parity(&mut renderer, &many_dl, surface, 2, "storage buffer growth");
}

#[test]
fn glyphs_and_transformed_text_match_cpu_and_skip_oversized_ppem() {
    use latticeui::text::SystemText;

    let css = "
    html, body { margin: 0; font-family: sans-serif }
    .plain { padding: 8px; font-size: 16px; color: #1b2230 }
    .bold { padding: 4px 8px; font-size: 18px; font-weight: 700; font-style: italic; color: #8c2230 }
    .tilted { display: inline-block; margin-left: 16px; font-size: 15px; color: #1d5b42; transform: rotate(12deg) }
    .giant { font-size: 2600px; color: #000 }
    ";
    let mut doc = Document::new();
    let plain = doc.append(doc.root(), Element::new("div").class("plain"));
    doc.append_text(plain, "Lattice GPU atlas 12345");
    let bold = doc.append(doc.root(), Element::new("div").class("bold"));
    doc.append_text(bold, "Bold italic gjpqy");
    let tilted = doc.append(doc.root(), Element::new("div").class("tilted"));
    doc.append_text(tilted, "Rotated text");
    let giant = doc.append(doc.root(), Element::new("div").class("giant"));
    doc.append_text(giant, "A");

    let mut stylist = Stylist::new(MediaEnv {
        width: 260.0,
        height: 120.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut text = SystemText::new();
    let frame = latticeui::render(&doc, &stylist, (260.0, 120.0), &mut text).expect("render");

    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    for (w, h, scale) in [(260, 120, 1.0), (520, 240, 2.0)] {
        assert_parity(
            &mut renderer,
            &frame.display_list,
            SurfaceInfo::new(w, h, scale, Rgba::WHITE),
            2,
            "glyph atlas parity",
        );
    }
    assert!(renderer.atlas_entry_count() > 0);
}

#[test]
fn text_decorations_with_ink_skipping_match_cpu() {
    use latticeui::text::SystemText;

    let css = "
    html, body { margin: 0; font-family: sans-serif; padding: 10px }
    .u { font-size: 18px; color: #163a70; text-decoration: underline }
    .o { font-size: 16px; color: #2b5a34; text-decoration: overline; margin-top: 8px }
    .s { font-size: 16px; color: #7a2323; text-decoration: line-through; margin-top: 8px }
    ";
    let mut doc = Document::new();
    let u = doc.append(doc.root(), Element::new("div").class("u"));
    doc.append_text(u, "Skipping gjpqy ink gaps");
    let o = doc.append(doc.root(), Element::new("div").class("o"));
    doc.append_text(o, "Overline sample");
    let s = doc.append(doc.root(), Element::new("div").class("s"));
    doc.append_text(s, "Strikethrough sample");

    let mut stylist = Stylist::new(MediaEnv {
        width: 280.0,
        height: 120.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut text = SystemText::new();
    let frame = latticeui::render(&doc, &stylist, (280.0, 120.0), &mut text).expect("render");

    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Rgba8Unorm).expect("headless GPU adapter");
    assert_parity(
        &mut renderer,
        &frame.display_list,
        SurfaceInfo::new(280, 120, 1.0, Rgba::WHITE),
        2,
        "text decorations",
    );
}

#[test]
fn svg_graphics_filled_stroked_and_transformed_match_cpu() {
    use latticeui::svg::{Graphic, ViewBox};
    use std::sync::Arc;

    let fill_icon = Arc::new(
        Graphic::new(ViewBox::new(0.0, 0.0, 24.0, 24.0).expect("vb"))
            .path("M4 4 L20 12 L4 20 Z")
            .expect("path")
            .circle(18.0, 6.0, 3.0)
            .expect("circle"),
    );
    let stroke_icon = Arc::new(
        Graphic::new(ViewBox::new(0.0, 0.0, 24.0, 24.0).expect("vb"))
            .path("M4 12 L10 18 L20 6")
            .expect("stroke path"),
    );
    let css = "
    html, body { margin: 0; display: flex; gap: 16px; padding: 12px }
    .filled { width: 24px; height: 24px; color: #2b5b84; fill: currentColor; stroke: none }
    .stroked { width: 24px; height: 24px; color: #b23a48; fill: none; stroke: currentColor; stroke-width: 2.5px; stroke-linecap: round; stroke-linejoin: round }
    .spun { width: 24px; height: 24px; color: #2f7d4b; fill: currentColor; stroke: none; transform: rotate(28deg) }
    ";
    let mut doc = Document::new();
    let mut a = Element::new("svg").class("filled");
    a.graphic = Some(fill_icon.clone());
    doc.append(doc.root(), a);
    let mut b = Element::new("svg").class("stroked");
    b.graphic = Some(stroke_icon);
    doc.append(doc.root(), b);
    let mut c = Element::new("svg").class("spun");
    c.graphic = Some(fill_icon);
    doc.append(doc.root(), c);

    let mut stylist = Stylist::new(MediaEnv {
        width: 140.0,
        height: 64.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let frame =
        latticeui::render(&doc, &stylist, (140.0, 64.0), &mut FixedAdvance).expect("render");

    let drawn = |item: &&Item| matches!(item, Item::Graphic(_));
    assert_eq!(frame.display_list.items.iter().filter(drawn).count(), 3);

    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    for (w, h, scale) in [(140, 64, 1.0), (210, 96, 1.5), (280, 128, 2.0)] {
        assert_parity(
            &mut renderer,
            &frame.display_list,
            SurfaceInfo::new(w, h, scale, Rgba::WHITE),
            2,
            "svg graphic parity",
        );
    }
}

#[test]
fn svg_shared_graphic_with_differing_paints_uses_true_shape_index() {
    use latticeui::svg::{Drawing, Graphic, ShapePaint, ViewBox};
    use std::sync::Arc;

    let shared = Arc::new(
        Graphic::new(ViewBox::new(0.0, 0.0, 24.0, 24.0).expect("vb"))
            .path("M2 2 L22 2 L2 22 Z")
            .expect("upper triangle")
            .path("M22 22 L2 22 L22 2 Z")
            .expect("lower triangle"),
    );
    let dl = list(vec![
        Item::Graphic(Box::new(Drawing {
            graphic: shared.clone(),
            map: Matrix([1.0, 0.0, 0.0, 1.0, 4.0, 4.0]),
            paints: vec![
                ShapePaint {
                    fill: Some(Rgba::new(0.85, 0.15, 0.2, 1.0)),
                    stroke: None,
                },
                ShapePaint {
                    fill: None,
                    stroke: None,
                },
            ],
        })),
        Item::Graphic(Box::new(Drawing {
            graphic: shared,
            map: Matrix([1.0, 0.0, 0.0, 1.0, 36.0, 4.0]),
            paints: vec![
                ShapePaint {
                    fill: None,
                    stroke: None,
                },
                ShapePaint {
                    fill: Some(Rgba::new(0.15, 0.35, 0.85, 1.0)),
                    stroke: None,
                },
            ],
        })),
    ]);

    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    assert_parity(
        &mut renderer,
        &dl,
        SurfaceInfo::new(68, 32, 1.0, Rgba::WHITE),
        2,
        "shared svg graphic differing paints",
    );
    assert_eq!(renderer.atlas_entry_count(), 2);
}

fn logo(side: u32, tint: u8) -> latticeui::svg::Graphic {
    let middle = side as f32 / 2.0;
    let rgba: Vec<u8> = (0..side)
        .flat_map(|y| (0..side).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let away = (x as f32 + 0.5 - middle).hypot(y as f32 + 0.5 - middle);
            let share = |v: u32| (v * 255 / side) as u8;
            let alpha = ((middle - away).clamp(0.0, 1.0) * 255.0) as u8;
            [share(x), share(y), tint, alpha]
        })
        .collect();
    latticeui::svg::Graphic::picture(side, side, &rgba).expect("picture")
}

#[test]
fn pictures_match_cpu_at_every_scale_turned_faded_and_clipped() {
    use std::sync::Arc;

    let css = "
    main { display: flex; gap: 12px; padding: 10px }
    svg, .tile { width: 36px; height: 36px }
    .turned { transform: rotate(28deg) scale(1.1) }
    .faded { opacity: .4 }
    .tile { overflow: hidden; border-radius: 10px }
    .odd { width: 21.5px; height: 30px; object-fit: fill }
    ";
    let mut doc = Document::new();
    let page = doc.append(doc.root(), Element::new("main"));
    let picture = Arc::new(logo(180, 60));
    for class in ["plain", "turned", "faded", "tile", "odd"] {
        if class == "tile" {
            let tile = doc.append(page, Element::new("div").class(class));
            doc.append(tile, Element::new("svg").graphic(logo(16, 200)));
        } else {
            let mut element = Element::new("svg").class(class);
            element.graphic = Some(picture.clone());
            doc.append(page, element);
        }
    }
    let mut stylist = Stylist::new(MediaEnv {
        width: 260.0,
        height: 64.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let frame =
        latticeui::render(&doc, &stylist, (260.0, 64.0), &mut FixedAdvance).expect("render");
    let pictures = |item: &&Item| matches!(item, Item::Graphic(_));
    assert_eq!(frame.display_list.items.iter().filter(pictures).count(), 5);

    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    for (w, h, scale) in [(260, 64, 1.0), (390, 96, 1.5), (520, 128, 2.0)] {
        let surface = SurfaceInfo::new(w, h, scale, Rgba::WHITE);
        let shown = assert_parity(
            &mut renderer,
            &frame.display_list,
            surface,
            2,
            "picture parity",
        );
        let at = |x: f32, y: f32| {
            let i = ((y * scale) as usize * w + (x * scale) as usize) * 4;
            shown.premul_bgra()[i..i + 3].to_vec()
        };
        let middle = at(28.0, 28.0);
        assert!(
            middle[0].abs_diff(60) < 4
                && middle[1].abs_diff(128) < 8
                && middle[2].abs_diff(128) < 8,
            "{middle:?}"
        );
        for (x, blue) in [(76.0, 60), (172.0, 200), (212.0, 60)] {
            assert!(at(x, 28.0)[0].abs_diff(blue) < 6, "{x}: {:?}", at(x, 28.0));
        }
        let faded = at(124.0, 28.0);
        assert!(faded[0].abs_diff(177) < 6, "{faded:?}");
        assert_eq!(at(10.5, 10.5), [255, 255, 255]);
    }
}

#[test]
fn a_moving_picture_is_drawn_once_for_each_quarter_pixel() {
    use latticeui::svg::Drawing;
    use std::sync::Arc;

    let picture = Arc::new(logo(96, 90));
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    for i in 0..60 {
        let dl = list(vec![Item::Graphic(Box::new(Drawing {
            graphic: picture.clone(),
            map: Matrix([0.375, 0.0, 0.0, 0.375, 4.0, 2.0 + f64::from(i) * 0.31]),
            paints: Vec::new(),
        }))]);
        assert_parity(
            &mut renderer,
            &dl,
            SurfaceInfo::new(48, 64, 1.0, Rgba::WHITE),
            2,
            "moving picture",
        );
    }
    assert_eq!(renderer.atlas_entry_count(), 4);
}

#[test]
fn a_reused_picture_keeps_its_colours_when_its_scale_differs_by_a_hair() {
    use latticeui::svg::Drawing;
    use std::sync::Arc;

    let picture = Arc::new(logo(180, 90));
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    for scale in [0.20004339218139644, 0.20004339218139647] {
        let dl = list(vec![Item::Graphic(Box::new(Drawing {
            graphic: picture.clone(),
            map: Matrix([scale, 0.0, 0.0, scale, 4.0, 4.0]),
            paints: Vec::new(),
        }))]);
        assert_parity(
            &mut renderer,
            &dl,
            SurfaceInfo::new(48, 48, 1.0, Rgba::WHITE),
            4,
            "reused picture",
        );
    }
    assert_eq!(renderer.atlas_entry_count(), 1);
}

#[test]
fn a_full_atlas_keeps_every_picture_and_a_lock_drops_them() {
    use latticeui::gpu::MAX_LAYER_VRAM_BYTES;
    use latticeui::svg::Drawing;
    use std::sync::Arc;

    let items = (0..24)
        .map(|i| {
            Item::Graphic(Box::new(Drawing {
                graphic: Arc::new(logo(48, i * 10)),
                map: Matrix([
                    0.5,
                    0.0,
                    0.0,
                    0.5,
                    f64::from(i % 6) * 26.0,
                    f64::from(i / 6) * 26.0,
                ]),
                paints: Vec::new(),
            }))
        })
        .collect();
    let dl = list(items);
    let surface = SurfaceInfo::new(160, 108, 1.0, Rgba::WHITE);
    let mut renderer = GpuRenderer::with_limits(GpuFormat::Rgba8Unorm, 128, MAX_LAYER_VRAM_BYTES)
        .expect("small atlas renderer");
    assert_parity(&mut renderer, &dl, surface, 2, "pictures through eviction");
    assert!(renderer.atlas_evictions() >= 1);
    assert!(renderer.atlas_entry_count() > 0);
    renderer.scrub_session();
    assert_eq!(renderer.atlas_entry_count(), 0);
    assert_parity(&mut renderer, &dl, surface, 2, "pictures after a lock");
}

#[test]
fn mask_atlas_overflow_flushes_evicts_and_preserves_every_mask() {
    use latticeui::gpu::{MAX_ATLAS_BYTES, MAX_LAYER_VRAM_BYTES};
    use latticeui::svg::{Drawing, Graphic, ShapePaint, ViewBox};
    use std::sync::Arc;

    let mut items = Vec::new();
    for i in 0..48 {
        let col = (i % 8) as f64;
        let row = (i / 8) as f64;
        let r = 8.0 + i as f32 * 0.07;
        let g = Arc::new(
            Graphic::new(ViewBox::new(0.0, 0.0, 24.0, 24.0).expect("vb"))
                .circle(12.0, 12.0, r)
                .expect("circle")
                .rect(1.0 + (i as f32 * 0.1), 1.0, 14.0, 14.0, 1.0)
                .expect("rect"),
        );
        let drawing = Drawing {
            graphic: g,
            map: Matrix([1.0, 0.0, 0.0, 1.0, col * 24.0, row * 24.0]),
            paints: vec![
                ShapePaint {
                    fill: Some(Rgba::new(0.15 + (i % 5) as f32 * 0.16, 0.35, 0.75, 0.9)),
                    stroke: None,
                },
                ShapePaint {
                    fill: Some(Rgba::new(0.85, 0.25, 0.2, 0.8)),
                    stroke: None,
                },
            ],
        };
        items.push(Item::Graphic(Box::new(drawing)));
    }
    let dl = list(items);
    let surface = SurfaceInfo::new(192, 144, 1.0, Rgba::WHITE);

    let mut renderer = GpuRenderer::with_limits(GpuFormat::Rgba8Unorm, 128, MAX_LAYER_VRAM_BYTES)
        .expect("small atlas renderer");
    assert_eq!(renderer.atlas_size(), 128);
    assert!(renderer.atlas_vram_bytes() <= MAX_ATLAS_BYTES);
    assert_parity(&mut renderer, &dl, surface, 2, "mid-frame atlas eviction");
    assert!(
        renderer.atlas_evictions() >= 1,
        "expected atlas eviction on overflow, got {}",
        renderer.atlas_evictions()
    );
}

#[test]
fn offscreen_layers_nested_clipped_zero_opacity_and_caps_match_cpu() {
    use latticeui::gpu::{MAX_LAYER_DEPTH, MAX_LAYER_VRAM_BYTES};

    let angle = 18.0_f64.to_radians();
    let (s, c) = angle.sin_cos();
    let rot = Matrix([1.0, 0.0, 0.0, 1.0, 64.0, 48.0])
        .compose(Matrix([c, s, -s, c, 0.0, 0.0]))
        .compose(Matrix([1.0, 0.0, 0.0, 1.0, -64.0, -48.0]));

    let dl = list(vec![
        Item::Fill {
            rect: rect(4.0, 4.0, 120.0, 84.0),
            radii: Radii([6.0; 4]),
            color: Rgba::new(0.92, 0.94, 0.96, 1.0),
        },
        Item::PushClip {
            rect: rect(10.0, 10.0, 108.0, 72.0),
            radii: Radii([12.0; 4]),
        },
        Item::PushLayer { opacity: 0.5 },
        Item::Fill {
            rect: rect(12.0, 12.0, 56.0, 46.0),
            radii: Radii([6.0; 4]),
            color: Rgba::new(0.85, 0.15, 0.2, 1.0),
        },
        Item::Fill {
            rect: rect(36.0, 24.0, 56.0, 46.0),
            radii: Radii([6.0; 4]),
            color: Rgba::new(0.15, 0.35, 0.85, 1.0),
        },
        Item::PushLayer { opacity: 0.6 },
        Item::Fill {
            rect: rect(24.0, 18.0, 72.0, 52.0),
            radii: Radii([8.0; 4]),
            color: Rgba::new(0.15, 0.75, 0.35, 0.85),
        },
        Item::PopLayer,
        Item::PopLayer,
        Item::PushLayer { opacity: 0.55 },
        Item::SetTransform(rot),
        Item::Fill {
            rect: rect(40.0, 28.0, 48.0, 36.0),
            radii: Radii([6.0; 4]),
            color: Rgba::new(0.75, 0.25, 0.65, 0.9),
        },
        Item::SetTransform(Matrix::ID),
        Item::PopLayer,
        Item::PushLayer { opacity: 0.0 },
        Item::Fill {
            rect: rect(0.0, 0.0, 128.0, 96.0),
            radii: Radii::default(),
            color: Rgba::new(1.0, 0.0, 0.0, 1.0),
        },
        Item::PopLayer,
        Item::PopClip,
    ]);

    let surface = SurfaceInfo::new(128, 96, 1.0, Rgba::WHITE);
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    assert_parity(&mut renderer, &dl, surface, 2, "nested offscreen layers");
    assert!(renderer.layer_pool_vram_bytes() <= renderer.layer_pool_cap_bytes());

    let mut deep_items = Vec::new();
    for _ in 0..20 {
        deep_items.push(Item::PushLayer { opacity: 0.9 });
    }
    deep_items.push(Item::Fill {
        rect: rect(8.0, 8.0, 40.0, 40.0),
        radii: Radii([4.0; 4]),
        color: Rgba::new(0.2, 0.4, 0.8, 1.0),
    });
    for _ in 0..20 {
        deep_items.push(Item::PopLayer);
    }
    let deep_dl = list(deep_items);

    let mut depth_capped =
        GpuRenderer::with_limits(GpuFormat::Rgba8Unorm, 256, MAX_LAYER_VRAM_BYTES)
            .expect("depth capped layer renderer");
    let depth_frame = depth_capped
        .render_offscreen(&deep_dl, surface)
        .expect("deep layers must respect MAX_LAYER_DEPTH");
    assert_eq!(depth_frame.bytes.len(), 128 * 96 * 4);
    let max_depth_bytes = MAX_LAYER_DEPTH as u64 * 42 * 42 * 4;
    let min_depth_bytes = MAX_LAYER_DEPTH as u64 * 40 * 40 * 4;
    assert!(
        depth_capped.layer_pool_vram_bytes() <= max_depth_bytes
            && depth_capped.layer_pool_vram_bytes() >= min_depth_bytes,
        "expected exactly MAX_LAYER_DEPTH allocations ({min_depth_bytes}..={max_depth_bytes} bytes), got {}",
        depth_capped.layer_pool_vram_bytes()
    );

    let mut capped = GpuRenderer::with_limits(GpuFormat::Rgba8Unorm, 256, 16 * 1024)
        .expect("capped layer renderer");
    let frame = capped
        .render_offscreen(&deep_dl, surface)
        .expect("deep capped layers must not fail validation");
    assert_eq!(frame.bytes.len(), 128 * 96 * 4);
    assert!(capped.layer_pool_vram_bytes() <= 16 * 1024);
}

#[test]
fn masked_password_with_system_text_emits_only_bullets_to_gpu_atlas() {
    use latticeui::text::SystemText;

    let secret_text = "S3cr3tAtlasToken7744";
    let mut doc = Document::new();
    let input = doc.append(
        doc.root(),
        Element::new("input")
            .attr("type", "password")
            .secret_value(&Secret::from(secret_text)),
    );
    let mut stylist = Stylist::new(MediaEnv {
        width: 240.0,
        height: 64.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(
        ":root { overflow-wrap:anywhere; word-break:break-all } input { width: 200px; height: 32px; padding: 4px 8px; background: #fff; border: 1px solid #888; border-radius: 6px; color: #111; font-size: 14px }",
    ));
    let mut view = View::new(doc, stylist, SystemText::new());
    view.update().expect("layout");
    assert!(view.focus(Some(input), true));
    let surface = SurfaceInfo::new(240, 64, 1.0, Rgba::WHITE);
    let PreparedFrame::Ready { display_list, .. } = view.prepare(surface) else {
        panic!("expected Ready");
    };
    let mut glyph_ids: Vec<u32> = display_list
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Glyphs { runs, .. } => Some(runs),
            _ => None,
        })
        .flatten()
        .flat_map(|r| r.glyphs.iter().map(|g| g.id))
        .collect();
    assert_eq!(glyph_ids.len(), secret_text.chars().count());
    glyph_ids.sort_unstable();
    glyph_ids.dedup();
    assert_eq!(glyph_ids.len(), 1);

    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    assert_parity(
        &mut renderer,
        display_list,
        surface,
        2,
        "masked password with real glyphs",
    );
    assert!(renderer.atlas_entry_count() > 0 && renderer.atlas_entry_count() <= 4);
}

#[test]
fn real_card_and_task_picker_screens_match_cpu_in_light_dark_and_hidpi() {
    use latticeui::dom::State;
    use latticeui::svg::{Graphic, ViewBox};
    use latticeui::text::SystemText;
    use std::sync::Arc;

    let card_css = r#"
    :root {
      --bg: #f6f3ee; --surface: #ffffff; --line: #e4ddd2; --text: #2b2620; --accent: #3b6e5a;
      --space-2: 8px; --space-3: 12px; --space-6: 24px; --radius: 10px;
      background-color: var(--bg); color: var(--text); font-size: 14px;
    }
    @media (prefers-color-scheme: dark) {
      :root { --bg: #171512; --surface: #221f1b; --line: #36312a; --text: #ece6dc; --accent: #7fb59c; }
    }
    .shell { display: grid; grid-template-columns: 140px minmax(0, 1fr); height: 100% }
    .side { border-right: 1px solid var(--line); padding: 12px; display: flex; flex-direction: column; gap: 8px }
    .nav { height: 26px; border-radius: 6px; padding: 4px 8px }
    .nav.active { background-color: color-mix(in srgb, var(--accent) 16%, transparent) }
    .search { height: 28px; padding: 4px 8px; border: 1px solid var(--line); border-radius: 6px; background: var(--surface); color: var(--text) }
    .main { height: 220px; padding: 14px; display: flex; flex-direction: column; gap: 10px; overflow: auto }
    .grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 12px; align-content: start }
    .card { background-color: var(--surface); border: 1px solid var(--line); border-radius: var(--radius);
      padding: 10px; box-shadow: 0 1px 2px rgba(0, 0, 0, .08), 0 6px 16px rgba(0, 0, 0, .06);
      display: flex; flex-direction: column; gap: 8px }
    .card:hover { border-color: var(--accent) }
    .row { display: flex; align-items: center; gap: 8px }
    .badge { width: 24px; height: 24px; border-radius: 50%;
      background-image: linear-gradient(135deg, var(--accent), color-mix(in srgb, var(--accent) 40%, white)) }
    .icon { width: 16px; height: 16px; color: var(--accent); fill: currentColor; stroke: none }
    .muted { opacity: 0.65; font-size: 12px; text-decoration: underline }
    "#;
    let icon = Arc::new(
        Graphic::new(ViewBox::new(0.0, 0.0, 16.0, 16.0).expect("vb"))
            .path("M3 8 L7 12 L13 4")
            .expect("check"),
    );

    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    for dark in [false, true] {
        let mut doc = Document::new();
        let shell = doc.append(doc.root(), Element::new("div").class("shell"));
        let side = doc.append(shell, Element::new("nav").class("side"));
        doc.append(
            side,
            Element::new("input")
                .class("search")
                .attr("value", "Filter tasks"),
        );
        for (i, label) in ["All tasks", "Active", "Archived"].iter().enumerate() {
            let nav = doc.append(
                side,
                Element::new("div").class(if i == 1 { "nav active" } else { "nav" }),
            );
            doc.append_text(nav, label);
        }
        let main = doc.append(shell, Element::new("main").class("main"));
        let grid = doc.append(main, Element::new("div").class("grid"));
        for i in 0..6 {
            let card = doc.append(grid, Element::new("article").class("card"));
            if i == 0 {
                doc.set_state(card, State::HOVER, true);
            }
            let row = doc.append(card, Element::new("div").class("row"));
            doc.append(row, Element::new("div").class("badge"));
            let mut ic = Element::new("svg").class("icon");
            ic.graphic = Some(icon.clone());
            doc.append(row, ic);
            let title = doc.append(row, Element::new("span"));
            doc.append_text(title, &format!("Task #{i}"));
            let muted = doc.append(card, Element::new("div").class("muted"));
            doc.append_text(muted, "Review gjpqy detail");
        }
        let mut stylist = Stylist::new(MediaEnv {
            width: 480.0,
            height: 280.0,
            dark,
            ..MediaEnv::default()
        });
        stylist.add_stylesheet(Stylesheet::parse(card_css));
        let mut view = View::new(doc, stylist, SystemText::new());
        view.update().expect("layout");
        assert!(view.scroll_to(main, 0.0, 24.0));
        for (w, h, scale) in [(480, 280, 1.0), (960, 560, 2.0)] {
            let surface = SurfaceInfo::new(w, h, scale, Rgba::WHITE);
            let PreparedFrame::Ready { display_list, .. } = view.prepare(surface) else {
                panic!("expected Ready");
            };
            assert_parity(
                &mut renderer,
                display_list,
                surface,
                2,
                if dark {
                    "real screen dark"
                } else {
                    "real screen light"
                },
            );
        }
    }
}

#[test]
fn gpu_profiled_offscreen_matches_regular_readback_and_handles_no_readback() {
    use latticeui::svg::{Drawing, Graphic, ShapePaint, ViewBox};
    use std::sync::Arc;

    let icon = Arc::new(
        Graphic::new(ViewBox::new(0.0, 0.0, 24.0, 24.0).expect("vb"))
            .path("M4 4 L20 12 L4 20 Z")
            .expect("path"),
    );
    let dl = list(vec![
        Item::Fill {
            rect: rect(8.0, 10.0, 96.0, 64.0),
            radii: Radii([10.0; 4]),
            color: Rgba::new(0.2, 0.45, 0.78, 0.85),
        },
        Item::Border {
            rect: rect(8.0, 10.0, 96.0, 64.0),
            radii: Radii([10.0; 4]),
            widths: [2.0; 4],
            colors: [Rgba::new(0.1, 0.2, 0.35, 1.0); 4],
        },
        Item::Graphic(Box::new(Drawing {
            graphic: icon,
            map: Matrix([1.0, 0.0, 0.0, 1.0, 16.0, 16.0]),
            paints: vec![ShapePaint {
                fill: Some(Rgba::new(0.95, 0.95, 0.95, 1.0)),
                stroke: None,
            }],
        })),
    ]);
    let surface = SurfaceInfo::new(128, 96, 1.0, Rgba::WHITE);
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let baseline = renderer
        .render_offscreen(&dl, surface)
        .expect("baseline offscreen");
    let (with_readback, _) = renderer
        .render_offscreen_profiled(&dl, surface, true)
        .expect("profiled with readback");
    let with_readback = with_readback.expect("frame present when include_readback is true");
    assert_eq!(with_readback, baseline);

    let mut fresh = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("fresh GPU adapter");
    assert_eq!(fresh.atlas_entry_count(), 0);
    let (without_readback, timings_without) = fresh
        .render_offscreen_profiled(&dl, surface, false)
        .expect("profiled without readback");
    assert!(without_readback.is_none());
    assert_eq!(timings_without.readback, std::time::Duration::ZERO);
    assert!(fresh.atlas_entry_count() > 0);
}

#[test]
fn container_queries_and_modern_css_match_cpu_canvas_on_gpu() {
    let css = "
        @layer base, theme;
        @layer base {
            .shell {
                width: 100%;
                height: 100%;
                padding: 12px;
                box-sizing: border-box;
                container: frame / inline-size;
                background-color: #f4f6f8;
                .grid {
                    display: flex;
                    flex-direction: row;
                    gap: 8px;
                    .tile {
                        width: 90px;
                        height: 44px;
                        border-radius: 6px;
                        background-color: #2c62b8;
                    }
                }
            }
        }
        @layer theme {
            @supports (container-type: inline-size) and (display: flex) {
                @container frame (max-width: 240px) {
                    .shell {
                        .grid {
                            flex-direction: column;
                            .tile {
                                width: 140px;
                                background-color: #c84232;
                            }
                        }
                    }
                }
            }
        }
    ";
    let mut doc = Document::new();
    let shell = doc.append(doc.root(), Element::new("div").class("shell"));
    let grid = doc.append(shell, Element::new("div").class("grid"));
    doc.append(grid, Element::new("div").class("tile"));
    doc.append(grid, Element::new("div").class("tile"));

    let mut stylist = Stylist::new(MediaEnv {
        width: 320.0,
        height: 180.0,
        ..MediaEnv::default()
    });
    let sheet = Stylesheet::parse(css);
    assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
    stylist.add_stylesheet(sheet);

    let mut view = View::new(doc, stylist, FixedAdvance);
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");

    let wide_surface = SurfaceInfo::new(320, 180, 1.0, Rgba::WHITE);
    let (wide_gpu, wide_cpu) = match view.prepare(wide_surface) {
        PreparedFrame::Ready { display_list, .. } => (
            assert_parity(&mut renderer, display_list, wide_surface, 2, "cq wide"),
            render_cpu_bgra(display_list, wide_surface),
        ),
        other => panic!("expected Ready, got {other:?}"),
    };
    let wide_fresh =
        latticeui::render(&view.doc, &view.stylist, (320.0, 180.0), &mut FixedAdvance).expect("ok");
    let wide_fresh_cpu = render_cpu_bgra(&wide_fresh.display_list, wide_surface);
    assert_eq!(wide_cpu, wide_fresh_cpu);

    let mut actions = Vec::new();
    view.handle(
        &latticeui::platform::Event::Resized {
            width: 220.0,
            height: 180.0,
            scale: 1.0,
        },
        &mut actions,
    );
    let narrow_surface = SurfaceInfo::new(220, 180, 1.0, Rgba::WHITE);
    let (narrow_gpu, narrow_cpu) = match view.prepare(narrow_surface) {
        PreparedFrame::Ready { display_list, .. } => (
            assert_parity(&mut renderer, display_list, narrow_surface, 2, "cq narrow"),
            render_cpu_bgra(display_list, narrow_surface),
        ),
        other => panic!("expected Ready, got {other:?}"),
    };
    let narrow_fresh =
        latticeui::render(&view.doc, &view.stylist, (220.0, 180.0), &mut FixedAdvance).expect("ok");
    let narrow_fresh_cpu = render_cpu_bgra(&narrow_fresh.display_list, narrow_surface);
    assert_eq!(narrow_cpu, narrow_fresh_cpu);
    assert_ne!(wide_gpu.pixel(24, 24), narrow_gpu.pixel(24, 24));
}

#[test]
fn virtual_window_jump_matches_cpu_at_both_scales() {
    use latticeui::ui::{Context, El, Program, RowHeight, Runtime, el, virtual_list};
    struct List;
    impl Program for List {
        type Msg = ();
        fn view(&self) -> El<()> {
            virtual_list(100_000, RowHeight::Fixed(28.), |i| {
                el("div")
                    .style(if i % 2 == 0 {
                        "background:#164893"
                    } else {
                        "background:#bedefe"
                    })
                    .text(i.to_string())
            })
            .style("display:grid; overflow:auto; height:120px; width:160px; gap:3px")
        }
        fn update(&mut self, _: (), _: &mut Context) {}
    }
    let mut rt = Runtime::new(
        List,
        Stylist::new(MediaEnv {
            width: 200.,
            height: 150.,
            ..Default::default()
        }),
        latticeui::text::SystemText::new(),
    );
    let mut renderer = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).unwrap();
    let node = rt.view().doc.children(rt.view().doc.root())[0];
    assert!(rt.view_mut().scroll_to_index(node, 89_013));
    assert!(rt.view().hit_test(30., 100.).is_some());
    for scale in [1, 2] {
        let surface = SurfaceInfo::new(200 * scale, 150 * scale, scale as f32, Rgba::WHITE);
        assert_parity(
            &mut renderer,
            &rt.view().frame().unwrap().display_list,
            surface,
            2,
            "virtual rows",
        );
    }
}

#[test]
fn wrapped_lines_reach_both_renderers() {
    let mut d = Document::new();
    let p = d.append(d.root(), Element::new("div"));
    d.append_text(p, "ab");
    let s = d.append(p, Element::new("span"));
    d.append_text(s, "cdefghij");
    let mut sty = Stylist::new(MediaEnv::default());
    sty.add_stylesheet(Stylesheet::parse("div{font-family:'Wrap Fixture';font-size:20px;line-height:24px;width:61px;overflow-wrap:anywhere;overflow:hidden}"));
    let mut text = latticeui::text::SystemText::new();
    assert_eq!(
        text.register_font(include_bytes!("fonts/wrap.ttf").to_vec()),
        1
    );
    let f = latticeui::render(&d, &sty, (100.0, 80.0), &mut text).unwrap();
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    for scale in [1, 2] {
        let surface = SurfaceInfo::new(100 * scale, 80 * scale, scale as f32, Rgba::WHITE);
        let frame = assert_parity(&mut renderer, &f.display_list, surface, 2, "wrapped spans");
        let ink = |x: usize, y: usize| {
            frame.premul_bgra()[4 * (y * scale * surface.width + x * scale)] < 128
        };
        for y in [10, 34] {
            for x in [2, 14, 26, 38, 50] {
                assert!(ink(x, y));
            }
        }
        assert!(!ink(62, 10) && !ink(2, 58));
    }
}

#[test]
fn css_layers_and_inline_images_match_at_both_scales() {
    let mut d = Document::new();
    let n = d.append(d.root(), Element::new("div"));
    d.append(n, Element::new("section"));
    d.append(d.root(), Element::new("aside"));
    let mut sty = Stylist::new(MediaEnv::default());
    sty.add_stylesheet(Stylesheet::parse(r#"div{position:absolute;left:4px;top:3px;width:40px;height:20px;clip:rect(0,39px,auto,1px);background:red;filter:brightness(.5);mask-image:linear-gradient(to left,transparent,black 10px,black calc(100% - 10px),transparent)}
 section{height:20px;background:url("data:image/svg+xml,%3Csvg viewBox='0 0 8 8'%3E%3Cpath fill='%23fff' d='M0 0H8V8H0Z'/%3E%3C/svg%3E") center / 8px 8px no-repeat}
 aside{position:absolute;top:28px;width:40px;height:16px;background:linear-gradient(to right,black 50%,white 50%)}
 aside::before{content:'';display:block;width:40px;height:16px;backdrop-filter:blur(3px)}"#));
    let f = latticeui::render(&d, &sty, (64., 48.), &mut FixedAdvance).unwrap();
    let mut renderer = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).unwrap();
    for scale in [1, 2] {
        let surface = SurfaceInfo::new(64 * scale, 48 * scale, scale as f32, Rgba::TRANSPARENT);
        let frame = assert_parity(&mut renderer, &f.display_list, surface, 2, "CSS effects");
        let pixels = frame.premul_bgra();
        let at = |x: usize, y: usize| {
            let i = 4 * (y * scale * surface.width + x * scale);
            &pixels[i..i + 4]
        };
        assert_eq!(at(4, 8), [0; 4]);
        assert!(at(24, 12)[0].abs_diff(128) <= 1);
        assert!(at(15, 8)[2].abs_diff(128) <= 1);
        assert!((100..150).contains(&at(9, 8)[3]));
        assert!((80..128).contains(&at(19, 36)[0]));
    }
}

#[test]
fn conic_gradient_has_a_clockwise_hard_edge() {
    let mut d = Document::new();
    d.append(d.root(), Element::new("div"));
    let mut s = Stylist::new(MediaEnv::default());
    s.add_stylesheet(Stylesheet::parse("div{width:32px;height:32px;border-radius:50%;--sweep:25%;background:conic-gradient(red var(--sweep),blue 0)}"));
    let f = latticeui::render(&d, &s, (32., 32.), &mut FixedAdvance).unwrap();
    let mut g = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).unwrap();
    for scale in [1, 2] {
        let result = assert_parity(
            &mut g,
            &f.display_list,
            SurfaceInfo::new(32 * scale, 32 * scale, scale as f32, Rgba::WHITE),
            2,
            "conic",
        );
        assert_eq!(result.pixel(21 * scale, 10 * scale), [255, 0, 0, 255]);
        assert_eq!(result.pixel(10 * scale, 10 * scale), [0, 0, 255, 255]);
    }
}

#[test]
fn exhausted_layer_pool_never_draws_the_unmasked_group() {
    let mut d = Document::new();
    d.append(d.root(), Element::new("div"));
    let mut s = Stylist::new(MediaEnv::default());
    s.add_stylesheet(Stylesheet::parse("div{width:32px;height:32px;background:red;mask-image:linear-gradient(transparent,transparent)}"));
    let f = latticeui::render(&d, &s, (32., 32.), &mut FixedAdvance).unwrap();
    let mut g = GpuRenderer::with_limits(GpuFormat::Bgra8Unorm, 256, 32).unwrap();
    let surface = SurfaceInfo::new(32, 32, 1., Rgba::WHITE);
    assert!(matches!(
        g.render_offscreen(&f.display_list, surface),
        Err(GpuError::OutOfMemory(_))
    ));
    let normal = g
        .render_offscreen(&DisplayList::default(), surface)
        .unwrap();
    assert_eq!(normal.pixel(10, 10), [255; 4]);
}

#[test]
fn webkit_scrollbar_track_and_inset_thumb_reach_both_renderers() {
    let mut d = Document::new();
    let n = d.append(d.root(), Element::new("div"));
    d.append(n, Element::new("section"));
    let mut s = Stylist::new(MediaEnv::default());
    s.add_stylesheet(Stylesheet::parse("div{overflow:auto;width:80px;height:100px}section{height:400px}div::-webkit-scrollbar{width:12px}div::-webkit-scrollbar-track{background:blue}div::-webkit-scrollbar-thumb{border:4px solid transparent;border-radius:20px;background:red;background-clip:padding-box}"));
    let f = latticeui::render(&d, &s, (80., 100.), &mut FixedAdvance).unwrap();
    let mut g = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).unwrap();
    for scale in [1, 2] {
        let surface = SurfaceInfo::new(80 * scale, 100 * scale, scale as f32, Rgba::WHITE);
        let b = assert_parity(&mut g, &f.display_list, surface, 2, "scrollbar parts").premul_bgra();
        for (x, y, expected) in [
            (74, 12, [0, 0, 255, 255]),
            (69, 12, [255, 0, 0, 255]),
            (74, 76, [255, 0, 0, 255]),
        ] {
            let i = (y * surface.width + x) * scale * 4;
            assert_eq!(b[i..i + 4], expected);
        }
    }
}

#[test]
fn nested_allocation_failure_releases_the_frame_budget() {
    let surface = SurfaceInfo::new(64, 64, 1., Rgba::WHITE);
    let frame = |css: &str| {
        let mut d = Document::new();
        let host = d.append(d.root(), Element::new("div"));
        d.append(host, Element::new("section"));
        let mut sty = Stylist::new(MediaEnv::default());
        sty.add_stylesheet(Stylesheet::parse(css));
        latticeui::render(&d, &sty, (64., 64.), &mut FixedAdvance)
            .unwrap()
            .display_list
    };
    let small = frame("div{width:12px;height:12px;background:red;filter:brightness(.5)}");
    for (effect, cap) in [
        ("filter:brightness(.5)", 16384),
        ("backdrop-filter:blur(2px)", 32768),
    ] {
        let mut g = GpuRenderer::with_limits(GpuFormat::Bgra8Unorm, 256, cap).unwrap();
        let big = frame(&format!(
            "div{{width:64px;height:64px;background:blue;opacity:.5}}section{{width:64px;height:64px;background:red;{effect}}}"
        ));
        assert!(
            matches!(
                g.render_offscreen(&big, surface),
                Err(GpuError::OutOfMemory(_))
            ),
            "{effect}"
        );
        assert_eq!(g.layer_pool_vram_bytes(), 0, "{effect}");
        let result = g.render_offscreen(&small, surface).unwrap();
        assert!(result.pixel(4, 4)[0].abs_diff(128) <= 1);
    }
}

#[test]
fn translated_backdrop_samples_and_covers_the_same_pixels() {
    let items = list(vec![
        Item::Fill {
            rect: rect(50., 0., 30., 20.),
            radii: Radii::default(),
            color: Rgba::BLACK,
        },
        Item::SetTransform(Matrix([1., 0., 0., 1., 40., 0.])),
        Item::Backdrop {
            rect: rect(0., 0., 20., 20.),
            radii: Radii::default(),
            sigma: 3.,
            own_layer: false,
        },
    ]);
    let mut g = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).unwrap();
    for scale in [1, 2] {
        let result = assert_parity(
            &mut g,
            &items,
            SurfaceInfo::new(80 * scale, 20 * scale, scale as f32, Rgba::WHITE),
            2,
            "translated blur",
        );
        assert!((80..150).contains(&result.pixel(50 * scale, 10 * scale)[0]));
    }
}

fn tile(x: f32, y: f32, width: f32, height: f32, blue: f32) -> Item {
    Item::Fill {
        rect: rect(x, y, width, height),
        radii: Radii([5.0; 4]),
        color: Rgba::new(0.8, 0.25, blue, 1.0),
    }
}

#[test]
fn a_frame_with_layers_and_blur_reaches_the_card_in_one_batch() {
    let layers = vec![
        tile(4.0, 4.0, 60.0, 40.0, 0.1),
        Item::PushLayer { opacity: 0.5 },
        tile(10.0, 10.0, 50.0, 40.0, 0.4),
        Item::PushLayer { opacity: 0.6 },
        tile(20.0, 16.0, 60.0, 30.0, 0.7),
        Item::PopLayer,
        tile(30.0, 30.0, 40.0, 20.0, 0.9),
        Item::PopLayer,
        tile(70.0, 8.0, 20.0, 40.0, 0.3),
        Item::PushLayer { opacity: 0.8 },
        tile(60.0, 40.0, 30.0, 16.0, 0.6),
        Item::PopLayer,
    ];
    let mut blurred = layers.clone();
    blurred.push(Item::Backdrop {
        rect: rect(24.0, 12.0, 48.0, 36.0),
        radii: Radii([6.0; 4]),
        sigma: 3.0,
        own_layer: false,
    });
    blurred.push(tile(40.0, 20.0, 12.0, 12.0, 1.0));
    let surface = SurfaceInfo::new(96, 64, 1.0, Rgba::WHITE);
    let mut renderer = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).unwrap();
    for (items, label) in [(layers, "layers"), (blurred, "layers and blur")] {
        let before = renderer.submissions();
        assert_parity(&mut renderer, &list(items), surface, 2, label);
        assert_eq!(renderer.submissions() - before, 1, "{label}");
    }
}

#[test]
fn layers_that_push_each_other_out_of_memory_keep_their_pictures() {
    let cap = 8 * 1024;
    let mut items = Vec::new();
    for row in 0..3 {
        let y = row as f32 * 44.0;
        for (x, width, height) in [(2.0, 40.0, 40.0), (46.0, 60.0, 20.0)] {
            items.push(tile(x + 6.0, y + 6.0, 20.0, 12.0, 0.9));
            items.push(Item::PushLayer { opacity: 0.5 });
            items.push(tile(x, y + 2.0, width, height, row as f32 * 0.4));
            items.push(Item::PopLayer);
        }
    }
    items.push(Item::Backdrop {
        rect: rect(20.0, 90.0, 70.0, 20.0),
        radii: Radii::default(),
        sigma: 2.0,
        own_layer: false,
    });
    let surface = SurfaceInfo::new(112, 136, 1.0, Rgba::WHITE);
    let without_blur = list(items[..items.len() - 1].to_vec());
    let mut renderer = GpuRenderer::with_limits(GpuFormat::Bgra8Unorm, 256, cap).unwrap();
    assert_parity(&mut renderer, &without_blur, surface, 2, "crowded layers");
    assert!(renderer.submissions() > 1);
    assert!(renderer.layer_pool_vram_bytes() <= cap);

    let whole = 112 * 136 * 4;
    let mut renderer = GpuRenderer::with_limits(GpuFormat::Bgra8Unorm, 256, whole + cap).unwrap();
    assert_parity(&mut renderer, &list(items), surface, 2, "crowded blur");
    assert!(renderer.submissions() > 1);
    assert!(renderer.layer_pool_vram_bytes() <= whole + cap);
}

#[test]
fn a_full_atlas_keeps_the_pictures_inside_layers() {
    use latticeui::gpu::MAX_LAYER_VRAM_BYTES;
    use latticeui::svg::Drawing;
    use std::sync::Arc;

    let mut items = Vec::new();
    for i in 0..24 {
        if i % 3 == 0 {
            items.push(Item::PushLayer { opacity: 0.6 });
        }
        items.push(Item::Graphic(Box::new(Drawing {
            graphic: Arc::new(logo(48, i * 10)),
            map: Matrix([
                0.5,
                0.0,
                0.0,
                0.5,
                f64::from(i % 6) * 26.0,
                f64::from(i / 6) * 26.0,
            ]),
            paints: Vec::new(),
        })));
        if i % 3 == 1 {
            items.push(Item::PopLayer);
        }
    }
    let surface = SurfaceInfo::new(160, 108, 1.0, Rgba::WHITE);
    let mut renderer =
        GpuRenderer::with_limits(GpuFormat::Rgba8Unorm, 128, MAX_LAYER_VRAM_BYTES).unwrap();
    assert_parity(
        &mut renderer,
        &list(items),
        surface,
        2,
        "layers, full atlas",
    );
    assert!(renderer.atlas_evictions() >= 1);
}

#[test]
fn a_frame_with_too_many_parts_for_one_batch_keeps_them_all() {
    use latticeui::gpu::MAX_PRIMITIVES_PER_FRAME;

    let (width, height) = (320, 240);
    let mut items = vec![Item::PushClip {
        rect: rect(3.5, 3.5, 313.0, 233.0),
        radii: Radii([40.0; 4]),
    }];
    for i in 0..width * height {
        if i == 9_000 {
            items.push(Item::PushLayer { opacity: 0.5 });
        }
        if i == 71_000 {
            items.push(Item::PopLayer);
        }
        items.push(Item::Fill {
            rect: rect((i % width) as f32, (i / width) as f32, 1.0, 1.0),
            radii: Radii::default(),
            color: Rgba::new((i % 7) as f32 / 7.0, (i % 11) as f32 / 11.0, 0.5, 1.0),
        });
    }
    items.push(Item::PopClip);
    assert!(items.len() > MAX_PRIMITIVES_PER_FRAME);
    let surface = SurfaceInfo::new(width, height, 1.0, Rgba::WHITE);
    let mut renderer = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).unwrap();
    assert_parity(&mut renderer, &list(items), surface, 2, "crowded frame");
    assert_eq!(renderer.submissions(), 2);
}

#[test]
fn cached_sdf_bind_group_reuses_steady_buffers_and_rebuilds_on_growth() {
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let surface = SurfaceInfo::new(128, 96, 1.0, Rgba::WHITE);
    let small = list(vec![Item::Fill {
        rect: rect(8.0, 8.0, 40.0, 24.0),
        radii: Radii([4.0; 4]),
        color: Rgba::new(0.2, 0.5, 0.8, 1.0),
    }]);

    assert_parity(&mut renderer, &small, surface, 2, "initial steady draw");
    assert_eq!(renderer.sdf_bind_group_rebuilds(), 1);

    assert_parity(&mut renderer, &small, surface, 2, "second steady draw");
    assert_eq!(renderer.sdf_bind_group_rebuilds(), 1);

    let many_items: Vec<Item> = (0..100)
        .map(|i| Item::Fill {
            rect: rect((i % 10) as f32 * 12.0, (i / 10) as f32 * 9.0, 10.0, 7.0),
            radii: Radii([2.0; 4]),
            color: Rgba::new(0.15, 0.35 + (i % 5) as f32 * 0.1, 0.7, 0.9),
        })
        .collect();
    let large = list(many_items);
    assert_parity(&mut renderer, &large, surface, 2, "grown buffer draw");
    assert_eq!(renderer.sdf_bind_group_rebuilds(), 2);

    assert_parity(
        &mut renderer,
        &large,
        surface,
        2,
        "steady after buffer growth",
    );
    assert_eq!(renderer.sdf_bind_group_rebuilds(), 2);
}

#[test]
fn svg_fingerprint_and_quantized_keys_avoid_atlas_thrash_and_normalize_neg_zero() {
    use latticeui::svg::{Drawing, Graphic, Paint, Shape, ShapePaint, ViewBox};
    use std::sync::Arc;

    let pos_g = Arc::new(
        Graphic::new(ViewBox::new(0.0, 0.0, 24.0, 24.0).unwrap())
            .with(
                Shape::path("M4 12 L10 18 L20 6")
                    .unwrap()
                    .fill(Paint::None)
                    .stroke(Paint::CurrentColor),
            )
            .unwrap(),
    );
    let neg_g = Arc::new(
        Graphic::new(ViewBox::new(-0.0, -0.0, 24.0, 24.0).unwrap())
            .with(
                Shape::path("M4 12 L10 18 L20 6")
                    .unwrap()
                    .fill(Paint::None)
                    .stroke(Paint::CurrentColor),
            )
            .unwrap(),
    );
    assert_eq!(pos_g.fingerprint(), neg_g.fingerprint());

    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let surface = SurfaceInfo::new(96, 96, 1.0, Rgba::WHITE);
    let paints = vec![ShapePaint {
        fill: None,
        stroke: Some(latticeui::svg::StrokePaint {
            color: Rgba::new(0.1, 0.3, 0.7, 1.0),
            width: 2.0,
            cap: latticeui::svg::LineCap::Round,
            join: latticeui::svg::LineJoin::Round,
        }),
    }];

    let make_dl = |tx: f64, ty: f64, g: &Arc<Graphic>| {
        list(vec![Item::Graphic(Box::new(Drawing {
            graphic: g.clone(),
            map: Matrix([1.0, 0.0, 0.0, 1.0, tx, ty]),
            paints: paints.clone(),
        }))])
    };

    assert_parity(
        &mut renderer,
        &make_dl(12.0, 14.0, &pos_g),
        surface,
        2,
        "svg base",
    );
    let entries_after_first = renderer.atlas_entry_count();
    assert_eq!(entries_after_first, 1);

    for step in 0..20 {
        let jitter = (step as f64 - 10.0) * 1e-4;
        let g = if step % 2 == 0 { &pos_g } else { &neg_g };
        let dl = make_dl(12.0 + step as f64 + jitter, 14.0 - 0.0 + jitter, g);
        assert_parity(&mut renderer, &dl, surface, 2, "svg jittered integer shift");
    }
    assert_eq!(renderer.atlas_entry_count(), entries_after_first);
    assert_eq!(renderer.atlas_evictions(), 0);
}

#[test]
fn pure_translation_binary_gradient_and_shader_nan_guards_match_cpu() {
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let stops: Vec<GradientStop> = (0..100)
        .map(|i| {
            let at = if i == 50 { 0.5 } else { i as f32 / 99.0 };
            GradientStop {
                color: Rgba::new(at, 1.0 - at, 0.35, 0.85),
                at,
            }
        })
        .collect();
    let dl = list(vec![
        Item::SetTransform(Matrix([1.0, 0.0, 0.0, 1.0, 13.5, 9.25])),
        Item::Fill {
            rect: rect(4.0, 4.0, 44.0, 26.0),
            radii: Radii([8.0, 4.0, 10.0, 6.0]),
            color: Rgba::new(0.2, 0.65, 0.4, 0.9),
        },
        Item::Border {
            rect: rect(54.0, 4.0, 40.0, 26.0),
            radii: Radii([7.0; 4]),
            widths: [3.0, 2.0, 4.0, 2.0],
            colors: [
                Rgba::new(0.8, 0.1, 0.1, 1.0),
                Rgba::new(0.1, 0.8, 0.1, 1.0),
                Rgba::new(0.1, 0.1, 0.8, 1.0),
                Rgba::new(0.8, 0.6, 0.1, 1.0),
            ],
        },
        Item::SetTransform(Matrix::ID),
        Item::LinearGradient {
            rect: rect(6.0, 46.0, 116.0, 20.0),
            radii: Radii([5.0; 4]),
            angle_deg: 90.0,
            stops,
        },
        Item::ConicGradient {
            rect: rect(10.0, 72.0, 21.0, 21.0),
            radii: Radii::default(),
            angle_deg: 23.0,
            stops: vec![
                GradientStop {
                    color: Rgba::new(0.9, 0.2, 0.1, 1.0),
                    at: 0.0,
                },
                GradientStop {
                    color: Rgba::new(0.1, 0.3, 0.9, 1.0),
                    at: 1.0,
                },
            ],
        },
    ]);
    let surface = SurfaceInfo::new(129, 101, 1.0, Rgba::WHITE);
    assert_parity(
        &mut renderer,
        &dl,
        surface,
        2,
        "pure translate and binary gradient",
    );

    let underflow = list(vec![
        Item::SetTransform(Matrix([1.0e14, 0.0, 0.0, 1.0e14, -0.5e14, -0.5e14])),
        Item::Fill {
            rect: rect(0.0, 0.0, 1.0, 1.0),
            radii: Radii::default(),
            color: Rgba::new(0.1, 0.2, 0.3, 1.0),
        },
    ]);
    let underflow_frame = assert_parity(
        &mut renderer,
        &underflow,
        SurfaceInfo::new(32, 32, 1.0, Rgba::WHITE),
        2,
        "underflowing inverse scale",
    );
    let px = underflow_frame.pixel(16, 16);
    assert!(
        px[0] < 40 && (40..=65).contains(&px[1]) && (65..=90).contains(&px[2]),
        "expected dark fill at (16, 16), got {px:?}"
    );
}

#[test]
fn transformed_glyph_quantized_keys_avoid_atlas_thrash_and_match_cpu() {
    use latticeui::text::SystemText;

    let css = "html, body { margin: 0; font-family: sans-serif; font-size: 16px; color: #1b2230 }";
    let mut doc = Document::new();
    let div = doc.append(doc.root(), Element::new("div"));
    doc.append_text(div, "Lattice 123");
    let mut stylist = Stylist::new(MediaEnv {
        width: 240.0,
        height: 80.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut text = SystemText::new();
    let rendered = latticeui::render(&doc, &stylist, (240.0, 80.0), &mut text).expect("render");
    let glyph_item = rendered
        .display_list
        .items
        .into_iter()
        .find(|item| matches!(item, Item::Glyphs { .. }))
        .expect("shaped glyph item");

    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let surface = SurfaceInfo::new(240, 80, 1.0, Rgba::WHITE);

    let first = list(vec![
        Item::SetTransform(Matrix([1.0, 0.0, 0.0, 1.0, 8.0, 12.0])),
        glyph_item.clone(),
    ]);
    assert_parity(&mut renderer, &first, surface, 2, "transformed glyphs base");
    let entries_after_first = renderer.atlas_entry_count();
    assert!(entries_after_first > 0);

    for step in 0..16 {
        let zero = if step % 2 == 0 { -0.0 } else { 0.0 };
        let dl = list(vec![
            Item::SetTransform(Matrix([1.0, zero, zero, 1.0, 8.0 + step as f64, 12.0])),
            glyph_item.clone(),
        ]);
        assert_parity(
            &mut renderer,
            &dl,
            surface,
            2,
            "transformed glyphs integer shift",
        );
    }
    assert_eq!(renderer.atlas_entry_count(), entries_after_first);
    assert_eq!(renderer.atlas_evictions(), 0);

    let single_glyph = match glyph_item {
        Item::Glyphs {
            color, mut runs, ..
        } => {
            runs.truncate(1);
            let run = &mut runs[0];
            run.glyphs.truncate(1);
            run.glyphs[0].x = 0.0;
            run.glyphs[0].y = 0.0;
            Item::Glyphs {
                x: 0.0,
                y: 0.0,
                color,
                runs,
            }
        }
        _ => unreachable!(),
    };
    let mut single_renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let base_single = list(vec![
        Item::SetTransform(Matrix([1.0, 0.0, 0.0, 1.0, 20.0, 32.0])),
        single_glyph.clone(),
    ]);
    assert_parity(
        &mut single_renderer,
        &base_single,
        surface,
        2,
        "single transformed glyph base",
    );
    let single_entries = single_renderer.atlas_entry_count();
    assert_eq!(single_entries, 1);

    for step in 0..11 {
        let jitter = (step as f64 - 5.0) * 1e-4;
        let zero = if step % 2 == 0 { -0.0 } else { 0.0 };
        let dl = list(vec![
            Item::SetTransform(Matrix([
                1.0,
                zero,
                zero,
                1.0,
                20.0 + step as f64 + jitter,
                32.0 + jitter,
            ])),
            single_glyph.clone(),
        ]);
        assert_parity(
            &mut single_renderer,
            &dl,
            surface,
            2,
            "single transformed glyph sub-bin jitter",
        );
    }
    assert_eq!(single_renderer.atlas_entry_count(), single_entries);
    assert_eq!(single_renderer.atlas_evictions(), 0);
}

#[test]
fn offscreen_readback_staging_is_allocated_lazily() {
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let surface = SurfaceInfo::new(80, 60, 1.0, Rgba::WHITE);
    let dl = list(vec![Item::Fill {
        rect: rect(10.0, 10.0, 50.0, 30.0),
        radii: Radii([6.0; 4]),
        color: Rgba::new(0.3, 0.4, 0.85, 1.0),
    }]);

    let (no_frame, _) = renderer
        .render_offscreen_profiled(&dl, surface, false)
        .expect("no-readback render");
    assert!(no_frame.is_none());
    assert_eq!(renderer.offscreen_staging_bytes(), 0);

    let (with_frame, _) = renderer
        .render_offscreen_profiled(&dl, surface, true)
        .expect("readback render");
    assert!(renderer.offscreen_staging_bytes() > 0);
    let expected = renderer
        .render_offscreen(&dl, surface)
        .expect("regular offscreen");
    assert_eq!(with_frame.unwrap().bytes, expected.bytes);
}

#[test]
fn oversized_effect_stops_and_backdrop_blur_clamp_within_blit_uniform() {
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let surface = SurfaceInfo::new(64, 64, 1.0, Rgba::WHITE);
    let stop_list: Vec<String> = (0..32)
        .map(|i| {
            let pct = i * 100 / 31;
            let alpha = if i % 2 == 0 { 1.0 } else { 0.2 };
            format!("rgba(0,0,0,{alpha}) {pct}%")
        })
        .collect();
    let css = format!(
        "div{{width:64px;height:64px;background:red;mask-image:linear-gradient(90deg,{})}}",
        stop_list.join(",")
    );
    let mut d = Document::new();
    d.append(d.root(), Element::new("div"));
    let mut sty = Stylist::new(MediaEnv::default());
    sty.add_stylesheet(Stylesheet::parse(&css));
    let mut dl = latticeui::render(&d, &sty, (64.0, 64.0), &mut FixedAdvance)
        .unwrap()
        .display_list;
    dl.items.push(Item::Backdrop {
        rect: rect(12.0, 12.0, 32.0, 32.0),
        radii: Radii([6.0; 4]),
        sigma: 250.0,
        own_layer: false,
    });
    renderer.render_offscreen(&dl, surface).expect(
        "clamped effect stops and huge backdrop blur must succeed without validation error",
    );
}

#[test]
fn unclosed_push_clip_inside_layer_does_not_leak_after_pop_layer() {
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let surface = SurfaceInfo::new(80, 40, 1.0, Rgba::WHITE);
    let dl = list(vec![
        Item::PushLayer { opacity: 0.6 },
        Item::PushClip {
            rect: rect(0.0, 0.0, 20.0, 40.0),
            radii: Radii::default(),
        },
        Item::Fill {
            rect: rect(0.0, 0.0, 40.0, 40.0),
            radii: Radii::default(),
            color: Rgba::new(0.1, 0.3, 0.8, 1.0),
        },
        Item::PopLayer,
        Item::Fill {
            rect: rect(45.0, 8.0, 24.0, 24.0),
            radii: Radii::default(),
            color: Rgba::new(0.85, 0.15, 0.15, 1.0),
        },
    ]);
    let frame = assert_parity(
        &mut renderer,
        &dl,
        surface,
        2,
        "unclosed clip inside layer does not leak",
    );
    let right_px = frame.pixel(55, 20);
    assert!(
        right_px[0] > 200 && right_px[1] < 60,
        "expected unclipped red fill after PopLayer, got {right_px:?}"
    );
}

#[test]
fn session_scrub_clears_gpu_caches_layers_and_allows_clean_lock_screen() {
    use latticeui::svg::{Drawing, Graphic, Paint, Shape, ShapePaint, ViewBox};
    use std::sync::Arc;

    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let surface = SurfaceInfo::new(96, 64, 1.0, Rgba::WHITE);
    let icon = Arc::new(
        Graphic::new(ViewBox::new(0.0, 0.0, 16.0, 16.0).unwrap())
            .with(
                Shape::circle(8.0, 8.0, 6.0)
                    .unwrap()
                    .fill(Paint::CurrentColor)
                    .stroke(Paint::None),
            )
            .unwrap(),
    );
    let unlocked = list(vec![
        Item::PushLayer { opacity: 0.7 },
        Item::Fill {
            rect: rect(4.0, 4.0, 48.0, 32.0),
            radii: Radii([4.0; 4]),
            color: Rgba::new(0.2, 0.5, 0.85, 1.0),
        },
        Item::Graphic(Box::new(Drawing {
            graphic: icon,
            map: Matrix([1.0, 0.0, 0.0, 1.0, 10.0, 10.0]),
            paints: vec![ShapePaint {
                fill: Some(Rgba::new(0.9, 0.2, 0.2, 1.0)),
                stroke: None,
            }],
        })),
        Item::PopLayer,
    ]);
    assert_parity(&mut renderer, &unlocked, surface, 2, "before scrub");
    assert!(renderer.atlas_entry_count() > 0);
    assert!(renderer.layer_pool_vram_bytes() > 0);
    assert!(renderer.offscreen_staging_bytes() > 0);
    let rebuilds_before = renderer.sdf_bind_group_rebuilds();

    renderer.scrub_session();
    assert_eq!(renderer.atlas_entry_count(), 0);
    assert_eq!(renderer.layer_pool_vram_bytes(), 0);
    assert_eq!(renderer.offscreen_staging_bytes(), 0);

    let lock_screen = list(vec![Item::Fill {
        rect: rect(12.0, 12.0, 72.0, 40.0),
        radii: Radii([8.0; 4]),
        color: Rgba::new(0.12, 0.14, 0.18, 1.0),
    }]);
    assert_parity(&mut renderer, &lock_screen, surface, 2, "after scrub");
    assert!(renderer.sdf_bind_group_rebuilds() > rebuilds_before);
}

#[test]
fn skipping_hidden_parts_draws_the_same_picture() {
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut roll = |sides: u32| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % u64::from(sides)) as f32
    };
    for scene in 0..120 {
        let scale = [1.0, 1.25, 2.0][scene % 3];
        let mut items = Vec::new();
        let (mut clips, mut layers) = (0, Vec::new());
        for _ in 0..14 {
            let whole = roll(4) == 0.0;
            let area = if whole {
                rect(0.0, 0.0, 200.0, 160.0)
            } else {
                rect(
                    roll(120) - 10.0 + roll(4) / 4.0,
                    roll(100) - 10.0 + roll(4) / 4.0,
                    20.0 + roll(150),
                    20.0 + roll(130),
                )
            };
            let radii =
                Radii([[0.0f32, 0.0, 9.0, 24.0][roll(4) as usize].min(area.height / 2.0); 4]);
            let alpha = [1.0, 1.0, 1.0, 0.4][roll(4) as usize];
            let color = Rgba::new(
                roll(256) / 255.0,
                roll(256) / 255.0,
                roll(256) / 255.0,
                alpha,
            );
            match roll(9) as u32 {
                0..=3 => items.push(Item::Fill {
                    rect: area,
                    radii,
                    color,
                }),
                4 => items.push(Item::Border {
                    rect: area,
                    radii,
                    widths: [1.0 + roll(3), 1.0, 2.0, 1.0 + roll(5)],
                    colors: [color; 4],
                }),
                5 => items.push(Item::Shadow {
                    rect: area,
                    radii,
                    blur: roll(2) * 6.0,
                    color,
                    inset: roll(4) == 0.0,
                    clip: rect(area.x + 1.0, area.y - 2.0, area.width - 2.0, area.height),
                    clip_radii: radii,
                }),
                6 => {
                    items.push(Item::PushClip { rect: area, radii });
                    clips += 1;
                }
                7 if clips > layers.last().copied().unwrap_or(0) => {
                    items.push(Item::PopClip);
                    clips -= 1;
                }
                7 => {
                    items.push(Item::PushLayer { opacity: 0.6 });
                    layers.push(clips);
                }
                _ => items.push(Item::SetTransform(match roll(4) as u32 {
                    0 => Matrix([1.1, 0.0, 0.0, 0.9, 3.0, 5.0]),
                    1 => Matrix([1.0, 0.0, 0.0, 1.0, f64::from(roll(40)), 4.0]),
                    _ => Matrix::ID,
                })),
            }
        }
        while let Some(floor) = layers.pop() {
            items.extend((floor..clips).map(|_| Item::PopClip));
            items.push(Item::PopLayer);
            clips = floor;
        }
        items.extend((0..clips).map(|_| Item::PopClip));
        let surface = SurfaceInfo::new(
            (200.0 * scale) as usize,
            (160.0 * scale) as usize,
            scale,
            Rgba::new(0.9, 0.95, 1.0, 1.0),
        );
        let mut everything = vec![Item::PushLayer { opacity: 1.0 }];
        everything.extend(items.iter().cloned());
        everything.push(Item::PopLayer);
        let mut draw = |items| {
            renderer
                .render_offscreen(&list(items), surface)
                .expect("stacked boxes")
                .premul_bgra()
        };
        let (whole, skipped) = (draw(everything), draw(items));
        let worst = whole
            .iter()
            .zip(&skipped)
            .map(|(a, b)| a.abs_diff(*b))
            .max();
        assert!(worst <= Some(1), "stack {scene} differs by {worst:?}");
    }
}

#[test]
fn text_moving_by_tiny_steps_is_drawn_once_for_each_quarter_pixel() {
    use latticeui::text::SystemText;

    let mut doc = Document::new();
    let div = doc.append(doc.root(), Element::new("div"));
    doc.append_text(div, "moving");
    let mut stylist = Stylist::new(MediaEnv::default());
    stylist.add_stylesheet(Stylesheet::parse("div { font-family: sans-serif }"));
    let rendered =
        latticeui::render(&doc, &stylist, (240.0, 80.0), &mut SystemText::new()).expect("render");
    let glyphs = rendered
        .display_list
        .items
        .into_iter()
        .find(|item| matches!(item, Item::Glyphs { .. }))
        .expect("shaped text");
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let surface = SurfaceInfo::new(240, 80, 1.0, Rgba::WHITE);
    for step in 0..400 {
        let at = f64::from(step) * 0.0371;
        let dl = list(vec![
            Item::PushLayer { opacity: 0.8 },
            Item::SetTransform(Matrix([1.0, 0.0, 0.0, 1.0, 5.0 + at, 9.0 + at * 0.7])),
            glyphs.clone(),
            Item::PopLayer,
        ]);
        if step % 40 == 0 {
            assert_parity(&mut renderer, &dl, surface, 2, "moving text");
        } else {
            renderer
                .render_offscreen(&dl, surface)
                .expect("moving text");
        }
    }
    let kept = renderer.atlas_entry_count();
    assert!(
        kept <= "moving".len() * 16,
        "{kept} pictures of six letters"
    );
    renderer.scrub_session();
    assert_eq!(renderer.atlas_entry_count(), 0);
}

#[test]
fn forgotten_moved_text_leaves_the_atlas_at_the_next_frame() {
    use latticeui::text::SystemText;
    use latticeui::ui::{Context, El, Program, Runtime, el};
    use latticeui::view::Action;

    struct Page(bool);
    impl Program for Page {
        type Msg = ();
        fn view(&self) -> El<()> {
            el("div")
                .class("moved")
                .child(el("button").on_click(()).text("ab"))
                .child(el("p").text(if self.0 { "bQz7" } else { "ab" }))
        }
        fn update(&mut self, (): (), cx: &mut Context<()>) {
            self.0 = false;
            cx.forget_text();
        }
    }

    let surface = SurfaceInfo::new(200, 200, 1.0, Rgba::WHITE);
    let page = |shown: bool| {
        let mut stylist = Stylist::new(MediaEnv {
            width: 200.0,
            height: 200.0,
            ..MediaEnv::default()
        });
        stylist.add_stylesheet(Stylesheet::parse(
            ".moved { transform: translate(3.3px, 1.7px) } button, p { font: 14px sans-serif }",
        ));
        Runtime::new(Page(shown), stylist, SystemText::new())
    };
    let draw = |renderer: &mut GpuRenderer, runtime: &mut Runtime<Page, SystemText>| {
        let PreparedFrame::Ready { display_list, .. } = runtime.view_mut().prepare(surface) else {
            panic!("a new frame");
        };
        assert_parity(renderer, display_list, surface, 2, "moved text");
        renderer.atlas_entry_count()
    };
    let mut fresh = GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let hidden = draw(&mut fresh, &mut page(false));
    let mut renderer =
        GpuRenderer::new_headless(GpuFormat::Bgra8Unorm).expect("headless GPU adapter");
    let mut runtime = page(true);
    assert!(draw(&mut renderer, &mut runtime) > hidden);
    let doc = &runtime.view().doc;
    let button = doc
        .descendants(doc.root())
        .into_iter()
        .find(|&n| doc.element(n).is_some_and(|e| e.tag == "button"))
        .unwrap();
    runtime.apply(vec![Action::Click(button)]);
    assert_eq!(draw(&mut renderer, &mut runtime), hidden);
}
