use latticeui::{
    platform::Key,
    ui::{CollectionOrder, Selection, SelectionChange::*},
};
use std::collections::{BTreeSet, HashSet};

#[test]
fn selection_rejects_bad_identity_and_revisions_atomically() {
    assert!(CollectionOrder::new(1, vec![4, 7, 4]).is_none());
    for bad in [None, Some(0), Some(usize::MAX)] {
        assert!(CollectionOrder::from_lookup(1, 3, |p| p + 9, |_| bad).is_none());
    }
    let order = CollectionOrder::from_lookup(4, 5, |p| p + 10, |k| k.checked_sub(10)).unwrap();
    let mut s = Selection::default();
    assert!(s.apply(&order, 4, Replace(13)));
    assert_eq!(order.navigate(13, 2, &Key::Down), Some(14));
    assert_eq!(order.navigate(14, 2, &Key::Right), Some(14));
    let before = s.clone();
    for change in [Toggle(13), Clear, All, Extend(14), Replace(11)] {
        assert!(!s.apply(&order, 3, change));
        assert_eq!(s, before);
    }
    let changed = CollectionOrder::new(5, vec![10, 11, 12, 70, 14]).unwrap();
    assert!(!s.apply(&changed, 5, Extend(13)));
    assert_eq!(s, before);
    assert!(s.apply(&changed, 5, Extend(14)));
    assert_eq!(s.keys(), &HashSet::from([14]));
    assert_eq!(s.anchor(), Some(14));
    assert!(s.apply(&changed, 5, Extend(11)));
    assert_eq!(s.keys(), &HashSet::from([11, 12, 70, 14]));
    s.retain(|k| k != 14);
    assert_eq!(s.anchor(), None);
    assert_eq!(s.focused(), Some(11));
    assert!(s.apply(&CollectionOrder::default(), 0, All));
    assert!(s.keys().is_empty());
}

#[test]
fn deterministic_selection_replay() {
    for seed in [17u64, 413, 8219, 0xc0ffee] {
        let mut rng = seed;
        let mut keys: Vec<_> = (0..63).map(|k| k * 13 + 1).collect();
        let mut rev = 1;
        let mut selection = Selection::default();
        let mut expected = BTreeSet::new();
        let (mut anchor, mut focus) = (None, None);
        for step in 0..3000 {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
            let op = rng >> 60;
            let pos = (rng as usize >> 10) % keys.len();
            let key = keys[pos];
            match op {
                0 => {
                    keys.reverse();
                    rev += 1;
                }
                1 => {
                    keys.rotate_left(pos);
                    rev += 1;
                }
                2 => {
                    keys[pos] = 10000 + step;
                    rev += 1;
                }
                _ => {}
            }
            let order = CollectionOrder::new(rev, keys.clone()).unwrap();
            let change = match op {
                0..=2 => Focus(keys[0]),
                3 => All,
                4 => Clear,
                5 => Replace(key),
                6..=8 => Toggle(key),
                9 => Focus(key),
                _ => Extend(key),
            };
            let stale = rng & 31 == 0;
            assert_eq!(
                selection.apply(&order, rev - u64::from(stale), change),
                !stale
            );
            if !stale {
                match change {
                    All => {
                        expected = keys.iter().copied().collect();
                        anchor = None;
                    }
                    Clear => {
                        expected.clear();
                        anchor = None;
                    }
                    Focus(k) => focus = Some(k),
                    Toggle(k) => {
                        if !expected.remove(&k) {
                            expected.insert(k);
                        }
                        focus = Some(k);
                        anchor = focus;
                    }
                    Replace(k) => {
                        expected = BTreeSet::from([k]);
                        focus = Some(k);
                        anchor = focus;
                    }
                    Extend(k) => {
                        let start = keys
                            .iter()
                            .position(|&id| Some(id) == anchor.or(focus))
                            .unwrap_or(pos);
                        expected.clear();
                        for (i, &id) in keys.iter().enumerate() {
                            if (start <= i && i <= pos) || (pos <= i && i <= start) {
                                expected.insert(id);
                            }
                        }
                        anchor = Some(keys[start]);
                        focus = Some(k);
                    }
                }
            }
            assert_eq!(
                (selection.anchor(), selection.focused()),
                (anchor, focus),
                "seed {seed} step {step}"
            );
            assert_eq!(
                selection.keys().iter().copied().collect::<BTreeSet<_>>(),
                expected,
                "seed {seed} step {step}"
            );
            assert_eq!(
                selection.matching(&order),
                keys.iter().filter(|k| expected.contains(k)).count(),
                "seed {seed} step {step}"
            );
        }
    }
}

#[test]
fn mixed_pixels_and_accessibility_follow_independent_control_state() {
    use latticeui::{
        accesskit::{Action, Toggled},
        css::sheet::{MediaEnv, Stylesheet},
        dom::{Document, Element, State},
        layout::FixedAdvance,
        raster::Canvas,
        style::{cascade::Stylist, value::Rgba},
        view::View,
    };
    let mut doc = Document::new();
    let check = doc.append(
        doc.root(),
        Element::new("input")
            .attr("type", "checkbox")
            .attr("aria-label", "All"),
    );
    let radio = doc.append(
        doc.root(),
        Element::new("input")
            .attr("type", "radio")
            .attr("aria-label", "Radio"),
    );
    let mut css = Stylist::new(MediaEnv {
        width: 64.,
        height: 64.,
        ..Default::default()
    });
    css.add_stylesheet(Stylesheet::parse("input{display:block;width:20px;height:20px;padding:0;accent-color:red} input:is(:checked,:indeterminate){opacity:1} input:indeterminate + input{color:blue}"));
    let mut view = View::new(doc, css, FixedAdvance);
    let mut canvas = Canvas::new(64, 64, 1., Rgba::WHITE);
    view.doc.set_state(radio, State::INDETERMINATE, true);
    for (checked, mixed, aria, disabled, expected) in [
        (false, false, None, false, Toggled::False),
        (false, true, None, false, Toggled::Mixed),
        (true, true, None, true, Toggled::Mixed),
        (true, true, Some("false"), true, Toggled::False),
        (false, true, Some("true"), false, Toggled::True),
        (true, false, None, false, Toggled::True),
        (false, false, Some("mixed"), false, Toggled::Mixed),
    ] {
        view.doc.set_state(check, State::CHECKED, checked);
        view.doc.set_state(check, State::INDETERMINATE, mixed);
        view.doc.set_attr(check, "aria-checked", aria);
        view.doc.set_attr(check, "disabled", disabled.then_some(""));
        view.update().unwrap();
        view.draw(&mut canvas);
        assert_eq!(view.doc.state(check).contains(State::CHECKED), checked);
        assert_eq!(view.doc.is_indeterminate(check), mixed);
        assert!(!view.doc.is_indeterminate(radio));
        assert_eq!(canvas.pixel(4, 4) == [255, 0, 0, 255], checked || mixed);
        if mixed {
            assert_eq!(canvas.pixel(7, 10), [255; 4]);
            assert_eq!(canvas.pixel(7, 7), [255, 0, 0, 255]);
        }
        let tree = view.accessibility("Choices", true);
        let all = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("All"))
            .unwrap();
        assert_eq!(all.1.toggled(), Some(expected));
        if disabled {
            assert!(!all.1.supports_action(Action::Click));
        }
        assert_eq!(
            tree.nodes
                .iter()
                .find(|(_, n)| n.label() == Some("Radio"))
                .unwrap()
                .1
                .toggled(),
            Some(Toggled::False)
        );
        assert_eq!(
            view.frame().unwrap().styles.style(radio),
            view.stylist.compute(&view.doc).style(radio)
        );
    }
    view.stylist.add_stylesheet(Stylesheet::parse("input{appearance:none;display:grid;place-items:center;background:blue}input:is(:checked,:indeterminate){background:red}input:indeterminate::before{content:'';width:10px;height:2px;background:black}"));
    for mixed in [true, false, true, false] {
        view.doc.set_state(check, State::INDETERMINATE, mixed);
        view.update().unwrap();
        let damage = view.draw(&mut canvas);
        assert!(!damage.is_empty());
        assert_eq!(
            canvas.pixel(4, 4),
            if mixed {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        );
        assert_eq!(
            canvas.pixel(10, 10),
            if mixed {
                [0, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        );
        let mut reference = Canvas::new(64, 64, 1., Rgba::WHITE);
        reference.draw(&view.frame().unwrap().display_list);
        for y in 0..64 {
            for x in 0..64 {
                assert_eq!(canvas.pixel(x, y), reference.pixel(x, y));
            }
        }
        assert!(view.draw(&mut canvas).is_empty());
    }
}

#[test]
fn long_shadow_spans_match_independent_coverage_with_fractional_clipping() {
    use latticeui::{
        layout::Rect,
        paint::{DisplayList, Item, Radii},
        raster::Canvas,
        style::value::Rgba,
    };
    for scale in [1., 1.25, 2.] {
        let r = Rect {
            x: 8.25,
            y: 7.5,
            width: 192.25,
            height: 24.25,
        };
        let shape = Rect {
            x: 6.25,
            y: 11.5,
            width: 196.25,
            ..r
        };
        let radius = Radii([8.; 4]);
        let render = |corners| {
            let mut canvas = Canvas::new(450, 120, scale, Rgba::WHITE);
            canvas.draw(&DisplayList {
                items: vec![
                    Item::PushClip {
                        rect: Rect {
                            x: 16.5,
                            y: 1.,
                            width: 184.,
                            height: 48.,
                        },
                        radii: radius,
                    },
                    Item::Shadow {
                        rect: shape,
                        radii: corners,
                        clip: r,
                        clip_radii: radius,
                        blur: 7.,
                        color: Rgba::BLACK,
                        inset: false,
                    },
                    Item::PopClip,
                ],
                hits: vec![],
                warnings: vec![],
            });
            canvas
        };
        let fast = render(radius);
        let left = render(Radii([8., 3., 3., 8.]));
        let right = render(Radii([3., 8., 8., 3.]));
        for y in 0..120 {
            for x in 0..450 {
                let slow = if (x as f32) < 100. * scale {
                    &left
                } else {
                    &right
                };
                assert_eq!(fast.pixel(x, y), slow.pixel(x, y), "{x} {y} {scale}");
            }
        }
    }
}
