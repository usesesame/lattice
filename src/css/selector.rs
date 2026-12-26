use super::token::{Tok, split_commas};
use crate::dom::{Document, NodeId, State};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Specificity(pub u32, pub u32, pub u32);

impl std::ops::Add for Specificity {
    type Output = Specificity;
    fn add(self, o: Specificity) -> Specificity {
        Specificity(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combinator {
    Descendant,
    Child,
    NextSibling,
    SubsequentSibling,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttrOp {
    Exists,
    Equals,
    Includes,
    DashMatch,
    Prefix,
    Suffix,
    Substring,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttrSel {
    pub name: String,
    pub op: AttrOp,
    pub value: String,
    pub ignore_case: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PseudoElement {
    Before,
    After,
    Placeholder,
    Scrollbar,
    ScrollbarTrack,
    ScrollbarThumb,
    ScrollbarThumbHover,
    DetailsMarker,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pseudo {
    Hover,
    Active,
    Focus,
    FocusVisible,
    FocusWithin,
    Disabled,
    Enabled,
    Checked,
    Indeterminate,
    Root,
    Empty,
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    NthChild(i32, i32),
    NthLastChild(i32, i32),
    NthOfType(i32, i32),
    HasClass(Vec<String>),
    Not(Vec<Selector>),
    Is(Vec<Selector>),
    Where(Vec<Selector>),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Compound {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<AttrSel>,
    pub pseudos: Vec<Pseudo>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Selector {
    pub parts: Vec<(Compound, Option<Combinator>)>,
    pub pseudo_element: Option<PseudoElement>,
}

#[derive(Debug, PartialEq)]
pub struct SelectorError(pub String);

pub const MAX_SELECTOR_DEPTH: usize = 32;
pub const MAX_SELECTORS_PER_RULE: usize = 128;
pub const MAX_SELECTOR_NODES: usize = 256;
pub const MAX_RULE_SELECTOR_NODES: usize = 512;

fn err<T>(msg: impl Into<String>) -> Result<T, SelectorError> {
    Err(SelectorError(msg.into()))
}

fn count_nesting(toks: &[Tok], depth: usize) -> usize {
    if depth > MAX_SELECTOR_DEPTH {
        return MAX_SELECTOR_NODES + 1;
    }
    let mut total = 0usize;
    for t in toks {
        match t {
            Tok::Delim('&') => total = total.saturating_add(1),
            Tok::Func(_, inner) | Tok::Paren(inner) | Tok::Square(inner) => {
                total = total.saturating_add(count_nesting(inner, depth + 1));
            }
            _ => {}
        }
    }
    total
}

fn selector_cost_bounded(sel: &Selector, depth: usize) -> usize {
    if depth > MAX_SELECTOR_DEPTH {
        return MAX_RULE_SELECTOR_NODES + 1;
    }
    sel.parts
        .iter()
        .map(|(c, _)| {
            1usize.saturating_add(
                c.pseudos
                    .iter()
                    .map(|p| match p {
                        Pseudo::HasClass(classes) => classes.len(),
                        Pseudo::Not(l) | Pseudo::Is(l) | Pseudo::Where(l) => l
                            .iter()
                            .map(|s| selector_cost_bounded(s, depth + 1))
                            .fold(0usize, usize::saturating_add),
                        _ => 0,
                    })
                    .fold(0usize, usize::saturating_add),
            )
        })
        .fold(0usize, usize::saturating_add)
}

pub fn parse_list(toks: &[Tok]) -> Result<Vec<Selector>, SelectorError> {
    parse_list_inner(toks, None, 0)
}

pub fn parse_nested_list(
    toks: &[Tok],
    parent: &[Selector],
) -> Result<Vec<Selector>, SelectorError> {
    let parts = split_commas(toks);
    if parts.len() > MAX_SELECTORS_PER_RULE {
        return err("nested selector exceeds complexity limit");
    }
    let valid_parent: Vec<Selector> = parent
        .iter()
        .filter(|s| s.pseudo_element.is_none())
        .cloned()
        .collect();
    let parent_cost: usize = valid_parent
        .iter()
        .map(Selector::cost)
        .fold(0usize, usize::saturating_add);
    let mut out = Vec::with_capacity(parts.len());
    let mut total_cost = 0usize;
    for part in &parts {
        if part.is_empty() {
            return err("empty selector");
        }
        let amp = count_nesting(part, 0);
        let first = part.iter().find(|t| !matches!(t, Tok::Ws));
        let leading_comb = matches!(first, Some(Tok::Delim('>' | '+' | '~')));
        let needs_prefix = amp == 0 || leading_comb;
        let effective_amp = if needs_prefix {
            amp.saturating_add(1)
        } else {
            amp
        };
        let projected = effective_amp.saturating_mul(parent_cost);
        if projected > MAX_SELECTOR_NODES
            || total_cost.saturating_add(projected) > MAX_RULE_SELECTOR_NODES
        {
            return err("nested selector exceeds complexity limit");
        }
        let sel = if !needs_prefix {
            parse_one_inner(part, Some(&valid_parent), 0)?
        } else {
            let mut prefixed = Vec::with_capacity(part.len() + 2);
            prefixed.push(Tok::Delim('&'));
            if !leading_comb {
                prefixed.push(Tok::Ws);
            }
            prefixed.extend_from_slice(part);
            parse_one_inner(&prefixed, Some(&valid_parent), 0)?
        };
        let cost = sel.cost();
        if cost > MAX_SELECTOR_NODES || total_cost.saturating_add(cost) > MAX_RULE_SELECTOR_NODES {
            return err("nested selector exceeds complexity limit");
        }
        total_cost += cost;
        out.push(sel);
    }
    Ok(out)
}

fn parse_list_inner(
    toks: &[Tok],
    parent: Option<&[Selector]>,
    depth: usize,
) -> Result<Vec<Selector>, SelectorError> {
    if depth > MAX_SELECTOR_DEPTH {
        return err("selector nesting exceeds maximum depth");
    }
    let parts = split_commas(toks);
    if parts.len() > MAX_SELECTORS_PER_RULE {
        return err("selector list exceeds complexity limit");
    }
    let mut out = Vec::with_capacity(parts.len());
    let mut total_cost = 0usize;
    for part in &parts {
        let sel = parse_one_inner(part, parent, depth)?;
        let cost = sel.cost();
        if cost > MAX_SELECTOR_NODES || total_cost.saturating_add(cost) > MAX_RULE_SELECTOR_NODES {
            return err("selector exceeds complexity limit");
        }
        total_cost += cost;
        out.push(sel);
    }
    Ok(out)
}

fn parse_one_inner(
    toks: &[Tok],
    parent: Option<&[Selector]>,
    depth: usize,
) -> Result<Selector, SelectorError> {
    if depth > MAX_SELECTOR_DEPTH {
        return err("selector nesting exceeds maximum depth");
    }
    if toks.is_empty() {
        return err("empty selector");
    }
    let mut left_to_right: Vec<(Compound, Option<Combinator>)> = Vec::new();
    let mut current = Compound::default();
    let mut has_current = false;
    let mut pending: Option<Combinator> = None;
    let mut pseudo_element = None;
    let mut i = 0;
    while i < toks.len() {
        if pseudo_element.is_some() && !matches!(toks[i], Tok::Ws) {
            return err("nothing may follow a pseudo-element");
        }
        let combinator = match &toks[i] {
            Tok::Ws => Some(Combinator::Descendant),
            Tok::Delim('>') => Some(Combinator::Child),
            Tok::Delim('+') => Some(Combinator::NextSibling),
            Tok::Delim('~') => Some(Combinator::SubsequentSibling),
            _ => None,
        };
        if let Some(c) = combinator {
            match (c, pending) {
                (Combinator::Descendant, _) => {
                    pending.get_or_insert(Combinator::Descendant);
                }
                (_, Some(p)) if p != Combinator::Descendant => {
                    return err("two combinators in a row");
                }
                _ if !has_current => return err("selector starts with a combinator"),
                _ => pending = Some(c),
            }
            i += 1;
            continue;
        }
        if let Some(c) = pending.take()
            && has_current
        {
            left_to_right.push((std::mem::take(&mut current), Some(c)));
            has_current = false;
        }
        match &toks[i] {
            Tok::Ident(tag) => {
                if has_current {
                    return err("type selector must come first in a compound");
                }
                current.tag = Some(tag.to_ascii_lowercase());
            }
            Tok::Delim('*') => {
                if has_current {
                    return err("universal selector must come first in a compound");
                }
            }
            Tok::Delim('&') => match parent {
                Some(list) => current.pseudos.push(Pseudo::Is(list.to_vec())),
                None => current.pseudos.push(Pseudo::Where(vec![Selector {
                    parts: vec![(
                        Compound {
                            pseudos: vec![Pseudo::Root],
                            ..Compound::default()
                        },
                        None,
                    )],
                    pseudo_element: None,
                }])),
            },
            Tok::Delim('.') => match toks.get(i + 1) {
                Some(Tok::Ident(name)) => {
                    current.classes.push(name.clone());
                    i += 1;
                }
                _ => return err("class selector without a name"),
            },
            Tok::Hash(id) => current.id = Some(id.clone()),
            Tok::Square(inner) => current.attrs.push(parse_attr(inner)?),
            Tok::Colon => {
                if let Some(Tok::Colon) = toks.get(i + 1) {
                    let name = match toks.get(i + 2) {
                        Some(Tok::Ident(n)) => n.to_ascii_lowercase(),
                        _ => return err("pseudo-element without a name"),
                    };
                    pseudo_element = Some(match name.as_str() {
                        "before" => PseudoElement::Before,
                        "after" => PseudoElement::After,
                        "placeholder" => PseudoElement::Placeholder,
                        "-webkit-scrollbar" => PseudoElement::Scrollbar,
                        "-webkit-scrollbar-track" => PseudoElement::ScrollbarTrack,
                        "-webkit-scrollbar-thumb" if matches!(toks.get(i+3..i+5),Some([Tok::Colon,Tok::Ident(n)]) if n.eq_ignore_ascii_case("hover")) =>
                        {
                            i += 2;
                            PseudoElement::ScrollbarThumbHover
                        }
                        "-webkit-scrollbar-thumb" => PseudoElement::ScrollbarThumb,
                        "-webkit-details-marker" => PseudoElement::DetailsMarker,
                        other => return err(format!("unsupported pseudo-element ::{other}")),
                    });
                    i += 3;
                    has_current = true;
                    continue;
                }
                match toks.get(i + 1) {
                    Some(Tok::Ident(name)) => {
                        let name = name.to_ascii_lowercase();
                        if matches!(name.as_str(), "before" | "after") {
                            pseudo_element = Some(if name == "before" {
                                PseudoElement::Before
                            } else {
                                PseudoElement::After
                            });
                        } else {
                            current.pseudos.push(simple_pseudo(&name)?);
                        }
                    }
                    Some(Tok::Func(name, args)) => {
                        current
                            .pseudos
                            .push(functional_pseudo(name, args, parent, depth + 1)?)
                    }
                    _ => return err("pseudo-class without a name"),
                }
                i += 1;
            }
            _ => return err("unexpected token in selector"),
        }
        has_current = true;
        i += 1;
    }
    if pending.is_some_and(|c| c != Combinator::Descendant) {
        return err("selector ends with a combinator");
    }
    if !has_current {
        return err("empty selector");
    }
    left_to_right.push((current, None));
    let combinators: Vec<Option<Combinator>> = left_to_right.iter().map(|(_, c)| *c).collect();
    let parts = left_to_right
        .into_iter()
        .enumerate()
        .rev()
        .map(|(i, (compound, _))| (compound, if i > 0 { combinators[i - 1] } else { None }))
        .collect();
    Ok(Selector {
        parts,
        pseudo_element,
    })
}

fn simple_pseudo(name: &str) -> Result<Pseudo, SelectorError> {
    Ok(match name {
        "hover" => Pseudo::Hover,
        "active" => Pseudo::Active,
        "focus" => Pseudo::Focus,
        "focus-visible" => Pseudo::FocusVisible,
        "focus-within" => Pseudo::FocusWithin,
        "disabled" => Pseudo::Disabled,
        "enabled" => Pseudo::Enabled,
        "indeterminate" => Pseudo::Indeterminate,
        "checked" => Pseudo::Checked,
        "root" => Pseudo::Root,
        "empty" => Pseudo::Empty,
        "first-child" => Pseudo::FirstChild,
        "last-child" => Pseudo::LastChild,
        "only-child" => Pseudo::OnlyChild,
        "first-of-type" => Pseudo::FirstOfType,
        "last-of-type" => Pseudo::LastOfType,
        other => return err(format!("unsupported pseudo-class :{other}")),
    })
}

fn functional_pseudo(
    name: &str,
    args: &[Tok],
    parent: Option<&[Selector]>,
    depth: usize,
) -> Result<Pseudo, SelectorError> {
    Ok(match name {
        "has" => {
            let mut classes = Vec::new();
            for part in args.split(|t| matches!(t, Tok::Comma)) {
                if classes.len() == MAX_SELECTORS_PER_RULE {
                    return err("too many relative selectors in :has()");
                }
                let part = part.strip_prefix(&[Tok::Ws]).unwrap_or(part);
                let part = part.strip_suffix(&[Tok::Ws]).unwrap_or(part);
                let [Tok::Delim('.'), Tok::Ident(class)] = part else {
                    return err("unsupported relative selector in :has()");
                };
                classes.push(class.clone());
            }
            Pseudo::HasClass(classes)
        }
        "not" => Pseudo::Not(parse_list_inner(args, parent, depth)?),
        "is" => Pseudo::Is(parse_list_inner(args, parent, depth)?),
        "where" => Pseudo::Where(parse_list_inner(args, parent, depth)?),
        "nth-child" => {
            let (a, b) = parse_nth(args)?;
            Pseudo::NthChild(a, b)
        }
        "nth-last-child" => {
            let (a, b) = parse_nth(args)?;
            Pseudo::NthLastChild(a, b)
        }
        "nth-of-type" => {
            let (a, b) = parse_nth(args)?;
            Pseudo::NthOfType(a, b)
        }
        other => return err(format!("unsupported pseudo-class :{other}()")),
    })
}

fn parse_nth(args: &[Tok]) -> Result<(i32, i32), SelectorError> {
    let text: String = super::token::serialize(args)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase();
    match text.as_str() {
        "odd" => return Ok((2, 1)),
        "even" => return Ok((2, 0)),
        _ => {}
    }
    let parse_int = |s: &str| -> Result<i32, SelectorError> {
        match s {
            "" | "+" => Ok(1),
            "-" => Ok(-1),
            _ => s
                .parse()
                .map_err(|_| SelectorError("bad nth expression".into())),
        }
    };
    match text.find('n') {
        Some(pos) => {
            let a = parse_int(&text[..pos])?;
            let rest = &text[pos + 1..];
            let b = if rest.is_empty() {
                0
            } else {
                rest.parse()
                    .map_err(|_| SelectorError("bad nth expression".into()))?
            };
            Ok((a, b))
        }
        None => Ok((0, parse_int(&text)?)),
    }
}

fn parse_attr(inner: &[Tok]) -> Result<AttrSel, SelectorError> {
    let toks: Vec<&Tok> = inner.iter().filter(|t| !matches!(t, Tok::Ws)).collect();
    let name = match toks.first() {
        Some(Tok::Ident(n)) => n.to_ascii_lowercase(),
        _ => return err("attribute selector without a name"),
    };
    if toks.len() == 1 {
        return Ok(AttrSel {
            name,
            op: AttrOp::Exists,
            value: String::new(),
            ignore_case: false,
        });
    }
    let (op, value_at) = match (toks.get(1), toks.get(2)) {
        (Some(Tok::Delim('=')), _) => (AttrOp::Equals, 2),
        (Some(Tok::Delim(c)), Some(Tok::Delim('='))) => (
            match c {
                '~' => AttrOp::Includes,
                '|' => AttrOp::DashMatch,
                '^' => AttrOp::Prefix,
                '$' => AttrOp::Suffix,
                '*' => AttrOp::Substring,
                _ => return err("unknown attribute operator"),
            },
            3,
        ),
        _ => return err("bad attribute selector"),
    };
    let value = match toks.get(value_at) {
        Some(Tok::Ident(v)) | Some(Tok::Str(v)) => v.clone(),
        _ => return err("attribute selector without a value"),
    };
    let ignore_case = match toks.get(value_at + 1) {
        None => false,
        Some(Tok::Ident(f)) if f.eq_ignore_ascii_case("i") => true,
        Some(Tok::Ident(f)) if f.eq_ignore_ascii_case("s") => false,
        _ => return err("bad attribute selector flag"),
    };
    if toks.len() > value_at + 2 {
        return err("bad attribute selector");
    }
    Ok(AttrSel {
        name,
        op,
        value,
        ignore_case,
    })
}

#[derive(Default)]
pub(crate) struct MatchCache {
    siblings: HashMap<NodeId, Vec<NodeId>>,
    sibling_index: Vec<u32>,
    type_parents: HashSet<NodeId>,
    type_index: Vec<u32>,
    focus_within: Option<HashSet<NodeId>>,
    subtree_ranges: Vec<std::ops::Range<usize>>,
    class_positions: HashMap<String, Vec<usize>>,
}

impl MatchCache {
    pub(crate) fn has_descendant_class(
        &mut self,
        doc: &Document,
        node: NodeId,
        class: &str,
    ) -> bool {
        if self.subtree_ranges.is_empty() {
            self.subtree_ranges.resize(doc.len(), 0..0);
            let mut stack = vec![(doc.root(), false)];
            let mut pos = 0;
            while let Some((id, leaving)) = stack.pop() {
                if leaving {
                    self.subtree_ranges[id].end = pos;
                    continue;
                }
                if let Some(el) = doc.element(id) {
                    for name in &el.classes {
                        self.class_positions
                            .entry(name.clone())
                            .or_default()
                            .push(pos);
                    }
                }
                pos += 1;
                self.subtree_ranges[id].start = pos;
                stack.push((id, true));
                stack.extend(doc.children(id).iter().rev().map(|&child| (child, false)));
            }
        }
        let Some(positions) = self.class_positions.get(class) else {
            return false;
        };
        let range = &self.subtree_ranges[node];
        let first = positions.partition_point(|&pos| pos < range.start);
        positions.get(first).is_some_and(|&pos| pos < range.end)
    }

    fn ensure_siblings(&mut self, doc: &Document, parent: NodeId) -> &[NodeId] {
        if self.sibling_index.len() < doc.len() {
            self.sibling_index.resize(doc.len(), u32::MAX);
        }
        let indices = &mut self.sibling_index;
        self.siblings.entry(parent).or_insert_with(|| {
            let mut elems = Vec::new();
            for &child in doc.children(parent) {
                if doc.element(child).is_some() {
                    indices[child] = elems.len() as u32;
                    elems.push(child);
                }
            }
            elems
        })
    }

    fn sibling_pos_and_len(&mut self, doc: &Document, node: NodeId) -> (usize, usize) {
        let Some(parent) = doc.parent(node) else {
            return (0, 1);
        };
        let len = self.ensure_siblings(doc, parent).len();
        let idx = self.sibling_index[node];
        let pos = if idx == u32::MAX { 0 } else { idx as usize };
        (pos, len)
    }

    fn prev_element_sibling(&mut self, doc: &Document, node: NodeId) -> Option<NodeId> {
        let parent = doc.parent(node)?;
        let _ = self.ensure_siblings(doc, parent);
        let idx = self.sibling_index[node];
        if idx == 0 || idx == u32::MAX {
            return None;
        }
        self.siblings
            .get(&parent)
            .and_then(|elems| elems.get(idx as usize - 1).copied())
    }

    fn preceding_siblings_bound(
        &mut self,
        doc: &Document,
        node: NodeId,
    ) -> Option<(NodeId, usize)> {
        let parent = doc.parent(node)?;
        let _ = self.ensure_siblings(doc, parent);
        let idx = self.sibling_index[node];
        if idx == 0 || idx == u32::MAX {
            return None;
        }
        Some((parent, idx as usize))
    }

    fn type_pos(&mut self, doc: &Document, node: NodeId) -> usize {
        let Some(parent) = doc.parent(node) else {
            return 0;
        };
        if self.type_index.len() < doc.len() {
            self.type_index.resize(doc.len(), u32::MAX);
        }
        if self.type_parents.insert(parent) {
            let mut counts: HashMap<&str, u32> = HashMap::new();
            for &child in doc.children(parent) {
                if let Some(el) = doc.element(child) {
                    let entry = counts.entry(el.tag.as_str()).or_insert(0);
                    self.type_index[child] = *entry;
                    *entry += 1;
                }
            }
        }
        let idx = self.type_index[node];
        if idx == u32::MAX { 0 } else { idx as usize }
    }

    fn contains_focus(&mut self, doc: &Document, node: NodeId) -> bool {
        let set = self.focus_within.get_or_insert_with(|| {
            let mut out = HashSet::new();
            for n in 0..doc.len() {
                if doc.state(n).contains(State::FOCUS) {
                    let mut at = Some(n);
                    while let Some(cur) = at {
                        if !out.insert(cur) {
                            break;
                        }
                        at = doc.parent(cur);
                    }
                }
            }
            out
        });
        set.contains(&node)
    }
}

impl Selector {
    pub fn cost(&self) -> usize {
        selector_cost_bounded(self, 0)
    }

    pub fn specificity(&self) -> Specificity {
        let mut s = self
            .parts
            .iter()
            .map(|(c, _)| c.specificity())
            .fold(Specificity::default(), |a, b| a + b);
        if self.pseudo_element.is_some() {
            s.2 += 1;
            if self.pseudo_element == Some(PseudoElement::ScrollbarThumbHover) {
                s.1 += 1;
            }
        }
        s
    }

    pub fn matches(&self, doc: &Document, node: NodeId) -> bool {
        let mut none: Option<&mut MatchCache> = None;
        matches_from(&self.parts, 0, doc, node, &mut none)
    }

    pub(crate) fn matches_cached(
        &self,
        doc: &Document,
        node: NodeId,
        cache: &mut MatchCache,
    ) -> bool {
        let mut some = Some(cache);
        matches_from(&self.parts, 0, doc, node, &mut some)
    }
}

fn max_specificity(list: &[Selector]) -> Specificity {
    list.iter()
        .map(|s| s.specificity())
        .max()
        .unwrap_or_default()
}

impl Compound {
    fn specificity(&self) -> Specificity {
        let mut s = Specificity(
            self.id.is_some() as u32,
            (self.classes.len() + self.attrs.len()) as u32,
            self.tag.is_some() as u32,
        );
        for p in &self.pseudos {
            s = s + match p {
                Pseudo::Not(l) | Pseudo::Is(l) => max_specificity(l),
                Pseudo::Where(_) => Specificity::default(),
                _ => Specificity(0, 1, 0),
            };
        }
        s
    }

    pub fn may_match(&self, doc: &Document, node: NodeId) -> bool {
        self.matches_basic(doc, node)
            && self.pseudos.iter().all(|pseudo| match pseudo {
                Pseudo::Is(list) | Pseudo::Where(list) => list.iter().any(|selector| {
                    selector
                        .parts
                        .first()
                        .is_some_and(|(subject, _)| subject.may_match(doc, node))
                }),
                _ => true,
            })
    }

    fn matches_basic(&self, doc: &Document, node: NodeId) -> bool {
        let Some(el) = doc.element(node) else {
            return false;
        };
        if self
            .tag
            .as_ref()
            .is_some_and(|t| !t.eq_ignore_ascii_case(&el.tag))
        {
            return false;
        }
        if self
            .id
            .as_ref()
            .is_some_and(|id| el.id.as_ref() != Some(id))
        {
            return false;
        }
        if !self.classes.iter().all(|c| el.has_class(c)) {
            return false;
        }
        self.attrs
            .iter()
            .all(|a| attr_matches(a, attr_value(el, &a.name).as_deref()))
    }

    fn matches_pseudos(
        &self,
        doc: &Document,
        node: NodeId,
        cache: &mut Option<&mut MatchCache>,
    ) -> bool {
        self.pseudos
            .iter()
            .all(|p| pseudo_matches(p, doc, node, cache))
    }
}

fn attr_value<'a>(el: &'a crate::dom::Element, name: &str) -> Option<Cow<'a, str>> {
    match name {
        "class" if !el.classes.is_empty() => Some(Cow::Owned(el.classes.join(" "))),
        "id" => el.id.as_deref().map(Cow::Borrowed),
        _ => el.get_attr(name).map(Cow::Borrowed),
    }
}

fn attr_matches(sel: &AttrSel, value: Option<&str>) -> bool {
    let Some(value) = value else {
        return false;
    };
    if matches!(sel.op, AttrOp::Exists) {
        return true;
    }
    if !sel.ignore_case {
        let want = sel.value.as_str();
        return match sel.op {
            AttrOp::Exists => true,
            AttrOp::Equals => value == want,
            AttrOp::Includes => value.split_ascii_whitespace().any(|w| w == want),
            AttrOp::DashMatch => {
                value == want
                    || value
                        .strip_prefix(want)
                        .is_some_and(|rest| rest.starts_with('-'))
            }
            AttrOp::Prefix => !want.is_empty() && value.starts_with(want),
            AttrOp::Suffix => !want.is_empty() && value.ends_with(want),
            AttrOp::Substring => !want.is_empty() && value.contains(want),
        };
    }
    let v = value.to_ascii_lowercase();
    let want = sel.value.to_ascii_lowercase();
    match sel.op {
        AttrOp::Exists => true,
        AttrOp::Equals => v == want,
        AttrOp::Includes => v.split_ascii_whitespace().any(|w| w == want),
        AttrOp::DashMatch => {
            v == want
                || v.strip_prefix(want.as_str())
                    .is_some_and(|rest| rest.starts_with('-'))
        }
        AttrOp::Prefix => !want.is_empty() && v.starts_with(&want),
        AttrOp::Suffix => !want.is_empty() && v.ends_with(&want),
        AttrOp::Substring => !want.is_empty() && v.contains(&want),
    }
}

fn nth_matches(a: i32, b: i32, index: i32) -> bool {
    let (a, b, index) = (i64::from(a), i64::from(b), i64::from(index));
    if a == 0 {
        return index == b;
    }
    let diff = index - b;
    diff % a == 0 && diff / a >= 0
}

fn uncached_sibling_pos_and_len(doc: &Document, node: NodeId) -> (usize, usize) {
    let Some(parent) = doc.parent(node) else {
        return (0, 1);
    };
    let mut pos = 0usize;
    let mut len = 0usize;
    for child in doc.element_children(parent) {
        if child == node {
            pos = len;
        }
        len += 1;
    }
    (pos, len)
}

fn uncached_type_pos(doc: &Document, node: NodeId) -> usize {
    let Some(parent) = doc.parent(node) else {
        return 0;
    };
    let Some(tag) = doc.element(node).map(|e| e.tag.as_str()) else {
        return 0;
    };
    let mut pos = 0usize;
    for child in doc.element_children(parent) {
        if child == node {
            return pos;
        }
        if doc.element(child).is_some_and(|e| e.tag == tag) {
            pos += 1;
        }
    }
    pos
}

fn pseudo_matches(
    p: &Pseudo,
    doc: &Document,
    node: NodeId,
    cache: &mut Option<&mut MatchCache>,
) -> bool {
    let state = doc.state(node);
    match p {
        Pseudo::Hover => state.contains(State::HOVER),
        Pseudo::Active => state.contains(State::ACTIVE),
        Pseudo::Focus => state.contains(State::FOCUS),
        Pseudo::FocusVisible => state.contains(State::FOCUS_VISIBLE),
        Pseudo::FocusWithin => match cache.as_deref_mut() {
            Some(c) => c.contains_focus(doc, node),
            None => doc.contains_focus(node),
        },
        Pseudo::Disabled => is_disabled(doc, node),
        Pseudo::Enabled => is_form_control(doc, node) && !is_disabled(doc, node),
        Pseudo::Indeterminate => doc.is_indeterminate(node),
        Pseudo::Checked => state.contains(State::CHECKED),
        Pseudo::Root => doc.parent(node).is_none(),
        Pseudo::Empty => doc
            .children(node)
            .iter()
            .all(|c| doc.text(*c).is_some_and(str::is_empty)),
        Pseudo::FirstChild => doc.is_first_element_child(node),
        Pseudo::LastChild => doc.is_last_element_child(node),
        Pseudo::OnlyChild => doc.is_only_element_child(node),
        Pseudo::FirstOfType => doc.is_first_of_type(node),
        Pseudo::LastOfType => doc.is_last_of_type(node),
        Pseudo::NthChild(a, b) => {
            let (pos, _) = match cache.as_deref_mut() {
                Some(c) => c.sibling_pos_and_len(doc, node),
                None => uncached_sibling_pos_and_len(doc, node),
            };
            nth_matches(*a, *b, pos as i32 + 1)
        }
        Pseudo::NthLastChild(a, b) => {
            let (pos, len) = match cache.as_deref_mut() {
                Some(c) => c.sibling_pos_and_len(doc, node),
                None => uncached_sibling_pos_and_len(doc, node),
            };
            nth_matches(*a, *b, len as i32 - pos as i32)
        }
        Pseudo::NthOfType(a, b) => {
            let pos = match cache.as_deref_mut() {
                Some(c) => c.type_pos(doc, node),
                None => uncached_type_pos(doc, node),
            };
            nth_matches(*a, *b, pos as i32 + 1)
        }
        Pseudo::HasClass(classes) => match cache.as_deref_mut() {
            Some(c) => classes
                .iter()
                .any(|class| c.has_descendant_class(doc, node, class)),
            None => doc.descendants(node).into_iter().skip(1).any(|n| {
                doc.element(n)
                    .is_some_and(|e| classes.iter().any(|class| e.has_class(class)))
            }),
        },
        Pseudo::Not(list) => !list
            .iter()
            .any(|s| matches_from(&s.parts, 0, doc, node, cache)),
        Pseudo::Is(list) | Pseudo::Where(list) => list
            .iter()
            .any(|s| matches_from(&s.parts, 0, doc, node, cache)),
    }
}

fn is_form_control(doc: &Document, node: NodeId) -> bool {
    doc.is_form_control(node)
}

fn is_disabled(doc: &Document, node: NodeId) -> bool {
    doc.is_disabled(node)
}

fn matches_from(
    parts: &[(Compound, Option<Combinator>)],
    index: usize,
    doc: &Document,
    node: NodeId,
    cache: &mut Option<&mut MatchCache>,
) -> bool {
    let (compound, combinator) = &parts[index];
    if !compound.matches_basic(doc, node) {
        return false;
    }
    if let Some(Combinator::Child) = combinator {
        let Some(parent) = doc.parent(node) else {
            return false;
        };
        if !parts[index + 1].0.matches_basic(doc, parent) {
            return false;
        }
    }
    if !compound.matches_pseudos(doc, node, cache) {
        return false;
    }
    let Some(combinator) = combinator else {
        return true;
    };
    let next = index + 1;
    match combinator {
        Combinator::Child => doc
            .parent(node)
            .is_some_and(|p| matches_from(parts, next, doc, p, cache)),
        Combinator::Descendant => doc
            .ancestors(node)
            .any(|a| matches_from(parts, next, doc, a, cache)),
        Combinator::NextSibling => {
            let prev = match cache.as_deref_mut() {
                Some(c) => c.prev_element_sibling(doc, node),
                None => doc.prev_element_sibling(node),
            };
            prev.is_some_and(|p| matches_from(parts, next, doc, p, cache))
        }
        Combinator::SubsequentSibling => {
            let bound = cache
                .as_deref_mut()
                .map(|c| c.preceding_siblings_bound(doc, node));
            match bound {
                Some(Some((parent, idx))) => {
                    for i in 0..idx {
                        let prev = cache.as_deref().expect("checked").siblings[&parent][i];
                        if matches_from(parts, next, doc, prev, cache) {
                            return true;
                        }
                    }
                    false
                }
                Some(None) => false,
                None => {
                    let Some(parent) = doc.parent(node) else {
                        return false;
                    };
                    for &sib in doc.children(parent) {
                        if sib == node {
                            break;
                        }
                        if doc.element(sib).is_some() && matches_from(parts, next, doc, sib, cache)
                        {
                            return true;
                        }
                    }
                    false
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::token::parse_str;
    use crate::dom::Element;

    fn sel(s: &str) -> Vec<Selector> {
        parse_list(&parse_str(s)).unwrap_or_else(|e| panic!("{s}: {e:?}"))
    }

    fn one(s: &str) -> Selector {
        sel(s).remove(0)
    }

    struct Fixture {
        doc: Document,
        list: NodeId,
        first: NodeId,
        second: NodeId,
        button: NodeId,
    }

    fn fixture() -> Fixture {
        let mut doc = Document::new();
        let app = doc.append(doc.root(), Element::new("div").id("app").class("shell"));
        let list = doc.append(app, Element::new("ul").class("items"));
        let first = doc.append(
            list,
            Element::new("li")
                .class("item selected")
                .attr("data-kind", "login"),
        );
        let second = doc.append(
            list,
            Element::new("li")
                .class("item")
                .attr("data-kind", "card-visa"),
        );
        let button = doc.append(
            app,
            Element::new("button").class("primary").attr("disabled", ""),
        );
        Fixture {
            doc,
            list,
            first,
            second,
            button,
        }
    }

    #[test]
    fn specificity_follows_the_spec_examples() {
        assert_eq!(one("*").specificity(), Specificity(0, 0, 0));
        assert_eq!(one("li").specificity(), Specificity(0, 0, 1));
        assert_eq!(one("ul li").specificity(), Specificity(0, 0, 2));
        assert_eq!(one("ul ol+li").specificity(), Specificity(0, 0, 3));
        assert_eq!(one("h1 + *[rel=up]").specificity(), Specificity(0, 1, 1));
        assert_eq!(one("ul ol li.red").specificity(), Specificity(0, 1, 3));
        assert_eq!(one("li.red.level").specificity(), Specificity(0, 2, 1));
        assert_eq!(one("#x34y").specificity(), Specificity(1, 0, 0));
        assert_eq!(one("#s12:not(FOO)").specificity(), Specificity(1, 0, 1));
        assert_eq!(
            one(".foo :is(.bar, #baz)").specificity(),
            Specificity(1, 1, 0)
        );
        assert_eq!(one(":where(#a, .b) p").specificity(), Specificity(0, 0, 1));
        assert_eq!(one("a::before").specificity(), Specificity(0, 0, 2));
    }

    #[test]
    fn combinators_match_the_right_relatives() {
        let f = fixture();
        assert!(one("#app li").matches(&f.doc, f.first));
        assert!(one(".items > .item").matches(&f.doc, f.second));
        assert!(!one(".shell > .item").matches(&f.doc, f.second));
        assert!(one(".selected + .item").matches(&f.doc, f.second));
        assert!(!one(".selected + .item").matches(&f.doc, f.first));
        assert!(one(".items ~ button").matches(&f.doc, f.button));
        assert!(one(":root .item").matches(&f.doc, f.first));
    }

    #[test]
    fn descendant_matching_backtracks_past_a_wrong_ancestor() {
        let mut doc = Document::new();
        let a = doc.append(doc.root(), Element::new("div").class("a"));
        let b = doc.append(a, Element::new("div").class("b"));
        let c = doc.append(b, Element::new("div").class("a"));
        let d = doc.append(c, Element::new("span"));
        assert!(one(".a > .b .a span").matches(&doc, d));
        assert!(one(".a .b span").matches(&doc, d));
        assert!(!one(".b > .b span").matches(&doc, d));
    }

    #[test]
    fn structural_pseudo_classes() {
        let f = fixture();
        assert!(one("li:first-child").matches(&f.doc, f.first));
        assert!(one("li:last-child").matches(&f.doc, f.second));
        assert!(one("li:nth-child(2n)").matches(&f.doc, f.second));
        assert!(one("li:nth-child(odd)").matches(&f.doc, f.first));
        assert!(one("li:nth-of-type(-n+1)").matches(&f.doc, f.first));
        assert!(!one("li:nth-of-type(-n+1)").matches(&f.doc, f.second));
        assert!(one("li:nth-last-child(1)").matches(&f.doc, f.second));
        assert!(!one("ul:empty").matches(&f.doc, f.list));
    }

    #[test]
    fn state_pseudo_classes_follow_the_document_state() {
        let mut f = fixture();
        assert!(one("button:disabled").matches(&f.doc, f.button));
        assert!(!one("button:enabled").matches(&f.doc, f.button));
        assert!(!one("li:hover").matches(&f.doc, f.first));
        f.doc.set_state(f.first, State::HOVER, true);
        assert!(one("li:hover").matches(&f.doc, f.first));
        f.doc.set_state(f.second, State::FOCUS, true);
        assert!(one(".items:focus-within").matches(&f.doc, f.list));
        assert!(!one(".item:focus-within").matches(&f.doc, f.first));
    }

    #[test]
    fn not_is_and_where_take_selector_lists() {
        let f = fixture();
        assert!(one(".item:not(.selected)").matches(&f.doc, f.second));
        assert!(!one(".item:not(.selected, .x)").matches(&f.doc, f.first));
        assert!(one(":is(ul, ol) > :where(.item)").matches(&f.doc, f.first));
    }

    #[test]
    fn attribute_selectors() {
        let f = fixture();
        assert!(one("[data-kind]").matches(&f.doc, f.first));
        assert!(one("[data-kind=login]").matches(&f.doc, f.first));
        assert!(one("[data-kind=\"LOGIN\" i]").matches(&f.doc, f.first));
        assert!(!one("[data-kind=\"LOGIN\"]").matches(&f.doc, f.first));
        assert!(one("[data-kind|=card]").matches(&f.doc, f.second));
        assert!(one("[data-kind^=card]").matches(&f.doc, f.second));
        assert!(one("[data-kind$=visa]").matches(&f.doc, f.second));
        assert!(one("[data-kind*=rd-v]").matches(&f.doc, f.second));
        assert!(one("[class~=selected]").matches(&f.doc, f.first));
        assert!(!one("[data-kind^=\"\"]").matches(&f.doc, f.first));
    }

    #[test]
    fn invalid_selectors_are_rejected_whole() {
        for bad in [
            "",
            "> a",
            "a >",
            "a > > b",
            ".",
            "a:unknown",
            "a::-webkit-scrollbar-unknown",
            "a::before b",
            "[=x]",
            "a, ",
            "a:nth-child(x)",
        ] {
            assert!(
                parse_list(&parse_str(bad)).is_err(),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn whitespace_around_combinators_is_not_a_descendant_combinator() {
        let s = one("ul  >  li");
        assert_eq!(s.parts.len(), 2);
        assert_eq!(s.parts[0].1, Some(Combinator::Child));
    }

    #[test]
    fn pseudo_elements_are_recorded_and_do_not_match_elements_directly() {
        let s = one(".item::after");
        assert_eq!(s.pseudo_element, Some(PseudoElement::After));
        let legacy = one(".item:before");
        assert_eq!(legacy.pseudo_element, Some(PseudoElement::Before));
    }

    #[test]
    fn nth_arithmetic_does_not_overflow() {
        assert!(!nth_matches(-1, -2147483647, 1));
        assert!(!nth_matches(i32::MIN, i32::MAX, 1));
        assert!(nth_matches(-1, 3, 1));
        assert!(!nth_matches(-1, 3, 4));
        assert!(nth_matches(2, 1, 5));
        assert!(!nth_matches(i32::MAX, i32::MIN, 1));
        assert!(nth_matches(0, 7, 7));
    }

    #[test]
    fn cached_and_uncached_structural_selectors_ignore_text_nodes_and_match_root() {
        let mut doc = Document::new();
        let box_el = doc.append(doc.root(), Element::new("div").class("list"));
        doc.append_text(box_el, "leading");
        let a = doc.append(box_el, Element::new("div").class("a"));
        doc.append_text(box_el, "between");
        let s = doc.append(box_el, Element::new("span").class("b"));
        doc.append_text(box_el, "mid");
        let c = doc.append(box_el, Element::new("div").class("c"));
        doc.append_text(box_el, "trailing");
        let solo_wrap = doc.append(doc.root(), Element::new("section").class("other"));
        doc.append_text(solo_wrap, "before");
        let solo = doc.append(solo_wrap, Element::new("div"));
        doc.append_text(solo_wrap, "after");

        let selectors = [
            ":first-child",
            ":last-child",
            ":only-child",
            ":first-of-type",
            ":last-of-type",
            ":nth-child(1)",
            ":nth-child(2)",
            ":nth-child(odd)",
            ":nth-last-child(1)",
            ":nth-last-child(2)",
            ":nth-of-type(2)",
            ":nth-of-type(2n+1)",
            ".other > div:first-child",
            ".other > div:nth-child(2)",
            ".list > div:nth-child(odd)",
            ".a + .b",
            ".a ~ .c",
            "div + div",
            "div ~ div",
        ];
        let parsed: Vec<Selector> = selectors.iter().map(|src| one(src)).collect();
        let mut cache = MatchCache::default();
        for n in [doc.root(), box_el, a, s, c, solo_wrap, solo] {
            for (src, sel) in selectors.iter().zip(&parsed) {
                assert_eq!(
                    sel.matches(&doc, n),
                    sel.matches_cached(&doc, n, &mut cache),
                    "mismatch for {src} on node {n}"
                );
            }
        }
        assert!(one(":first-child").matches(&doc, doc.root()));
        assert!(one(":last-child").matches(&doc, doc.root()));
        assert!(one(":only-child").matches(&doc, doc.root()));
        assert!(one(":first-of-type").matches(&doc, doc.root()));
        assert!(one(":last-of-type").matches(&doc, doc.root()));
        assert!(one(":first-child").matches(&doc, a));
        assert!(one(":last-child").matches(&doc, c));
        assert!(one(":only-child").matches(&doc, solo));
        assert!(one(":first-of-type").matches(&doc, a));
        assert!(one(":last-of-type").matches(&doc, c));
        assert!(one(":nth-of-type(2)").matches(&doc, c));
        assert!(one(".a + .b").matches(&doc, s));
        assert!(one(".a ~ .c").matches(&doc, c));
        assert!(!one("div + div").matches(&doc, c));
        assert!(one("div ~ div").matches(&doc, c));

        doc.remove(s).expect("remove middle span");
        let mut fresh = MatchCache::default();
        for n in [a, c] {
            for (src, sel) in selectors.iter().zip(&parsed) {
                assert_eq!(
                    sel.matches(&doc, n),
                    sel.matches_cached(&doc, n, &mut fresh),
                    "after mutation mismatch for {src} on node {n}"
                );
            }
        }
        assert!(one("div + div").matches_cached(&doc, c, &mut fresh));
    }

    #[test]
    fn cached_focus_within_matches_document_focus_across_moves() {
        let mut doc = Document::new();
        let shell = doc.append(doc.root(), Element::new("div").class("shell"));
        let left = doc.append(shell, Element::new("div").class("left"));
        let left_btn = doc.append(left, Element::new("button"));
        let right = doc.append(shell, Element::new("div").class("right"));
        let right_btn = doc.append(right, Element::new("button"));
        let nodes = [doc.root(), shell, left, left_btn, right, right_btn];
        let s_within = one(":focus-within");
        let s_not = one(":not(:focus-within)");

        for target in [None, Some(left_btn), Some(right_btn), None] {
            for &n in &nodes {
                doc.set_state(n, State::FOCUS, target == Some(n));
            }
            let mut cache = MatchCache::default();
            for &n in &nodes {
                assert_eq!(
                    s_within.matches_cached(&doc, n, &mut cache),
                    doc.contains_focus(n),
                    "focus-within mismatch for node {n}"
                );
                assert_eq!(
                    s_not.matches_cached(&doc, n, &mut cache),
                    !doc.contains_focus(n),
                    "not(focus-within) mismatch for node {n}"
                );
            }
        }
    }

    #[test]
    fn dash_match_and_case_insensitive_attributes_match_exact_rules() {
        let mut doc = Document::new();
        let a = doc.append(
            doc.root(),
            Element::new("div")
                .id("Main-Box")
                .attr("lang", "en-US")
                .attr("data-tag", "english"),
        );
        assert!(one("[lang|=en]").matches(&doc, a));
        assert!(one("[lang|=\"EN\" i]").matches(&doc, a));
        assert!(!one("[data-tag|=en]").matches(&doc, a));
        assert!(one("[id=\"Main-Box\"]").matches(&doc, a));
        assert!(one("[id=\"main-box\" i]").matches(&doc, a));
        assert!(!one("[id=\"main-box\"]").matches(&doc, a));
    }

    #[test]
    fn many_descendant_classes_share_the_index() {
        let mut doc = Document::new();
        let host = doc.append(doc.root(), Element::new("div"));
        let sibling = doc.append(doc.root(), Element::new("div"));
        let mut cache = MatchCache::default();
        for i in 0..40 {
            doc.append(host, Element::new("span").class(&format!("item{i}")));
        }
        for i in 0..40 {
            let name = format!("item{i}");
            assert!(cache.has_descendant_class(&doc, host, &name));
            assert!(!cache.has_descendant_class(&doc, sibling, &name));
        }
        assert_eq!(cache.class_positions.len(), 40);
    }
}
