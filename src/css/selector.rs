use super::token::{Tok, split_commas};
use crate::dom::{Document, NodeId, State};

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

fn err<T>(msg: impl Into<String>) -> Result<T, SelectorError> {
    Err(SelectorError(msg.into()))
}

pub fn parse_list(toks: &[Tok]) -> Result<Vec<Selector>, SelectorError> {
    split_commas(toks)
        .iter()
        .map(|part| parse_one(part))
        .collect()
}

fn parse_one(toks: &[Tok]) -> Result<Selector, SelectorError> {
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
                        current.pseudos.push(functional_pseudo(name, args)?)
                    }
                    _ => return err("pseudo-class without a name"),
                }
                i += 1;
            }
            other => return err(format!("unexpected token in selector: {other:?}")),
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

fn functional_pseudo(name: &str, args: &[Tok]) -> Result<Pseudo, SelectorError> {
    Ok(match name {
        "not" => Pseudo::Not(parse_list(args)?),
        "is" => Pseudo::Is(parse_list(args)?),
        "where" => Pseudo::Where(parse_list(args)?),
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
                .map_err(|_| SelectorError(format!("bad nth expression {text}"))),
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
                    .map_err(|_| SelectorError(format!("bad nth expression {text}")))?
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

impl Selector {
    pub fn specificity(&self) -> Specificity {
        let mut s = self
            .parts
            .iter()
            .map(|(c, _)| c.specificity())
            .fold(Specificity::default(), |a, b| a + b);
        if self.pseudo_element.is_some() {
            s.2 += 1;
        }
        s
    }

    pub fn matches(&self, doc: &Document, node: NodeId) -> bool {
        matches_from(&self.parts, 0, doc, node)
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
        let Some(el) = doc.element(node) else {
            return false;
        };
        self.tag.as_ref().is_none_or(|t| *t == el.tag)
            && self.id.as_ref().is_none_or(|id| el.id.as_ref() == Some(id))
            && self.classes.iter().all(|c| el.has_class(c))
            && self
                .attrs
                .iter()
                .all(|a| attr_matches(a, attr_value(el, &a.name).as_deref()))
    }

    fn matches(&self, doc: &Document, node: NodeId) -> bool {
        let Some(el) = doc.element(node) else {
            return false;
        };
        if self.tag.as_ref().is_some_and(|t| *t != el.tag) {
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
        if !self
            .attrs
            .iter()
            .all(|a| attr_matches(a, attr_value(el, &a.name).as_deref()))
        {
            return false;
        }
        self.pseudos.iter().all(|p| pseudo_matches(p, doc, node))
    }
}

fn attr_value(el: &crate::dom::Element, name: &str) -> Option<String> {
    match name {
        "class" if !el.classes.is_empty() => Some(el.classes.join(" ")),
        "id" => el.id.clone(),
        _ => el.get_attr(name).map(str::to_string),
    }
}

fn attr_matches(sel: &AttrSel, value: Option<&str>) -> bool {
    let Some(value) = value else {
        return false;
    };
    let (v, want) = if sel.ignore_case {
        (value.to_ascii_lowercase(), sel.value.to_ascii_lowercase())
    } else {
        (value.to_string(), sel.value.clone())
    };
    match sel.op {
        AttrOp::Exists => true,
        AttrOp::Equals => v == want,
        AttrOp::Includes => v.split_ascii_whitespace().any(|w| w == want),
        AttrOp::DashMatch => v == want || v.starts_with(&format!("{want}-")),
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

fn pseudo_matches(p: &Pseudo, doc: &Document, node: NodeId) -> bool {
    let state = doc.state(node);
    let siblings = || doc.element_siblings(node);
    let position = |list: &[NodeId]| list.iter().position(|n| *n == node).unwrap_or(0) as i32;
    let same_type = || -> Vec<NodeId> {
        let tag = doc.element(node).map(|e| e.tag.clone());
        doc.element_siblings(node)
            .into_iter()
            .filter(|n| doc.element(*n).map(|e| e.tag.clone()) == tag)
            .collect()
    };
    match p {
        Pseudo::Hover => state.contains(State::HOVER),
        Pseudo::Active => state.contains(State::ACTIVE),
        Pseudo::Focus => state.contains(State::FOCUS),
        Pseudo::FocusVisible => state.contains(State::FOCUS_VISIBLE),
        Pseudo::FocusWithin => doc.contains_focus(node),
        Pseudo::Disabled => is_disabled(doc, node),
        Pseudo::Enabled => is_form_control(doc, node) && !is_disabled(doc, node),
        Pseudo::Checked => state.contains(State::CHECKED),
        Pseudo::Root => doc.parent(node).is_none(),
        Pseudo::Empty => doc
            .children(node)
            .iter()
            .all(|c| doc.text(*c).is_some_and(str::is_empty)),
        Pseudo::FirstChild => position(&siblings()) == 0,
        Pseudo::LastChild => {
            let s = siblings();
            position(&s) as usize + 1 == s.len()
        }
        Pseudo::OnlyChild => siblings().len() == 1,
        Pseudo::FirstOfType => position(&same_type()) == 0,
        Pseudo::LastOfType => {
            let s = same_type();
            position(&s) as usize + 1 == s.len()
        }
        Pseudo::NthChild(a, b) => nth_matches(*a, *b, position(&siblings()) + 1),
        Pseudo::NthLastChild(a, b) => {
            let s = siblings();
            nth_matches(*a, *b, s.len() as i32 - position(&s))
        }
        Pseudo::NthOfType(a, b) => nth_matches(*a, *b, position(&same_type()) + 1),
        Pseudo::Not(list) => !list.iter().any(|s| s.matches(doc, node)),
        Pseudo::Is(list) | Pseudo::Where(list) => list.iter().any(|s| s.matches(doc, node)),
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
) -> bool {
    let (compound, combinator) = &parts[index];
    if !compound.matches(doc, node) {
        return false;
    }
    let Some(combinator) = combinator else {
        return true;
    };
    let next = index + 1;
    match combinator {
        Combinator::Child => doc
            .parent(node)
            .is_some_and(|p| matches_from(parts, next, doc, p)),
        Combinator::Descendant => doc
            .ancestors(node)
            .any(|a| matches_from(parts, next, doc, a)),
        Combinator::NextSibling => {
            let s = doc.element_siblings(node);
            let i = s.iter().position(|n| *n == node).unwrap_or(0);
            i > 0 && matches_from(parts, next, doc, s[i - 1])
        }
        Combinator::SubsequentSibling => {
            let s = doc.element_siblings(node);
            let i = s.iter().position(|n| *n == node).unwrap_or(0);
            s[..i].iter().any(|p| matches_from(parts, next, doc, *p))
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
            "a::-webkit-scrollbar",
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
}
