use latticeui::{
    platform::{App, Button, Event, Key, KeyEvent, Modifiers},
    raster::Canvas,
    style::value::Rgba,
    text::SystemText,
    ui::{CollectionOrder, Runtime, Selection, SelectionChange},
};
use sesame_native_ui as sesame;
use std::time::{Duration, Instant};
type Session = Runtime<sesame::Desktop, SystemText>;

fn node(rt: &Session, name: &str) -> usize {
    let doc = &rt.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .find(|&n| {
            doc.element(n)
                .is_some_and(|e| e.id.as_deref() == Some(name))
        })
        .unwrap_or_else(|| panic!("missing {name}"))
}

fn click(rt: &Session, name: &str) -> Vec<Event> {
    let b = rt
        .view()
        .visible_bounds(node(rt, name))
        .unwrap_or_else(|| panic!("not visible: {name}"));
    vec![
        Event::PointerMoved {
            x: b.x + b.width * 0.5,
            y: b.y + b.height * 0.5,
        },
        Event::PointerButton {
            button: Button::Left,
            pressed: true,
        },
        Event::PointerButton {
            button: Button::Left,
            pressed: false,
        },
    ]
}

fn key(key: Key, ctrl: bool) -> Event {
    Event::Key(KeyEvent {
        key,
        modifiers: Modifiers {
            ctrl,
            ..Default::default()
        },
        pressed: true,
        repeat: false,
        text: None,
    })
}

fn input(text: &str) -> Event {
    Event::Key(KeyEvent {
        key: Key::Char(text.chars().next().unwrap()),
        text: Some(text.into()),
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    })
}

fn settle(rt: &mut Session, c: &mut Canvas) {
    rt.advance(Duration::from_secs(2));
    sesame::selection::place_markers(rt);
    rt.draw(c);
}

fn rss() -> usize {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))?
                .split_whitespace()
                .nth(1)?
                .parse()
                .ok()
        })
        .unwrap_or_default()
}

fn compare(rt: &Session, c: &Canvas, old: &[u8], damage: &[latticeui::raster::PixelRect]) {
    let mut fresh = Canvas::new(c.width, c.height, c.scale, Rgba::WHITE);
    fresh.draw(&rt.view().frame().unwrap().display_list);
    let mut a = vec![];
    let mut b = vec![];
    c.write_argb8888(&mut a);
    fresh.write_argb8888(&mut b);
    for (index, (before, after)) in old
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .enumerate()
    {
        if before != after {
            let (x, y) = (index % c.width, index / c.width);
            assert!(
                damage.iter().any(
                    |r| (r.x..r.x + r.width).contains(&x) && (r.y..r.y + r.height).contains(&y)
                ),
                "missing damage at {x},{y}"
            );
        }
    }
    assert!(a == b, "incremental pixels differ from a fresh canvas");
}

fn main() {
    let count: usize = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "2000".into())
        .parse()
        .unwrap();
    let rounds: usize = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "23".into())
        .parse()
        .unwrap();
    assert!(matches!(count, 100 | 2000 | 10000) && rounds > 0);
    let assets = sesame::load(std::path::Path::new(
        &std::env::var_os("SESAME_UI").expect("set SESAME_UI"),
    ))
    .unwrap();
    assert!(assets.font_warnings.is_empty());
    let mut rt = Runtime::new(
        sesame::Desktop::overview(false, true, count),
        sesame::stylist(assets.sheet, 1260., 772., false),
        assets.text,
    );
    rt.track_element_class("entry-row");
    sesame::start(&mut rt);
    let mut c = Canvas::new(1260, 772, 1., Rgba::WHITE);
    settle(&mut rt, &mut c);
    settle(&mut rt, &mut c);
    #[cfg(feature = "gpu")]
    let mut gpu =
        latticeui::gpu::GpuRenderer::new_headless(latticeui::gpu::GpuFormat::Bgra8Unorm).unwrap();
    println!(
        "size round action cpu_ms update_ms patch_ms raster_ms built live handlers rows access rss_kib damage atlas layer_bytes encode_ms wait_ms list_built all_built"
    );
    let mut warm = None;
    for round in 0..rounds {
        let pos = count * 9 / 10 - 9;
        let target = rt.program.shown_indices()[pos];
        let list = node(&rt, "results");
        rt.view_mut().scroll_to_index(list, pos / 2);
        settle(&mut rt, &mut c);
        let order = CollectionOrder::new(0, rt.program.shown_indices().to_vec()).unwrap();
        let mut selection = Selection::default();
        let start = Instant::now();
        assert!(selection.apply(&order, 0, SelectionChange::All));
        let elapsed = start.elapsed().as_secs_f64() * 1000.;
        assert_eq!(selection.keys().len(), count);
        println!("{count} {round} enumerate {elapsed:.6} 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0");
        for name in [
            "wheel",
            "small",
            "burst",
            "reverse",
            "select",
            "toggle",
            "all",
            "uncheck",
            "move",
            "destination",
            "dismiss",
            "cancel",
            "tag",
            "type",
            "submit",
            "lock",
            "unlock",
        ] {
            if name == "toggle" {
                rt.view_mut().scroll_to_index(list, pos / 2);
                settle(&mut rt, &mut c);
            }
            let wheel = |dy| Event::Scroll { dx: 0., dy };
            let events = match name {
                "wheel" => vec![Event::PointerMoved { x: 650., y: 390. }, wheel(180.)],
                "small" => vec![wheel(3.25)],
                "burst" => vec![wheel(6.25); 8],
                "reverse" => vec![wheel(-36.), wheel(16.)],
                "toggle" | "uncheck" => click(&rt, &format!("check-{target}")),
                "all" => click(&rt, "select-all"),
                "dismiss" | "cancel" => vec![key(Key::Escape, false)],
                "type" => vec![input("Travel")],
                "lock" => vec![key(Key::Char('l'), true)],
                "unlock" => vec![input("fictional"), key(Key::Enter, false)],
                _ => click(&rt, name),
            };
            let mut old = vec![];
            if std::env::var_os("CHECK_PIXELS").is_some() {
                c.write_argb8888(&mut old);
            }
            let mut metrics = latticeui::metrics::DispatchMetrics::default();
            let _ = rt.view_mut().take_work();
            let start = Instant::now();
            for e in events {
                sesame::dispatch(&mut rt, &e);
                metrics.accumulate(rt.last_dispatch_metrics());
            }
            sesame::selection::place_markers(&mut rt);
            let damage = rt.draw(&mut c);
            let cpu = start.elapsed();
            let draw = rt.last_draw_metrics().clone();
            let built = metrics.patch_counts.tracked_elements_built;
            let list_built = rt.view_mut().take_work().lists.tracked_elements_built;
            let selected = rt.program.selection().map(|s| s.keys().len());
            match name {
                "toggle" => {
                    assert_eq!(selected, Some(1));
                    assert_eq!(built, 1);
                }
                "all" => assert_eq!(selected, Some(count)),
                "uncheck" | "cancel" => assert_eq!(selected, Some(count - 1)),
                "dismiss" => assert_eq!(rt.view().focused(), Some(node(&rt, "destination"))),
                "submit" => {
                    assert!(selected.is_none());
                    assert!(rt.program.tags(target).unwrap().is_empty());
                    assert!(rt.program.tags(rt.program.shown_indices()[0]).unwrap() == ["Travel"]);
                }
                "lock" => {
                    assert!(selected.is_none());
                    node(&rt, "master-password");
                }
                "unlock" => {
                    node(&rt, "results");
                }
                _ => {}
            }
            if std::env::var_os("CHECK_PIXELS").is_some() {
                compare(&rt, &c, &old, &damage);
            }
            #[cfg(feature = "gpu")]
            let (atlas, bytes, encode, wait) = {
                let (_, g) = gpu
                    .render_offscreen_profiled(
                        &rt.view().frame().unwrap().display_list,
                        c.surface_info(),
                        false,
                    )
                    .unwrap();
                assert!(gpu.layer_pool_vram_bytes() <= gpu.layer_pool_cap_bytes());
                (
                    gpu.atlas_entry_count(),
                    gpu.layer_pool_vram_bytes(),
                    g.encode_submit,
                    g.gpu_wait,
                )
            };
            #[cfg(not(feature = "gpu"))]
            let (atlas, bytes, encode, wait) = (0, 0, Duration::ZERO, Duration::ZERO);
            let access = rt.accessibility("Preview", true).nodes.len();
            let doc = &rt.view().doc;
            let live = doc.descendants(doc.root()).len();
            let rows = if name == "lock" {
                0
            } else {
                doc.children(node(&rt, "results")).len()
            };
            let handlers = rt.mounted_handlers();
            assert!(live < 2000 && access < 1000 && handlers <= live && rows < 40);
            let memory = rss();
            let ms = |t: Duration| t.as_secs_f64() * 1000.;
            println!(
                "{count} {round} {name} {:.6} {:.6} {:.6} {:.6} {built} {live} {handlers} {rows} {access} {memory} {} {atlas} {bytes} {:.6} {:.6} {list_built} {}",
                ms(cpu),
                ms(metrics.update_messages),
                ms(metrics.patch),
                ms(draw.raster),
                damage.len(),
                ms(encode),
                ms(wait),
                built + list_built
            );
            settle(&mut rt, &mut c);
            if name == "all" {
                assert!(rt.draw(&mut c).is_empty());
            }
            if name == "unlock" && round >= 3 {
                let baseline = warm.get_or_insert((live, handlers, rows, memory));
                assert_eq!((live, handlers, rows), (baseline.0, baseline.1, baseline.2));
                assert!(memory < baseline.3 + 32768);
            }
        }
    }
}
