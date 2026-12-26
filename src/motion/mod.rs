pub mod blink;
pub mod spec;
pub mod timing;
pub mod value;

use crate::dom::{Document, NodeId, NodeRef};
use crate::style::cascade::{StyleResult, Styled, Stylist};
use crate::style::computed::{BoxDisplay, ComputedStyle};
use spec::{Direction, Fill, Iterations, TransitionProperty};
use std::collections::HashMap;
use std::rc::Rc;
use timing::Easing;
use value::{ALL, Prop, Value, interpolable, interpolate, read, resolve, write};

pub const MAX_AHEAD: f64 = 86_400.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Need {
    Frame { node: NodeId, layout: bool },
    At(f64),
}

#[derive(Clone, Debug)]
struct Transition {
    prop: Prop,
    from: Value,
    to: Value,
    reversing_start: Value,
    factor: f64,
    start: f64,
    duration: f64,
    easing: Easing,
    born: Option<f64>,
}

impl Transition {
    fn output(&self, now: f64) -> f64 {
        if now < self.start {
            return self.easing.eval(0.0, true);
        }
        if self.duration <= 0.0 {
            return 1.0;
        }
        self.easing.eval((now - self.start) / self.duration, false)
    }

    fn done(&self, now: f64) -> bool {
        now >= self.start && (self.duration <= 0.0 || now - self.start >= self.duration)
    }

    fn value(&self, now: f64) -> Value {
        if now < self.start {
            self.from.clone()
        } else if self.done(now) {
            self.to.clone()
        } else {
            interpolate(&self.from, &self.to, self.output(now))
        }
    }
}

#[derive(Clone, Debug)]
struct Frame {
    offset: f64,
    value: Value,
    easing: Option<Easing>,
}

#[derive(Clone, Debug)]
struct Track {
    prop: Prop,
    frames: Vec<Frame>,
}

#[derive(Clone)]
struct Resolved {
    base: Rc<ComputedStyle>,
    tracks: Rc<Vec<Track>>,
}

#[derive(Clone)]
struct Animation {
    name: String,
    index: usize,
    origin: f64,
    hold: Option<f64>,
    born: Option<f64>,
    resolved: Option<Resolved>,
}

impl std::fmt::Debug for Animation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Animation")
            .field("name", &self.name)
            .field("index", &self.index)
            .field("origin", &self.origin)
            .field("hold", &self.hold)
            .field("born", &self.born)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Before,
    Active,
    After,
}

#[derive(Clone, Copy, Debug)]
struct Timing {
    delay: f64,
    duration: f64,
    iterations: f64,
    direction: Direction,
    fill: Fill,
    easing: Easing,
}

fn pick<T: Copy>(list: &[T], i: usize, fallback: T) -> T {
    if list.is_empty() {
        fallback
    } else {
        list[i % list.len()]
    }
}

impl Timing {
    fn of(style: &ComputedStyle, i: usize) -> Timing {
        let m = &style.motion;
        Timing {
            delay: pick(&m.animation_delay, i, 0.0),
            duration: pick(&m.animation_duration, i, 0.0).max(0.0),
            iterations: match pick(&m.animation_iterations, i, Iterations::Count(1.0)) {
                Iterations::Infinite => f64::INFINITY,
                Iterations::Count(n) if n.is_finite() && n >= 0.0 => n,
                Iterations::Count(_) => 1.0,
            },
            direction: pick(&m.animation_direction, i, Direction::Normal),
            fill: pick(&m.animation_fill, i, Fill::None),
            easing: pick(&m.animation_timing, i, timing::EASE),
        }
    }

    fn active_duration(&self) -> f64 {
        if self.duration <= 0.0 || self.iterations <= 0.0 {
            0.0
        } else {
            self.duration * self.iterations
        }
    }

    fn sample(&self, local: f64) -> (Phase, Option<(f64, bool)>) {
        let active = self.active_duration();
        let end = (self.delay + active).max(0.0);
        let before_edge = self.delay.min(end).max(0.0);
        let after_edge = (self.delay + active).min(end).max(0.0);
        let phase = if local < before_edge {
            Phase::Before
        } else if local >= after_edge {
            Phase::After
        } else {
            Phase::Active
        };
        let backwards = matches!(self.fill, Fill::Backwards | Fill::Both);
        let forwards = matches!(self.fill, Fill::Forwards | Fill::Both);
        let active_time = match phase {
            Phase::Before if backwards => Some((local - self.delay).max(0.0)),
            Phase::Before => None,
            Phase::Active => Some(local - self.delay),
            Phase::After if forwards => Some((local - self.delay).min(active).max(0.0)),
            Phase::After => None,
        };
        let Some(active_time) = active_time else {
            return (phase, None);
        };
        let overall = if self.duration <= 0.0 {
            if phase == Phase::Before {
                0.0
            } else {
                self.iterations
            }
        } else {
            active_time / self.duration
        };
        let mut simple = if overall.is_finite() {
            overall % 1.0
        } else {
            0.0
        };
        if simple == 0.0
            && phase != Phase::Before
            && active_time >= active
            && self.iterations != 0.0
            && overall != 0.0
        {
            simple = 1.0;
        }
        let iteration = if phase == Phase::After && self.iterations.is_infinite() {
            f64::INFINITY
        } else if simple == 1.0 {
            overall.floor() - 1.0
        } else {
            overall.floor()
        };
        let mut d = iteration;
        if self.direction == Direction::AlternateReverse {
            d += 1.0;
        }
        let forwards_now = match self.direction {
            Direction::Normal => true,
            Direction::Reverse => false,
            Direction::Alternate | Direction::AlternateReverse => {
                !d.is_finite() || d.rem_euclid(2.0) == 0.0
            }
        };
        let directed = if forwards_now { simple } else { 1.0 - simple };
        let before_flag =
            (phase == Phase::Before && forwards_now) || (phase == Phase::After && !forwards_now);
        (phase, Some((directed.clamp(0.0, 1.0), before_flag)))
    }
}

fn sample_track(track: &Track, p: f64, before: bool, fallback: Easing) -> Option<Value> {
    let frames = &track.frames;
    let last = frames.len().checked_sub(1)?;
    if last == 0 {
        return Some(frames[0].value.clone());
    }
    let mut i = frames.iter().rposition(|f| f.offset <= p).unwrap_or(0);
    if i == last {
        i = last - 1;
    }
    let (a, b) = (&frames[i], &frames[i + 1]);
    let span = b.offset - a.offset;
    if span <= 0.0 {
        return Some(b.value.clone());
    }
    let local = ((p - a.offset) / span).clamp(0.0, 1.0);
    let eased = a.easing.unwrap_or(fallback).eval(local, before);
    Some(interpolate(&a.value, &b.value, eased))
}

#[derive(Clone, Debug, Default)]
struct Slot {
    handle: Option<NodeRef>,
    rendered: bool,
    before: Option<Rc<ComputedStyle>>,
}

#[derive(Clone, Debug, Default)]
struct ActiveMotion {
    transitions: Vec<Transition>,
    animations: Vec<Animation>,
}

#[derive(Clone, Default)]
pub struct Engine {
    doc_id: u64,
    last_serial: Option<u64>,
    last_doc_rev: u64,
    slots: Vec<Slot>,
    active: HashMap<NodeRef, ActiveMotion>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("slots", &self.slots.len())
            .field("active", &self.active.len())
            .field("transitions", &self.transition_count())
            .field("animations", &self.animation_count())
            .finish()
    }
}

#[derive(Debug, Default)]
pub struct Output {
    pub overrides: HashMap<NodeId, Vec<(Prop, Value)>>,
    pub needs: Vec<Need>,
}

fn matching(style: &ComputedStyle, prop: Prop) -> Option<(f64, f64, Easing)> {
    let m = &style.motion;
    let mut found = None;
    for (i, p) in m.transition_property.iter().enumerate() {
        let covers = match p {
            TransitionProperty::All => true,
            TransitionProperty::None => false,
            TransitionProperty::Name(n) => Prop::expand(n).contains(&prop),
        };
        if covers {
            found = Some((
                pick(&m.transition_duration, i, 0.0).max(0.0),
                pick(&m.transition_delay, i, 0.0),
                pick(&m.transition_timing, i, timing::EASE),
            ));
        }
    }
    found
}

fn shown(style: &ComputedStyle, prop: Prop) -> Value {
    resolve(read(style, prop), style)
}

fn has_animations(style: &ComputedStyle) -> bool {
    style.motion.animation_name.iter().any(Option::is_some)
}

fn has_transitions(style: &ComputedStyle) -> bool {
    let m = &style.motion;
    !m.transition_property.is_empty()
        && m.transition_property
            .iter()
            .any(|p| !matches!(p, TransitionProperty::None))
        && (m.transition_duration.iter().any(|&d| d > 0.0)
            || m.transition_delay.iter().any(|&d| d > 0.0))
}

impl Engine {
    pub(crate) fn transform_targets(
        &self,
        handle: NodeRef,
    ) -> impl Iterator<Item = &crate::transform::Transform> {
        self.active.get(&handle).into_iter().flat_map(|entry| {
            let transitions = entry.transitions.iter().map(|t| &t.to);
            let frames = entry
                .animations
                .iter()
                .filter_map(|a| a.resolved.as_ref())
                .flat_map(|r| r.tracks.iter())
                .filter(|t| t.prop == Prop::Transform)
                .flat_map(|t| t.frames.iter().map(|f| &f.value));
            transitions.chain(frames).filter_map(|v| match v {
                Value::Transform(t) => Some(t),
                _ => None,
            })
        })
    }

    pub fn transition_count(&self) -> usize {
        self.active.values().map(|n| n.transitions.len()).sum()
    }

    pub fn animation_count(&self) -> usize {
        self.active.values().map(|n| n.animations.len()).sum()
    }

    pub fn clear(&mut self) {
        self.doc_id = 0;
        self.last_serial = None;
        self.last_doc_rev = 0;
        self.slots.clear();
        self.active.clear();
    }

    fn settle(&mut self, now: f64) {
        for node in self.active.values_mut() {
            for t in &mut node.transitions {
                if let Some(b) = t.born.take() {
                    t.start += (now - b).max(0.0);
                }
            }
            for a in &mut node.animations {
                if let Some(b) = a.born.take()
                    && a.hold.is_none()
                {
                    a.origin += (now - b).max(0.0);
                }
            }
        }
    }

    fn clear_slot(&mut self, node: NodeId) {
        if let Some(slot) = self.slots.get_mut(node) {
            if let Some(old_handle) = slot.handle.take() {
                self.active.remove(&old_handle);
            }
            slot.rendered = false;
            slot.before = None;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn sync_node(
        &mut self,
        doc: &Document,
        base: &StyleResult,
        stylist: &Stylist,
        root_font: f32,
        now: f64,
        born: Option<f64>,
        node: NodeId,
        parent_ok: bool,
    ) -> (bool, bool) {
        let prev_rendered = self.slots[node].rendered;
        let Some(styled) = base.styles.get(node).and_then(|s| s.as_ref()) else {
            self.clear_slot(node);
            return (prev_rendered, false);
        };
        let on = parent_ok && styled.style.display != BoxDisplay::None;
        if !on {
            self.clear_slot(node);
            return (prev_rendered, false);
        }
        if doc.text(node).is_some() {
            self.slots[node].rendered = true;
            return (prev_rendered, true);
        }
        let Some(handle) = doc.handle(node) else {
            self.clear_slot(node);
            return (prev_rendered, false);
        };
        let same_node = self.slots[node].handle == Some(handle);
        if !same_node {
            if let Some(old_handle) = self.slots[node].handle.replace(handle) {
                self.active.remove(&old_handle);
            }
            self.slots[node].before = None;
        }
        self.slots[node].rendered = true;
        let changed = !self.slots[node]
            .before
            .as_ref()
            .is_some_and(|b| Rc::ptr_eq(b, &styled.style));
        if changed {
            let needs_motion = self.active.contains_key(&handle)
                || has_animations(&styled.style)
                || (self.slots[node].before.is_some() && has_transitions(&styled.style));
            if needs_motion {
                let mut motion = self.active.remove(&handle).unwrap_or_default();
                update_animations(&mut motion, &styled.style, now, born);
                let animated = animated_props(&mut motion, styled, stylist, root_font, now);
                if let Some(before) = &self.slots[node].before {
                    update_transitions(&mut motion, before, &styled.style, animated, now, born);
                }
                if !motion.transitions.is_empty() || !motion.animations.is_empty() {
                    self.active.insert(handle, motion);
                }
            }
            self.slots[node].before = Some(styled.style.clone());
        }
        (prev_rendered, true)
    }

    pub fn update(
        &mut self,
        doc: &Document,
        base: &StyleResult,
        stylist: &Stylist,
        now: f64,
        frame: bool,
    ) -> Output {
        if frame {
            self.settle(now);
        }
        let born = (!frame).then_some(now);
        let mut out = Output::default();
        let root_font = base.style(doc.root()).map_or(16.0, |s| s.font_size);
        let doc_id = doc.doc_id();
        let doc_rev = doc.revision();
        let serial = base.serial();
        let same_state = self.doc_id == doc_id
            && base.doc_id() == doc_id
            && self.last_serial == Some(serial)
            && self.last_doc_rev == doc_rev
            && serial != 0;
        let incremental = !same_state
            && self.doc_id == doc_id
            && base.doc_id() == doc_id
            && !base.was_full_cascade()
            && base.parent_serial().is_some()
            && base.parent_serial() == self.last_serial
            && base.doc_revision() == doc_rev;
        if !same_state {
            if incremental {
                if self.slots.len() < doc.len() {
                    self.slots.resize_with(doc.len(), Slot::default);
                }
                for &removed in base.removed_nodes() {
                    self.clear_slot(removed);
                }
                for &node in base.changed_nodes() {
                    if node >= self.slots.len() || !doc.is_live(node) {
                        continue;
                    }
                    let parent_ok = doc
                        .parent(node)
                        .is_none_or(|p| self.slots.get(p).is_some_and(|s| s.rendered));
                    let (was_on, is_on) =
                        self.sync_node(doc, base, stylist, root_font, now, born, node, parent_ok);
                    if was_on != is_on {
                        for d in doc.descendants(node).into_iter().skip(1) {
                            let d_parent_ok = doc
                                .parent(d)
                                .is_none_or(|p| self.slots.get(p).is_some_and(|s| s.rendered));
                            self.sync_node(
                                doc,
                                base,
                                stylist,
                                root_font,
                                now,
                                born,
                                d,
                                d_parent_ok,
                            );
                        }
                    }
                }
            } else {
                if self.doc_id != doc_id {
                    self.slots.clear();
                    self.active.clear();
                }
                if self.slots.len() < doc.len() {
                    self.slots.resize_with(doc.len(), Slot::default);
                }
                let mut seen = vec![false; self.slots.len()];
                for node in doc.descendants(doc.root()) {
                    let parent_ok = doc
                        .parent(node)
                        .is_none_or(|p| self.slots.get(p).is_some_and(|s| s.rendered));
                    let (_, is_on) =
                        self.sync_node(doc, base, stylist, root_font, now, born, node, parent_ok);
                    if is_on && node < seen.len() {
                        seen[node] = true;
                    }
                }
                for (node, &was_seen) in seen.iter().enumerate() {
                    if !was_seen && (self.slots[node].rendered || self.slots[node].handle.is_some())
                    {
                        self.clear_slot(node);
                    }
                }
            }
        }
        self.doc_id = doc_id;
        self.last_serial = (base.doc_id() == doc_id && serial != 0).then_some(serial);
        self.last_doc_rev = doc_rev;
        if !self.active.is_empty() {
            let mut active_handles: Vec<NodeRef> = self.active.keys().copied().collect();
            active_handles.sort_unstable_by_key(|h| (h.id(), h.generation()));
            for handle in active_handles {
                let Some(node) = doc.resolve(handle) else {
                    self.active.remove(&handle);
                    continue;
                };
                if !self
                    .slots
                    .get(node)
                    .is_some_and(|s| s.rendered && s.handle == Some(handle))
                {
                    self.active.remove(&handle);
                    continue;
                }
                let Some(styled) = base.styles.get(node).and_then(|s| s.as_ref()) else {
                    self.active.remove(&handle);
                    continue;
                };
                let mut drop_entry = false;
                if let Some(motion) = self.active.get_mut(&handle) {
                    let values = evaluate(
                        motion,
                        styled,
                        stylist,
                        root_font,
                        now,
                        node,
                        &mut out.needs,
                    );
                    if !values.is_empty() {
                        out.overrides.insert(node, values);
                    }
                    drop_entry = motion.transitions.is_empty() && motion.animations.is_empty();
                }
                if drop_entry {
                    self.active.remove(&handle);
                }
            }
        }
        out
    }
}

fn update_animations(entry: &mut ActiveMotion, style: &ComputedStyle, now: f64, born: Option<f64>) {
    let names = &style.motion.animation_name;
    let mut old = std::mem::take(&mut entry.animations);
    for (i, name) in names.iter().enumerate() {
        let Some(name) = name else {
            continue;
        };
        let anim = match old.iter().position(|a| a.name == *name) {
            Some(at) => {
                let mut a = old.remove(at);
                a.index = i;
                a
            }
            None => Animation {
                name: name.clone(),
                index: i,
                origin: now,
                hold: None,
                born,
                resolved: None,
            },
        };
        entry.animations.push(anim);
    }
    let paused = &style.motion.animation_paused;
    for a in &mut entry.animations {
        if pick(paused, a.index, false) {
            if a.hold.is_none() {
                a.hold = Some((now - a.origin).max(0.0));
            }
        } else if let Some(h) = a.hold.take() {
            a.origin = now - h;
        }
    }
}

fn tracks(a: &mut Animation, styled: &Styled, stylist: &Stylist, root_font: f32) -> Rc<Vec<Track>> {
    if let Some(r) = &a.resolved
        && Rc::ptr_eq(&r.base, &styled.style)
    {
        return r.tracks.clone();
    }
    let rules = stylist.keyframe_values(&a.name, styled, root_font);
    let mut by_prop: Vec<Track> = Vec::new();
    for rule in &rules {
        for &offset in &rule.offsets {
            let offset = f64::from(offset).clamp(0.0, 1.0);
            for (prop, value) in &rule.values {
                let t = match by_prop.iter().position(|t| t.prop == *prop) {
                    Some(i) => &mut by_prop[i],
                    None => {
                        by_prop.push(Track {
                            prop: *prop,
                            frames: Vec::new(),
                        });
                        let last = by_prop.len() - 1;
                        &mut by_prop[last]
                    }
                };
                t.frames.retain(|f| f.offset != offset);
                t.frames.push(Frame {
                    offset,
                    value: value.clone(),
                    easing: rule.easing,
                });
            }
        }
    }
    for t in &mut by_prop {
        t.frames.sort_by(|a, b| a.offset.total_cmp(&b.offset));
        let underlying = shown(&styled.style, t.prop);
        if t.frames.first().is_none_or(|f| f.offset > 0.0) {
            t.frames.insert(
                0,
                Frame {
                    offset: 0.0,
                    value: underlying.clone(),
                    easing: None,
                },
            );
        }
        if t.frames.last().is_none_or(|f| f.offset < 1.0) {
            t.frames.push(Frame {
                offset: 1.0,
                value: underlying,
                easing: None,
            });
        }
    }
    by_prop.sort_by_key(|t| t.prop);
    let tracks = Rc::new(by_prop);
    a.resolved = Some(Resolved {
        base: styled.style.clone(),
        tracks: tracks.clone(),
    });
    tracks
}

fn animated_props(
    entry: &mut ActiveMotion,
    styled: &Styled,
    stylist: &Stylist,
    root_font: f32,
    now: f64,
) -> u16 {
    let mut bits = 0;
    for a in &mut entry.animations {
        let timing = Timing::of(&styled.style, a.index);
        let local = a.hold.unwrap_or(now - a.origin);
        if timing.sample(local).1.is_none() {
            continue;
        }
        for t in tracks(a, styled, stylist, root_font).iter() {
            bits |= t.prop.bit();
        }
    }
    bits & !styled.style.important
}

fn update_transitions(
    entry: &mut ActiveMotion,
    before: &ComputedStyle,
    after_style: &ComputedStyle,
    animated: u16,
    now: f64,
    born: Option<f64>,
) {
    for prop in ALL {
        if animated & prop.bit() != 0 {
            continue;
        }
        let after = shown(after_style, prop);
        let matched = matching(after_style, prop);
        let running = entry.transitions.iter().position(|t| t.prop == prop);
        let Some(i) = running else {
            let Some((duration, delay, easing)) = matched else {
                continue;
            };
            let from = shown(before, prop);
            if duration + delay > 0.0 && from != after && interpolable(&from, &after) {
                entry.transitions.push(Transition {
                    prop,
                    from: from.clone(),
                    to: after,
                    reversing_start: from,
                    factor: 1.0,
                    start: now + delay,
                    duration,
                    easing,
                    born,
                });
            }
            continue;
        };
        let Some((duration, delay, easing)) = matched else {
            entry.transitions.remove(i);
            continue;
        };
        let old = &entry.transitions[i];
        if old.to == after {
            continue;
        }
        let current = old.value(now);
        if current == after || !interpolable(&current, &after) || duration + delay <= 0.0 {
            entry.transitions.remove(i);
            continue;
        }
        let next = if old.reversing_start == after {
            let factor = (old.output(now) * old.factor + 1.0 - old.factor)
                .abs()
                .clamp(0.0, 1.0);
            Transition {
                prop,
                from: current,
                to: after,
                reversing_start: old.to.clone(),
                factor,
                start: now + if delay < 0.0 { delay * factor } else { delay },
                duration: duration * factor,
                easing,
                born,
            }
        } else {
            Transition {
                prop,
                from: current.clone(),
                to: after,
                reversing_start: current,
                factor: 1.0,
                start: now + delay,
                duration,
                easing,
                born,
            }
        };
        entry.transitions[i] = next;
    }
}

fn evaluate(
    entry: &mut ActiveMotion,
    styled: &Styled,
    stylist: &Stylist,
    root_font: f32,
    now: f64,
    node: NodeId,
    needs: &mut Vec<Need>,
) -> Vec<(Prop, Value)> {
    let mut values: Vec<(Prop, Value)> = Vec::new();
    entry.transitions.retain(|t| !t.done(now));
    for t in &entry.transitions {
        values.push((t.prop, t.value(now)));
        needs.push(if now < t.start {
            Need::At(t.start)
        } else {
            Need::Frame {
                node,
                layout: t.prop.affects_layout(),
            }
        });
    }
    for a in &mut entry.animations {
        let timing = Timing::of(&styled.style, a.index);
        let local = a.hold.unwrap_or(now - a.origin);
        let (phase, sampled) = timing.sample(local);
        let tracks = tracks(a, styled, stylist, root_font);
        let blocked = styled.style.important;
        if tracks.iter().all(|t| blocked & t.prop.bit() != 0) {
            continue;
        }
        if a.hold.is_none() {
            match phase {
                Phase::Before => needs.push(Need::At(a.origin + timing.delay.max(0.0))),
                Phase::Active => needs.push(Need::Frame {
                    node,
                    layout: tracks.iter().any(|t| t.prop.affects_layout()),
                }),
                Phase::After => {}
            }
        }
        let Some((p, before)) = sampled else {
            continue;
        };
        for t in tracks.iter() {
            if blocked & t.prop.bit() != 0 {
                continue;
            }
            if let Some(v) = sample_track(t, p, before, timing.easing) {
                values.retain(|(q, _)| *q != t.prop);
                values.push((t.prop, v));
            }
        }
    }
    values
}

pub fn apply(
    doc: &Document,
    base: &StyleResult,
    overrides: &HashMap<NodeId, Vec<(Prop, Value)>>,
) -> StyleResult {
    if overrides.is_empty() {
        return base.clone();
    }
    let mut out = base.derived(base.styles.clone());
    let inherited: Vec<Prop> = ALL.into_iter().filter(|p| p.inherited()).collect();
    let mut inherited_nodes: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
    for (&node, list) in overrides {
        if doc.is_live(node) && list.iter().any(|(p, _)| p.inherited()) {
            inherited_nodes.insert(node);
        }
    }
    let mut inherited_roots: Vec<NodeId> = inherited_nodes
        .iter()
        .copied()
        .filter(|&n| !doc.ancestors(n).any(|a| inherited_nodes.contains(&a)))
        .collect();
    inherited_roots.sort_unstable();
    let mut visited: std::collections::HashSet<NodeId> = std::collections::HashSet::new();
    for root in inherited_roots {
        for node in doc.descendants(root) {
            visited.insert(node);
            let Some(own) = base.styles.get(node).and_then(|s| s.clone()) else {
                continue;
            };
            let parent = doc.parent(node).and_then(|p| {
                let b = base.styles.get(p)?.as_ref()?;
                let a = out.styles.get(p)?.as_ref()?;
                (!Rc::ptr_eq(&a.style, &b.style)).then(|| a.style.clone())
            });
            let list = overrides.get(&node);
            if parent.is_none() && list.is_none() {
                continue;
            }
            let mut style = (*own.style).clone();
            if let Some(parent) = &parent {
                for &p in &inherited {
                    if own.style.own & p.bit() == 0 {
                        write(&mut style, p, &read(parent, p));
                    }
                }
            }
            for (p, v) in list.into_iter().flatten() {
                write(&mut style, *p, v);
            }
            if list.is_none()
                && inherited
                    .iter()
                    .all(|p| read(&style, *p) == read(&own.style, *p))
            {
                continue;
            }
            out.styles[node] = Some(Styled {
                style: Rc::new(style),
                custom: own.custom,
                reads_container: own.reads_container,
            });
        }
    }
    for (&node, list) in overrides {
        if visited.contains(&node) || !doc.is_live(node) {
            continue;
        }
        let Some(own) = base.styles.get(node).and_then(|s| s.clone()) else {
            continue;
        };
        let mut style = (*own.style).clone();
        for (p, v) in list {
            write(&mut style, *p, v);
        }
        out.styles[node] = Some(Styled {
            style: Rc::new(style),
            custom: own.custom,
            reads_container: own.reads_container,
        });
    }
    out
}

pub fn wake_after(now: f64, at: f64) -> f64 {
    if at.is_finite() {
        at.clamp(now, now + MAX_AHEAD)
    } else {
        now + MAX_AHEAD
    }
}
