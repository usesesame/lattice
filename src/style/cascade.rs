use super::computed::{
    ComputedStyle, ContainerType, FontPlan, INHERITED, css_wide, expand, font_size_of,
    invalid_transform, is_math, logical_alias, longhands_of, plan_font, set_longhand, set_value,
    transfer_longhand,
};
use super::value::{
    CustomProps, LenCtx, absolutize, has_var, resolve_custom_props, substitute_vars,
};
use crate::css::selector::{
    Combinator, Compound, MatchCache, Pseudo, PseudoElement, Selector, Specificity,
};
use crate::css::sheet::{
    ContainerQuery, ContainerSize, Declaration, LayerSegment, MediaEnv, Stylesheet,
    parse_declarations,
};
use crate::css::token::{Tok, words};
use crate::dom::{ChangeKind, Document, NodeId, NodeRef, State};
use crate::motion::value::Prop;
use std::cell::{RefCell, RefMut};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_STYLE_SERIAL: AtomicU64 = AtomicU64::new(1);

fn next_style_serial() -> u64 {
    NEXT_STYLE_SERIAL.fetch_add(1, Ordering::Relaxed)
}

pub const UA_STYLESHEET: &str = "
root, address, article, aside, blockquote, body, dd, details, dialog, div, dl, dt,
fieldset, figcaption, figure, footer, form, h1, h2, h3, h4, h5, h6, header, hgroup, hr,
html, legend, li, main, menu, nav, ol, p, pre, search, section, summary, ul { display: block }
[hidden], head, link, meta, script, style, template, title { display: none }
h1 { font-size: 2em; font-weight: bold }
h2 { font-size: 1.5em; font-weight: bold }
h3 { font-size: 1.17em; font-weight: bold }
strong, b { font-weight: bold }
em, i { font-style: italic }
button, input, meter, progress, select, textarea { display: inline-block; font: inherit }
button { padding: 2px 6px 3px 6px; box-sizing: border-box; text-align: center }
input { padding: 1px }
input[type=search], select { box-sizing: border-box }
textarea { padding: 2px }
code, pre, kbd, samp { font-family: monospace }
pre { white-space: pre }
svg { overflow: hidden }
a[href] { text-decoration: underline }
bdi { unicode-bidi: plaintext }
bdi[dir=ltr], bdi[dir=rtl] { unicode-bidi: isolate }
";

const PRESENTATION: &[&str] = &[
    "fill",
    "stroke",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "width",
    "height",
];

fn presentation(doc: &Document, node: NodeId) -> Vec<Declaration> {
    let Some(e) = doc.element(node) else {
        return Vec::new();
    };
    if !e.is_graphic() {
        return Vec::new();
    }
    e.attrs
        .iter()
        .filter(|(name, _)| PRESENTATION.contains(&name.as_str()))
        .filter_map(|(name, value)| {
            let toks = crate::css::token::parse_str(value);
            let value = match words(&toks).as_slice() {
                [Tok::Number(v)] if matches!(name.as_str(), "width" | "height") => {
                    vec![Tok::Dim(*v as f32, "px".into())]
                }
                _ => toks.clone(),
            };
            (!value.is_empty()).then(|| Declaration {
                name: name.clone(),
                value,
                important: false,
            })
        })
        .collect()
}

#[derive(Clone, Debug, Default)]
pub struct Styled {
    pub style: Rc<ComputedStyle>,
    pub custom: Rc<CustomProps>,
    pub(crate) reads_container: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PseudoBox {
    pub owner: NodeId,
    pub after: bool,
}

#[derive(Clone, Debug, Default)]
pub struct StyleResult {
    pub styles: Vec<Option<Styled>>,
    pub warnings: BTreeSet<String>,
    pub dark: bool,
    pub(crate) hovered_thumb: Option<(NodeId, bool)>,
    env: MediaEnv,
    pub first_pseudo: NodeId,
    pub pseudos: Vec<PseudoBox>,
    pseudo_index: HashMap<NodeId, [Option<NodeId>; 2]>,
    doc_id: u64,
    doc_revision: u64,
    serial: u64,
    parent_serial: Option<u64>,
    changed_nodes: Rc<Vec<NodeId>>,
    removed_nodes: Rc<Vec<NodeId>>,
    cv_nodes: Rc<Vec<NodeId>>,
    container_nodes: Rc<Vec<NodeId>>,
    container_sizes: Rc<HashMap<NodeId, ContainerSize>>,
    generations: Rc<Vec<Option<u64>>>,
    focused_ancestors: Vec<NodeId>,
    states: Rc<Vec<State>>,
    relations: Rc<HashMap<NodeRef, Vec<bool>>>,
    restyled: usize,
    full_cascade: bool,
}

impl StyleResult {
    pub fn pseudo_of(&self, owner: NodeId) -> [Option<NodeId>; 2] {
        self.pseudo_index
            .get(&owner)
            .copied()
            .unwrap_or([None, None])
    }

    pub fn pseudo(&self, node: NodeId) -> Option<PseudoBox> {
        node.checked_sub(self.first_pseudo)
            .and_then(|i| self.pseudos.get(i))
            .copied()
    }

    pub fn real(&self, node: NodeId) -> NodeId {
        self.pseudo(node).map_or(node, |p| p.owner)
    }

    pub(crate) fn derived(&self, styles: Vec<Option<Styled>>) -> StyleResult {
        StyleResult {
            styles,
            warnings: self.warnings.clone(),
            dark: self.dark,
            hovered_thumb: self.hovered_thumb,
            env: self.env,
            first_pseudo: self.first_pseudo,
            pseudos: self.pseudos.clone(),
            pseudo_index: self.pseudo_index.clone(),
            doc_id: self.doc_id,
            doc_revision: self.doc_revision,
            serial: next_style_serial(),
            parent_serial: Some(self.serial),
            changed_nodes: Rc::new(Vec::new()),
            removed_nodes: Rc::new(Vec::new()),
            cv_nodes: self.cv_nodes.clone(),
            container_nodes: self.container_nodes.clone(),
            container_sizes: self.container_sizes.clone(),
            generations: self.generations.clone(),
            focused_ancestors: self.focused_ancestors.clone(),
            states: self.states.clone(),
            relations: self.relations.clone(),
            restyled: self.restyled,
            full_cascade: self.full_cascade,
        }
    }

    pub(crate) fn doc_id(&self) -> u64 {
        self.doc_id
    }

    pub(crate) fn doc_revision(&self) -> u64 {
        self.doc_revision
    }

    pub(crate) fn serial(&self) -> u64 {
        self.serial
    }

    pub(crate) fn parent_serial(&self) -> Option<u64> {
        self.parent_serial
    }

    pub(crate) fn changed_nodes(&self) -> &[NodeId] {
        &self.changed_nodes
    }

    pub(crate) fn removed_nodes(&self) -> &[NodeId] {
        &self.removed_nodes
    }

    pub(crate) fn cv_nodes(&self) -> &[NodeId] {
        &self.cv_nodes
    }

    pub(crate) fn container_nodes(&self) -> &[NodeId] {
        &self.container_nodes
    }

    pub(crate) fn container_sizes(&self) -> &HashMap<NodeId, ContainerSize> {
        &self.container_sizes
    }

    fn container_readers(&self, doc: &Document, resized: &HashSet<NodeId>) -> Vec<NodeId> {
        let reads = |id: usize| {
            self.styles
                .get(id)
                .and_then(|s| s.as_ref())
                .is_some_and(|s| s.reads_container)
        };
        let inside = |start: Option<NodeId>| {
            std::iter::successors(start, |&n| doc.parent(n))
                .find(|n| self.container_sizes.contains_key(n))
                .is_some_and(|n| resized.contains(&n))
        };
        let nodes = (0..self.first_pseudo.min(self.styles.len())).filter(|&n| reads(n));
        let owners = self
            .pseudos
            .iter()
            .enumerate()
            .filter(|&(offset, _)| reads(self.first_pseudo + offset))
            .map(|(_, pseudo)| pseudo.owner);
        nodes
            .chain(owners)
            .filter(|&n| doc.is_live(n) && (inside(Some(n)) || inside(doc.parent(n))))
            .collect()
    }

    pub fn restyled(&self) -> usize {
        self.restyled
    }

    pub fn was_full_cascade(&self) -> bool {
        self.full_cascade
    }

    pub fn style(&self, node: NodeId) -> Option<&ComputedStyle> {
        self.styles
            .get(node)
            .and_then(|s| s.as_ref())
            .map(|s| s.style.as_ref())
    }

    pub fn custom(&self, node: NodeId, name: &str) -> Option<&Vec<Tok>> {
        self.styles
            .get(node)
            .and_then(|s| s.as_ref())
            .and_then(|s| s.custom.get(name))
    }
}

#[derive(Clone, Copy)]
struct Entry {
    sheet: u32,
    rule: u32,
    selector: u32,
}

#[derive(Default)]
struct RuleIndex {
    by_id: HashMap<String, Vec<Entry>>,
    by_class: HashMap<String, Vec<Entry>>,
    by_tag: HashMap<String, Vec<Entry>>,
    rest: Vec<Entry>,
    generated: Vec<Entry>,
    placeholders: Vec<Entry>,
    scrollbar: Vec<Entry>,
    markers: Vec<Entry>,
}

fn index_compound(sel: &Selector, depth: usize) -> Option<&Compound> {
    let (key, _) = sel.parts.first()?;
    if key.id.is_some() || !key.classes.is_empty() || key.tag.is_some() || depth >= 8 {
        return Some(key);
    }
    for p in &key.pseudos {
        if let Pseudo::Is(list) = p
            && list.len() == 1
            && let Some(inner) = index_compound(&list[0], depth + 1)
            && (inner.id.is_some() || !inner.classes.is_empty() || inner.tag.is_some())
        {
            return Some(inner);
        }
    }
    Some(key)
}

impl RuleIndex {
    fn add(&mut self, si: usize, sheet: &Stylesheet) {
        for (ri, rule) in sheet.rules.iter().enumerate() {
            for (xi, sel) in rule.selectors.iter().enumerate() {
                let entry = Entry {
                    sheet: si as u32,
                    rule: ri as u32,
                    selector: xi as u32,
                };
                if let Some(p) = sel.pseudo_element {
                    match p {
                        PseudoElement::Before | PseudoElement::After => self.generated.push(entry),
                        PseudoElement::Placeholder => self.placeholders.push(entry),
                        PseudoElement::DetailsMarker => self.markers.push(entry),
                        _ => self.scrollbar.push(entry),
                    }
                    continue;
                }
                let Some(key) = index_compound(sel, 0) else {
                    continue;
                };
                let bucket = if let Some(id) = &key.id {
                    self.by_id.entry(id.clone()).or_default()
                } else if let Some(class) = key.classes.first() {
                    self.by_class.entry(class.clone()).or_default()
                } else if let Some(tag) = &key.tag {
                    self.by_tag.entry(tag.clone()).or_default()
                } else {
                    &mut self.rest
                };
                bucket.push(entry);
            }
        }
    }
}

struct Parent<'a> {
    style: &'a ComputedStyle,
    custom: &'a Rc<CustomProps>,
    root_font: f32,
    generated: bool,
    inline_size: Option<f32>,
}

struct Scratch<'a> {
    initial: &'a ComputedStyle,
    backup: &'a mut ComputedStyle,
    warnings: &'a mut BTreeSet<String>,
}

const MAX_REMEMBERED: usize = 1024;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Element,
    Generated,
    Text,
}

#[derive(PartialEq, Eq, Hash)]
struct ShareKey {
    kind: Kind,
    style: usize,
    custom: usize,
    root_font: u32,
    inline_size: Option<u32>,
    rules: Vec<(u32, u32, Specificity)>,
}

impl ShareKey {
    fn new(kind: Kind, parent: &Styled, root_font: f32, inline_size: Option<f32>) -> ShareKey {
        ShareKey {
            kind,
            style: Rc::as_ptr(&parent.style) as usize,
            custom: Rc::as_ptr(&parent.custom) as usize,
            root_font: root_font.to_bits(),
            inline_size: inline_size.map(f32::to_bits),
            rules: Vec::new(),
        }
    }
}

struct Remembered {
    styled: Styled,
    warnings: BTreeSet<String>,
    _parent: Styled,
}

#[derive(Default)]
struct Memory {
    env: MediaEnv,
    recent: HashMap<ShareKey, Remembered>,
    older: HashMap<ShareKey, Remembered>,
}

impl Memory {
    fn find(&mut self, key: &ShareKey, warnings: &mut BTreeSet<String>) -> Option<Styled> {
        if !self.recent.contains_key(key) {
            let (key, known) = self.older.remove_entry(key)?;
            self.keep(key, known);
        }
        let known = self.recent.get(key)?;
        warnings.extend(known.warnings.iter().cloned());
        Some(known.styled.clone())
    }

    fn keep(&mut self, key: ShareKey, known: Remembered) {
        if self.recent.len() >= MAX_REMEMBERED {
            self.older = std::mem::take(&mut self.recent);
        }
        self.recent.insert(key, known);
    }
}

fn unchanged(before: Option<&Styled>, styled: Styled) -> Styled {
    match before {
        Some(before) if same_styled(before, &styled) => Styled {
            reads_container: styled.reads_container,
            ..before.clone()
        },
        _ => styled,
    }
}

struct Caches<'a> {
    memory: &'a mut Memory,
    matcher: &'a mut MatchCache,
    root: &'a Styled,
    initial: &'a ComputedStyle,
    backup: &'a mut ComputedStyle,
}

fn same_styled(a: &Styled, b: &Styled) -> bool {
    (Rc::ptr_eq(&a.style, &b.style) || a.style == b.style)
        && (Rc::ptr_eq(&a.custom, &b.custom) || a.custom == b.custom)
}

fn focused_ancestors(doc: &Document) -> Vec<NodeId> {
    let mut out = BTreeSet::new();
    for n in doc.focus_nodes() {
        let mut at = Some(n);
        while let Some(cur) = at {
            if !out.insert(cur) {
                break;
            }
            at = doc.parent(cur);
        }
    }
    out.into_iter().collect()
}

fn symmetric_diff(a: &[NodeId], b: &[NodeId]) -> Vec<NodeId> {
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => {
                out.push(a[i]);
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                out.push(b[j]);
                j += 1;
            }
            std::cmp::Ordering::Equal => {
                i += 1;
                j += 1;
            }
        }
    }
    out.extend_from_slice(&a[i..]);
    out.extend_from_slice(&b[j..]);
    out
}

#[derive(Clone, Debug)]
struct Relation {
    subject: Compound,
    classes: Vec<String>,
}

#[derive(Clone, Debug)]
enum Holder {
    Any,
    Parent(Compound),
    Ancestor(Compound),
}

impl Holder {
    fn of(sel: &Selector, part: usize, host: Option<&Holder>) -> Holder {
        for (at, (_, combinator)) in sel.parts.iter().enumerate().skip(part) {
            let left = sel.parts.get(at + 1).map(|(compound, _)| compound.clone());
            match (combinator, left) {
                (Some(Combinator::NextSibling | Combinator::SubsequentSibling), _) => {}
                (Some(Combinator::Child), Some(left)) => return Holder::Parent(left),
                (Some(Combinator::Descendant), Some(left)) => return Holder::Ancestor(left),
                _ => break,
            }
        }
        let beside_host = sel.parts.iter().take(part).all(|(_, combinator)| {
            matches!(
                combinator,
                Some(Combinator::NextSibling | Combinator::SubsequentSibling)
            )
        });
        match host {
            Some(host) if beside_host => host.clone(),
            _ => Holder::Any,
        }
    }

    fn may_hold(&self, doc: &Document, parent: NodeId) -> bool {
        match self {
            Holder::Any => true,
            Holder::Parent(compound) => compound.may_match(doc, parent),
            Holder::Ancestor(compound) => std::iter::once(parent)
                .chain(doc.ancestors(parent))
                .any(|node| compound.may_match(doc, node)),
        }
    }
}

#[derive(Clone, Debug)]
struct Placed {
    subject: Compound,
    holder: Holder,
    follows: bool,
}

fn depends_on_siblings(pseudo: &Pseudo) -> bool {
    matches!(
        pseudo,
        Pseudo::FirstChild
            | Pseudo::LastChild
            | Pseudo::OnlyChild
            | Pseudo::FirstOfType
            | Pseudo::LastOfType
            | Pseudo::NthChild(..)
            | Pseudo::NthLastChild(..)
            | Pseudo::NthOfType(..)
    )
}

#[derive(Clone, Debug, Default)]
struct StateReach {
    siblings: State,
    ancestors: Vec<(State, Compound)>,
    anywhere: State,
    focus_within: bool,
    within_ancestors: Vec<Compound>,
    within_anywhere: bool,
    empties: Vec<Compound>,
    positional: Vec<Placed>,
    relational: Vec<Relation>,
    has_subsequent_sibling: bool,
    max_next_sibling_chain: usize,
    descriptions: HashSet<u64>,
}

impl StateReach {
    fn add(&mut self, sel: &Selector) {
        struct Walk<'a> {
            states: State,
            siblings: bool,
            ancestors: &'a mut Vec<(State, Compound)>,
            anywhere: State,
            within: bool,
            within_ancestors: &'a mut Vec<Compound>,
            within_anywhere: bool,
            empties: &'a mut Vec<Compound>,
            positional: &'a mut Vec<Placed>,
            relational: &'a mut Vec<Relation>,
            subsequent_sibling: bool,
            next_sibling_count: usize,
            descriptions: &'a mut HashSet<u64>,
        }
        fn walk(
            sel: &Selector,
            outer: Option<&Compound>,
            host: Option<(&Compound, &Holder)>,
            w: &mut Walk<'_>,
        ) {
            let nested = host.is_some();
            for (i, (compound, combinator)) in sel.parts.iter().enumerate() {
                match combinator {
                    Some(Combinator::NextSibling) => {
                        w.siblings = true;
                        w.next_sibling_count += 1;
                    }
                    Some(Combinator::SubsequentSibling) => {
                        w.siblings = true;
                        w.subsequent_sibling = true;
                    }
                    _ => {}
                }
                w.descriptions.extend(
                    compound
                        .attrs
                        .iter()
                        .filter_map(|a| crate::dom::description(&a.name.to_ascii_lowercase())),
                );
                let reach = match (i, outer) {
                    (0, None) => None,
                    (0, Some(o)) => Some(o),
                    _ => Some(compound),
                };
                let subject = if i == 0 {
                    host.map_or(compound, |(compound, _)| compound)
                } else {
                    compound
                };
                let holder = Holder::of(sel, i, host.map(|(_, holder)| holder));
                let follows = matches!(
                    combinator,
                    Some(Combinator::NextSibling | Combinator::SubsequentSibling)
                );
                if follows || compound.pseudos.iter().any(depends_on_siblings) {
                    w.positional.push(Placed {
                        subject: subject.clone(),
                        holder: holder.clone(),
                        follows,
                    });
                }
                for p in &compound.pseudos {
                    let bit = match p {
                        Pseudo::Hover => State::HOVER,
                        Pseudo::Active => State::ACTIVE,
                        Pseudo::Focus => State::FOCUS,
                        Pseudo::FocusVisible => State::FOCUS_VISIBLE,
                        Pseudo::FocusWithin => {
                            w.within = true;
                            if nested && i > 0 {
                                w.within_anywhere = true;
                            } else if let Some(c) = reach {
                                w.within_ancestors.push(c.clone());
                            }
                            State::FOCUS
                        }
                        Pseudo::Disabled | Pseudo::Enabled => State::DISABLED,
                        Pseudo::Indeterminate => State::INDETERMINATE,
                        Pseudo::Checked => State::CHECKED,
                        Pseudo::Empty => {
                            w.empties.push(subject.clone());
                            continue;
                        }
                        Pseudo::HasClass(classes) => {
                            w.relational.push(Relation {
                                subject: subject.clone(),
                                classes: classes.clone(),
                            });
                            continue;
                        }
                        Pseudo::Not(list) | Pseudo::Is(list) | Pseudo::Where(list) => {
                            for inner in list {
                                walk(inner, reach, Some((subject, &holder)), w);
                            }
                            continue;
                        }
                        _ => continue,
                    };
                    if !matches!(p, Pseudo::FocusWithin) {
                        if nested && i > 0 {
                            w.anywhere = w.anywhere.union(bit);
                        } else if let Some(c) = reach {
                            w.ancestors.push((bit, c.clone()));
                        }
                    }
                    w.states = w.states.union(bit);
                }
            }
        }
        let mut w = Walk {
            states: State::default(),
            siblings: false,
            ancestors: &mut self.ancestors,
            anywhere: State::default(),
            within: false,
            within_ancestors: &mut self.within_ancestors,
            within_anywhere: false,
            empties: &mut self.empties,
            positional: &mut self.positional,
            relational: &mut self.relational,
            subsequent_sibling: false,
            next_sibling_count: 0,
            descriptions: &mut self.descriptions,
        };
        walk(sel, None, None, &mut w);
        let (
            states,
            siblings,
            anywhere,
            within,
            within_anywhere,
            subsequent_sibling,
            next_sibling_count,
        ) = (
            w.states,
            w.siblings,
            w.anywhere,
            w.within,
            w.within_anywhere,
            w.subsequent_sibling,
            w.next_sibling_count,
        );
        if siblings {
            self.siblings = self.siblings.union(states);
        }
        self.anywhere = self.anywhere.union(anywhere);
        self.focus_within |= within;
        self.within_anywhere |= within_anywhere;
        self.has_subsequent_sibling |= subsequent_sibling;
        self.max_next_sibling_chain = self.max_next_sibling_chain.max(next_sibling_count);
    }
}

pub struct Stylist {
    sheets: Vec<Stylesheet>,
    index: RuleIndex,
    reach: StateReach,
    has_container_queries: bool,
    generation: u64,
    memory: RefCell<Memory>,
    pub env: MediaEnv,
}

pub struct KeyframeValues {
    pub offsets: Vec<f32>,
    pub values: Vec<(Prop, crate::motion::value::Value)>,
    pub easing: Option<crate::motion::timing::Easing>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Origin {
    Agent,
    Presentation,
    Author,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct LayerId {
    origin: Origin,
    inline: bool,
    rank: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum ScopedSeg {
    Named(String),
    Anon(usize, u64),
}

#[derive(Default)]
struct LayerNode {
    order: Vec<ScopedSeg>,
    children: HashMap<ScopedSeg, LayerNode>,
}

impl LayerNode {
    fn insert(&mut self, path: &[ScopedSeg]) {
        let Some((first, rest)) = path.split_first() else {
            return;
        };
        if !self.children.contains_key(first) {
            self.order.push(first.clone());
            self.children.insert(first.clone(), LayerNode::default());
        }
        if let Some(child) = self.children.get_mut(first) {
            child.insert(rest);
        }
    }

    fn assign_postorder(
        &self,
        prefix: &mut Vec<ScopedSeg>,
        next_rank: &mut u32,
        out: &mut HashMap<Vec<ScopedSeg>, u32>,
    ) {
        for seg in &self.order {
            prefix.push(seg.clone());
            if let Some(child) = self.children.get(seg) {
                child.assign_postorder(prefix, next_rank, out);
            }
            out.insert(prefix.clone(), *next_rank);
            *next_rank = next_rank.saturating_add(1);
            prefix.pop();
        }
    }
}

struct LayerRanks {
    agent: HashMap<Vec<ScopedSeg>, u32>,
    author: HashMap<Vec<ScopedSeg>, u32>,
}

impl LayerRanks {
    fn build(sheets: &[Stylesheet], env: &MediaEnv) -> LayerRanks {
        let mut agent_tree = LayerNode::default();
        let mut author_tree = LayerNode::default();
        for (si, sheet) in sheets.iter().enumerate() {
            let tree = if si == 0 {
                &mut agent_tree
            } else {
                &mut author_tree
            };
            for ev in &sheet.layer_events {
                if ev.conditions.iter().all(|c| c.matches(env)) {
                    let scoped: Vec<ScopedSeg> = ev
                        .path
                        .iter()
                        .map(|seg| match seg {
                            LayerSegment::Named(n) => ScopedSeg::Named(n.clone()),
                            LayerSegment::Anon(id) => ScopedSeg::Anon(si, *id),
                        })
                        .collect();
                    tree.insert(&scoped);
                }
            }
        }
        let mut agent = HashMap::new();
        let mut author = HashMap::new();
        let mut prefix = Vec::new();
        let mut rank = 0u32;
        agent_tree.assign_postorder(&mut prefix, &mut rank, &mut agent);
        rank = 0;
        author_tree.assign_postorder(&mut prefix, &mut rank, &mut author);
        LayerRanks { agent, author }
    }

    fn rank(&self, si: usize, path: &[LayerSegment]) -> Option<u32> {
        let scoped: Vec<ScopedSeg> = path
            .iter()
            .map(|seg| match seg {
                LayerSegment::Named(n) => ScopedSeg::Named(n.clone()),
                LayerSegment::Anon(id) => ScopedSeg::Anon(si, *id),
            })
            .collect();
        let map = if si == 0 { &self.agent } else { &self.author };
        map.get(&scoped).copied()
    }
}

fn cascade_tier(
    origin: Origin,
    important: bool,
    inline: bool,
    rank: Option<u32>,
) -> (u8, bool, u32) {
    let band = match (important, origin) {
        (false, Origin::Agent) => 0,
        (false, Origin::Presentation) => 1,
        (false, Origin::Author) => 2,
        (true, Origin::Author | Origin::Presentation) => 3,
        (true, Origin::Agent) => 4,
    };
    let layer_key = if !important {
        rank.unwrap_or(u32::MAX)
    } else {
        rank.map_or(0, |r| u32::MAX - r)
    };
    (band, inline, layer_key)
}

struct Candidate<'a> {
    tier: (u8, bool, u32),
    layer_id: LayerId,
    important: bool,
    specificity: Specificity,
    order: (usize, usize, usize),
    decl: &'a Declaration,
}

fn same_container_size(a: ContainerSize, b: ContainerSize) -> bool {
    (a.width - b.width).abs() <= 1e-3 && (a.height - b.height).abs() <= 1e-3
}

fn container_width(
    doc: &Document,
    mut start: Option<NodeId>,
    containers: &HashMap<NodeId, ContainerSize>,
) -> Option<f32> {
    if containers.is_empty() {
        return None;
    }
    while let Some(n) = start {
        if let Some(size) = containers.get(&n) {
            return Some(size.width);
        }
        start = doc.parent(n);
    }
    None
}

fn matches_containers(
    doc: &Document,
    start: Option<NodeId>,
    queries: &[ContainerQuery],
    result: &StyleResult,
    containers: &HashMap<NodeId, ContainerSize>,
    root_font: f32,
    env: &MediaEnv,
) -> bool {
    queries.iter().all(|q| {
        q.arms.iter().any(|arm| {
            let mut cur = start;
            while let Some(anc) = cur {
                if let Some(style) = result.style(anc)
                    && arm.matches_container_meta(style)
                {
                    return containers
                        .get(&anc)
                        .is_some_and(|&size| arm.evaluate(size, style.font_size, root_font, env));
                }
                cur = doc.parent(anc);
            }
            false
        })
    })
}

impl Stylist {
    pub fn new(env: MediaEnv) -> Stylist {
        let mut stylist = Stylist {
            sheets: Vec::new(),
            index: RuleIndex::default(),
            reach: StateReach::default(),
            has_container_queries: false,
            generation: 0,
            memory: RefCell::default(),
            env,
        };
        stylist.add_stylesheet(Stylesheet::parse(UA_STYLESHEET));
        stylist
    }

    pub fn has_container_queries(&self) -> bool {
        self.has_container_queries
    }

    pub fn add_stylesheet(&mut self, mut sheet: Stylesheet) {
        for frame in sheet.keyframes.iter_mut().flat_map(|k| &mut k.frames) {
            frame.declarations.retain(|d| {
                if invalid_transform(&d.name, &d.value) {
                    sheet
                        .warnings
                        .push(format!("unsupported keyframe declaration for {}", d.name));
                    return false;
                }
                true
            });
        }
        if sheet
            .rules
            .iter()
            .any(|r| !r.container_conditions.is_empty())
        {
            self.has_container_queries = true;
        }
        self.index.add(self.sheets.len(), &sheet);
        for sel in sheet.rules.iter().flat_map(|r| &r.selectors) {
            self.reach.add(sel);
        }
        self.sheets.push(sheet);
        self.generation += 1;
        self.forget_styles();
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn keyframes(&self, name: &str) -> Option<&crate::css::sheet::Keyframes> {
        let has_layers = self.sheets.iter().any(|s| !s.layer_events.is_empty());
        let ranks = has_layers.then(|| LayerRanks::build(&self.sheets, &self.env));
        let mut best: Option<(_, &crate::css::sheet::Keyframes)> = None;
        for (si, sheet) in self.sheets.iter().enumerate() {
            let origin_rank = u8::from(si > 0);
            for (ki, kf) in sheet.keyframes.iter().enumerate() {
                if kf.name != name || !kf.conditions.iter().all(|c| c.matches(&self.env)) {
                    continue;
                }
                let layer_rank = match (&ranks, kf.layer.as_deref()) {
                    (Some(r), Some(path)) => r.rank(si, path).unwrap_or(u32::MAX),
                    _ => u32::MAX,
                };
                let key = (origin_rank, layer_rank, si, ki);
                if best.as_ref().is_none_or(|(b, _)| key > *b) {
                    best = Some((key, kf));
                }
            }
        }
        best.map(|(_, kf)| kf)
    }

    pub fn keyframe_values(
        &self,
        name: &str,
        base: &Styled,
        root_font: f32,
    ) -> Vec<KeyframeValues> {
        self.resolve_frames(name, base, root_font, |_| {})
    }

    fn resolve_frames(
        &self,
        name: &str,
        base: &Styled,
        root_font: f32,
        mut warn: impl FnMut(&str),
    ) -> Vec<KeyframeValues> {
        let Some(rule) = self.keyframes(name) else {
            return Vec::new();
        };
        let ctx = LenCtx {
            font_size: base.style.font_size,
            root_font_size: root_font,
            viewport_width: self.env.width,
            viewport_height: self.env.height,
            parent_font_weight: base.style.font_weight,
            inline_size: None,
            container_read: None,
        };
        let mut out = Vec::new();
        for frame in &rule.frames {
            let mut scratch = (*base.style).clone();
            let mut set: Vec<Prop> = Vec::new();
            let mut easing = None;
            for decl in frame.declarations.iter().filter(|d| !d.important) {
                let value = if has_var(&decl.value) {
                    substitute_vars(&decl.value, &base.custom)
                } else {
                    Some(decl.value.clone())
                };
                let Some(value) = value else {
                    if matches!(decl.name.as_str(), "transform" | "transform-origin") {
                        warn(&decl.name)
                    }
                    continue;
                };
                if invalid_transform(&decl.name, &value) {
                    warn(&decl.name);
                    continue;
                }
                if decl.name == "animation-timing-function" {
                    if let Some(e) = crate::motion::timing::Easing::parse(&value) {
                        easing = Some(e);
                    }
                    continue;
                }
                let name = logical_alias(&decl.name).unwrap_or(&decl.name);
                let longs = longhands_of(name);
                let v = absolutize(&value, &ctx);
                let pairs: Vec<(&str, Vec<Tok>)> = if longs.is_empty() {
                    vec![(name, v)]
                } else {
                    match expand(name, &v).flatten() {
                        Some(e) => e,
                        None => continue,
                    }
                };
                for (long, toks) in pairs {
                    let Some(prop) = Prop::from_name(long) else {
                        continue;
                    };
                    if css_wide(&toks).is_some() {
                        continue;
                    }
                    if set_longhand(long, &toks, &mut scratch, &ctx) {
                        set.retain(|p| *p != prop);
                        set.push(prop);
                    } else if prop == Prop::Transform {
                        warn(long)
                    }
                }
            }
            let values = set
                .into_iter()
                .map(|p| {
                    let v = crate::motion::value::read(&scratch, p);
                    (p, crate::motion::value::resolve(v, &scratch))
                })
                .collect();
            out.push(KeyframeValues {
                offsets: frame.offsets.clone(),
                values,
                easing,
            });
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn matched_rules(
        &self,
        doc: &Document,
        node: NodeId,
        pseudo: Option<PseudoElement>,
        active: &[Vec<bool>],
        result: &StyleResult,
        containers: &HashMap<NodeId, ContainerSize>,
        root_font: f32,
        matcher: &mut MatchCache,
    ) -> Vec<(u32, u32, Specificity)> {
        let mut matched: Vec<(u32, u32, Specificity)> = Vec::new();
        let mut visit = |entries: &[Entry], matcher: &mut MatchCache| {
            for e in entries {
                if !active[e.sheet as usize][e.rule as usize] {
                    continue;
                }
                let rule = &self.sheets[e.sheet as usize].rules[e.rule as usize];
                let sel = &rule.selectors[e.selector as usize];
                let part_matches = sel.pseudo_element == pseudo
                    || (pseudo == Some(PseudoElement::ScrollbarThumbHover)
                        && sel.pseudo_element == Some(PseudoElement::ScrollbarThumb));
                if !part_matches || !sel.matches_cached(doc, node, matcher) {
                    continue;
                }
                if !rule.container_conditions.is_empty()
                    && !matches_containers(
                        doc,
                        if pseudo.is_some() {
                            Some(node)
                        } else {
                            doc.parent(node)
                        },
                        &rule.container_conditions,
                        result,
                        containers,
                        root_font,
                        &self.env,
                    )
                {
                    continue;
                }
                matched.push((e.sheet, e.rule, sel.specificity()));
            }
        };
        if let Some(which) = pseudo {
            visit(
                match which {
                    PseudoElement::Placeholder => &self.index.placeholders,
                    PseudoElement::Before | PseudoElement::After => &self.index.generated,
                    PseudoElement::DetailsMarker => &self.index.markers,
                    _ => &self.index.scrollbar,
                },
                matcher,
            );
        } else {
            if let Some(el) = doc.element(node) {
                if let Some(entries) = el.id.as_ref().and_then(|id| self.index.by_id.get(id)) {
                    visit(entries, matcher);
                }
                for class in &el.classes {
                    if let Some(entries) = self.index.by_class.get(class) {
                        visit(entries, matcher);
                    }
                }
                let by_tag = if el.tag.bytes().any(|b| b.is_ascii_uppercase()) {
                    self.index.by_tag.get(&el.tag.to_ascii_lowercase())
                } else {
                    self.index.by_tag.get(el.tag.as_str())
                };
                if let Some(entries) = by_tag {
                    visit(entries, matcher);
                }
            }
            visit(&self.index.rest, matcher);
        }
        matched.sort_by(|a, b| (a.0, a.1, b.2).cmp(&(b.0, b.1, a.2)));
        matched.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
        matched
    }

    pub fn sheet_warnings(&self) -> impl Iterator<Item = &String> {
        self.sheets.iter().flat_map(|s| s.warnings.iter())
    }

    pub fn compute(&self, doc: &Document) -> StyleResult {
        let containers = Rc::new(HashMap::new());
        self.cascade(doc, None, None, containers, &mut Memory::default())
    }

    pub(crate) fn compute_with_container(
        &self,
        doc: &Document,
        node: NodeId,
        size: ContainerSize,
    ) -> StyleResult {
        let containers = Rc::new(HashMap::from([(node, size)]));
        self.cascade(doc, None, None, containers, &mut Memory::default())
    }

    pub(crate) fn forget_styles(&mut self) {
        *self.memory.get_mut() = Memory::default();
    }

    fn remembered(&self) -> RefMut<'_, Memory> {
        let mut memory = self.memory.borrow_mut();
        if memory.env != self.env {
            *memory = Memory {
                env: self.env,
                ..Memory::default()
            };
        }
        memory
    }

    pub(crate) fn restyle_containers(
        &self,
        doc: &Document,
        prev: &StyleResult,
        next_sizes: HashMap<NodeId, ContainerSize>,
    ) -> Option<StyleResult> {
        let mut changed_containers: Vec<NodeId> = Vec::new();
        for (&node, &size) in &next_sizes {
            let differs = prev
                .container_sizes
                .get(&node)
                .is_none_or(|&old| !same_container_size(old, size));
            if differs {
                changed_containers.push(node);
            }
        }
        for &node in prev.container_sizes.keys() {
            if !next_sizes.contains_key(&node) {
                changed_containers.push(node);
            }
        }
        if changed_containers.is_empty() {
            return None;
        }
        let mut dirty_trees: HashSet<NodeId> = HashSet::new();
        let mut pseudo_owners: Vec<NodeId> = Vec::new();
        let mut dirty_nodes = HashSet::new();
        let mut resized: HashSet<NodeId> = HashSet::new();
        for &c in &changed_containers {
            if !doc.is_live(c) {
                continue;
            }
            if let (Some(&old), Some(&new)) = (prev.container_sizes.get(&c), next_sizes.get(&c))
                && self.same_answers(doc, prev, c, old, new)
            {
                resized.insert(c);
                continue;
            }
            if !self.index.scrollbar.is_empty()
                || (!self.index.placeholders.is_empty()
                    && doc.element(c).is_some_and(crate::field::is_text_field))
            {
                dirty_nodes.insert(c);
            } else {
                pseudo_owners.push(c);
            }
            for &child in doc.children(c) {
                dirty_trees.insert(child);
            }
        }
        if !resized.is_empty() {
            dirty_nodes.extend(prev.container_readers(doc, &resized));
        }
        if dirty_nodes.is_empty() && dirty_trees.is_empty() && pseudo_owners.is_empty() {
            let mut out = prev.clone();
            out.container_sizes = Rc::new(next_sizes);
            out.serial = next_style_serial();
            out.parent_serial = Some(prev.serial);
            out.changed_nodes = Rc::new(Vec::new());
            out.removed_nodes = Rc::new(Vec::new());
            out.restyled = 0;
            out.full_cascade = false;
            return Some(out);
        }
        if dirty_trees.contains(&doc.root())
            || dirty_nodes.len() + dirty_trees.len() > (doc.len() / 4).max(64)
        {
            return Some(self.cascade(
                doc,
                Some(prev),
                Some(prev.focused_ancestors.clone()),
                Rc::new(next_sizes),
                &mut self.remembered(),
            ));
        }
        Some(self.restyle_incremental(
            doc,
            prev,
            dirty_nodes,
            dirty_trees,
            Vec::new(),
            Vec::new(),
            prev.focused_ancestors.clone(),
            false,
            Some(next_sizes),
            &pseudo_owners,
        ))
    }

    fn same_answers(
        &self,
        doc: &Document,
        prev: &StyleResult,
        container: NodeId,
        old: ContainerSize,
        new: ContainerSize,
    ) -> bool {
        let (Some(style), Some(root)) = (prev.style(container), prev.style(doc.root())) else {
            return false;
        };
        self.sheets
            .iter()
            .flat_map(|sheet| &sheet.rules)
            .flat_map(|rule| &rule.container_conditions)
            .flat_map(|query| &query.arms)
            .filter(|arm| arm.matches_container_meta(style))
            .all(|arm| {
                let answer = |size| arm.evaluate(size, style.font_size, root.font_size, &self.env);
                answer(old) == answer(new)
            })
    }

    pub fn restyle(&self, doc: &Document, prev: &StyleResult) -> StyleResult {
        if prev.doc_id != doc.doc_id() || prev.env != self.env || prev.doc_revision > doc.revision()
        {
            return self.compute(doc);
        }
        if prev.doc_revision < doc.log_base_rev() {
            return self.cascade_after(doc, prev, focused_ancestors(doc));
        }
        if prev.doc_revision == doc.revision() {
            let mut out = prev.clone();
            out.restyled = 0;
            out.full_cascade = false;
            out.parent_serial = Some(prev.serial);
            out.changed_nodes = Rc::new(Vec::new());
            out.removed_nodes = Rc::new(Vec::new());
            return out;
        }
        let mut dirty_nodes: HashSet<NodeId> = HashSet::new();
        let mut dirty_trees: HashSet<NodeId> = HashSet::new();
        let mut removed_raw: Vec<NodeId> = Vec::new();
        let mut state_nodes: Vec<NodeId> = Vec::new();
        let mark_following = |dirty_trees: &mut HashSet<NodeId>, node: NodeId| {
            if !self.reach.has_subsequent_sibling && self.reach.max_next_sibling_chain == 0 {
                return;
            }
            let Some(parent) = doc.parent(node) else {
                return;
            };
            let children = doc.children(parent);
            let Some(pos) = children.iter().position(|&c| c == node) else {
                return;
            };
            let mut rem = if self.reach.has_subsequent_sibling {
                usize::MAX
            } else {
                self.reach.max_next_sibling_chain
            };
            let followers: Vec<&Compound> = self
                .reach
                .positional
                .iter()
                .filter(|placed| placed.follows && placed.holder.may_hold(doc, parent))
                .map(|placed| &placed.subject)
                .collect();
            if followers.is_empty() {
                return;
            }
            for &sib in &children[pos + 1..] {
                if doc.element(sib).is_none() {
                    continue;
                }
                if followers.iter().any(|subject| subject.may_match(doc, sib)) {
                    dirty_trees.insert(sib);
                }
                rem -= 1;
                if rem == 0 {
                    break;
                }
            }
        };
        let mut structural_change = false;
        let inserted: HashSet<NodeId> = doc
            .changes_since(prev.doc_revision)
            .filter_map(|kind| match kind {
                ChangeKind::Inserted(node) => Some(node),
                _ => None,
            })
            .collect();
        let may_have_been_empty = |parent: NodeId| {
            self.may_be_empty(doc, parent)
                && doc
                    .element_children(parent)
                    .all(|child| inserted.contains(&child))
        };
        for kind in doc.changes_since(prev.doc_revision) {
            match kind {
                ChangeKind::State(node) => {
                    if doc.is_live(node) {
                        state_nodes.push(node);
                    }
                }
                ChangeKind::InlineStyle(node) => {
                    if doc.is_live(node) {
                        dirty_nodes.insert(node);
                    }
                }
                ChangeKind::Props(node) | ChangeKind::Classes(node) => {
                    if doc.is_live(node) {
                        dirty_trees.insert(node);
                        mark_following(&mut dirty_trees, node);
                    }
                }
                ChangeKind::Described(node, name) => {
                    if doc.is_live(node) && self.reach.descriptions.contains(&name) {
                        dirty_trees.insert(node);
                        mark_following(&mut dirty_trees, node);
                    }
                }
                ChangeKind::Text(parent) => {
                    if doc.is_live(parent) && may_have_been_empty(parent) {
                        dirty_trees.insert(parent);
                        mark_following(&mut dirty_trees, parent);
                    }
                }
                ChangeKind::Children(parent) => {
                    structural_change = true;
                    if !doc.is_live(parent) {
                        continue;
                    }
                    if may_have_been_empty(parent) {
                        dirty_trees.insert(parent);
                        mark_following(&mut dirty_trees, parent);
                    } else if doc.element(parent).is_some_and(|e| e.tag == "fieldset") {
                        dirty_trees.insert(parent);
                    } else {
                        let placed: Vec<&Compound> = self
                            .reach
                            .positional
                            .iter()
                            .filter(|placed| placed.holder.may_hold(doc, parent))
                            .map(|placed| &placed.subject)
                            .collect();
                        if !placed.is_empty() {
                            dirty_trees.extend(
                                doc.element_children(parent).filter(|&child| {
                                    placed.iter().any(|c| c.may_match(doc, child))
                                }),
                            );
                        }
                    }
                }
                ChangeKind::Inserted(node) => {
                    structural_change = true;
                    if doc.is_live(node) {
                        dirty_trees.insert(node);
                    }
                }
                ChangeKind::Removed(node) => {
                    structural_change = true;
                    removed_raw.push(node);
                }
                ChangeKind::ElementMut(node) => {
                    if doc.is_live(node) {
                        dirty_trees.insert(doc.parent(node).unwrap_or(node));
                    }
                }
                ChangeKind::NoStyle => {}
            }
        }
        let relations = self.moved_relations(doc, prev);
        for &(node, _) in &relations {
            dirty_trees.insert(node.id());
            mark_following(&mut dirty_trees, node.id());
        }
        let relations = if relations.is_empty() {
            prev.relations.clone()
        } else {
            let mut kept = (*prev.relations).clone();
            kept.retain(|&node, _| doc.resolve(node).is_some());
            for (node, answers) in relations {
                if answers.is_empty() {
                    kept.remove(&node);
                } else {
                    kept.insert(node, answers);
                }
            }
            Rc::new(kept)
        };
        removed_raw.sort_unstable();
        removed_raw.dedup();
        let removed_nodes: Vec<NodeId> = removed_raw
            .into_iter()
            .filter(|&n| !doc.is_live(n) && prev.generations.get(n).copied().flatten().is_some())
            .collect();
        state_nodes.sort_unstable();
        state_nodes.dedup();
        let mut focus_moved = false;
        for &node in &state_nodes {
            let prev_gen = prev.generations.get(node).copied().flatten();
            let current_gen = doc.live_generation(node);
            if prev_gen != current_gen {
                continue;
            }
            let was = prev.states.get(node).copied().unwrap_or_default();
            let now = doc.state(node);
            if was == now {
                continue;
            }
            let flipped = was.difference(now);
            focus_moved |= flipped.contains(State::FOCUS);
            let sibling_hit = flipped.intersects(self.reach.siblings);
            let top = if sibling_hit {
                doc.parent(node).unwrap_or(node)
            } else {
                node
            };
            let deep = sibling_hit
                || flipped.intersects(self.reach.anywhere)
                || self
                    .reach
                    .ancestors
                    .iter()
                    .any(|(bit, c)| flipped.intersects(*bit) && c.may_match(doc, node));
            if deep {
                dirty_trees.insert(top);
            } else {
                dirty_nodes.insert(node);
            }
        }
        let current_focus = focused_ancestors(doc);
        let within_changed = focus_moved || prev.focused_ancestors != current_focus;
        if within_changed && self.reach.focus_within {
            for node in symmetric_diff(&prev.focused_ancestors, &current_focus) {
                if !doc.is_live(node) {
                    continue;
                }
                let sibling_hit = self.reach.siblings.contains(State::FOCUS);
                let top = if sibling_hit {
                    doc.parent(node).unwrap_or(node)
                } else {
                    node
                };
                let deep = top != node
                    || self.reach.within_anywhere
                    || self
                        .reach
                        .within_ancestors
                        .iter()
                        .any(|c| c.may_match(doc, node));
                if deep {
                    dirty_trees.insert(top);
                } else {
                    dirty_nodes.insert(node);
                }
            }
        }
        if dirty_nodes.is_empty()
            && dirty_trees.is_empty()
            && removed_nodes.is_empty()
            && !structural_change
        {
            let mut out = prev.clone();
            if !state_nodes.is_empty() {
                let mut states = (*prev.states).clone();
                if states.len() < doc.len() {
                    states.resize(doc.len(), State::default());
                }
                for &n in &state_nodes {
                    if doc.is_live(n) && n < states.len() {
                        states[n] = doc.state(n);
                    }
                }
                out.states = Rc::new(states);
            }
            out.focused_ancestors = current_focus;
            out.doc_revision = doc.revision();
            out.serial = next_style_serial();
            out.parent_serial = Some(prev.serial);
            out.changed_nodes = Rc::new(Vec::new());
            out.removed_nodes = Rc::new(Vec::new());
            out.restyled = 0;
            out.full_cascade = false;
            return out;
        }
        let apart = |&node: &NodeId| doc.parent(node).is_none_or(|p| !inserted.contains(&p));
        dirty_nodes.retain(apart);
        dirty_trees.retain(apart);
        if dirty_trees.contains(&doc.root())
            || dirty_nodes.len() + dirty_trees.len() > (doc.len() / 4).max(64)
        {
            return self.cascade_after(doc, prev, current_focus);
        }
        let mut next = self.restyle_incremental(
            doc,
            prev,
            dirty_nodes,
            dirty_trees,
            removed_nodes,
            state_nodes,
            current_focus,
            structural_change,
            None,
            &[],
        );
        if !next.full_cascade {
            next.relations = relations;
        }
        next
    }

    fn cascade_after(
        &self,
        doc: &Document,
        prev: &StyleResult,
        focus_chain: Vec<NodeId>,
    ) -> StyleResult {
        let mut sizes = (*prev.container_sizes).clone();
        sizes.retain(|&n, _| {
            doc.is_live(n) && prev.generations.get(n).copied().flatten() == doc.live_generation(n)
        });
        self.cascade(
            doc,
            Some(prev),
            Some(focus_chain),
            Rc::new(sizes),
            &mut self.remembered(),
        )
    }

    fn may_be_empty(&self, doc: &Document, node: NodeId) -> bool {
        self.reach.empties.iter().any(|c| c.may_match(doc, node))
    }

    fn relations(&self, doc: &Document, node: NodeId, matcher: &mut MatchCache) -> Vec<bool> {
        let mut answers = Vec::new();
        for (i, relation) in self.reach.relational.iter().enumerate() {
            if relation.subject.may_match(doc, node) {
                answers.resize(self.reach.relational.len(), false);
                answers[i] = relation
                    .classes
                    .iter()
                    .any(|class| matcher.has_descendant_class(doc, node, class));
            }
        }
        answers
    }

    fn moved_relations(&self, doc: &Document, prev: &StyleResult) -> Vec<(NodeRef, Vec<bool>)> {
        if self.reach.relational.is_empty() {
            return Vec::new();
        }
        let mut seen = HashSet::new();
        let mut moved = Vec::new();
        let mut matcher = MatchCache::default();
        for start in doc
            .changes_since(prev.doc_revision)
            .filter_map(|kind| match kind {
                ChangeKind::Children(n)
                | ChangeKind::Classes(n)
                | ChangeKind::Props(n)
                | ChangeKind::ElementMut(n) => Some(n),
                ChangeKind::Described(n, name) if self.reach.descriptions.contains(&name) => {
                    Some(n)
                }
                _ => None,
            })
            .filter(|&n| doc.is_live(n))
        {
            for node in std::iter::once(start)
                .chain(doc.ancestors(start))
                .take_while(|&n| seen.insert(n))
            {
                let Some(handle) = doc.handle(node) else {
                    continue;
                };
                let now = self.relations(doc, node, &mut matcher);
                let before = prev.relations.get(&handle).map_or(&[][..], Vec::as_slice);
                if now != before {
                    moved.push((handle, now));
                }
            }
        }
        moved
    }

    #[allow(clippy::too_many_arguments)]
    fn restyle_incremental(
        &self,
        doc: &Document,
        prev: &StyleResult,
        dirty_nodes: HashSet<NodeId>,
        dirty_trees: HashSet<NodeId>,
        removed_nodes: Vec<NodeId>,
        state_nodes: Vec<NodeId>,
        current_focus: Vec<NodeId>,
        structural_change: bool,
        override_containers: Option<HashMap<NodeId, ContainerSize>>,
        extra_pseudo_owners: &[NodeId],
    ) -> StyleResult {
        let mut base_styles = prev.styles[..prev.first_pseudo.min(prev.styles.len())].to_vec();
        if base_styles.len() < doc.len() {
            base_styles.resize(doc.len(), None);
        }
        let mut result = StyleResult {
            styles: base_styles,
            warnings: prev.warnings.clone(),
            dark: self.env.dark,
            env: self.env,
            doc_id: doc.doc_id(),
            doc_revision: doc.revision(),
            serial: next_style_serial(),
            parent_serial: Some(prev.serial),
            full_cascade: false,
            ..StyleResult::default()
        };
        let mut cv_changed = false;
        let mut containers_changed = false;
        let mut container_sizes_dirty = override_containers.is_some();
        let mut next_containers =
            override_containers.unwrap_or_else(|| (*prev.container_sizes).clone());
        let removed_set: HashSet<NodeId> = removed_nodes.iter().copied().collect();
        for &r in &removed_nodes {
            if r < prev.first_pseudo
                && let Some(s) = prev.styles.get(r).and_then(|s| s.as_ref())
            {
                if s.style.content_visibility != super::computed::ContentVisibility::Visible {
                    cv_changed = true;
                }
                if s.style.container_type != ContainerType::Normal {
                    containers_changed = true;
                }
            }
            if next_containers.remove(&r).is_some() {
                container_sizes_dirty = true;
            }
            if r < result.styles.len() {
                result.styles[r] = None;
            }
        }
        let active: Vec<Vec<bool>> = self
            .sheets
            .iter()
            .map(|sheet| {
                sheet
                    .rules
                    .iter()
                    .map(|r| r.conditions.iter().all(|c| c.matches(&self.env)))
                    .collect()
            })
            .collect();
        let layers = LayerRanks::build(&self.sheets, &self.env);
        let above_root = Styled::default();
        let mut memory = self.remembered();
        let mut root_font = result.style(doc.root()).map_or(16.0, |s| s.font_size);
        let initial = ComputedStyle::default();
        let mut backup = ComputedStyle::default();
        let mut matcher = MatchCache::default();

        let mut seeds: Vec<(usize, NodeId, bool)> = Vec::new();
        for &n in &dirty_trees {
            if !doc.is_live(n) {
                continue;
            }
            if doc.ancestors(n).any(|a| dirty_trees.contains(&a)) {
                continue;
            }
            let depth = doc.ancestors(n).count();
            seeds.push((depth, n, true));
        }
        for &n in &dirty_nodes {
            if !doc.is_live(n)
                || dirty_trees.contains(&n)
                || doc.ancestors(n).any(|a| dirty_trees.contains(&a))
            {
                continue;
            }
            let depth = doc.ancestors(n).count();
            seeds.push((depth, n, false));
        }
        seeds.sort_unstable();

        let mut visited: HashSet<NodeId> = HashSet::new();
        let mut changed_nodes: Vec<NodeId> = Vec::new();
        let mut stack: Vec<(NodeId, bool)> = Vec::new();

        for (_, seed, subtree) in seeds {
            if visited.contains(&seed) {
                continue;
            }
            stack.push((seed, subtree));
            while let Some((node, force_children)) = stack.pop() {
                if !visited.insert(node) {
                    continue;
                }
                let same_gen =
                    prev.generations.get(node).copied().flatten() == doc.live_generation(node);
                if !same_gen && next_containers.remove(&node).is_some() {
                    container_sizes_dirty = true;
                }
                changed_nodes.push(node);
                result.restyled += 1;
                let before = if same_gen {
                    prev.styles.get(node).and_then(|s| s.as_ref())
                } else {
                    None
                };
                let styled = self.style_node(
                    doc,
                    node,
                    &active,
                    &layers,
                    &next_containers,
                    &mut result,
                    Caches {
                        memory: &mut memory,
                        matcher: &mut matcher,
                        root: &above_root,
                        initial: &initial,
                        backup: &mut backup,
                    },
                    root_font,
                    before,
                );
                if node == doc.root() {
                    root_font = styled.style.font_size;
                }
                if node == doc.root() && before.is_none_or(|b| b.style.font_size != root_font) {
                    return self.cascade(
                        doc,
                        Some(prev),
                        Some(current_focus),
                        Rc::new(next_containers),
                        &mut memory,
                    );
                }
                let was_cv = node != doc.root()
                    && before.is_some_and(|b| {
                        b.style.content_visibility != super::computed::ContentVisibility::Visible
                    });
                let is_cv = node != doc.root()
                    && doc.element(node).is_some()
                    && styled.style.content_visibility
                        != super::computed::ContentVisibility::Visible;
                if was_cv != is_cv {
                    cv_changed = true;
                }
                let was_container =
                    before.is_some_and(|b| b.style.container_type != ContainerType::Normal);
                let is_container = doc.element(node).is_some()
                    && styled.style.container_type != ContainerType::Normal;
                if was_container != is_container {
                    containers_changed = true;
                }
                if !is_container && next_containers.remove(&node).is_some() {
                    container_sizes_dirty = true;
                }
                let container_meta_changed = before.is_none_or(|b| {
                    b.style.container_type != styled.style.container_type
                        || b.style.container_name != styled.style.container_name
                        || (styled.style.container_type != ContainerType::Normal
                            && b.style.font_size != styled.style.font_size)
                });
                let force_children =
                    force_children || dirty_trees.contains(&node) || container_meta_changed;
                let push_children =
                    force_children || !before.is_some_and(|b| same_styled(b, &styled));
                result.styles[node] = Some(styled);
                if push_children {
                    for &c in doc.children(node).iter().rev() {
                        stack.push((c, force_children));
                    }
                }
            }
        }

        let mut pseudo_nodes: Vec<NodeId> = changed_nodes.clone();
        let mut pseudo_visited = visited.clone();
        for &owner in extra_pseudo_owners {
            if doc.is_live(owner) && pseudo_visited.insert(owner) {
                pseudo_nodes.push(owner);
            }
        }
        self.generate_incremental(
            doc,
            prev,
            &pseudo_nodes,
            &pseudo_visited,
            &removed_set,
            structural_change,
            &active,
            &layers,
            &next_containers,
            &mut result,
            root_font,
            (&mut memory, &mut matcher),
        );

        let mut states = (*prev.states).clone();
        if states.len() < doc.len() {
            states.resize(doc.len(), State::default());
        }
        let mut generations = (*prev.generations).clone();
        if generations.len() < doc.len() {
            generations.resize(doc.len(), None);
        }
        for &r in &removed_nodes {
            if r < states.len() {
                states[r] = State::default();
            }
            if r < generations.len() {
                generations[r] = None;
            }
        }
        for &n in &changed_nodes {
            states[n] = doc.state(n);
            generations[n] = doc.live_generation(n);
        }
        for &n in &state_nodes {
            if doc.is_live(n) && n < states.len() {
                states[n] = doc.state(n);
            }
        }
        result.cv_nodes = if cv_changed {
            let mut cv: Vec<NodeId> = prev
                .cv_nodes
                .iter()
                .copied()
                .filter(|&n| {
                    !removed_set.contains(&n)
                        && !visited.contains(&n)
                        && doc.is_live(n)
                        && doc.element(n).is_some()
                        && n != doc.root()
                })
                .collect();
            for &n in &changed_nodes {
                if n != doc.root()
                    && doc.element(n).is_some()
                    && result.style(n).is_some_and(|s| {
                        s.content_visibility != super::computed::ContentVisibility::Visible
                    })
                {
                    cv.push(n);
                }
            }
            cv.sort_unstable();
            cv.dedup();
            Rc::new(cv)
        } else {
            prev.cv_nodes.clone()
        };
        result.container_nodes = if containers_changed {
            let mut cn: Vec<NodeId> = prev
                .container_nodes
                .iter()
                .copied()
                .filter(|&n| {
                    !removed_set.contains(&n)
                        && !visited.contains(&n)
                        && doc.is_live(n)
                        && doc.element(n).is_some()
                })
                .collect();
            for &n in &changed_nodes {
                if doc.element(n).is_some()
                    && result
                        .style(n)
                        .is_some_and(|s| s.container_type != ContainerType::Normal)
                {
                    cn.push(n);
                }
            }
            cn.sort_unstable();
            cn.dedup();
            Rc::new(cn)
        } else {
            prev.container_nodes.clone()
        };
        result.container_sizes = if container_sizes_dirty {
            Rc::new(next_containers)
        } else {
            prev.container_sizes.clone()
        };
        result.changed_nodes = Rc::new(changed_nodes);
        result.removed_nodes = Rc::new(removed_nodes);
        result.states = Rc::new(states);
        result.generations = Rc::new(generations);
        result.focused_ancestors = current_focus;
        result.relations = prev.relations.clone();
        result
    }

    fn cascade(
        &self,
        doc: &Document,
        prev: Option<&StyleResult>,
        focus_chain: Option<Vec<NodeId>>,
        containers: Rc<HashMap<NodeId, ContainerSize>>,
        memory: &mut Memory,
    ) -> StyleResult {
        let mut result = StyleResult {
            styles: vec![None; doc.len()],
            warnings: self.sheet_warnings().cloned().collect(),
            dark: self.env.dark,
            env: self.env,
            doc_id: doc.doc_id(),
            doc_revision: doc.revision(),
            serial: next_style_serial(),
            parent_serial: None,
            full_cascade: true,
            ..StyleResult::default()
        };
        for e in &self.index.scrollbar {
            let rule = &self.sheets[e.sheet as usize].rules[e.rule as usize];
            let bar = rule.selectors[e.selector as usize].pseudo_element
                == Some(PseudoElement::Scrollbar);
            for decl in &rule.declarations {
                let name = decl.name.as_str();
                if !(name.starts_with("--")
                    || ((name.starts_with("background-") || name.starts_with("border-"))
                        && super::computed::supports_declaration(name, &decl.value))
                    || matches!(
                        name,
                        "background" | "border" | "box-shadow" | "display" | "visibility" | "color"
                    )
                    || bar && matches!(name, "width" | "height"))
                {
                    result
                        .warnings
                        .insert(format!("unsupported scrollbar property: {name}"));
                }
            }
        }
        for e in &self.index.markers {
            let rule = &self.sheets[e.sheet as usize].rules[e.rule as usize];
            for decl in &rule.declarations {
                if decl.name != "display"
                    || !matches!(words(&decl.value).as_slice(),[Tok::Ident(n)] if n.eq_ignore_ascii_case("none"))
                {
                    result.warnings.insert(
                        "only display:none is supported on ::-webkit-details-marker".into(),
                    );
                }
            }
        }
        for e in &self.index.placeholders {
            let rule = &self.sheets[e.sheet as usize].rules[e.rule as usize];
            for decl in &rule.declarations {
                if !matches!(decl.name.as_str(), "color" | "opacity")
                    && !decl.name.starts_with("--")
                {
                    result
                        .warnings
                        .insert(format!("unsupported ::placeholder property: {}", decl.name));
                }
            }
        }
        let active: Vec<Vec<bool>> = self
            .sheets
            .iter()
            .map(|sheet| {
                sheet
                    .rules
                    .iter()
                    .map(|r| r.conditions.iter().all(|c| c.matches(&self.env)))
                    .collect()
            })
            .collect();
        let layers = LayerRanks::build(&self.sheets, &self.env);
        let above_root = Styled::default();
        let mut root_font = 16.0;
        let initial = ComputedStyle::default();
        let mut backup = ComputedStyle::default();
        let mut matcher = MatchCache::default();
        let mut cv_nodes: Vec<NodeId> = Vec::new();
        let mut container_nodes: Vec<NodeId> = Vec::new();
        let order = doc.descendants(doc.root());
        for &node in &order {
            result.restyled += 1;
            let before = prev
                .filter(|prev| {
                    prev.generations.get(node).copied().flatten() == doc.live_generation(node)
                })
                .and_then(|prev| prev.styles.get(node)?.as_ref());
            let styled = self.style_node(
                doc,
                node,
                &active,
                &layers,
                &containers,
                &mut result,
                Caches {
                    memory,
                    matcher: &mut matcher,
                    root: &above_root,
                    initial: &initial,
                    backup: &mut backup,
                },
                root_font,
                before,
            );
            if node == doc.root() {
                root_font = styled.style.font_size;
            }
            if node != doc.root()
                && doc.element(node).is_some()
                && styled.style.content_visibility != super::computed::ContentVisibility::Visible
            {
                cv_nodes.push(node);
            }
            if doc.element(node).is_some() && styled.style.container_type != ContainerType::Normal {
                container_nodes.push(node);
            }
            result.styles[node] = Some(styled);
        }
        self.generate(
            (doc, &order),
            &active,
            &layers,
            &containers,
            &mut result,
            root_font,
            (memory, &mut matcher),
        );
        result.changed_nodes = Rc::new(Vec::new());
        result.removed_nodes = Rc::new(Vec::new());
        result.cv_nodes = Rc::new(cv_nodes);
        result.container_nodes = Rc::new(container_nodes);
        result.container_sizes = containers;
        result.states = Rc::new((0..doc.len()).map(|n| doc.state(n)).collect());
        result.generations = Rc::new((0..doc.len()).map(|n| doc.live_generation(n)).collect());
        result.focused_ancestors = focus_chain.unwrap_or_else(|| focused_ancestors(doc));
        if !self.reach.relational.is_empty() {
            result.relations = Rc::new(
                order
                    .iter()
                    .filter_map(|&n| {
                        let answers = self.relations(doc, n, &mut matcher);
                        (!answers.is_empty()).then_some((doc.handle(n)?, answers))
                    })
                    .collect(),
            );
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn style_node(
        &self,
        doc: &Document,
        node: NodeId,
        active: &[Vec<bool>],
        layers: &LayerRanks,
        containers: &HashMap<NodeId, ContainerSize>,
        result: &mut StyleResult,
        caches: Caches<'_>,
        root_font: f32,
        before: Option<&Styled>,
    ) -> Styled {
        let parent = doc
            .parent(node)
            .and_then(|p| result.styles[p].clone())
            .unwrap_or_else(|| caches.root.clone());
        if doc.text(node).is_some() {
            let key = ShareKey::new(Kind::Text, &parent, root_font, None);
            if let Some(known) = caches.memory.find(&key, &mut result.warnings) {
                return known;
            }
            let mut style = inherit_from(&parent.style);
            style.display = super::computed::BoxDisplay::Inline;
            style.unicode_bidi = parent.style.unicode_bidi;
            style.decorations = parent.style.decorations.clone();
            style.finish();
            let styled = unchanged(
                before,
                Styled {
                    style: Rc::new(style),
                    custom: parent.custom.clone(),
                    reads_container: false,
                },
            );
            let known = Remembered {
                styled: styled.clone(),
                warnings: BTreeSet::new(),
                _parent: parent,
            };
            caches.memory.keep(key, known);
            return styled;
        }
        let matched = self.matched_rules(
            doc,
            node,
            None,
            active,
            result,
            containers,
            root_font,
            caches.matcher,
        );
        let has_inline = doc.element(node).is_some_and(|e| {
            e.inline_style.is_some()
                || e.is_graphic()
                || e.tag == "input"
                || doc.node(node).resized_height.is_some()
        });
        let placeholder = !self.index.placeholders.is_empty()
            && doc.element(node).is_some_and(crate::field::is_text_field);
        let inline_size = container_width(doc, doc.parent(node), containers);
        let key = (!has_inline && !placeholder && node != doc.root()).then(|| ShareKey {
            rules: matched.clone(),
            ..ShareKey::new(Kind::Element, &parent, root_font, inline_size)
        });
        if let Some(known) = key
            .as_ref()
            .and_then(|key| caches.memory.find(key, &mut result.warnings))
        {
            return known;
        }
        let mut warnings = BTreeSet::new();
        let mut styled = self.compute_element(
            doc,
            node,
            &matched,
            layers,
            Parent {
                style: &parent.style,
                custom: &parent.custom,
                root_font,
                generated: false,
                inline_size,
            },
            Scratch {
                initial: caches.initial,
                backup: caches.backup,
                warnings: &mut warnings,
            },
        );
        let overflow = styled.style.layout.overflow;
        let scrollable = node == doc.root()
            || overflow.x == taffy::Overflow::Scroll
            || overflow.y == taffy::Overflow::Scroll;
        let scrollbar = !self.index.scrollbar.is_empty()
            && scrollable
            && styled.style.scrollbar_width == super::computed::ScrollbarWidth::Auto
            && styled.style.scrollbar_color.is_none();
        if self.has_container_queries && (placeholder || scrollbar) {
            result.styles[node] = Some(styled.clone());
        }
        if placeholder {
            let rules = self.matched_rules(
                doc,
                node,
                Some(PseudoElement::Placeholder),
                active,
                result,
                containers,
                root_font,
                caches.matcher,
            );
            if !rules.is_empty() {
                let placeholder = self.compute_element(
                    doc,
                    node,
                    &rules,
                    layers,
                    Parent {
                        style: &styled.style,
                        custom: &styled.custom,
                        root_font,
                        generated: true,
                        inline_size,
                    },
                    Scratch {
                        initial: caches.initial,
                        backup: caches.backup,
                        warnings: &mut warnings,
                    },
                );
                styled.reads_container |= placeholder.reads_container;
                let color = placeholder.style.color;
                Rc::make_mut(&mut styled.style).placeholder_color =
                    Some(color.with_alpha(color.a * placeholder.style.opacity));
            }
        }
        if scrollbar {
            let mut reads_container = false;
            let mut part = |which| {
                let rules = self.matched_rules(
                    doc,
                    node,
                    Some(which),
                    active,
                    result,
                    containers,
                    root_font,
                    caches.matcher,
                );
                if rules.is_empty() {
                    return None;
                }
                let part = self.compute_element(
                    doc,
                    node,
                    &rules,
                    layers,
                    Parent {
                        style: &styled.style,
                        custom: &styled.custom,
                        root_font,
                        generated: true,
                        inline_size: container_width(doc, Some(node), containers),
                    },
                    Scratch {
                        initial: caches.initial,
                        backup: caches.backup,
                        warnings: &mut warnings,
                    },
                );
                reads_container |= part.reads_container;
                Some(part.style)
            };
            let parts = crate::scroll::ScrollbarParts {
                bar: part(PseudoElement::Scrollbar),
                track: part(PseudoElement::ScrollbarTrack),
                thumb: part(PseudoElement::ScrollbarThumb),
                hover: part(PseudoElement::ScrollbarThumbHover),
            };
            styled.reads_container |= reads_container;
            if parts != crate::scroll::ScrollbarParts::default() {
                Rc::make_mut(&mut styled.style).scrollbar_parts = Some(Rc::new(parts));
            }
        }
        let font = match node == doc.root() {
            true => styled.style.font_size,
            false => root_font,
        };
        for name in styled.style.motion.animation_name.iter().flatten() {
            self.resolve_frames(name, &styled, font, |property| {
                warnings.insert(format!("unsupported keyframe declaration for {property}"));
            });
        }
        result.warnings.extend(warnings.iter().cloned());
        let styled = unchanged(before, styled);
        if let Some(key) = key.filter(|_| !scrollbar) {
            let known = Remembered {
                styled: styled.clone(),
                warnings,
                _parent: parent,
            };
            caches.memory.keep(key, known);
        }
        styled
    }

    #[allow(clippy::too_many_arguments)]
    fn generate_for_node(
        &self,
        doc: &Document,
        node: NodeId,
        active: &[Vec<bool>],
        layers: &LayerRanks,
        containers: &HashMap<NodeId, ContainerSize>,
        result: &mut StyleResult,
        root_font: f32,
        (memory, matcher): (&mut Memory, &mut MatchCache),
        initial: &ComputedStyle,
        backup: &mut ComputedStyle,
        made: &mut Vec<(PseudoBox, Styled)>,
    ) {
        if doc
            .element(node)
            .is_none_or(|e| e.is_graphic() || crate::field::is_text_field(e))
        {
            return;
        }
        let Some(owner) = result.styles[node].clone() else {
            return;
        };
        if owner.style.display == super::computed::BoxDisplay::None {
            return;
        }
        for after in [false, true] {
            let want = if after {
                PseudoElement::After
            } else {
                PseudoElement::Before
            };
            let matched = self.matched_rules(
                doc,
                node,
                Some(want),
                active,
                result,
                containers,
                root_font,
                matcher,
            );
            if matched.is_empty() {
                continue;
            }
            let inline_size = container_width(doc, Some(node), containers);
            let key = ShareKey {
                rules: matched,
                ..ShareKey::new(Kind::Generated, &owner, root_font, inline_size)
            };
            let styled = memory.find(&key, &mut result.warnings).unwrap_or_else(|| {
                let mut warnings = BTreeSet::new();
                let styled = self.compute_element(
                    doc,
                    node,
                    &key.rules,
                    layers,
                    Parent {
                        style: &owner.style,
                        custom: &owner.custom,
                        root_font,
                        generated: true,
                        inline_size,
                    },
                    Scratch {
                        initial,
                        backup,
                        warnings: &mut warnings,
                    },
                );
                result.warnings.extend(warnings.iter().cloned());
                let known = Remembered {
                    styled: styled.clone(),
                    warnings,
                    _parent: owner.clone(),
                };
                memory.keep(key, known);
                styled
            });
            if styled.style.content.is_none()
                || styled.style.display == super::computed::BoxDisplay::None
            {
                continue;
            }
            made.push((PseudoBox { owner: node, after }, styled));
        }
    }

    fn finish_generated(&self, result: &mut StyleResult, made: Vec<(PseudoBox, Styled)>) {
        for (pseudo, styled) in made {
            let id = result.styles.len();
            result.styles.push(Some(styled));
            result.pseudos.push(pseudo);
            result
                .pseudo_index
                .entry(pseudo.owner)
                .or_insert([None, None])[usize::from(pseudo.after)] = Some(id);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn generate(
        &self,
        (doc, order): (&Document, &[NodeId]),
        active: &[Vec<bool>],
        layers: &LayerRanks,
        containers: &HashMap<NodeId, ContainerSize>,
        result: &mut StyleResult,
        root_font: f32,
        (memory, matcher): (&mut Memory, &mut MatchCache),
    ) {
        result.first_pseudo = result.styles.len();
        if self.index.generated.is_empty() {
            return;
        }
        let initial = ComputedStyle::default();
        let mut backup = ComputedStyle::default();
        let mut made: Vec<(PseudoBox, Styled)> = Vec::new();
        for &node in order {
            self.generate_for_node(
                doc,
                node,
                active,
                layers,
                containers,
                result,
                root_font,
                (memory, matcher),
                &initial,
                &mut backup,
                &mut made,
            );
        }
        self.finish_generated(result, made);
    }

    #[allow(clippy::too_many_arguments)]
    fn generate_incremental(
        &self,
        doc: &Document,
        prev: &StyleResult,
        changed_nodes: &[NodeId],
        visited: &HashSet<NodeId>,
        removed_set: &HashSet<NodeId>,
        structural_change: bool,
        active: &[Vec<bool>],
        layers: &LayerRanks,
        containers: &HashMap<NodeId, ContainerSize>,
        result: &mut StyleResult,
        root_font: f32,
        (memory, matcher): (&mut Memory, &mut MatchCache),
    ) {
        result.first_pseudo = result.styles.len();
        if self.index.generated.is_empty() {
            return;
        }
        let initial = ComputedStyle::default();
        let mut backup = ComputedStyle::default();
        let mut fresh: Vec<(PseudoBox, Styled)> = Vec::new();
        for &node in changed_nodes {
            self.generate_for_node(
                doc,
                node,
                active,
                layers,
                containers,
                result,
                root_font,
                (memory, matcher),
                &initial,
                &mut backup,
                &mut fresh,
            );
        }
        let prev_touched = removed_set
            .iter()
            .any(|n| prev.pseudo_index.contains_key(n))
            || visited.iter().any(|n| prev.pseudo_index.contains_key(n));
        if !structural_change
            && !prev_touched
            && fresh.is_empty()
            && result.first_pseudo == prev.first_pseudo
        {
            result
                .styles
                .extend_from_slice(&prev.styles[prev.first_pseudo..]);
            result.pseudos = prev.pseudos.clone();
            result.pseudo_index = prev.pseudo_index.clone();
            return;
        }
        let mut made: Vec<(PseudoBox, Styled)> =
            Vec::with_capacity(prev.pseudos.len() + fresh.len());
        if !structural_change {
            let mut fresh_map: HashMap<(NodeId, bool), Styled> = fresh
                .into_iter()
                .map(|(p, s)| ((p.owner, p.after), s))
                .collect();
            for (offset, &pseudo) in prev.pseudos.iter().enumerate() {
                if removed_set.contains(&pseudo.owner) || !doc.is_live(pseudo.owner) {
                    continue;
                }
                if visited.contains(&pseudo.owner) {
                    if let Some(styled) = fresh_map.remove(&(pseudo.owner, pseudo.after)) {
                        made.push((pseudo, styled));
                    }
                } else if let Some(Some(styled)) = prev.styles.get(prev.first_pseudo + offset) {
                    made.push((pseudo, styled.clone()));
                }
            }
            for ((owner, after), styled) in fresh_map {
                let pseudo = PseudoBox { owner, after };
                let pos = made
                    .binary_search_by(|(p, _)| cmp_pseudo_order(doc, *p, pseudo))
                    .unwrap_or_else(|i| i);
                made.insert(pos, (pseudo, styled));
            }
        } else {
            for (offset, &pseudo) in prev.pseudos.iter().enumerate() {
                if visited.contains(&pseudo.owner)
                    || removed_set.contains(&pseudo.owner)
                    || !doc.is_live(pseudo.owner)
                {
                    continue;
                }
                if let Some(Some(styled)) = prev.styles.get(prev.first_pseudo + offset) {
                    made.push((pseudo, styled.clone()));
                }
            }
            for (pseudo, styled) in fresh {
                let pos = made
                    .binary_search_by(|(p, _)| cmp_pseudo_order(doc, *p, pseudo))
                    .unwrap_or_else(|i| i);
                made.insert(pos, (pseudo, styled));
            }
        }
        self.finish_generated(result, made);
    }

    fn compute_element(
        &self,
        doc: &Document,
        node: NodeId,
        matched: &[(u32, u32, Specificity)],
        layers: &LayerRanks,
        parent: Parent<'_>,
        scratch: Scratch<'_>,
    ) -> Styled {
        let Parent {
            style: parent,
            custom: parent_custom,
            root_font,
            generated,
            inline_size,
        } = parent;
        let Scratch {
            initial,
            backup,
            warnings,
        } = scratch;
        let mut candidates: Vec<Candidate> = Vec::new();
        for &(si, ri, specificity) in matched {
            let rule = &self.sheets[si as usize].rules[ri as usize];
            let origin = if si == 0 {
                Origin::Agent
            } else {
                Origin::Author
            };
            let rank = rule
                .layer
                .as_deref()
                .and_then(|path| layers.rank(si as usize, path));
            for (di, decl) in rule.declarations.iter().enumerate() {
                candidates.push(Candidate {
                    tier: cascade_tier(origin, decl.important, false, rank),
                    layer_id: LayerId {
                        origin,
                        inline: false,
                        rank,
                    },
                    important: decl.important,
                    specificity,
                    order: (si as usize, ri as usize, di),
                    decl,
                });
            }
        }
        let presented = if generated {
            Vec::new()
        } else {
            presentation(doc, node)
        };
        for (di, decl) in presented.iter().enumerate() {
            candidates.push(Candidate {
                tier: cascade_tier(Origin::Presentation, false, false, None),
                layer_id: LayerId {
                    origin: Origin::Presentation,
                    inline: false,
                    rank: None,
                },
                important: false,
                specificity: Specificity::default(),
                order: (0, 0, di),
                decl,
            });
        }
        let mut inline_warnings = Vec::new();
        let inline_decls = doc
            .element(node)
            .filter(|_| !generated)
            .and_then(|e| e.inline_style.as_deref())
            .map(|css| parse_declarations(css, &mut inline_warnings))
            .unwrap_or_default();
        warnings.extend(inline_warnings);
        for (di, decl) in inline_decls.iter().enumerate() {
            candidates.push(Candidate {
                tier: cascade_tier(Origin::Author, decl.important, true, None),
                layer_id: LayerId {
                    origin: Origin::Author,
                    inline: true,
                    rank: None,
                },
                important: decl.important,
                specificity: Specificity::default(),
                order: (usize::MAX, 0, di),
                decl,
            });
        }
        candidates.sort_by(|a, b| {
            (a.tier, a.specificity, a.order).cmp(&(b.tier, b.specificity, b.order))
        });

        let mut custom = parent_custom.clone();
        let has_custom_revert_layer = candidates.iter().any(|c| {
            c.decl.name.starts_with("--")
                && matches!(
                    words(&c.decl.value).as_slice(),
                    [Tok::Ident(k)] if k.eq_ignore_ascii_case("revert-layer")
                )
        });
        if has_custom_revert_layer {
            let mut touched: BTreeSet<&str> = BTreeSet::new();
            for c in &candidates {
                if c.decl.name.starts_with("--") {
                    touched.insert(&c.decl.name);
                }
            }
            for prop in touched {
                let custom = Rc::make_mut(&mut custom);
                let mut excluded: Vec<LayerId> = Vec::new();
                let mut winner: Option<&Candidate> = None;
                for c in candidates.iter().rev() {
                    if c.decl.name != prop || excluded.contains(&c.layer_id) {
                        continue;
                    }
                    if matches!(
                        words(&c.decl.value).as_slice(),
                        [Tok::Ident(k)] if k.eq_ignore_ascii_case("revert-layer")
                    ) {
                        excluded.push(c.layer_id);
                        continue;
                    }
                    winner = Some(c);
                    break;
                }
                match winner {
                    Some(c) => match words(&c.decl.value).as_slice() {
                        [Tok::Ident(k)] if k.eq_ignore_ascii_case("initial") => {
                            custom.remove(prop);
                        }
                        [Tok::Ident(k)]
                            if matches!(
                                k.to_ascii_lowercase().as_str(),
                                "inherit" | "unset" | "revert"
                            ) =>
                        {
                            match parent_custom.get(prop) {
                                Some(v) => custom.insert(prop.to_string(), v.clone()),
                                None => custom.remove(prop),
                            };
                        }
                        _ => {
                            custom.insert(prop.to_string(), c.decl.value.clone());
                        }
                    },
                    None => match parent_custom.get(prop) {
                        Some(v) => {
                            custom.insert(prop.to_string(), v.clone());
                        }
                        None => {
                            custom.remove(prop);
                        }
                    },
                }
            }
        } else {
            for c in &candidates {
                if c.decl.name.starts_with("--") {
                    let custom = Rc::make_mut(&mut custom);
                    match words(&c.decl.value).as_slice() {
                        [Tok::Ident(k)] if k.eq_ignore_ascii_case("initial") => {
                            custom.remove(&c.decl.name);
                        }
                        [Tok::Ident(k)]
                            if matches!(
                                k.to_ascii_lowercase().as_str(),
                                "inherit" | "unset" | "revert"
                            ) =>
                        {
                            match parent_custom.get(&c.decl.name) {
                                Some(v) => custom.insert(c.decl.name.clone(), v.clone()),
                                None => custom.remove(&c.decl.name),
                            };
                        }
                        _ => {
                            custom.insert(c.decl.name.clone(), c.decl.value.clone());
                        }
                    }
                }
            }
        }
        if let Some(local) = Rc::get_mut(&mut custom) {
            resolve_custom_props(local);
        }

        let mut style = inherit_from(parent);
        let mut resolved: Vec<(String, Option<Vec<Tok>>)> = Vec::new();
        let mut weights: Vec<bool> = Vec::new();
        let mut layer_ids: Vec<LayerId> = Vec::new();
        for c in &candidates {
            if c.decl.name.starts_with("--") {
                continue;
            }
            let name = logical_alias(&c.decl.name)
                .unwrap_or(&c.decl.name)
                .to_string();
            let value = if has_var(&c.decl.value) {
                let wrapping = matches!(name.as_str(), "word-break" | "overflow-wrap");
                if wrapping && !super::computed::valid_var_syntax(&c.decl.value, 0) {
                    warnings.insert(format!("invalid var() syntax for {name}"));
                    continue;
                }
                match substitute_vars(&c.decl.value, &custom) {
                    None => {
                        warnings
                            .insert(format!("{name} has a var() with no value and no fallback"));
                        if super::computed::UNRENDERED.contains(&name.as_str()) {
                            warnings.insert(format!("{name} is parsed but not rendered yet"));
                        }
                        None
                    }
                    Some(v) if wrapping && !super::computed::supports_declaration(&name, &v) => {
                        warnings.insert(format!("unsupported value for {name} after substitution"));
                        None
                    }
                    value => value,
                }
            } else {
                Some(c.decl.value.clone())
            };
            resolved.push((name, value));
            weights.push(c.important);
            layer_ids.push(c.layer_id);
        }

        let reads_container = std::cell::Cell::new(false);
        let parent_ctx = LenCtx {
            font_size: parent.font_size,
            root_font_size: root_font,
            viewport_width: self.env.width,
            viewport_height: self.env.height,
            parent_font_weight: parent.font_weight,
            inline_size,
            container_read: Some(&reads_container),
        };
        let is_root = node == doc.root() && !generated;
        let mut font_plans: Vec<Option<FontPlan>> = vec![None; resolved.len()];
        let mut font_entries: Vec<(LayerId, Option<f32>, bool)> = Vec::new();
        let mut has_font_revert_layer = false;
        let mut font_size = parent.font_size;
        for (i, (name, value)) in resolved.iter().enumerate() {
            let (size, is_rl) = match name.as_str() {
                "font-size" => match value {
                    None => (Some(parent.font_size), false),
                    Some(t) => match css_wide(t).as_deref() {
                        Some("revert-layer") => (None, true),
                        Some(k) => (Some(wide_font_size(k, parent)), false),
                        None => (font_size_of(t, &parent_ctx), false),
                    },
                },
                "font" => {
                    let plan = plan_font(value.as_deref(), &parent_ctx, is_root, backup);
                    let res = match &plan {
                        FontPlan::Invalid => (None, false),
                        FontPlan::Wide(k) if k == "revert-layer" => (None, true),
                        FontPlan::Wide(k) => (Some(wide_font_size(k, parent)), false),
                        FontPlan::Set { size, .. } => (Some(*size), false),
                    };
                    font_plans[i] = Some(plan);
                    res
                }
                _ => continue,
            };
            if is_rl {
                has_font_revert_layer = true;
                font_entries.push((layer_ids[i], None, true));
            } else if let Some(v) = size {
                font_size = v;
                font_entries.push((layer_ids[i], Some(v), false));
            } else {
                let shown = value
                    .as_deref()
                    .map(crate::css::token::diagnostic_value)
                    .unwrap_or_default();
                warnings.insert(format!("unsupported value for {name}: {shown}"));
            }
        }
        if has_font_revert_layer {
            let mut excluded: Vec<LayerId> = Vec::new();
            font_size = parent.font_size;
            for &(lid, val, is_rl) in font_entries.iter().rev() {
                if excluded.contains(&lid) {
                    continue;
                }
                if is_rl {
                    excluded.push(lid);
                    continue;
                }
                if let Some(v) = val {
                    font_size = v;
                    break;
                }
            }
        }
        style.font_size = font_size;
        let ctx = LenCtx {
            font_size,
            root_font_size: if is_root { font_size } else { root_font },
            ..parent_ctx
        };

        let has_revert_layer = resolved.iter().any(|(_, v)| {
            v.as_deref()
                .and_then(css_wide)
                .is_some_and(|k| k == "revert-layer")
        });
        let mut skipped: HashSet<(usize, String)> = HashSet::new();
        if has_revert_layer {
            let mut excluded: HashMap<String, Vec<LayerId>> = HashMap::new();
            for i in (0..resolved.len()).rev() {
                let (name, value) = &resolved[i];
                if name == "font-size" {
                    continue;
                }
                let is_rl = value
                    .as_deref()
                    .and_then(css_wide)
                    .is_some_and(|k| k == "revert-layer");
                let lid = layer_ids[i];
                let shorthand = longhands_of(name);
                let targets: Vec<&str> = if shorthand.is_empty() {
                    vec![name.as_str()]
                } else {
                    shorthand
                };
                for t in targets {
                    if t == "font-size" {
                        continue;
                    }
                    let blocked = excluded.get(t).is_some_and(|ls| ls.contains(&lid));
                    if blocked || is_rl {
                        skipped.insert((i, t.to_string()));
                    }
                    if is_rl && !blocked {
                        excluded.entry(t.to_string()).or_default().push(lid);
                    }
                }
            }
        }

        for (i, (name, value)) in resolved.into_iter().enumerate() {
            if name == "font-size" {
                continue;
            }
            if let Some(plan) = font_plans[i].take() {
                match plan {
                    FontPlan::Invalid => {}
                    FontPlan::Wide(k) if k == "revert-layer" => {}
                    FontPlan::Wide(k) => {
                        let snap = if k == "initial" { initial } else { parent };
                        for long in longhands_of("font") {
                            if long == "font-size" || skipped.contains(&(i, long.to_string())) {
                                continue;
                            }
                            transfer_longhand(long, &mut style, snap);
                        }
                    }
                    FontPlan::Set { parts, .. } => {
                        for (long, toks) in parts {
                            if skipped.contains(&(i, long.to_string())) {
                                continue;
                            }
                            if !set_value(long, &toks, &mut style, &ctx) {
                                warnings.insert(format!(
                                    "unsupported value for {long}: {}",
                                    crate::css::token::diagnostic_value(&toks)
                                ));
                            }
                        }
                    }
                }
                continue;
            }
            if value.as_ref().is_some_and(|v| invalid_transform(&name, v)) {
                warnings.insert(format!("unsupported declaration for {name}"));
                continue;
            }
            let keyword = value.as_ref().and_then(|v| match words(v).as_slice() {
                [Tok::Ident(k)] => Some(k.to_ascii_lowercase()),
                _ => None,
            });
            let shorthand = longhands_of(&name);
            let targets: Vec<&str> = if shorthand.is_empty() {
                vec![name.as_str()]
            } else {
                shorthand.clone()
            };
            let important = weights[i];
            let own = |style: &mut ComputedStyle, long: &str, on: bool| {
                let Some(p) = Prop::from_name(long) else {
                    return;
                };
                if important {
                    style.important |= p.bit();
                }
                if !p.inherited() {
                    return;
                }
                if on {
                    style.own |= p.bit();
                } else {
                    style.own &= !p.bit();
                }
            };
            match (keyword.as_deref(), &value) {
                (Some("initial"), _) => {
                    for t in &targets {
                        if *t == "font-size" || skipped.contains(&(i, (*t).to_string())) {
                            continue;
                        }
                        if !transfer_longhand(t, &mut style, initial) {
                            warnings.insert(format!("unsupported property {t}"));
                        }
                        own(&mut style, t, true);
                    }
                }
                (Some("inherit"), _) => {
                    for t in &targets {
                        if *t == "font-size" || skipped.contains(&(i, (*t).to_string())) {
                            continue;
                        }
                        if !transfer_longhand(t, &mut style, parent) {
                            warnings.insert(format!("unsupported property {t}"));
                        }
                        own(&mut style, t, false);
                    }
                }
                (Some("revert-layer"), _) => {
                    for t in &targets {
                        if *t == "font-size" {
                            continue;
                        }
                        if !transfer_longhand(t, backup, initial) {
                            warnings.insert(format!("unsupported property {t}"));
                        }
                    }
                }
                (Some("unset" | "revert"), _) | (_, None) => {
                    for t in &targets {
                        if *t == "font-size" || skipped.contains(&(i, (*t).to_string())) {
                            continue;
                        }
                        own(&mut style, t, false);
                        let src = if INHERITED.contains(t) {
                            parent
                        } else {
                            initial
                        };
                        if !transfer_longhand(t, &mut style, src) {
                            warnings.insert(format!("unsupported property {t}"));
                        }
                    }
                }
                (_, Some(raw)) => {
                    let v = absolutize(raw, &ctx);
                    let pairs: Vec<(&str, Vec<Tok>)> = if shorthand.is_empty() {
                        vec![(name.as_str(), v.clone())]
                    } else {
                        match expand(&name, &v).flatten() {
                            Some(e) => e,
                            None => {
                                warnings.insert(format!(
                                    "unsupported value for {name}: {}",
                                    crate::css::token::diagnostic_value(&v)
                                ));
                                continue;
                            }
                        }
                    };
                    let shorthand_pairs = pairs.len() > 1;
                    let mut applied: Vec<&str> = Vec::new();
                    for (long, toks) in &pairs {
                        if *long == "font-size" {
                            continue;
                        }
                        let is_skipped = skipped.contains(&(i, (*long).to_string()));
                        if shorthand_pairs || is_skipped {
                            transfer_longhand(long, backup, &style);
                        }
                        if shorthand_pairs && !is_skipped {
                            applied.push(long);
                        }
                        let toks = match words(toks).as_slice() {
                            [Tok::Ident(k)] if k.eq_ignore_ascii_case("initial") => {
                                if !is_skipped {
                                    transfer_longhand(long, &mut style, initial);
                                    own(&mut style, long, true);
                                }
                                continue;
                            }
                            _ => toks,
                        };
                        let set = if shorthand.is_empty() && is_math(raw) {
                            set_value(long, raw, &mut style, &ctx)
                        } else {
                            set_longhand(long, toks, &mut style, &ctx)
                        };
                        if is_skipped {
                            transfer_longhand(long, &mut style, backup);
                        }
                        if !set {
                            for done in &applied {
                                transfer_longhand(done, &mut style, backup);
                            }
                            let known = transfer_longhand(long, backup, initial);
                            warnings.insert(if known {
                                format!(
                                    "unsupported value for {long}: {}",
                                    crate::css::token::diagnostic_value(toks)
                                )
                            } else {
                                format!("unsupported property {long}")
                            });
                            break;
                        }
                        if !is_skipped {
                            own(&mut style, long, true);
                        }
                    }
                }
            }
        }
        for (name, _) in &style.unrendered {
            warnings.insert(format!("{name} is parsed but not rendered yet"));
        }
        if !generated {
            if style.resize_vertical
                && let Some(h) = doc.node(node).resized_height
            {
                style.layout.size.height = taffy::Dimension::length(h);
            }
            if style.appearance.unwrap_or(style.accent.is_some()) {
                style.control = control(doc, node);
            }
        }
        style.finish();
        style.propagate_decorations(parent);
        Styled {
            style: Rc::new(style),
            custom,
            reads_container: reads_container.get(),
        }
    }
}

fn control(doc: &Document, node: NodeId) -> Option<super::computed::Control> {
    use super::computed::Control;
    let element = doc.element(node)?;
    if element.tag != "input" || element.secret.is_some() {
        return None;
    }
    let kind = element.get_attr("type")?.trim().to_ascii_lowercase();
    match kind.as_str() {
        "checkbox"
            if element
                .get_attr("role")
                .is_some_and(|s| s.trim().eq_ignore_ascii_case("switch")) =>
        {
            Some(Control::Switch(doc.state(node).contains(State::CHECKED)))
        }
        "checkbox" | "radio" => Some(Control::Check {
            mixed: doc.is_indeterminate(node),
            checked: doc.state(node).contains(State::CHECKED),
            radio: kind == "radio",
        }),
        "range" => {
            crate::control::Range::from_element(element).map(|r| Control::Range(r.fraction()))
        }
        _ => None,
    }
}

fn wide_font_size(keyword: &str, parent: &ComputedStyle) -> f32 {
    if keyword == "initial" {
        ComputedStyle::default().font_size
    } else {
        parent.font_size
    }
}

fn inherit_from(parent: &ComputedStyle) -> ComputedStyle {
    let mut s = ComputedStyle::default();
    for name in INHERITED {
        transfer_longhand(name, &mut s, parent);
    }
    s
}

fn dom_path(doc: &Document, mut node: NodeId) -> Vec<NodeId> {
    let mut path = Vec::with_capacity(16);
    path.push(node);
    while let Some(parent) = doc.parent(node) {
        path.push(parent);
        node = parent;
    }
    path.reverse();
    path
}

fn cmp_pseudo_order(doc: &Document, a: PseudoBox, b: PseudoBox) -> std::cmp::Ordering {
    if a.owner == b.owner {
        return a.after.cmp(&b.after);
    }
    let pa = dom_path(doc, a.owner);
    let pb = dom_path(doc, b.owner);
    match pa.len().cmp(&pb.len()) {
        std::cmp::Ordering::Equal => {}
        ord => return ord,
    }
    let common = pa.iter().zip(&pb).take_while(|(x, y)| x == y).count();
    if common == 0 || common == pa.len() {
        return a.owner.cmp(&b.owner);
    }
    let parent = pa[common - 1];
    let ca = pa[common];
    let cb = pb[common];
    for &child in doc.children(parent) {
        if child == ca {
            return std::cmp::Ordering::Less;
        }
        if child == cb {
            return std::cmp::Ordering::Greater;
        }
    }
    a.owner.cmp(&b.owner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::{Element, State};
    use crate::style::computed::BoxDisplay;
    use crate::style::value::Rgba;
    use taffy::{Dimension, LengthPercentage, LengthPercentageAuto};

    fn run(
        css: &str,
        build: impl FnOnce(&mut Document) -> Vec<NodeId>,
    ) -> (StyleResult, Vec<NodeId>) {
        let mut doc = Document::new();
        let ids = build(&mut doc);
        let mut stylist = Stylist::new(MediaEnv::default());
        stylist.add_stylesheet(Stylesheet::parse(css));
        (stylist.compute(&doc), ids)
    }

    fn rgb(css: &str) -> Rgba {
        crate::style::value::parse_color(&crate::css::token::parse_str(css), Rgba::BLACK)
            .unwrap_or_default()
    }

    #[test]
    fn specificity_then_order_then_importance() {
        let (r, ids) = run(
            "#x { color: red } .a { color: blue } div { color: green } #x.a { color: orange !important } .b { color: purple !important } .a { color: pink !important }",
            |d| vec![d.append(d.root(), Element::new("div").id("x").class("a b"))],
        );
        assert_eq!(r.style(ids[0]).map(|s| s.color), Some(rgb("orange")));
    }

    #[test]
    fn inline_style_beats_selectors_but_not_important_rules() {
        let (r, ids) = run("#x { width: 10px } #x { height: 5px !important }", |d| {
            vec![
                d.append(
                    d.root(),
                    Element::new("div")
                        .id("x")
                        .style("width: 20px; height: 30px"),
                ),
            ]
        });
        let s = r.style(ids[0]).cloned().unwrap_or_default();
        assert_eq!(s.layout.size.width, Dimension::length(20.0));
        assert_eq!(s.layout.size.height, Dimension::length(5.0));
    }

    #[test]
    fn inherited_properties_flow_down_and_others_do_not() {
        let (r, ids) = run(
            ".p { color: red; padding: 4px; font-size: 20px } .c { margin: 1em }",
            |d| {
                let p = d.append(d.root(), Element::new("div").class("p"));
                let c = d.append(p, Element::new("div").class("c"));
                vec![p, c]
            },
        );
        let c = r.style(ids[1]).cloned().unwrap_or_default();
        assert_eq!(c.color, rgb("red"));
        assert_eq!(c.layout.padding.top, LengthPercentage::length(0.0));
        assert_eq!(c.font_size, 20.0);
        assert_eq!(c.layout.margin.top, LengthPercentageAuto::length(20.0));
    }

    #[test]
    fn custom_properties_inherit_and_feed_var() {
        let (r, ids) = run(
            ":root { --space: 8px; --accent: #336699 } .card { --space: 12px; padding: var(--space) calc(var(--space) * 2) } .card > * { color: var(--accent); margin-top: var(--missing, var(--space)) }",
            |d| {
                let card = d.append(d.root(), Element::new("div").class("card"));
                let inner = d.append(card, Element::new("div"));
                vec![card, inner]
            },
        );
        let card = r.style(ids[0]).cloned().unwrap_or_default();
        assert_eq!(card.layout.padding.top, LengthPercentage::length(12.0));
        assert_eq!(card.layout.padding.right, LengthPercentage::length(24.0));
        let inner = r.style(ids[1]).cloned().unwrap_or_default();
        assert_eq!(inner.color, rgb("#336699"));
        assert_eq!(inner.layout.margin.top, LengthPercentageAuto::length(12.0));
    }

    #[test]
    fn an_invalid_var_falls_back_to_unset() {
        let (r, ids) = run(
            ".p { color: red } .c { color: blue; color: var(--nope); width: 5px; width: var(--nope) }",
            |d| {
                let p = d.append(d.root(), Element::new("div").class("p"));
                vec![d.append(p, Element::new("div").class("c"))]
            },
        );
        let c = r.style(ids[0]).cloned().unwrap_or_default();
        assert_eq!(c.color, rgb("red"));
        assert_eq!(c.layout.size.width, Dimension::auto());
        assert!(r.warnings.iter().any(|w| w.contains("var() with no value")));
    }

    #[test]
    fn an_unsupported_value_leaves_the_earlier_declaration_in_place() {
        let (r, ids) = run(
            ".c { margin: 4px; margin: 1px 2px 3px 4px 5px; display: flex; display: table }",
            |d| vec![d.append(d.root(), Element::new("div").class("c"))],
        );
        let c = r.style(ids[0]).cloned().unwrap_or_default();
        assert_eq!(c.layout.margin.left, LengthPercentageAuto::length(4.0));
        assert_eq!(c.display, super::super::computed::BoxDisplay::Flex);
        assert!(
            r.warnings
                .iter()
                .any(|w| w.contains("unsupported value for margin"))
        );
        assert!(
            r.warnings
                .iter()
                .any(|w| w.contains("unsupported value for display"))
        );
    }

    #[test]
    fn keywords_inherit_initial_and_unset() {
        let (r, ids) = run(
            ".p { color: red; padding: 9px } .a { padding: inherit; color: initial } .b { color: blue; color: unset; padding: 3px; padding: unset }",
            |d| {
                let p = d.append(d.root(), Element::new("div").class("p"));
                vec![
                    d.append(p, Element::new("div").class("a")),
                    d.append(p, Element::new("div").class("b")),
                ]
            },
        );
        let a = r.style(ids[0]).cloned().unwrap_or_default();
        assert_eq!(a.layout.padding.left, LengthPercentage::length(9.0));
        assert_eq!(a.color, Rgba::BLACK);
        let b = r.style(ids[1]).cloned().unwrap_or_default();
        assert_eq!(b.color, rgb("red"));
        assert_eq!(b.layout.padding.left, LengthPercentage::length(0.0));
    }

    #[test]
    fn media_queries_follow_the_environment() {
        let css = ".c { color: black } @media (prefers-color-scheme: dark) { .c { color: white } }";
        let mut doc = Document::new();
        let c = doc.append(doc.root(), Element::new("div").class("c"));
        let mut stylist = Stylist::new(MediaEnv::default());
        stylist.add_stylesheet(Stylesheet::parse(css));
        assert_eq!(
            stylist.compute(&doc).style(c).map(|s| s.color),
            Some(Rgba::BLACK)
        );
        stylist.env.dark = true;
        assert_eq!(
            stylist.compute(&doc).style(c).map(|s| s.color),
            Some(Rgba::WHITE)
        );
    }

    #[test]
    fn state_changes_restyle() {
        let css = "button { background-color: gray } button:hover:not(:disabled) { background-color: blue }";
        let mut doc = Document::new();
        let b = doc.append(doc.root(), Element::new("button"));
        let mut stylist = Stylist::new(MediaEnv::default());
        stylist.add_stylesheet(Stylesheet::parse(css));
        doc.set_state(b, State::HOVER, true);
        assert_eq!(
            stylist.compute(&doc).style(b).map(|s| s.background_color),
            Some(rgb("blue"))
        );
        doc.set_state(b, State::DISABLED, true);
        assert_eq!(
            stylist.compute(&doc).style(b).map(|s| s.background_color),
            Some(rgb("gray"))
        );
    }

    #[test]
    fn rem_follows_the_root_font_size() {
        let (r, ids) = run(
            ":root { font-size: 10px } .c { font-size: 1.5rem; width: 2rem; height: 2em }",
            |d| vec![d.append(d.root(), Element::new("div").class("c"))],
        );
        let c = r.style(ids[0]).cloned().unwrap_or_default();
        assert_eq!(c.font_size, 15.0);
        assert_eq!(c.layout.size.width, Dimension::length(20.0));
        assert_eq!(c.layout.size.height, Dimension::length(30.0));
    }

    #[test]
    fn unknown_and_unrendered_properties_are_reported() {
        let (r, _) = run(".c { frobnicate: 1; transform: rotate(4deg) }", |d| {
            vec![d.append(d.root(), Element::new("div").class("c"))]
        });
        assert!(r.warnings.contains("unsupported property frobnicate"));
        assert!(
            !r.warnings
                .contains("transform is parsed but not rendered yet")
        );
    }

    #[test]
    fn text_nodes_take_inherited_style() {
        let (r, ids) = run(".p { color: red; padding: 4px }", |d| {
            let p = d.append(d.root(), Element::new("div").class("p"));
            vec![d.append_text(p, "hello")]
        });
        let t = r.style(ids[0]).cloned().unwrap_or_default();
        assert_eq!(t.color, rgb("red"));
        assert_eq!(t.layout.padding.top, LengthPercentage::length(0.0));
    }

    #[test]
    fn shared_styles_never_cross_different_matches() {
        let (r, ids) = run(
            ".row { width: 10px } .row:nth-child(2) { width: 20px } .row:hover { width: 30px } .alt .row { width: 40px } :is(.x) { height: 5px } #solo { height: 7px } span { height: 9px }",
            |d| {
                let list = d.append(d.root(), Element::new("div"));
                let a = d.append(list, Element::new("div").class("row"));
                let b = d.append(list, Element::new("div").class("row"));
                let c = d.append(list, Element::new("div").class("row"));
                let e = d.append(list, Element::new("div").class("row"));
                d.set_state(e, State::HOVER, true);
                let alt = d.append(d.root(), Element::new("div").class("alt"));
                let f = d.append(alt, Element::new("div").class("row"));
                let g = d.append(d.root(), Element::new("div").class("x"));
                let h = d.append(d.root(), Element::new("div").id("solo"));
                let i = d.append(d.root(), Element::new("span"));
                let j = d.append(
                    d.root(),
                    Element::new("div").class("row").style("width: 50px"),
                );
                vec![a, b, c, e, f, g, h, i, j]
            },
        );
        let w = |n: NodeId| r.style(n).map(|s| s.layout.size.width);
        let h = |n: NodeId| r.style(n).map(|s| s.layout.size.height);
        assert_eq!(w(ids[0]), Some(Dimension::length(10.0)));
        assert_eq!(w(ids[1]), Some(Dimension::length(20.0)));
        assert_eq!(w(ids[2]), Some(Dimension::length(10.0)));
        assert_eq!(w(ids[3]), Some(Dimension::length(30.0)));
        assert_eq!(w(ids[4]), Some(Dimension::length(40.0)));
        assert_eq!(h(ids[5]), Some(Dimension::length(5.0)));
        assert_eq!(h(ids[6]), Some(Dimension::length(7.0)));
        assert_eq!(h(ids[7]), Some(Dimension::length(9.0)));
        assert_eq!(w(ids[8]), Some(Dimension::length(50.0)));
        let same = |a: NodeId, b: NodeId| {
            Rc::ptr_eq(
                &r.styles[a].as_ref().expect("a").style,
                &r.styles[b].as_ref().expect("b").style,
            )
        };
        assert!(same(ids[0], ids[2]));
        assert!(!same(ids[0], ids[1]));
    }

    #[test]
    fn elements_start_from_the_html_display_and_authors_override_it() {
        let (r, ids) = run(".flat { display: inline } .gone { display: block }", |d| {
            vec![
                d.append(d.root(), Element::new("div")),
                d.append(d.root(), Element::new("span")),
                d.append(d.root(), Element::new("button")),
                d.append(d.root(), Element::new("style")),
                d.append(d.root(), Element::new("p").class("flat")),
                d.append(d.root(), Element::new("script").class("gone")),
            ]
        });
        let d = |n: NodeId| r.style(n).map(|s| s.display);
        assert_eq!(d(ids[0]), Some(BoxDisplay::Block));
        assert_eq!(d(ids[1]), Some(BoxDisplay::Inline));
        assert_eq!(d(ids[2]), Some(BoxDisplay::InlineBlock));
        assert_eq!(d(ids[3]), Some(BoxDisplay::None));
        assert_eq!(d(ids[4]), Some(BoxDisplay::Inline));
        assert_eq!(d(ids[5]), Some(BoxDisplay::Block));
    }

    #[test]
    fn a_universal_author_rule_beats_html_defaults_and_presentation_attributes() {
        let (r, ids) = run("* { display: inline; width: 7px }", |d| {
            let html = d.append(d.root(), Element::new("html"));
            vec![
                d.append(html, Element::new("div")),
                d.append(html, Element::new("svg").attr("width", "20")),
            ]
        });
        let s = |n: NodeId| r.style(n).expect("styled");
        assert_eq!(s(ids[0]).display, BoxDisplay::Inline);
        assert_eq!(s(ids[1]).layout.size.width, Dimension::length(7.0));
    }

    #[test]
    fn before_and_after_make_styled_boxes_only_with_content() {
        let long = "x".repeat(super::super::computed::MAX_CONTENT_CHARS + 50);
        let css = format!(
            ".a::before {{ content: \"\u{b7}\"; color: red; margin-right: 6px }} .a::after {{ content: none }} .b::after {{ content: \"{long}\" }} .gone::before {{ content: \"x\" }} .gone {{ display: none }} input::before {{ content: \"x\" }} .c::before {{ content: \"x\"; display: none }} .d::before {{ content: attr(title) }}"
        );
        let (r, ids) = run(&css, |d| {
            vec![
                d.append(d.root(), Element::new("p").class("a")),
                d.append(d.root(), Element::new("p").class("b")),
                d.append(d.root(), Element::new("p").class("gone")),
                d.append(d.root(), Element::new("input").class("a")),
                d.append(d.root(), Element::new("p").class("c")),
                d.append(
                    d.root(),
                    Element::new("p").class("d").attr("title", "fictional"),
                ),
            ]
        });
        let [before, after] = r.pseudo_of(ids[0]);
        let before = before.expect("before");
        assert!(after.is_none());
        assert_eq!(r.real(before), ids[0]);
        assert_eq!(
            r.pseudo(before),
            Some(PseudoBox {
                owner: ids[0],
                after: false
            })
        );
        let s = r.style(before).expect("style");
        assert_eq!(s.content.as_deref(), Some("\u{b7}"));
        assert_eq!(s.display, BoxDisplay::Inline);
        let after = r.pseudo_of(ids[1])[1].expect("after");
        assert_eq!(
            r.style(after)
                .and_then(|s| s.content.as_ref())
                .map(|c| c.chars().count()),
            Some(super::super::computed::MAX_CONTENT_CHARS)
        );
        for n in &ids[2..] {
            assert_eq!(r.pseudo_of(*n), [None, None], "{n}");
        }
        assert!(before >= r.first_pseudo && r.real(ids[0]) == ids[0]);
    }

    #[test]
    fn a_selector_matches_through_any_of_its_classes() {
        let (r, ids) = run(".b.a { width: 3px } div.c { height: 4px }", |d| {
            vec![d.append(d.root(), Element::new("div").class("a b c"))]
        });
        let s = r.style(ids[0]).expect("style");
        assert_eq!(s.layout.size.width, Dimension::length(3.0));
        assert_eq!(s.layout.size.height, Dimension::length(4.0));
    }

    #[test]
    fn a_shorthand_with_one_bad_part_changes_nothing() {
        let (r, ids) = run(
            ".a { margin: 1px 2px; margin: 3px bogus; padding: 4px; padding: 5px 6px 7px calc(1px * 2px) }",
            |d| vec![d.append(d.root(), Element::new("div").class("a"))],
        );
        let s = r.style(ids[0]).expect("style");
        assert_eq!(s.layout.margin.top, LengthPercentageAuto::length(1.0));
        assert_eq!(s.layout.margin.right, LengthPercentageAuto::length(2.0));
        assert_eq!(s.layout.padding.top, LengthPercentage::length(4.0));
        assert_eq!(s.layout.padding.left, LengthPercentage::length(4.0));
        assert!(
            r.warnings.iter().any(|w| w.contains("margin-right")),
            "{:?}",
            r.warnings
        );
    }

    #[test]
    fn an_invalid_font_shorthand_changes_nothing_including_size() {
        let (r, ids) = run(
            ".a { font: 2000 20px serif; width: 1em } .b { font: italic -5px serif } .c { font: bold 20px/1.5 serif; width: 1em }",
            |d| {
                vec![
                    d.append(d.root(), Element::new("div").class("a")),
                    d.append(d.root(), Element::new("div").class("b")),
                    d.append(d.root(), Element::new("div").class("c")),
                ]
            },
        );
        let a = r.style(ids[0]).expect("a");
        assert_eq!(a.font_size, 16.0);
        assert_eq!(a.layout.size.width, Dimension::length(16.0));
        assert_eq!(a.font_family, vec!["sans-serif".to_string()]);
        let b = r.style(ids[1]).expect("b");
        assert_eq!(b.font_family, vec!["sans-serif".to_string()]);
        assert!(!b.italic);
        let c = r.style(ids[2]).expect("c");
        assert_eq!(c.font_size, 20.0);
        assert_eq!(c.layout.size.width, Dimension::length(20.0));
        assert_eq!(c.font_weight, 700.0);
        assert_eq!(c.font_family, vec!["serif".to_string()]);
    }

    #[test]
    fn font_shorthand_cases_decide_the_same_in_both_passes() {
        let css = ".p { font-size: 10px; font-weight: 300; font-family: mono }
            .wide-inherit { font-size: 30px; font: inherit }
            .wide-initial { font: initial }
            .wide-unset { font-size: 30px; font: unset }
            .em-size { font-size: 30px; font: bold calc(1em - 15px) serif }
            .lh-bad { font-size: 30px; font: 20px/calc(15px - 1em) serif }
            .lh-good { font-size: 30px; font: 20px/calc(1em - 15px) serif }
            .part-wide { font-size: 30px; font: 20px/inherit serif }
            .family-wide { font-size: 30px; font: 20px inherit }
            .later-size { font: 12px serif; font-size: 20px; width: 1em }";
        let names = [
            "wide-inherit",
            "wide-initial",
            "wide-unset",
            "em-size",
            "lh-bad",
            "lh-good",
            "part-wide",
            "family-wide",
            "later-size",
        ];
        let (r, ids) = run(css, |d| {
            let p = d.append(d.root(), Element::new("div").class("p"));
            names
                .iter()
                .map(|n| d.append(p, Element::new("h1").class(n)))
                .collect()
        });
        let s = |i: usize| r.style(ids[i]).expect("style");
        let mono = vec!["mono".to_string()];
        let serif = vec!["serif".to_string()];

        assert_eq!(
            (s(0).font_size, s(0).font_weight, &s(0).font_family),
            (10.0, 300.0, &mono)
        );
        assert_eq!(s(1).font_size, 16.0);
        assert_eq!(s(1).font_weight, 400.0);
        assert_eq!((s(2).font_size, s(2).font_weight), (10.0, 300.0));
        assert_eq!(
            (s(3).font_size, s(3).font_weight, &s(3).font_family),
            (0.0, 700.0, &serif)
        );
        assert_eq!((s(4).font_size, &s(4).font_family), (20.0, &serif));
        assert_eq!(s(4).line_height_px(), 0.0);
        assert_eq!((s(5).font_size, &s(5).font_family), (20.0, &serif));
        assert_eq!(s(5).line_height_px(), 5.0);
        assert_eq!((s(6).font_size, &s(6).font_family), (30.0, &mono));
        assert_eq!((s(7).font_size, &s(7).font_family), (30.0, &mono));
        assert_eq!((s(8).font_size, &s(8).font_family), (20.0, &serif));
        assert_eq!(s(8).layout.size.width, Dimension::length(20.0));
    }

    #[test]
    fn font_grammar_and_computed_values_follow_css_fonts() {
        let css = ":root { font: 20px/2rem serif; padding: 1rem }
            .p { font: 10px/2em mono; font-weight: 400 }
            .heavy { font-weight: 900 }
            .late { font: italic bold 20px/calc(1em - 15px) serif; font-size: 10px }
            .bolder { font-weight: 900; font: bolder 12px serif }
            .bolder-long { font-weight: 900; font-weight: bolder }
            .lighter { font-weight: 100; font: lighter 12px serif }
            .fam-wide { font: 12px serif, inherit }
            .fam-default { font: 12px default }
            .fam-long { font-family: serif, inherit }
            .fam-quoted { font: 12px \"default\" }
            .caps { font: Bold Italic 12px serif }
            .large { font: LARGE serif }
            .xxx { font: xxx-large serif }
            .two-weights { font: bold 300 12px serif }
            .two-styles { font: italic oblique 12px serif }
            .rem { width: 1rem }";
        let names = [
            "late",
            "bolder",
            "bolder-long",
            "fam-wide",
            "fam-default",
            "fam-long",
            "fam-quoted",
            "caps",
            "large",
            "xxx",
            "two-weights",
            "two-styles",
            "rem",
        ];
        let (r, ids) = run(css, |d| {
            let p = d.append(d.root(), Element::new("div").class("p"));
            let heavy = d.append(d.root(), Element::new("div").class("heavy"));
            let mut ids: Vec<NodeId> = names
                .iter()
                .map(|n| d.append(p, Element::new("div").class(n)))
                .collect();
            ids.push(d.append(heavy, Element::new("div").class("lighter")));
            ids.push(d.root());
            ids
        });
        let s = |i: usize| r.style(ids[i]).expect("style");
        let mono = vec!["mono".to_string()];
        let serif = vec!["serif".to_string()];

        assert!(s(0).italic);
        assert_eq!(
            (s(0).font_size, s(0).font_weight, &s(0).font_family),
            (10.0, 700.0, &serif)
        );
        assert_eq!(s(0).line_height_px(), 0.0);
        assert_eq!(s(1).font_weight, 700.0);
        assert_eq!(s(2).font_weight, 700.0);
        for (i, name) in names.iter().enumerate().take(6).skip(3) {
            assert_eq!(s(i).font_family, mono, "{name}");
            assert_eq!(s(i).font_size, 10.0, "{name}");
        }
        assert_eq!(s(6).font_family, vec!["default".to_string()]);
        assert!(s(7).italic);
        assert_eq!(s(7).font_weight, 700.0);
        assert_eq!(s(8).font_size, 18.0);
        assert_eq!(s(9).font_size, 48.0);
        assert_eq!((s(10).font_weight, &s(10).font_family), (400.0, &mono));
        assert!(!s(11).italic);
        assert_eq!(s(11).font_family, mono);
        assert_eq!(s(12).layout.size.width, Dimension::length(20.0));
        assert_eq!(s(13).font_weight, 700.0);
        let root = s(14);
        assert_eq!(root.font_size, 20.0);
        assert_eq!(root.line_height_px(), 40.0);
        assert_eq!(root.layout.padding.top, LengthPercentage::length(20.0));
    }

    #[test]
    fn math_results_are_typed_and_clamped_to_each_range() {
        let css = ".n { width: 7px; width: calc(-5); width: calc(0); letter-spacing: 2px; letter-spacing: calc(-5);
                margin-top: 3px; margin-top: calc(-5); border: 4px solid red; border-top-width: calc(-1) }
            .i { z-index: calc(-1.5); order: calc(-2.5) }
            .j { z-index: calc(1.5) }
            .w1 { font-weight: calc(-5) } .w2 { font-weight: calc(0.5) } .w3 { font-weight: calc(2000) }
            .sh { border: calc(-1px) solid red; flex: calc(-1); flex: calc(2) }
            .neg { width: 9px; width: -5px; padding-top: 2px; padding-top: -5px; gap: calc(-5px); min-width: calc(-5px) }
            .ok { margin-top: calc(-5px); letter-spacing: calc(-1px); opacity: calc(5) }";
        let names = ["n", "i", "j", "w1", "w2", "w3", "sh", "neg", "ok"];
        let (r, ids) = run(css, |d| {
            names
                .iter()
                .map(|n| d.append(d.root(), Element::new("div").class(n)))
                .collect()
        });
        let s = |i: usize| r.style(ids[i]).expect("style");
        assert_eq!(s(0).layout.size.width, Dimension::length(7.0));
        assert_eq!(s(0).letter_spacing, 2.0);
        assert_eq!(s(0).layout.margin.top, LengthPercentageAuto::length(3.0));
        assert_eq!(s(0).border_widths[0], 4.0);
        assert_eq!((s(1).z_index, s(1).order), (Some(-1), -2));
        assert_eq!(s(2).z_index, Some(2));
        assert_eq!(
            [s(3).font_weight, s(4).font_weight, s(5).font_weight],
            [1.0, 1.0, 1000.0]
        );
        assert_eq!(
            s(6).border_styles[0],
            crate::style::computed::BorderStyle::None
        );
        assert_eq!(s(6).layout.flex_grow, 2.0);
        assert_eq!(s(7).layout.size.width, Dimension::length(9.0));
        assert_eq!(s(7).layout.padding.top, LengthPercentage::length(2.0));
        assert_eq!(s(7).layout.gap.width, LengthPercentage::length(0.0));
        assert_eq!(
            s(7).layout.min_size.width,
            LengthPercentageAuto::length(0.0)
        );
        assert_eq!(s(8).layout.margin.top, LengthPercentageAuto::length(-5.0));
        assert_eq!(s(8).letter_spacing, -1.0);
        assert_eq!(s(8).opacity, 1.0);
    }

    #[test]
    fn edge_values_resolve_to_finite_bounded_results() {
        let css = ".p { font-size: 20px }
            .grow { font-size: calc(100% + 2px) }
            .shrink { font-size: calc(50% - 30px) }
            .zero { aspect-ratio: 2; aspect-ratio: 0 / 1 }
            .tiny { aspect-ratio: 1e-30 / 1e30 }
            .wide { aspect-ratio: 3 / 2 }
            .big { z-index: calc(8388609) }
            .round { border-top-left-radius: 4px; border-top-left-radius: calc(-5px) }
            .tall { font-size: 1e7px; line-height: 1e6% }";
        let names = [
            "grow", "shrink", "zero", "tiny", "wide", "big", "round", "tall",
        ];
        let (r, ids) = run(css, |d| {
            let p = d.append(d.root(), Element::new("div").class("p"));
            names
                .iter()
                .map(|n| d.append(p, Element::new("div").class(n)))
                .collect()
        });
        let s = |i: usize| r.style(ids[i]).expect("style");
        assert_eq!(s(0).font_size, 22.0);
        assert_eq!(s(1).font_size, 0.0);
        assert_eq!(s(2).layout.aspect_ratio, None);
        assert_eq!(s(3).layout.aspect_ratio, Some(1.0e-4));
        assert_eq!(s(4).layout.aspect_ratio, Some(1.5));
        assert_eq!(s(5).z_index, Some(8_388_609));
        assert_eq!(s(6).radii[0], Default::default());
        let lh = s(7).line_height_px();
        assert!(lh.is_finite() && lh <= crate::style::value::MAX_PX, "{lh}");
    }

    #[test]
    fn calc_constants_mixing_and_integer_ranges_follow_css_values() {
        let css = ".zero-first { width: 7px; width: calc(0 + 10px); margin-top: 3px; margin-top: calc(0 - 10px) }
            .zero-last { width: 7px; width: calc(10px + 0) }
            .pi { width: calc(pi * 10px); border-top-left-radius: calc(infinity * 1px) }
            .top { z-index: 2147483647 } .near { z-index: 2100000000 } .ctop { z-index: calc(2147483647) }
            .unitless { font-size: 1e7px; line-height: 1000000 }
            .hue { color: hsl(1e39deg 50% 50%); background-color: hsl(calc(infinity * 1deg) 50% 50%) }";
        let names = [
            "zero-first",
            "zero-last",
            "pi",
            "top",
            "near",
            "ctop",
            "unitless",
            "hue",
        ];
        let (r, ids) = run(css, |d| {
            names
                .iter()
                .map(|n| d.append(d.root(), Element::new("div").class(n)))
                .collect()
        });
        let s = |i: usize| r.style(ids[i]).expect("style");
        assert_eq!(s(0).layout.size.width, Dimension::length(7.0));
        assert_eq!(s(0).layout.margin.top, LengthPercentageAuto::length(3.0));
        assert_eq!(s(1).layout.size.width, Dimension::length(7.0));
        assert_eq!(
            s(2).layout.size.width,
            Dimension::length((std::f64::consts::PI * 10.0) as f32)
        );
        assert_ne!(s(2).radii[0], Default::default());
        assert_eq!(s(3).z_index, Some(i32::MAX));
        assert_eq!(s(4).z_index, Some(2_100_000_000));
        assert_eq!(s(5).z_index, Some(i32::MAX));
        let (r, ids) = run(
            ".a { width: calc(1e8px - 9.5e7px) } .b { width: 3px; width: min(NaN * 1px, 5px) }
             .c { width: 3px; width: max(5px, NaN * 1px) } .d { width: clamp(1px, NaN * 1px, 10px) }",
            |d| {
                ["a", "b", "c", "d"]
                    .iter()
                    .map(|n| d.append(d.root(), Element::new("div").class(n)))
                    .collect()
            },
        );
        let w = |i: usize| r.style(ids[i]).expect("style").layout.size.width;
        assert_eq!(w(0), Dimension::length(5.0e6));
        assert_eq!([w(1), w(2), w(3)], [Dimension::length(0.0); 3]);
        let (r, ids) = run(
            ".a { aspect-ratio: 3e9 / 1e9; opacity: 0.5; opacity: calc(3000000000 / 3e9) }
             .b { width: calc(2px * 3000000000 / 1000000000); aspect-ratio: 3000000000 / 1000000000 }",
            |d| {
                ["a", "b"]
                    .iter()
                    .map(|n| d.append(d.root(), Element::new("div").class(n)))
                    .collect()
            },
        );
        let a = r.style(ids[0]).expect("style");
        let b = r.style(ids[1]).expect("style");
        assert_eq!((a.layout.aspect_ratio, a.opacity), (Some(3.0), 1.0));
        assert_eq!(b.layout.size.width, Dimension::length(6.0));
        assert_eq!(b.layout.aspect_ratio, Some(3.0));
        let (r, ids) = run(
            ".a { z-index: 2147483646; order: 16777217 } .b { z-index: -2147483648; order: -16777217 }",
            |d| {
                ["a", "b"]
                    .iter()
                    .map(|n| d.append(d.root(), Element::new("div").class(n)))
                    .collect()
            },
        );
        let a = r.style(ids[0]).expect("style");
        let b = r.style(ids[1]).expect("style");
        assert_eq!((a.z_index, a.order), (Some(2_147_483_646), 16_777_217));
        assert_eq!((b.z_index, b.order), (Some(i32::MIN), -16_777_217));
        let (r, ids) = run(
            ".a { z-index: calc(2147483647 - 1); order: 2147483647 } .b { z-index: 3000000000; width: 4px; width: calc(1px -(2px)) }",
            |d| {
                ["a", "b"]
                    .iter()
                    .map(|n| d.append(d.root(), Element::new("div").class(n)))
                    .collect()
            },
        );
        let a = r.style(ids[0]).expect("style");
        let b = r.style(ids[1]).expect("style");
        assert_eq!((a.z_index, a.order), (Some(2_147_483_646), i32::MAX));
        assert_eq!(b.z_index, Some(i32::MAX));
        assert_eq!(b.layout.size.width, Dimension::length(4.0));
        assert!(s(6).line_height_px() <= crate::style::value::MAX_PX);
        for c in [s(7).color, s(7).background_color] {
            assert!([c.r, c.g, c.b, c.a].iter().all(|v| v.is_finite()), "{c:?}");
        }
    }

    #[test]
    fn the_memory_of_styles_stays_small_and_belongs_to_one_environment() {
        let mut stylist = Stylist::new(MediaEnv::default());
        let css: String = (0..90)
            .map(|i| format!(".a{i} {{ width: {i}px }} .b{i} {{ height: {i}px }}"))
            .collect();
        stylist.add_stylesheet(Stylesheet::parse(&css));
        let mut doc = Document::new();
        let node = doc.append(doc.root(), Element::new("div"));
        let mut prev = stylist.compute(&doc);
        for i in 0..90 {
            for j in 0..90 {
                doc.set_classes(node, &[format!("a{i}"), format!("b{j}")]);
                prev = stylist.restyle(&doc, &prev);
            }
        }
        let remembered = |stylist: &Stylist| {
            let memory = stylist.remembered();
            (memory.recent.len(), memory.older.len())
        };
        let (recent, older) = remembered(&stylist);
        assert!((1..=MAX_REMEMBERED).contains(&recent), "{recent}");
        assert_eq!(older, MAX_REMEMBERED);
        stylist.env.dark = true;
        assert_eq!(remembered(&stylist), (0, 0));
        doc.set_classes(node, &["a1".into()]);
        prev = stylist.compute(&doc);
        doc.set_classes(node, &["a2".into()]);
        stylist.restyle(&doc, &prev);
        assert_eq!(remembered(&stylist), (1, 0));
        stylist.add_stylesheet(Stylesheet::parse(".a2 { width: 1px }"));
        assert_eq!(remembered(&stylist), (0, 0));
    }
}
