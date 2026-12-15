use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::dom::{Document, Element, NodeId, State};
use latticeui::layout::FixedAdvance;
use latticeui::motion::blink::BlinkSettings;
use latticeui::platform::ime::{ImeEvent, Preedit};
use latticeui::platform::{Event, Key, KeyEvent, Modifiers, Settings};
use latticeui::raster::Canvas;
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::style::computed::ComputedStyle;
use latticeui::style::value::Rgba;
use latticeui::view::{Action, View};
use std::time::Duration;

type V = View<FixedAdvance>;

const BASE: &str = "html, body { margin: 0 } div { width: 40px; height: 20px }";

fn view_with(css: &str, build: impl FnOnce(&mut Document) -> Vec<NodeId>) -> (V, Vec<NodeId>) {
    let mut doc = Document::new();
    let ids = build(&mut doc);
    let mut stylist = Stylist::new(MediaEnv {
        width: 400.0,
        height: 300.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(BASE));
    stylist.add_stylesheet(Stylesheet::parse(css));
    let mut v = View::new(doc, stylist, FixedAdvance);
    v.update().expect("layout");
    (v, ids)
}

fn one(css: &str, class: &str) -> (V, NodeId) {
    let (v, ids) = view_with(css, |d| {
        vec![d.append(d.root(), Element::new("div").class(class))]
    });
    (v, ids[0])
}

fn at(v: &mut V, t: f64) {
    let when = v.origin() + Duration::from_secs_f64(t);
    v.tick(when);
    v.update().expect("layout");
}

fn style(v: &V, n: NodeId) -> ComputedStyle {
    v.frame()
        .and_then(|f| f.styles.style(n))
        .expect("styled")
        .clone()
}

fn bg(v: &V, n: NodeId) -> f32 {
    style(v, n).background_color.r
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 2e-3
}

fn classes(v: &mut V, n: NodeId, names: &str) {
    let list: Vec<String> = names.split_whitespace().map(String::from).collect();
    v.doc.set_classes(n, &list);
}

fn assert_finite(s: &ComputedStyle) {
    let c = |c: Rgba| {
        [c.r, c.g, c.b, c.a]
            .iter()
            .all(|x| x.is_finite() && (0.0..=1.0).contains(x))
    };
    assert!(c(s.color) && c(s.background_color), "colours stay valid");
    assert!(s.opacity.is_finite() && (0.0..=1.0).contains(&s.opacity));
    for sh in &s.box_shadow {
        assert!(sh.x.is_finite() && sh.y.is_finite() && sh.blur >= 0.0 && sh.spread.is_finite());
    }
}

const FADE: &str = ".a { background-color: rgb(0, 0, 0); transition: background-color 1s linear }
.a.on { background-color: rgb(255, 255, 255) }
.a.red { background-color: rgb(255, 0, 0) }
.a.stop { transition: none }
.a.zero { transition-duration: 0s }";

#[test]
fn a_transition_runs_from_the_shown_value_and_ends_exactly() {
    let (mut v, n) = one(FADE, "a");
    at(&mut v, 1.0);
    assert_eq!(v.wake_time(), None, "an idle page wants no wakeup");
    classes(&mut v, n, "a on");
    at(&mut v, 1.0);
    assert_eq!(bg(&v, n), 0.0);
    assert_eq!(v.motion().transition_count(), 1);
    assert_eq!(v.wake_time(), Some(1.0));
    at(&mut v, 1.5);
    assert!(near(bg(&v, n), 0.5), "{}", bg(&v, n));
    at(&mut v, 2.0);
    assert_eq!(bg(&v, n), 1.0);
    assert_eq!(v.motion().transition_count(), 0);
    assert_eq!(v.wake_time(), None, "a finished transition wants no wakeup");
}

#[test]
fn transitions_that_must_not_start() {
    let cases = [
        (
            ".a { background-color: black; transition: background-color 0s } .a.on { background-color: white }",
            "zero duration",
        ),
        (
            ".a { background-color: black; transition: color 1s } .a.on { background-color: white }",
            "not listed",
        ),
        (
            ".a { background-color: black; transition: none } .a.on { background-color: white }",
            "none",
        ),
        (
            ".a { background-color: black; transition: background-color -1s } .a.on { background-color: white }",
            "negative duration is invalid",
        ),
        (
            ".a { background-color: black; transition: background-color 1s -1s } .a.on { background-color: white }",
            "delay cancels the duration",
        ),
        (
            ".a { width: auto; transition: width 1s } .a.on { width: 100px }",
            "auto to a length",
        ),
        (
            ".a { transition: all 1s } .a.on { padding: 10px; transform: translateZ(10px); margin-left: 9px }",
            "properties Lattice cannot interpolate",
        ),
        (
            ".a { background-color: black; transition: transform 1s } .a.on { background-color: white; transform: scaleZ(2) }",
            "transform only",
        ),
    ];
    for (css, why) in cases {
        let (mut v, n) = one(css, "a");
        classes(&mut v, n, "a on");
        at(&mut v, 0.5);
        assert_eq!(v.motion().transition_count(), 0, "{why}");
        assert_eq!(v.wake_time(), None, "{why}");
    }
}

#[test]
fn new_and_reshown_nodes_start_no_transition() {
    let css = ".a { background-color: black; transition: background-color 1s } .a.on { background-color: white } .gone { display: none }";
    let (mut v, ids) = view_with(css, |d| {
        vec![d.append(d.root(), Element::new("div").class("a gone"))]
    });
    let n = ids[0];
    let fresh = v
        .doc
        .append(v.doc.root(), Element::new("div").class("a on"));
    at(&mut v, 0.2);
    assert_eq!(
        v.motion().transition_count(),
        0,
        "an inserted node starts at its value"
    );
    assert_eq!(bg(&v, fresh), 1.0);
    classes(&mut v, n, "a on");
    at(&mut v, 0.4);
    assert_eq!(
        v.motion().transition_count(),
        0,
        "a node shown after display none starts at its value"
    );
    assert_eq!(bg(&v, n), 1.0);
}

#[test]
fn an_interrupted_transition_restarts_from_the_current_value() {
    let (mut v, n) = one(FADE, "a");
    classes(&mut v, n, "a on");
    at(&mut v, 1.0);
    at(&mut v, 1.5);
    classes(&mut v, n, "a red");
    at(&mut v, 1.5);
    let s = style(&v, n).background_color;
    assert!(near(s.r, 0.5) && near(s.g, 0.5));
    at(&mut v, 2.0);
    let s = style(&v, n).background_color;
    assert!(near(s.r, 0.75) && near(s.g, 0.25), "{s:?}");
    at(&mut v, 2.4999);
    assert_eq!(
        v.motion().transition_count(),
        1,
        "the new transition has the full duration"
    );
    at(&mut v, 2.5);
    assert_eq!(style(&v, n).background_color, Rgba::new(1.0, 0.0, 0.0, 1.0));
}

#[test]
fn a_reversed_transition_is_shortened() {
    let (mut v, n) = one(FADE, "a");
    classes(&mut v, n, "a on");
    at(&mut v, 1.0);
    at(&mut v, 1.25);
    classes(&mut v, n, "a");
    at(&mut v, 1.25);
    assert!(near(bg(&v, n), 0.25));
    at(&mut v, 1.375);
    assert!(near(bg(&v, n), 0.125), "{}", bg(&v, n));
    at(&mut v, 1.5);
    assert_eq!(bg(&v, n), 0.0);
    assert_eq!(
        v.motion().transition_count(),
        0,
        "the reversed run lasted a quarter"
    );
}

#[test]
fn a_reversed_transition_scales_a_negative_delay() {
    let css = ".a { background-color: rgb(0, 0, 0); transition: background-color 1s linear -0.4s }
.a.on { background-color: rgb(255, 255, 255) }";
    let (mut v, n) = one(css, "a");
    classes(&mut v, n, "a on");
    at(&mut v, 1.0);
    assert!(near(bg(&v, n), 0.4), "a negative delay starts partway");
    at(&mut v, 1.1);
    assert!(near(bg(&v, n), 0.5));
    classes(&mut v, n, "a");
    at(&mut v, 1.1);
    at(&mut v, 1.3);
    assert!(near(bg(&v, n), 0.1), "{}", bg(&v, n));
    at(&mut v, 1.401);
    assert_eq!(bg(&v, n), 0.0);
}

#[test]
fn changes_during_the_delay() {
    let css = ".a { background-color: rgb(0, 0, 0); transition: background-color 1s linear 1s }
.a.on { background-color: rgb(255, 255, 255) } .a.red { background-color: rgb(255, 0, 0) }";
    let (mut v, n) = one(css, "a");
    classes(&mut v, n, "a on");
    at(&mut v, 1.0);
    assert_eq!(
        v.wake_time(),
        Some(2.0),
        "a delay sets a timer for its start"
    );
    at(&mut v, 1.5);
    assert_eq!(bg(&v, n), 0.0);
    classes(&mut v, n, "a");
    at(&mut v, 1.5);
    assert_eq!(
        v.motion().transition_count(),
        0,
        "back to the start value cancels"
    );
    assert_eq!(v.wake_time(), None);
    classes(&mut v, n, "a on");
    at(&mut v, 2.0);
    classes(&mut v, n, "a red");
    at(&mut v, 2.5);
    assert_eq!(
        v.wake_time(),
        Some(3.5),
        "a third value restarts with the full delay"
    );
    at(&mut v, 4.0);
    let s = style(&v, n).background_color;
    assert!(
        near(s.r, 0.5) && s.g == 0.0,
        "it runs from the start value, {s:?}"
    );
}

#[test]
fn an_animation_in_its_delay_sets_a_timer() {
    let css =
        "@keyframes k { from { opacity: 0 } to { opacity: 1 } } .a { animation: k 1s linear 2s }";
    let (mut v, n) = one(css, "a");
    at(&mut v, 0.5);
    assert_eq!(
        v.wake_time(),
        Some(2.0),
        "a timer for the start and no frames"
    );
    assert_eq!(style(&v, n).opacity, 1.0);
    at(&mut v, 2.5);
    assert!(near(style(&v, n).opacity, 0.5));
    assert_eq!(v.wake_time(), Some(2.5));
}

#[test]
fn hostile_durations_and_delays() {
    let css = ".a { background-color: rgb(0, 0, 0); transition: background-color 1e30s linear }
.a.on { background-color: rgb(255, 255, 255) }
.b { background-color: rgb(0, 0, 0); transition: background-color 1s linear 1e30s }
.b.on { background-color: rgb(255, 255, 255) }
.c { background-color: rgb(0, 0, 0); transition: background-color 1e40s }
.c.on { background-color: rgb(255, 255, 255) }
.d { background-color: rgb(0, 0, 0); opacity: 1; transition-property: background-color, opacity; transition-duration: 1s; transition-timing-function: linear }
.d.on { background-color: rgb(255, 255, 255); opacity: 0 }";
    let (mut v, ids) = view_with(css, |d| {
        ["a", "b", "c", "d"]
            .iter()
            .map(|c| d.append(d.root(), Element::new("div").class(c)))
            .collect()
    });
    for (n, c) in ids.iter().zip(["a on", "b on", "c on", "d on"]) {
        classes(&mut v, *n, c);
    }
    at(&mut v, 1.0);
    at(&mut v, 1.5);
    for &n in &ids {
        assert_finite(&style(&v, n));
    }
    assert!(bg(&v, ids[0]) < 1e-6, "a huge duration barely moves");
    assert_eq!(bg(&v, ids[1]), 0.0, "a huge delay holds the start value");
    assert!(
        near(style(&v, ids[3]).opacity, 0.5),
        "a short duration list repeats"
    );
    at(&mut v, 3.0);
    let w = v.wake_time().expect("the long transition still runs");
    assert!(w.is_finite() && w <= 3.0 + 86_400.0);
    at(&mut v, 1e12);
    for &n in &ids {
        assert_finite(&style(&v, n));
    }
}

#[test]
fn a_cancelled_transition_shows_the_end_value_at_once() {
    let (mut v, n) = one(FADE, "a");
    classes(&mut v, n, "a on");
    at(&mut v, 1.0);
    at(&mut v, 1.3);
    classes(&mut v, n, "a on stop");
    at(&mut v, 1.3);
    assert_eq!(v.motion().transition_count(), 0);
    assert_eq!(bg(&v, n), 1.0);

    let (mut v, n) = one(FADE, "a");
    classes(&mut v, n, "a on");
    at(&mut v, 1.0);
    at(&mut v, 1.3);
    classes(&mut v, n, "a on zero");
    at(&mut v, 1.4);
    assert_eq!(
        v.motion().transition_count(),
        1,
        "a zero duration with the same end value keeps the transition"
    );
    assert!(near(bg(&v, n), 0.4), "{}", bg(&v, n));
    classes(&mut v, n, "a red zero");
    at(&mut v, 1.4);
    assert_eq!(
        v.motion().transition_count(),
        0,
        "a new end value with a zero duration cancels it"
    );
    let c = style(&v, n).background_color;
    assert_eq!((c.r, c.g), (1.0, 0.0));
}

#[test]
fn shorthand_details_follow_css() {
    let css = ":root { --d: 2s; --e: linear }
.a { background-color: rgb(0, 0, 0); transition: background-color var(--d) var(--e) }
.a.on { background-color: rgb(255, 255, 255) }
.b { background-color: rgb(0, 0, 0); transition-duration: 2s !important; transition: background-color 1s linear }
.b.on { background-color: rgb(255, 255, 255) }
.c { background-color: rgb(0, 0, 0); transition: background-color 1s linear, background-color 2s linear }
.c.on { background-color: rgb(255, 255, 255) }
.d { background-color: rgb(0, 0, 0); transition: background 2s linear }
.d.on { background-color: rgb(255, 255, 255) }";
    let (mut v, ids) = view_with(css, |d| {
        ["a", "b", "c", "d"]
            .iter()
            .map(|c| d.append(d.root(), Element::new("div").class(c)))
            .collect()
    });
    for (n, c) in ids.iter().zip(["a on", "b on", "c on", "d on"]) {
        classes(&mut v, *n, c);
    }
    at(&mut v, 1.0);
    at(&mut v, 2.0);
    for (i, &n) in ids.iter().enumerate() {
        assert!(near(bg(&v, n), 0.5), "case {i}: {}", bg(&v, n));
    }
}

#[test]
fn every_kind_of_style_change_starts_a_transition() {
    let css = ".a { background-color: rgb(0, 0, 0); transition: background-color 1s linear }
.a:hover { background-color: rgb(255, 255, 255) }
.b { background-color: rgb(0, 0, 0); transition: background-color 1s linear }
.b:focus { background-color: rgb(255, 255, 255) }
.c { background-color: rgb(0, 0, 0); transition: background-color 1s linear }
.c[data-on] { background-color: rgb(255, 255, 255) }
.d { background-color: rgb(0, 0, 0); transition: background-color 1s linear }
.e { background-color: rgb(0, 0, 0); transition: background-color 1s linear }
@media (max-width: 300px) { .e { background-color: rgb(255, 255, 255) } }
.f { background-color: rgb(0, 0, 0); transition: background-color 1s linear }
@media (prefers-reduced-motion: reduce) { .f { background-color: rgb(255, 255, 255) } }
.g { background-color: rgb(0, 0, 0); transition: background-color 1s linear }
.g:active { background-color: rgb(255, 255, 255) }";
    let (mut v, ids) = view_with(css, |d| {
        let mut out = Vec::new();
        for c in ["a", "b", "c", "d", "e", "f", "g"] {
            let el = Element::new(if c == "b" { "button" } else { "div" }).class(c);
            out.push(d.append(d.root(), el));
        }
        out
    });
    at(&mut v, 1.0);
    v.doc.set_state(ids[0], State::HOVER, true);
    v.focus(Some(ids[1]), true);
    v.doc.set_attr(ids[2], "data-on", Some(""));
    v.doc
        .set_inline_style(ids[3], Some("background-color: rgb(255, 255, 255)"));
    let mut actions = Vec::new();
    v.handle(
        &Event::Resized {
            width: 280.0,
            height: 300.0,
            scale: 1.0,
        },
        &mut actions,
    );
    v.set_settings(Settings {
        reduced_motion: true,
        blink: BlinkSettings::default(),
    });
    v.doc.set_state(ids[6], State::ACTIVE, true);
    at(&mut v, 1.0);
    at(&mut v, 1.5);
    for (i, &n) in ids.iter().enumerate() {
        assert!(near(bg(&v, n), 0.5), "change {i}: {}", bg(&v, n));
    }
}

#[test]
fn inherited_colour_follows_a_transitioning_parent() {
    let css = ".p { color: rgb(0, 0, 0); transition: color 1s linear } .p.on { color: rgb(255, 255, 255) }
.own { color: rgb(0, 0, 255) }";
    let (mut v, ids) = view_with(css, |d| {
        let p = d.append(d.root(), Element::new("div").class("p"));
        let kid = d.append(p, Element::new("span"));
        let deep = d.append(kid, Element::new("b"));
        let own = d.append(p, Element::new("span").class("own"));
        vec![p, kid, deep, own]
    });
    classes(&mut v, ids[0], "p on");
    at(&mut v, 1.0);
    at(&mut v, 1.5);
    assert!(near(style(&v, ids[1]).color.r, 0.5));
    assert!(near(style(&v, ids[2]).color.r, 0.5));
    assert_eq!(style(&v, ids[3]).color, Rgba::new(0.0, 0.0, 1.0, 1.0));
}

#[test]
fn current_colour_resolves_at_both_ends() {
    let css = ".a { color: rgb(0, 0, 255); border: 2px solid currentColor; transition: border-color 1s linear }
.a.on { border-color: rgb(255, 0, 0) }";
    let (mut v, n) = one(css, "a");
    classes(&mut v, n, "a on");
    at(&mut v, 1.0);
    at(&mut v, 1.5);
    let c = style(&v, n).border_colors[0].expect("a colour while running");
    assert!(near(c.r, 0.5) && near(c.b, 0.5));
    at(&mut v, 3.0);
    classes(&mut v, n, "a");
    at(&mut v, 3.0);
    at(&mut v, 4.0);
    assert_eq!(
        style(&v, n).border_colors[0],
        None,
        "it follows currentColor again"
    );
}

#[test]
fn keyframes_are_built_like_css() {
    let css = "@keyframes k {
  50%, 100% { opacity: 0.5 }
  0% { opacity: 1 }
  50% { opacity: 0 }
  25% { opacity: 0.9 !important }
}
@keyframes half { 50% { background-color: rgb(255, 255, 255) } }
@keyframes eased { from { opacity: 0; animation-timing-function: steps(2, end) } to { opacity: 1 } }
.a { animation: k 1s linear }
.b { background-color: rgb(0, 0, 0); animation: half 1s linear }
.c { animation: eased 1s linear }";
    let (mut v, ids) = view_with(css, |d| {
        ["a", "b", "c"]
            .iter()
            .map(|c| d.append(d.root(), Element::new("div").class(c)))
            .collect()
    });
    at(&mut v, 0.25);
    assert!(
        near(style(&v, ids[0]).opacity, 0.5),
        "!important is ignored and 50% merges"
    );
    at(&mut v, 0.5);
    assert!(near(style(&v, ids[0]).opacity, 0.0), "the later 50% wins");
    at(&mut v, 0.75);
    assert!(near(style(&v, ids[0]).opacity, 0.25));
    assert!(
        near(bg(&v, ids[1]), 0.5),
        "100% is filled from the underlying value"
    );
    assert_eq!(
        style(&v, ids[2]).opacity,
        0.5,
        "a keyframe's timing function applies"
    );
    at(&mut v, 0.25);
    assert!(near(bg(&v, ids[1]), 0.5), "the clock never runs backwards");
}

#[test]
fn keyframes_with_no_effect() {
    let css = "@keyframes empty { }
@keyframes moves { to { transform: translateZ(10px); margin-left: 5px } }
@keyframes twice { to { opacity: 0 } }
@keyframes twice { to { opacity: 0.5 } }
.a { animation: missing 1s infinite }
.b { animation: empty 1s infinite }
.c { animation: moves 1s infinite }
.d { animation: none }";
    let (mut v, ids) = view_with(css, |d| {
        ["a", "b", "c", "d"]
            .iter()
            .map(|c| d.append(d.root(), Element::new("div").class(c)))
            .collect()
    });
    at(&mut v, 0.5);
    assert_eq!(
        v.wake_time(),
        None,
        "animations with no effect ask for nothing"
    );
    for &n in &ids {
        assert_eq!(style(&v, n).opacity, 1.0);
    }
    let (mut v, n) = one(
        "@keyframes twice { to { opacity: 0 } } @keyframes twice { to { opacity: 0.5 } } .x { animation: twice 1s linear forwards }",
        "x",
    );
    at(&mut v, 2.0);
    assert_eq!(style(&v, n).opacity, 0.5, "the last @keyframes rule wins");
    v.stylist.add_stylesheet(Stylesheet::parse(
        "@keyframes twice { to { opacity: 0.25 } }",
    ));
    at(&mut v, 2.1);
    assert_eq!(style(&v, n).opacity, 0.25, "a later sheet redefines it");
}

#[test]
fn iteration_counts_and_durations() {
    let css = "@keyframes k { from { opacity: 0 } to { opacity: 1 } }
.zero { animation: k 0s linear forwards }
.neg { animation: k 1s linear -0.5s }
.none { animation: k 1s linear 0 forwards }
.frac { animation: k 1s linear 1.5 forwards }
.inf { animation: k 1s linear infinite }
.huge { animation: k 1s linear 1e300 }
.bad { animation: k 1s linear; animation-iteration-count: -1 }
.end { animation: k 1s linear forwards }";
    let names = ["zero", "neg", "none", "frac", "inf", "huge", "bad", "end"];
    let (mut v, ids) = view_with(css, |d| {
        names
            .iter()
            .map(|c| d.append(d.root(), Element::new("div").class(c)))
            .collect()
    });
    at(&mut v, 0.0);
    assert_eq!(
        style(&v, ids[0]).opacity,
        1.0,
        "zero duration fills to the end"
    );
    assert!(
        near(style(&v, ids[1]).opacity, 0.5),
        "a negative delay starts partway"
    );
    assert_eq!(
        style(&v, ids[2]).opacity,
        0.0,
        "zero iterations fill at the start"
    );
    at(&mut v, 3.25);
    assert!(
        near(style(&v, ids[3]).opacity, 0.5),
        "a fraction ends partway"
    );
    assert!(near(style(&v, ids[4]).opacity, 0.25));
    assert!(near(style(&v, ids[5]).opacity, 0.25));
    assert_eq!(
        style(&v, ids[6]).opacity,
        1.0,
        "a negative count is invalid, so one run"
    );
    assert_eq!(
        style(&v, ids[7]).opacity,
        1.0,
        "the end of the last iteration shows 100%"
    );
    at(&mut v, 1e15);
    for &n in &ids {
        assert_finite(&style(&v, n));
    }
}

#[test]
fn directions_fill_modes_and_pausing() {
    let css = "@keyframes k { from { opacity: 0 } to { opacity: 1 } }
.n { animation: k 1s linear 2 normal }
.r { animation: k 1s linear 2 reverse }
.al { animation: k 1s linear 2 alternate }
.ar { animation: k 1s linear 2 alternate-reverse }
.fb { opacity: 0.5; animation: k 1s linear 1s backwards }
.fn { opacity: 0.5; animation: k 1s linear 1s none }
.ff { opacity: 0.5; animation: k 1s linear forwards reverse }
.fboth { opacity: 0.5; animation: k 1s linear 1s both }
.p { animation: k 1s linear }
.p.hold { animation-play-state: paused }";
    let names = ["n", "r", "al", "ar", "fb", "fn", "ff", "fboth", "p"];
    let (mut v, ids) = view_with(css, |d| {
        names
            .iter()
            .map(|c| d.append(d.root(), Element::new("div").class(c)))
            .collect()
    });
    at(&mut v, 0.5);
    let o = |v: &V, i: usize| style(v, ids[i]).opacity;
    assert_eq!(
        o(&v, 4),
        0.0,
        "backwards fills the delay with the first frame"
    );
    assert_eq!(o(&v, 5), 0.5, "none leaves the delay alone");
    assert_eq!(o(&v, 7), 0.0);
    classes(&mut v, ids[8], "p hold");
    at(&mut v, 0.5);
    at(&mut v, 1.25);
    assert!(near(o(&v, 0), 0.25));
    assert!(near(o(&v, 1), 0.75));
    assert!(
        near(o(&v, 2), 0.75),
        "alternate runs the second pass backwards"
    );
    assert!(near(o(&v, 3), 0.25));
    assert!(near(o(&v, 8), 0.5), "paused holds its place");
    classes(&mut v, ids[8], "p");
    at(&mut v, 1.25);
    at(&mut v, 1.5);
    assert!(near(o(&v, 8), 0.75), "it resumes from the same point");
    at(&mut v, 5.0);
    assert_eq!(o(&v, 4), 0.5, "backwards does not fill after the end");
    assert_eq!(o(&v, 6), 0.0, "forwards in reverse keeps the first frame");
    assert_eq!(o(&v, 7), 1.0, "both fills after the end");
}

#[test]
fn changing_animation_properties_does_not_restart() {
    let css = "@keyframes k { from { opacity: 0 } to { opacity: 1 } }
@keyframes w { from { background-color: rgb(0, 0, 0) } to { background-color: rgb(255, 255, 255) } }
.a { animation: k 1s linear }
.a.slow { animation-duration: 2s }
.a.both { animation: k 2s linear, w 1s linear }
.a.only { animation: w 1s linear }";
    let (mut v, n) = one(css, "a");
    at(&mut v, 0.5);
    classes(&mut v, n, "a slow");
    at(&mut v, 0.5);
    assert!(
        near(style(&v, n).opacity, 0.25),
        "a new duration keeps the start time"
    );
    classes(&mut v, n, "a both");
    at(&mut v, 1.0);
    assert!(near(style(&v, n).opacity, 0.5), "a kept name keeps running");
    assert_eq!(bg(&v, n), 0.0, "an added name starts now");
    classes(&mut v, n, "a only");
    at(&mut v, 1.5);
    assert_eq!(style(&v, n).opacity, 1.0, "a removed name stops");
    assert!(near(bg(&v, n), 0.5));
}

#[test]
fn removed_or_hidden_nodes_drop_their_animations() {
    let css = "@keyframes k { from { opacity: 0 } to { opacity: 1 } }
.a { animation: k 1s linear infinite } .gone { display: none }";
    let (mut v, ids) = view_with(css, |d| {
        let wrap = d.append(d.root(), Element::new("section"));
        let a = d.append(wrap, Element::new("div").class("a"));
        let b = d.append(d.root(), Element::new("div").class("a"));
        let c = d.append(d.root(), Element::new("div").class("a"));
        vec![wrap, a, b, c]
    });
    at(&mut v, 0.25);
    assert_eq!(v.motion().animation_count(), 3);
    v.doc.remove(ids[2]).expect("removed");
    classes(&mut v, ids[3], "a gone");
    classes(&mut v, ids[0], "gone");
    at(&mut v, 0.5);
    assert_eq!(v.motion().animation_count(), 0);
    assert_eq!(v.wake_time(), None, "nothing visible animates");
    let fresh = v.doc.append(v.doc.root(), Element::new("div").class("a"));
    classes(&mut v, ids[0], "");
    at(&mut v, 0.75);
    assert_eq!(
        style(&v, fresh).opacity,
        0.0,
        "a new node in a reused slot starts fresh"
    );
    assert_eq!(
        style(&v, ids[1]).opacity,
        0.0,
        "a node shown again starts from the beginning"
    );
}

#[test]
fn an_animated_property_ignores_base_changes() {
    let css = "@keyframes k { from { opacity: 0 } to { opacity: 1 } }
.a { opacity: 1; transition: opacity 1s linear; animation: k 2s linear }
.a.on { opacity: 0.2 }";
    let (mut v, n) = one(css, "a");
    at(&mut v, 0.5);
    classes(&mut v, n, "a on");
    at(&mut v, 1.0);
    assert_eq!(v.motion().transition_count(), 0);
    assert!(near(style(&v, n).opacity, 0.5));
}

#[test]
fn important_declarations_beat_animations_like_chromium() {
    let css = "@keyframes k { from { opacity: 0; background-color: rgb(0, 0, 0) } to { opacity: 1; background-color: rgb(255, 255, 255) } }
.a { opacity: 1 !important; animation: k 1s linear }
.b { opacity: 1 !important; background-color: rgb(255, 0, 0); animation: k 1s linear }
.c { opacity: 1 !important; transition: opacity 1s linear; animation: k 4s linear } .c.on { opacity: 0 !important }";
    let (mut v, ids) = view_with(css, |d| {
        ["a", "b", "c"]
            .iter()
            .map(|c| d.append(d.root(), Element::new("div").class(c)))
            .collect()
    });
    at(&mut v, 0.5);
    assert_eq!(style(&v, ids[0]).opacity, 1.0);
    assert_eq!(v.wake_time(), Some(0.5), "the other animation still runs");
    assert_eq!(style(&v, ids[1]).opacity, 1.0);
    assert!(
        near(bg(&v, ids[1]), 0.5),
        "an unblocked property still animates"
    );
    classes(&mut v, ids[2], "c on");
    at(&mut v, 0.5);
    at(&mut v, 1.0);
    assert!(
        near(style(&v, ids[2]).opacity, 0.5),
        "a transition runs above the important value"
    );
    let (mut v, _) = one(
        "@keyframes k { from { opacity: 0 } to { opacity: 1 } } .a { opacity: 1 !important; animation: k 1s linear infinite }",
        "a",
    );
    at(&mut v, 0.5);
    assert_eq!(
        v.wake_time(),
        None,
        "an animation with every property blocked asks for nothing"
    );
}

#[test]
fn hostile_timing_functions_and_overshoot() {
    let css = ".a { opacity: 1; background-color: rgb(0, 0, 0); width: 10px;
  transition: all 1s cubic-bezier(0.5, -3, 0.5, 4) }
.a.on { opacity: 0; background-color: rgb(255, 255, 255); width: 0px }
.b { opacity: 1; transition: opacity 1s cubic-bezier(2, 0, 0.5, 1) } .b.on { opacity: 0 }
.c { opacity: 1; transition: opacity 1s steps(0) } .c.on { opacity: 0 }
.d { opacity: 1; transition: opacity 1s steps(1, jump-none) } .d.on { opacity: 0 }";
    let (mut v, ids) = view_with(css, |d| {
        ["a", "b", "c", "d"]
            .iter()
            .map(|c| d.append(d.root(), Element::new("div").class(c)))
            .collect()
    });
    for (n, c) in ids.iter().zip(["a on", "b on", "c on", "d on"]) {
        classes(&mut v, *n, c);
    }
    at(&mut v, 0.0);
    for i in 1..100 {
        at(&mut v, f64::from(i) / 100.0);
        let s = style(&v, ids[0]);
        assert_finite(&s);
        if let taffy::style::ExpandedDimension::Length(w) = s.layout.size.width.expand() {
            assert!(w >= 0.0);
        }
    }
    for &n in &ids[1..] {
        assert_eq!(
            style(&v, n).opacity,
            0.0,
            "a forbidden function makes the declaration invalid"
        );
    }
}

#[test]
fn the_clock_never_runs_backwards_and_survives_jumps() {
    let (mut v, n) = one(FADE, "a");
    classes(&mut v, n, "a on");
    at(&mut v, 10.0);
    at(&mut v, 10.5);
    v.tick(v.origin());
    v.update().expect("layout");
    assert_eq!(v.clock(), 10.5);
    assert!(near(bg(&v, n), 0.5));
    v.tick(v.origin() + Duration::from_secs(1 << 40));
    v.update().expect("layout");
    assert_eq!(bg(&v, n), 1.0, "one jump lands at the end");
    assert_eq!(v.wake_time(), None);
}

#[test]
fn a_hidden_window_catches_up_in_one_frame() {
    let css = "@keyframes k { from { opacity: 0 } to { opacity: 1 } }
.a { animation: k 1s linear infinite } .b { background-color: rgb(0, 0, 0); transition: background-color 1s linear }
.b.on { background-color: rgb(255, 255, 255) }";
    let (mut v, ids) = view_with(css, |d| {
        vec![
            d.append(d.root(), Element::new("div").class("a")),
            d.append(d.root(), Element::new("div").class("b")),
        ]
    });
    let mut canvas = Canvas::new(400, 300, 1.0, Rgba::WHITE);
    classes(&mut v, ids[1], "b on");
    at(&mut v, 0.0);
    v.draw(&mut canvas);
    v.tick(v.origin() + Duration::from_secs_f64(600.25));
    let areas = v.draw(&mut canvas);
    assert!(!areas.is_empty());
    assert!(
        near(style(&v, ids[0]).opacity, 0.25),
        "the animation is at its place"
    );
    assert_eq!(bg(&v, ids[1]), 1.0, "the transition finished");
    assert_eq!(v.motion().transition_count(), 0);
    assert_eq!(v.wake_time(), Some(600.25), "one more frame, not a burst");
}

fn pixels(c: &Canvas, w: usize, h: usize) -> Vec<[u8; 4]> {
    (0..h)
        .flat_map(|y| (0..w).map(move |x| c.pixel(x, y)))
        .collect()
}

#[test]
fn motion_frames_redraw_only_what_moved() {
    let css = "@keyframes k { from { opacity: 0.2 } to { opacity: 1 } }
.a { background-color: rgb(200, 30, 30); animation: k 1s linear infinite; margin: 10px }
.b { background-color: rgb(0, 0, 0); transition: background-color 1s linear, box-shadow 1s linear; margin: 10px }
.b.on { background-color: rgb(255, 255, 255); box-shadow: 0 2px 6px rgba(0, 0, 0, 0.5) }
.still { background-color: rgb(30, 30, 200); margin: 10px }";
    let (mut v, ids) = view_with(css, |d| {
        ["a", "b", "still"]
            .iter()
            .map(|c| d.append(d.root(), Element::new("div").class(c)))
            .collect()
    });
    let (w, h) = (400, 300);
    let mut canvas = Canvas::new(w, h, 1.0, Rgba::WHITE);
    at(&mut v, 0.0);
    v.draw(&mut canvas);
    classes(&mut v, ids[1], "b on");
    for i in 1..20 {
        v.tick(v.origin() + Duration::from_secs_f64(f64::from(i) * 0.05));
        let areas = v.draw(&mut canvas);
        let total: usize = areas.iter().map(|a| a.width * a.height).sum();
        assert!(
            total > 0 && total < w * h / 4,
            "frame {i} redrew {total} pixels"
        );
        let mut fresh = Canvas::new(w, h, 1.0, Rgba::WHITE);
        let full = fresh.full();
        fresh.redraw(&v.frame().expect("frame").display_list, &[full]);
        assert!(
            pixels(&canvas, w, h) == pixels(&fresh, w, h),
            "frame {i} matches a full redraw"
        );
        let layout = v.frame().expect("frame").layout_reused;
        assert!(layout, "paint-only motion reuses the layout");
    }
}

#[test]
fn size_animations_lay_out_again() {
    let css = "@keyframes grow { from { width: 10px } to { width: 110px } } .a { animation: grow 1s linear }";
    let (mut v, n) = one(css, "a");
    at(&mut v, 0.5);
    let f = v.frame().expect("frame");
    assert!(!f.layout_reused);
    let w = f.layout.get(n).expect("box").border_box.width;
    assert!((w - 60.0).abs() < 0.5, "{w}");
}

#[test]
fn off_screen_motion_asks_for_no_frames() {
    let css = "*{scrollbar-width:none}@keyframes k { from { opacity: 0 } to { opacity: 1 } }
.far { position: fixed; left: 0; top: 1000px; animation: k 1s linear infinite }
.list { height: 50px; overflow-y: auto } .pad { height: 100px }
.in { animation: k 1s linear infinite }";
    let (mut v, ids) = view_with(css, |d| {
        let list = d.append(d.root(), Element::new("div").class("list"));
        d.append(list, Element::new("div").class("pad"));
        let inner = d.append(list, Element::new("div").class("in"));
        let far = d.append(d.root(), Element::new("div").class("far"));
        vec![far, list, inner]
    });
    at(&mut v, 0.1);
    let inner = v
        .frame()
        .expect("frame")
        .layout
        .get(ids[2])
        .expect("box")
        .border_box;
    assert!(
        inner.y < 300.0,
        "the inner box is inside the viewport but outside its list"
    );
    at(&mut v, 0.2);
    assert_eq!(v.wake_time(), None, "nothing visible moves");
    v.scroll_to(ids[1], 0.0, 80.0);
    at(&mut v, 0.3);
    assert_eq!(v.wake_time(), Some(0.3), "scrolled into view it runs");
    assert!(
        near(style(&v, ids[2]).opacity, 0.3),
        "at its place on the timeline"
    );
}

#[test]
fn off_screen_size_motion_still_asks_for_frames() {
    let css = "@keyframes grow { from { width: 10px } to { width: 110px } }
.far { position: fixed; left: 0; top: 1000px; height: 10px; animation: grow 1s linear infinite }";
    let (mut v, _) = one(css, "far");
    at(&mut v, 0.1);
    at(&mut v, 0.2);
    assert_eq!(
        v.wake_time(),
        Some(0.2),
        "a size change can move content on screen"
    );
    let css = ".far { position: fixed; left: 0; top: 1000px; height: 10px; width: 10px; transition: width 1s linear }
.far.on { width: 110px }";
    let (mut v, n) = one(css, "far");
    at(&mut v, 0.0);
    classes(&mut v, n, "far on");
    at(&mut v, 0.1);
    at(&mut v, 0.2);
    assert_eq!(v.wake_time(), Some(0.2), "a size transition too");
}

#[test]
fn a_huge_delay_caps_the_wake_time() {
    let css = ".a { background-color: rgb(0, 0, 0); transition: background-color 1s linear 1e30s }
.a.on { background-color: rgb(255, 255, 255) }";
    let (mut v, n) = one(css, "a");
    classes(&mut v, n, "a on");
    at(&mut v, 2.0);
    assert_eq!(v.wake_time(), Some(2.0 + 86_400.0));
    assert!(v.wake().is_some(), "the capped time fits in an Instant");
}

fn field_view(css: &str, kind: &str) -> (V, NodeId) {
    let (mut v, ids) = view_with(css, |d| {
        let f = d.append(
            d.root(),
            Element::new("input")
                .attr("type", kind)
                .attr("value", "fictional"),
        );
        let g = d.append(d.root(), Element::new("input").attr("value", "other"));
        vec![f, g]
    });
    v.focus(Some(ids[0]), true);
    at(&mut v, 0.0);
    (v, ids[0])
}

fn key(v: &mut V, key: Key, text: Option<&str>) {
    key_with(v, key, text, Modifiers::default());
}

fn key_with(v: &mut V, key: Key, text: Option<&str>, modifiers: Modifiers) {
    let mut actions = Vec::new();
    let event = KeyEvent {
        key,
        pressed: true,
        repeat: false,
        text: text.map(Secret::from),
        modifiers,
    };
    if !v.edit_key(&event, &mut actions) {
        v.default_key(&event);
    }
    for a in actions {
        if let Action::Input { target, value } = a {
            v.doc.set_attr(target, "value", Some(value.expose()));
        }
    }
}

fn caret_paint(v: &V) -> Option<f32> {
    use latticeui::paint::Item;
    v.frame()
        .expect("frame")
        .display_list
        .items
        .iter()
        .find_map(|item| match item {
            Item::Fill { rect, color, .. } if rect.width == 1.0 && rect.height > 5.0 => {
                Some(color.a)
            }
            _ => None,
        })
}

#[test]
fn the_caret_blinks_on_the_gtk_cadence() {
    let (mut v, _) = field_view("input { width: 120px; height: 20px }", "text");
    assert_eq!(v.caret_alpha(), 1.0);
    assert_eq!(caret_paint(&v), Some(1.0));
    assert_eq!(v.wake_time(), Some(0.3));
    at(&mut v, 0.45);
    assert!(near(v.caret_alpha(), 0.5));
    assert!(
        caret_paint(&v).is_some_and(|a| near(a, 0.5)),
        "the painted caret fades"
    );
    assert_eq!(v.wake_time(), Some(0.45), "a fade asks for frames");
    at(&mut v, 0.7);
    assert_eq!(v.caret_alpha(), 0.0);
    assert_eq!(caret_paint(&v), None, "a hidden caret paints nothing");
    assert!(v.wake_time().is_some_and(|t| (t - 0.9).abs() < 1e-9));
    key(&mut v, Key::Char('x'), Some("x"));
    at(&mut v, 0.7);
    assert_eq!(v.caret_alpha(), 1.0, "typing shows the caret");
    at(&mut v, 1.6);
    assert_eq!(v.caret_alpha(), 1.0, "it stays solid for three quarters");
    at(&mut v, 1.75);
    assert!(near(v.caret_alpha(), 0.5));
    at(&mut v, 10.69);
    assert!(v.wake_time().is_some());
    at(&mut v, 10.7);
    assert_eq!(v.caret_alpha(), 1.0, "the timeout counts from the last key");
    assert_eq!(v.wake_time(), None, "after the timeout nothing wakes");
    key(&mut v, Key::Left, None);
    at(&mut v, 11.0);
    assert!(v.wake_time().is_some(), "a caret move starts it again");
}

#[test]
fn any_key_in_a_field_pends_the_blink_and_app_changes_do_not() {
    let (mut v, f) = field_view("input { width: 120px; height: 20px }", "text");
    key(&mut v, Key::Home, None);
    at(&mut v, 0.7);
    assert_eq!(v.caret_alpha(), 1.0);
    at(&mut v, 1.4);
    assert!(v.caret_alpha() < 1.0);
    key(&mut v, Key::Backspace, None);
    at(&mut v, 1.4);
    assert_eq!(
        v.caret_alpha(),
        1.0,
        "a key that changes nothing still pends, as in GTK"
    );
    at(&mut v, 3.0);
    let before = v.caret_alpha();
    v.doc.set_attr(f, "value", Some("fictional and longer"));
    at(&mut v, 3.0);
    assert_eq!(
        v.caret_alpha(),
        before,
        "an app change keeps the cycle, as in GTK"
    );
}

#[test]
fn the_caret_never_blinks_when_it_should_not() {
    let (mut v, f) = field_view("input { width: 120px; height: 20px }", "text");
    let mut actions = Vec::new();
    v.handle(&Event::Focus(false), &mut actions);
    at(&mut v, 0.7);
    assert_eq!(
        (v.caret_alpha(), v.wake_time()),
        (1.0, None),
        "unfocused window"
    );
    v.handle(&Event::Focus(true), &mut actions);
    at(&mut v, 0.8);
    assert_eq!(
        v.wake_time(),
        Some(1.1),
        "focus regained starts a fresh cycle"
    );
    at(&mut v, 1.5);
    assert_eq!(v.caret_alpha(), 0.0);
    v.set_settings(Settings {
        reduced_motion: true,
        blink: BlinkSettings::default(),
    });
    at(&mut v, 1.5);
    assert_eq!(
        (v.caret_alpha(), v.wake_time()),
        (1.0, None),
        "reduced motion"
    );
    v.set_settings(Settings {
        reduced_motion: false,
        blink: BlinkSettings::from_desktop(Some(false), None, None),
    });
    at(&mut v, 1.6);
    assert_eq!(
        (v.caret_alpha(), v.wake_time()),
        (1.0, None),
        "cursor-blink off"
    );
    v.set_settings(Settings::default());
    at(&mut v, 1.7);
    assert!(v.wake_time().is_some());
    key(&mut v, Key::Home, None);
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    key_with(&mut v, Key::End, None, shift);
    at(&mut v, 2.5);
    assert_eq!((v.caret_alpha(), v.wake_time()), (1.0, None), "a selection");
    key(&mut v, Key::End, None);
    v.text_input();
    v.handle(
        &Event::Ime(ImeEvent::Done {
            preedit: Some(Preedit {
                text: Secret::from("ka"),
                cursor: Some((2, 2)),
            }),
            commit: None,
            delete: (0, 0),
        }),
        &mut actions,
    );
    at(&mut v, 3.3);
    assert_eq!((v.caret_alpha(), v.wake_time()), (1.0, None), "a preedit");
    assert_eq!(caret_paint(&v), Some(1.0), "the preedit caret is solid");
    v.handle(&Event::Ime(ImeEvent::Reset), &mut actions);
    at(&mut v, 3.3);
    assert!(
        v.wake_time().is_some_and(|t| (t - 3.6).abs() < 1e-9),
        "the preedit ending starts a fresh cycle"
    );
    v.doc.set_attr(f, "readonly", Some(""));
    at(&mut v, 4.0);
    assert_eq!((v.caret_alpha(), v.wake_time()), (1.0, None), "read only");
}

#[test]
fn a_focus_move_restarts_the_cycle() {
    let (mut v, ids) = view_with("input { width: 120px; height: 20px }", |d| {
        vec![
            d.append(d.root(), Element::new("input")),
            d.append(d.root(), Element::new("input")),
        ]
    });
    v.focus(Some(ids[0]), true);
    at(&mut v, 0.0);
    at(&mut v, 0.7);
    assert_eq!(v.caret_alpha(), 0.0);
    v.focus(Some(ids[1]), true);
    at(&mut v, 0.7);
    assert_eq!(v.caret_alpha(), 1.0);
    assert!(v.wake_time().is_some_and(|t| (t - 1.0).abs() < 1e-9));
}

#[test]
fn a_blink_frame_redraws_only_the_caret() {
    let (mut v, _) = field_view(
        "input { display: block; width: 200px; height: 24px; transition: background-color 1s }",
        "text",
    );
    let mut canvas = Canvas::new(400, 300, 1.0, Rgba::WHITE);
    v.draw(&mut canvas);
    v.tick(v.origin() + Duration::from_secs_f64(0.45));
    let areas = v.draw(&mut canvas);
    let total: usize = areas.iter().map(|a| a.width * a.height).sum();
    assert!(total > 0 && total <= 4 * 30, "{areas:?}");
}

fn glyph_text(v: &V) -> String {
    use latticeui::paint::Item;
    let mut out = String::new();
    for item in &v.frame().expect("frame").display_list.items {
        if let Item::Text { text, .. } = item {
            out.push_str(text);
        }
    }
    out
}

#[test]
fn masked_fields_paint_bullets_on_every_motion_frame() {
    let css = "@keyframes pulse { from { opacity: 0.2; color: rgb(0, 0, 0) } to { opacity: 1; color: rgb(255, 0, 0) } }
input { width: 160px; height: 24px; color: rgb(0, 0, 0); transition: color 1s linear, width 1s linear }
input.on { color: rgb(0, 0, 255); width: 200px; animation: pulse 0.5s infinite }";
    let (mut v, f) = field_view(css, "password");
    let mut canvas = Canvas::new(400, 300, 1.0, Rgba::WHITE);
    classes(&mut v, f, "on");
    for i in 0..30 {
        v.tick(v.origin() + Duration::from_secs_f64(f64::from(i) * 0.04));
        if i == 10 {
            key(&mut v, Key::Char('q'), Some("q"));
        }
        if i == 20 {
            v.doc.set_attr(f, "type", Some("text"));
        }
        v.draw(&mut canvas);
        let text = glyph_text(&v);
        if i < 20 {
            let bullets = text.chars().filter(|c| *c == '\u{2022}').count();
            let rest: String = text.chars().filter(|c| *c != '\u{2022}').collect();
            assert_eq!(
                rest, "other",
                "frame {i}: only bullets in the password field"
            );
            let expect = if i < 10 { 9 } else { 10 };
            assert_eq!(bullets, expect, "frame {i}: an edit shows at once");
        } else {
            assert!(
                text.contains("fictional"),
                "the type switch shows in the next frame"
            );
        }
    }
}

#[test]
fn a_preedit_shows_at_once_and_never_fades() {
    let css = "input { width: 160px; height: 24px; opacity: 1; transition: opacity 1s linear } input.on { opacity: 0.2 }";
    let (mut v, f) = field_view(css, "text");
    classes(&mut v, f, "on");
    at(&mut v, 0.1);
    v.text_input();
    let mut actions = Vec::new();
    v.handle(
        &Event::Ime(ImeEvent::Done {
            preedit: Some(Preedit {
                text: Secret::from("zq"),
                cursor: Some((2, 2)),
            }),
            commit: None,
            delete: (0, 0),
        }),
        &mut actions,
    );
    at(&mut v, 0.2);
    assert!(
        glyph_text(&v).contains("zq"),
        "the preedit is in the next frame"
    );
    at(&mut v, 0.7);
    assert_eq!(v.caret_alpha(), 1.0);
    v.handle(&Event::Ime(ImeEvent::Reset), &mut actions);
    at(&mut v, 0.75);
    assert!(
        !glyph_text(&v).contains("zq"),
        "a removed preedit leaves in the next frame"
    );
}

#[test]
fn reduced_motion_switches_while_motion_runs() {
    let css = "@keyframes k { from { opacity: 0 } to { opacity: 1 } }
.a { animation: k 1s linear infinite both }
.b { background-color: rgb(0, 0, 0); transition: background-color 1s linear }
.b.on { background-color: rgb(255, 255, 255) }
@media (prefers-reduced-motion: reduce) {
  *, *::before, *::after { animation-duration: .01ms !important; animation-iteration-count: 1 !important; transition-duration: .01ms !important; }
}";
    let (mut v, ids) = view_with(css, |d| {
        vec![
            d.append(d.root(), Element::new("div").class("a")),
            d.append(d.root(), Element::new("div").class("b")),
        ]
    });
    classes(&mut v, ids[1], "b on");
    at(&mut v, 0.25);
    at(&mut v, 0.5);
    let reduce = Settings {
        reduced_motion: true,
        blink: BlinkSettings::default(),
    };
    assert!(v.set_settings(reduce));
    assert!(!v.set_settings(reduce), "the same settings change nothing");
    at(&mut v, 0.5);
    assert_eq!(
        style(&v, ids[0]).opacity,
        1.0,
        "the animation ends at its fill state"
    );
    assert!(
        near(bg(&v, ids[1]), 0.25),
        "a running transition keeps its duration"
    );
    classes(&mut v, ids[1], "b");
    at(&mut v, 0.6);
    at(&mut v, 0.61);
    assert_eq!(
        bg(&v, ids[1]),
        0.0,
        "new transitions take Sesame's short duration"
    );
    v.set_settings(Settings::default());
    classes(&mut v, ids[1], "b on");
    at(&mut v, 1.0);
    at(&mut v, 1.5);
    assert!(
        near(bg(&v, ids[1]), 0.5),
        "no-preference lets motion run again"
    );
}

#[test]
fn motion_debug_output_holds_no_field_text() {
    let css =
        "input { color: rgb(0, 0, 0); transition: color 1s } input.on { color: rgb(255, 0, 0) }";
    let (mut v, f) = field_view(css, "password");
    classes(&mut v, f, "on");
    at(&mut v, 0.5);
    let shown = format!("{:?}", v.motion());
    assert!(!shown.contains("fictional"), "{shown}");
}

#[test]
fn every_frame_of_a_menu_animation_over_a_scroller_repaints_only_the_menu() {
    let css = ".app { height: 280px; overflow: hidden } .main { height: 260px; overflow-y: auto }
.tools { position: relative; height: 30px }
.row { height: 24px; background-color: rgb(220, 220, 220); margin: 2px }
@keyframes menu-in { from { opacity: 0 } to { opacity: 1 } }
.menu { position: absolute; z-index: 4; top: 30px; left: 10px; width: 100px; height: 60px; overflow-y: auto;
  background-color: rgb(0, 128, 0); animation: menu-in .14s ease-out both }";
    let (mut v, ids) = view_with(css, |d| {
        let app = d.append(d.root(), Element::new("div").class("app"));
        let main = d.append(app, Element::new("div").class("main"));
        let tools = d.append(main, Element::new("div").class("tools"));
        for _ in 0..20 {
            d.append(main, Element::new("div").class("row"));
        }
        vec![tools]
    });
    let mut canvas = Canvas::new(400, 300, 1.0, Rgba::WHITE);
    at(&mut v, 0.0);
    v.draw(&mut canvas);
    v.doc.append(ids[0], Element::new("div").class("menu"));
    let mut painted = 0;
    for i in 1..14 {
        v.tick(v.origin() + Duration::from_secs_f64(f64::from(i) * 0.016));
        let areas = v.draw(&mut canvas);
        let total: usize = areas.iter().map(|a| a.width * a.height).sum();
        assert!(total <= 104 * 64, "frame {i} repainted {areas:?}");
        painted += usize::from(total > 0);
        let mut whole = Canvas::new(400, 300, 1.0, Rgba::WHITE);
        whole.draw(&v.frame().expect("frame").display_list);
        let (mut a, mut b) = (Vec::new(), Vec::new());
        canvas.write_argb8888(&mut a);
        whole.write_argb8888(&mut b);
        assert!(a == b, "frame {i} differs from a full draw");
    }
    assert!(painted >= 8, "{painted}");
}

#[test]
fn motion_started_between_frames_starts_at_the_frame_that_draws_it() {
    let css = ".a { opacity: 0; transition: opacity 1s linear } .a.on { opacity: 1 }
@keyframes k { from { opacity: 0 } to { opacity: 1 } }
.b.on { animation: k 1s linear both }";
    let (mut v, ids) = view_with(css, |d| {
        vec![
            d.append(d.root(), Element::new("div").class("a")),
            d.append(d.root(), Element::new("div").class("b")),
            d.append(d.root(), Element::new("div").class("a")),
        ]
    });
    let mut canvas = Canvas::new(400, 300, 1.0, Rgba::WHITE);
    let draw_at = |v: &mut V, canvas: &mut Canvas, t: f64| {
        v.tick(v.origin() + Duration::from_secs_f64(t));
        v.draw(canvas);
    };
    draw_at(&mut v, &mut canvas, 0.0);
    at(&mut v, 0.1);
    classes(&mut v, ids[0], "a on");
    classes(&mut v, ids[1], "b on");
    v.update().expect("layout");
    draw_at(&mut v, &mut canvas, 0.3);
    for n in [ids[0], ids[1]] {
        assert!(near(style(&v, n).opacity, 0.0), "{}", style(&v, n).opacity);
    }
    draw_at(&mut v, &mut canvas, 0.8);
    for n in [ids[0], ids[1]] {
        assert!(near(style(&v, n).opacity, 0.5), "{}", style(&v, n).opacity);
    }
    classes(&mut v, ids[2], "a on");
    draw_at(&mut v, &mut canvas, 1.0);
    draw_at(&mut v, &mut canvas, 1.5);
    assert!(
        near(style(&v, ids[2]).opacity, 0.5),
        "{}",
        style(&v, ids[2]).opacity
    );
    at(&mut v, 1.6);
    classes(&mut v, ids[0], "a");
    v.update().expect("layout");
    at(&mut v, 1.7);
    assert!(
        near(style(&v, ids[0]).opacity, 0.9),
        "{}",
        style(&v, ids[0]).opacity
    );
}

#[test]
fn incremental_motion_engine_matches_full_cascade_across_transitions_and_animations() {
    use latticeui::motion::Engine;

    let css = "
    @keyframes fade { from { opacity: 0.2 } to { opacity: 1.0 } }
    .box { opacity: 1.0; background-color: rgb(0, 0, 0); transition: background-color 1s linear, opacity 1s linear 0.2s }
    .box.on { background-color: rgb(200, 0, 0); opacity: 0.4 }
    .anim { animation: fade 1s linear infinite }
    .anim.paused { animation-play-state: paused }
    @media (prefers-reduced-motion: reduce) {
        .box { transition-duration: 0.01ms !important; transition-delay: 0s !important }
    }
    ";
    let mut doc = Document::new();
    let root = doc.append(doc.root(), Element::new("div"));
    let box_id = doc.append(root, Element::new("div").class("box"));
    let anim_id = doc.append(root, Element::new("div").class("anim"));
    let mut stylist = Stylist::new(MediaEnv {
        width: 400.0,
        height: 300.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(BASE));
    stylist.add_stylesheet(Stylesheet::parse(css));

    let mut inc_engine = Engine::default();
    let mut full_engine = Engine::default();

    let mut prev_inc = stylist.compute(&doc);
    let mut check_step = |doc: &Document,
                          stylist: &Stylist,
                          prev_inc: &mut latticeui::style::cascade::StyleResult,
                          now: f64,
                          frame: bool,
                          same_style: bool| {
        if !same_style {
            *prev_inc = stylist.restyle(doc, prev_inc);
        }
        let full_style = stylist.compute(doc);
        let inc_out = inc_engine.update(doc, prev_inc, stylist, now, frame);
        let full_out = full_engine.update(doc, &full_style, stylist, now, frame);
        assert_eq!(inc_out.overrides, full_out.overrides);
        assert_eq!(inc_out.needs, full_out.needs);
        assert_eq!(
            inc_engine.transition_count(),
            full_engine.transition_count()
        );
        assert_eq!(inc_engine.animation_count(), full_engine.animation_count());
    };

    check_step(&doc, &stylist, &mut prev_inc, 0.0, true, true);
    check_step(&doc, &stylist, &mut prev_inc, 0.25, true, true);

    doc.set_classes(box_id, &["box".into(), "on".into()]);
    check_step(&doc, &stylist, &mut prev_inc, 0.3, false, false);
    check_step(&doc, &stylist, &mut prev_inc, 0.6, true, true);

    doc.set_classes(box_id, &["box".into()]);
    check_step(&doc, &stylist, &mut prev_inc, 0.7, true, false);

    doc.set_classes(anim_id, &["anim".into(), "paused".into()]);
    check_step(&doc, &stylist, &mut prev_inc, 0.8, true, false);
    check_step(&doc, &stylist, &mut prev_inc, 1.0, true, true);

    stylist.env.reduced_motion = true;
    doc.set_classes(box_id, &["box".into(), "on".into()]);
    check_step(&doc, &stylist, &mut prev_inc, 1.1, true, false);
}

#[test]
fn incremental_motion_display_none_ancestor_propagation_and_removal_cleanup() {
    let css = "
    @keyframes pulse { from { opacity: 0.2 } to { opacity: 1.0 } }
    .child { opacity: 1.0; transition: opacity 1s linear; animation: pulse 1s linear infinite }
    .child.dim { opacity: 0.3 }
    .hidden { display: none }
    ";
    let (mut v, ids) = view_with(css, |d| {
        let wrap = d.append(d.root(), Element::new("div"));
        let mid = d.append(wrap, Element::new("div"));
        let child = d.append(mid, Element::new("div").class("child"));
        let extra = d.append(wrap, Element::new("div").class("child"));
        vec![wrap, mid, child, extra]
    });
    at(&mut v, 0.1);
    assert_eq!(v.motion().animation_count(), 2);

    v.doc.set_inline_style(ids[0], Some("display: none"));
    at(&mut v, 0.2);
    assert_eq!(v.motion().animation_count(), 0);
    assert_eq!(v.motion().transition_count(), 0);

    classes(&mut v, ids[2], "child dim");
    v.doc.set_inline_style(ids[0], None);
    at(&mut v, 0.3);
    assert_eq!(v.motion().animation_count(), 2);
    assert_eq!(
        v.motion().transition_count(),
        0,
        "reshown subtree must not start transitions from pre-hide styles"
    );

    v.doc.remove(ids[3]).expect("remove extra");
    at(&mut v, 0.4);
    assert_eq!(v.motion().animation_count(), 1);

    let reused = v.doc.append(ids[0], Element::new("div").class("child"));
    assert_eq!(reused, ids[3]);
    at(&mut v, 0.5);
    assert_eq!(v.motion().animation_count(), 2);
    assert_eq!(v.motion().transition_count(), 0);
}

#[test]
fn targeted_motion_apply_updates_only_overridden_and_inheriting_descendants() {
    use latticeui::motion::value::{Prop, Value};
    use std::collections::HashMap;
    use std::rc::Rc;

    let css = "
    .parent { color: rgb(10, 20, 30); opacity: 1.0 }
    .own-color { color: rgb(0, 128, 0) }
    .sibling { color: rgb(40, 50, 60); opacity: 1.0 }
    ";
    let mut doc = Document::new();
    let root = doc.append(doc.root(), Element::new("div"));
    let parent = doc.append(root, Element::new("div").class("parent"));
    let inherit_child = doc.append(parent, Element::new("span"));
    let own_child = doc.append(parent, Element::new("span").class("own-color"));
    let sibling = doc.append(root, Element::new("div").class("sibling"));
    let mut stylist = Stylist::new(MediaEnv {
        width: 400.0,
        height: 300.0,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(BASE));
    stylist.add_stylesheet(Stylesheet::parse(css));
    let base = stylist.compute(&doc);

    let mut non_inherited = HashMap::new();
    non_inherited.insert(sibling, vec![(Prop::Opacity, Value::Number(0.5))]);
    let applied_non = latticeui::motion::apply(&doc, &base, &non_inherited);
    assert!(near(applied_non.style(sibling).unwrap().opacity, 0.5));
    assert!(Rc::ptr_eq(
        &applied_non.styles[parent].as_ref().unwrap().style,
        &base.styles[parent].as_ref().unwrap().style
    ));
    assert!(Rc::ptr_eq(
        &applied_non.styles[inherit_child].as_ref().unwrap().style,
        &base.styles[inherit_child].as_ref().unwrap().style
    ));

    let red = Rgba::from_u8(255, 0, 0, 255);
    let mut inherited = HashMap::new();
    inherited.insert(parent, vec![(Prop::Color, Value::Color(red))]);
    inherited.insert(sibling, vec![(Prop::Opacity, Value::Number(0.25))]);
    let applied_inh = latticeui::motion::apply(&doc, &base, &inherited);
    assert_eq!(applied_inh.style(parent).unwrap().color, red);
    assert_eq!(applied_inh.style(inherit_child).unwrap().color, red);
    assert_eq!(
        applied_inh.style(own_child).unwrap().color,
        Rgba::from_u8(0, 128, 0, 255)
    );
    assert!(near(applied_inh.style(sibling).unwrap().opacity, 0.25));
    assert_eq!(
        applied_inh.style(sibling).unwrap().color,
        Rgba::from_u8(40, 50, 60, 255)
    );
}

#[test]
fn container_crossing_starts_a_transition_without_flashing_the_end() {
    let (mut v, ids) = view_with(
        ".parent{container-type:inline-size;width:100px}.child{opacity:1;transition:opacity 1s linear}@container (width > 150px){.child{opacity:0}}",
        |d| {
            let n = d.append(d.root(), Element::new("div").class("parent"));
            let c = d.append(n, Element::new("div").class("child"));
            vec![n, c]
        },
    );
    at(&mut v, 0.);
    assert_eq!(style(&v, ids[1]).opacity, 1.);
    v.doc.set_inline_style(ids[0], Some("width:200px"));
    at(&mut v, 0.2);
    assert_eq!(style(&v, ids[1]).opacity, 1.);
    assert_eq!(v.wake_time(), Some(0.2));
    at(&mut v, 0.7);
    assert!((style(&v, ids[1]).opacity - 0.5).abs() < 0.01);
    at(&mut v, 1.3);
    assert_eq!(style(&v, ids[1]).opacity, 0.);
}
