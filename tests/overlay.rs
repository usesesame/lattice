use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    layout::FixedAdvance,
    platform::*,
    raster::Canvas,
    style::cascade::Stylist,
    style::value::Rgba,
    ui::*,
};
#[derive(Clone, Copy)]
enum Msg {
    Open(f32, f32),
    Close,
    Behind,
    Inside,
}
struct Demo {
    point: Option<(f32, f32)>,
    behind: usize,
    inside: usize,
}
impl Program for Demo {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        let mut root = el("main").child(el("button").id("behind").on_click(Msg::Behind));
        if let Some((x, y)) = self.point {
            let menu = el("div")
                .id("menu")
                .overlay(Anchor::Point(x, y), Msg::Close)
                .child(el("button").id("inside").on_click(Msg::Inside));
            root = root.child(el("div").class("clip").child(menu));
        }
        root
    }
    fn update(&mut self, msg: Msg, _: &mut Context<Msg>) {
        match msg {
            Msg::Open(x, y) => self.point = Some((x, y)),
            Msg::Close => self.point = None,
            Msg::Behind => self.behind += 1,
            Msg::Inside => self.inside += 1,
        }
    }
}
fn demo(point: Option<(f32, f32)>) -> Runtime<Demo, FixedAdvance> {
    let mut s = Stylist::new(MediaEnv {
        width: 480.,
        height: 320.,
        ..Default::default()
    });
    s.add_stylesheet(Stylesheet::parse("main{height:320px}#behind{position:fixed;left:0;top:0;width:480px;height:320px;background:blue;z-index:9999}.clip{height:2px;overflow:hidden;transform:translateX(40px)}#menu{position:fixed;left:0;top:0;width:104px;background:white;border-radius:8px;box-shadow:0 3px 6px #0004}#inside{width:104px;height:56px;background:red}#inside:hover{background:green}"));
    Runtime::new(
        Demo {
            point,
            behind: 0,
            inside: 0,
        },
        s,
        FixedAdvance,
    )
}
#[test]
fn above_clips_and_fixed_siblings() {
    let mut rt = demo(Some((470., 319.)));
    let mut c = Canvas::new(480, 320, 1., Rgba::WHITE);
    rt.draw(&mut c);
    assert_eq!(c.pixel(425, 290), [255, 0, 0, 255]);
    let n = rt.view().hit_test(425., 290.).unwrap();
    assert_eq!(
        rt.view().doc.element(n).unwrap().id.as_deref(),
        Some("inside")
    );
}
use std::time::Duration;
fn apply(rt: &mut Runtime<Demo, FixedAdvance>, msg: Msg) {
    assert!(rt.sender().send(msg).is_ok());
    rt.advance(Duration::ZERO);
}
fn bytes(c: &Canvas) -> Vec<u8> {
    let mut out = vec![];
    c.write_argb8888(&mut out);
    out
}
fn exact(rt: &Runtime<Demo, FixedAdvance>, c: &Canvas) {
    let s = c.surface_info();
    let mut fresh = Canvas::new(s.width, s.height, s.scale, Rgba::WHITE);
    fresh.draw(&rt.view().frame().unwrap().display_list);
    let (a, b) = (bytes(&fresh), bytes(c));
    assert!(
        a == b,
        "first different byte {:?}",
        a.iter().zip(b).position(|(a, b)| *a != b)
    );
}
fn click(rt: &mut Runtime<Demo, FixedAdvance>, x: f32, y: f32) {
    rt.dispatch(&Event::PointerMoved { x, y });
    for pressed in [true, false] {
        rt.dispatch(&Event::PointerButton {
            button: Button::Left,
            pressed,
        });
    }
}
#[test]
fn isolated_ink_repaints_only_changed_areas() {
    for scale in [1., 1.25, 2.] {
        let mut rt = demo(None);
        let mut c = Canvas::new(
            (480. * scale) as usize,
            (320. * scale) as usize,
            scale,
            Rgba::WHITE,
        );
        rt.draw(&mut c);
        for (x, y) in [(0., 0.), (478., 2.), (478., 319.), (0., 319.)] {
            apply(&mut rt, Msg::Open(x, y));
            let areas = rt.draw(&mut c);
            assert!(!areas.is_empty());
            assert!(
                areas.iter().map(|r| r.width * r.height).sum::<usize>()
                    < c.full().width * c.full().height / 3
            );
            exact(&rt, &c);
            let n = rt
                .view()
                .doc
                .descendants(0)
                .into_iter()
                .find(|&n| {
                    rt.view()
                        .doc
                        .element(n)
                        .is_some_and(|e| e.id.as_deref() == Some("inside"))
                })
                .unwrap();
            let r = rt.view().visible_bounds(n).unwrap();
            assert!(r.x >= 8. && r.y >= 8. && r.x + r.width <= 472. && r.y + r.height <= 312.);
            let id = rt.view().doc.handle(n).unwrap().generation();
            let bounds = rt
                .accessibility("overlay", true)
                .nodes
                .into_iter()
                .find(|(k, _)| k.0 == id)
                .unwrap()
                .1
                .bounds()
                .unwrap();
            assert_eq!((bounds.x0 as f32, bounds.y0 as f32), (r.x, r.y));
            let (px, py) = (r.x + 40., r.y + 28.);
            assert_eq!(rt.view().hit_test(px, py), Some(n));
            assert_ne!(rt.view().hit_test(r.x, r.y), Some(n));
            rt.dispatch(&Event::PointerMoved { x: px, y: py });
            let damage = rt.draw(&mut c);
            assert!(!damage.is_empty() && !damage.contains(&c.full()));
            assert!(rt.view().frame().unwrap().layout_reused);
            exact(&rt, &c);
            let mut rebuilt = demo(Some((x, y)));
            rebuilt.dispatch(&Event::PointerMoved { x: px, y: py });
            let mut full = Canvas::new(c.full().width, c.full().height, scale, Rgba::WHITE);
            rebuilt.draw(&mut full);
            assert!(bytes(&full) == bytes(&c));
        }
        click(&mut rt, 260., 100.);
        assert_eq!(rt.program.behind, 0);
        assert!(rt.program.point.is_none());
        let areas = rt.draw(&mut c);
        assert!(!areas.is_empty() && !areas.contains(&c.full()));
        exact(&rt, &c);
        assert!(rt.draw(&mut c).is_empty());
        assert!(rt.wake().is_none());
    }
}

#[test]
fn animation_matches_fresh_raster_and_gpu() {
    #[cfg(feature = "gpu")]
    let mut gpu =
        latticeui::gpu::GpuRenderer::new_headless(latticeui::gpu::GpuFormat::Bgra8Unorm).unwrap();
    for scale in [1., 1.25, 2.] {
        let mut rt = demo(None);
        rt.view_mut().stylist.add_stylesheet(Stylesheet::parse("@keyframes enter{from{opacity:0;transform:translateY(-3px) scale(.98)}to{opacity:1;transform:none}}#menu{animation:enter 160ms linear both}#inside:focus{outline:2px solid yellow}"));
        let mut c = Canvas::new(
            (480. * scale) as usize,
            (320. * scale) as usize,
            scale,
            Rgba::WHITE,
        );
        rt.draw(&mut c);
        apply(&mut rt, Msg::Open(471., 318.));
        for t in [0, 40, 80, 120, 160, 200] {
            rt.pump(rt.view().origin() + Duration::from_millis(t));
            let damage = rt.draw(&mut c);
            assert!(!damage.contains(&c.full()));
            exact(&rt, &c);
            if t == 80 {
                let p = c.pixel((425. * scale) as usize, (290. * scale) as usize);
                assert!(
                    p[0] > 100 && p[0] < 155 && p[2] > 100 && p[2] < 155,
                    "{p:?}"
                );
            }
            #[cfg(feature = "gpu")]
            {
                let frame = gpu
                    .render_offscreen(&rt.view().frame().unwrap().display_list, c.surface_info())
                    .unwrap();
                let diffs: Vec<_> = frame
                    .premul_bgra()
                    .iter()
                    .zip(bytes(&c))
                    .map(|(a, b)| a.abs_diff(b))
                    .collect();
                let worst = diffs.iter().max().unwrap();
                let outside = diffs.iter().filter(|&&d| d > 2).count();
                println!("scale {scale} ms {t} worst {worst} outside {outside}");
                assert_eq!(outside, 0);
                assert!(gpu.layer_pool_vram_bytes() <= gpu.layer_pool_cap_bytes());
            }
        }
        click(&mut rt, 425., 290.);
        assert_eq!(rt.program.inside, 1);
    }
}

#[test]
fn discard_then_resize_and_close_prepares_current_contents() {
    use latticeui::view::PreparedFrame;
    let mut rt = demo(Some((450., 300.)));
    let mut c = Canvas::new(480, 320, 1., Rgba::WHITE);
    let surface = c.surface_info();
    assert!(matches!(
        rt.prepare(surface),
        Some(PreparedFrame::Ready { .. })
    ));
    assert!(matches!(
        rt.prepare(surface),
        Some(PreparedFrame::Unchanged { .. })
    ));
    rt.dispatch(&Event::Resized {
        width: 240.,
        height: 120.,
        scale: 2.,
    });
    c.ensure(480, 240, 2., Rgba::WHITE);
    let surface = c.surface_info();
    let Some(PreparedFrame::Ready { display_list, .. }) = rt.prepare(surface) else {
        panic!()
    };
    c.draw(display_list);
    assert_eq!(c.pixel(382, 162), [255, 0, 0, 255]);
    apply(&mut rt, Msg::Close);
    let Some(PreparedFrame::Ready { display_list, .. }) = rt.prepare(surface) else {
        panic!()
    };
    c.draw(display_list);
    assert_eq!(c.pixel(382, 162), [0, 0, 255, 255]);
    click(&mut rt, 191., 81.);
    assert_eq!((rt.program.inside, rt.program.behind), (0, 1));
}

#[test]
fn element_anchor_remeasures_and_scrolls_past_disabled_choices() {
    struct Choices(usize);
    impl Program for Choices {
        type Msg = usize;
        fn view(&self) -> El<usize> {
            let mut page = el("main").child(el("button").id("trigger"));
            if self.0 != 0 {
                page = page.child(
                    el("div")
                        .id("options")
                        .overlay(Anchor::Element("trigger".into()), 0)
                        .children((0..self.0).map(|i| {
                            el("button")
                                .id(&format!("item-{i}"))
                                .attr("role", "menuitem")
                                .attr_if("disabled", "", i == 1)
                                .text(format!("Item {i}"))
                        })),
                );
            }
            page
        }
        fn update(&mut self, count: usize, cx: &mut Context<usize>) {
            self.0 = count;
            if count != 0 {
                cx.focus("item-0");
            }
        }
    }
    let mut s = Stylist::new(MediaEnv {
        width: 230.,
        height: 160.,
        ..Default::default()
    });
    s.add_stylesheet(Stylesheet::parse("main{height:140px;overflow:auto}#trigger{position:fixed;left:160px;top:118px;height:26px;width:60px}#options{background:white;width:160px}#options button{display:block;width:140px;height:31px;background:red}"));
    let mut rt = Runtime::new(Choices(0), s, FixedAdvance);
    let mut c = Canvas::new(230, 160, 1., Rgba::WHITE);
    let mut last = 0.;
    let key = |key| {
        Event::Key(KeyEvent {
            key,
            pressed: true,
            repeat: false,
            text: None,
            modifiers: Default::default(),
        })
    };
    for count in [2, 18] {
        assert!(rt.sender().send(count).is_ok());
        rt.advance(Duration::ZERO);
        rt.draw(&mut c);
        let menu = rt.view().doc.parent(rt.view().focused().unwrap()).unwrap();
        let r = rt.view().visible_bounds(menu).unwrap();
        assert!(r.height > last && r.y >= 8. && r.y + r.height <= 152.);
        last = r.height;
    }
    for (k, name) in [
        (Key::Down, "item-2"),
        (Key::End, "item-17"),
        (Key::Home, "item-0"),
        (Key::Escape, "trigger"),
    ] {
        rt.dispatch(&key(k));
        rt.draw(&mut c);
        let v = rt.view();
        let n = v.focused().unwrap();
        assert_eq!(v.doc.element(n).unwrap().id.as_deref(), Some(name));
        let b = v.visible_bounds(n).unwrap();
        assert!(b.height >= 25., "{name} {b:?} {:?}", v.scrollers());
        assert_eq!(v.hit_test(b.x + 5., b.y + 10.), Some(n));
    }
}

#[test]
fn clone_rebinds_overlay_without_reusing_live_handles() {
    let mut rt = demo(Some((470., 319.)));
    let mut c = Canvas::new(480, 320, 1., Rgba::WHITE);
    rt.draw(&mut c);
    let n = rt.view().hit_test(425., 290.).unwrap();
    let original = rt.view().doc.handle(n).unwrap();
    rt.view_mut().doc = rt.view().doc.clone();
    rt.draw(&mut c);
    assert_eq!(rt.view().hit_test(425., 290.), Some(n));
    assert_eq!(c.pixel(425, 290), [255, 0, 0, 255]);
    assert!(rt.view().doc.resolve(original).is_none());
}
