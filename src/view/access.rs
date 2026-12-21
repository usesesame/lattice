use super::{Action, View, html_integer};
use crate::dom::{Element, NodeId, NodeRef};
use crate::field::{self, Edit};
use crate::layout::{Rect, TextMeasure};
use crate::platform::{AccessAction, AccessRequest, MAX_ACCESS_VALUE};
use crate::style::computed::BoxDisplay;
use accesskit as ak;
use accesskit::Role;
use std::collections::HashMap;

const RUN_BIT: u64 = 1 << 63;
const MAX_NAME_DEPTH: usize = 32;
const MAX_NAME_BYTES: usize = 4096;

type Stamp = (u64, u64, String);

#[derive(Default)]
pub(super) struct Sent {
    nodes: HashMap<ak::NodeId, ak::Node>,
    targets: HashMap<u64, NodeRef>,
    stamp: Option<Stamp>,
    focus: u64,
    warnings: Vec<String>,
}

pub fn is_secret(el: &Element) -> bool {
    el.secret.is_some() || field::is_masked(el)
}

fn public_value(el: &Element) -> Option<&str> {
    (!is_secret(el)).then(|| field::value_of(el))
}

fn collapse(text: &str) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if out.len() + word.len() >= MAX_NAME_BYTES {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

fn attr<'a>(el: &'a Element, name: &str) -> Option<&'a str> {
    el.get_attr(name).map(str::trim).filter(|v| !v.is_empty())
}

fn flag(el: &Element, name: &str) -> Option<bool> {
    match attr(el, name)?.to_ascii_lowercase().as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn input_type(el: &Element) -> String {
    el.get_attr("type")
        .map(|t| t.trim().to_ascii_lowercase())
        .unwrap_or_default()
}

fn aria_role(token: &str) -> Option<Option<Role>> {
    Some(Some(match token {
        "button" => Role::Button,
        "link" => Role::Link,
        "checkbox" => Role::CheckBox,
        "radio" => Role::RadioButton,
        "radiogroup" => Role::RadioGroup,
        "switch" => Role::Switch,
        "heading" => Role::Heading,
        "list" => Role::List,
        "listitem" => Role::ListItem,
        "img" | "image" => Role::Image,
        "alert" => Role::Alert,
        "alertdialog" => Role::AlertDialog,
        "dialog" => Role::Dialog,
        "separator" => Role::Splitter,
        "navigation" => Role::Navigation,
        "main" => Role::Main,
        "region" => Role::Region,
        "banner" => Role::Banner,
        "contentinfo" => Role::ContentInfo,
        "complementary" => Role::Complementary,
        "form" => Role::Form,
        "search" => Role::Search,
        "article" => Role::Article,
        "group" => Role::Group,
        "toolbar" => Role::Toolbar,
        "textbox" => Role::TextInput,
        "searchbox" => Role::SearchInput,
        "tab" => Role::Tab,
        "tablist" => Role::TabList,
        "tabpanel" => Role::TabPanel,
        "menu" => Role::Menu,
        "menubar" => Role::MenuBar,
        "menuitem" => Role::MenuItem,
        "menuitemcheckbox" => Role::MenuItemCheckBox,
        "menuitemradio" => Role::MenuItemRadio,
        "combobox" => Role::ComboBox,
        "listbox" => Role::ListBox,
        "option" => Role::ListBoxOption,
        "status" => Role::Status,
        "log" => Role::Log,
        "progressbar" => Role::ProgressIndicator,
        "tooltip" => Role::Tooltip,
        "paragraph" => Role::Paragraph,
        "presentation" | "none" | "generic" => return Some(None),
        _ => return None,
    }))
}

fn presents_children(role: Role) -> bool {
    !matches!(
        role,
        Role::Button
            | Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::Image
            | Role::DisclosureTriangle
            | Role::Slider
            | Role::ProgressIndicator
            | Role::Splitter
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::Tab
            | Role::ListBoxOption
            | Role::ComboBox
    ) && !is_text_role(role)
}

fn folds_text(role: Role) -> bool {
    matches!(
        role,
        Role::Link | Role::Heading | Role::Label | Role::MenuItem | Role::Tooltip
    )
}

fn named_by_content(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::DisclosureTriangle
            | Role::Link
            | Role::Heading
            | Role::Label
            | Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::Tab
            | Role::ListBoxOption
            | Role::MenuItem
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
            | Role::Tooltip
            | Role::Legend
    )
}

fn is_text_role(role: Role) -> bool {
    matches!(
        role,
        Role::TextInput
            | Role::MultilineTextInput
            | Role::SearchInput
            | Role::EmailInput
            | Role::NumberInput
            | Role::PasswordInput
            | Role::PhoneNumberInput
            | Role::UrlInput
    )
}

fn toggles(role: Role) -> bool {
    matches!(
        role,
        Role::CheckBox
            | Role::RadioButton
            | Role::Switch
            | Role::MenuItemCheckBox
            | Role::MenuItemRadio
    )
}

fn ak_rect(r: Rect) -> ak::Rect {
    ak::Rect::new(
        r.x as f64,
        r.y as f64,
        (r.x + r.width) as f64,
        (r.y + r.height) as f64,
    )
}

fn char_lengths(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for pair in field::boundaries(text).windows(2) {
        let mut start = pair[0];
        while start < pair[1] {
            let mut end = start;
            for (i, c) in text[start..pair[1]].char_indices() {
                if i + c.len_utf8() > u8::MAX as usize {
                    break;
                }
                end = start + i + c.len_utf8();
            }
            out.push((end - start) as u8);
            start = end;
        }
    }
    out
}

fn char_index(lengths: &[u8], offset: usize) -> usize {
    let mut at = 0;
    for (i, len) in lengths.iter().enumerate() {
        if at + *len as usize > offset {
            return i;
        }
        at += *len as usize;
    }
    lengths.len()
}

fn char_offset(lengths: &[u8], index: usize) -> Option<usize> {
    (index <= lengths.len()).then(|| lengths[..index].iter().map(|l| *l as usize).sum())
}

struct Built {
    nodes: Vec<(ak::NodeId, ak::Node)>,
    emitted: HashMap<NodeId, usize>,
    warnings: Vec<String>,
}

struct Builder<'a, M: TextMeasure> {
    view: &'a View<M>,
    ids: HashMap<&'a str, NodeId>,
    labels: HashMap<&'a str, Vec<NodeId>>,

    nodes: Vec<(ak::NodeId, ak::Node)>,
    emitted: HashMap<NodeId, usize>,
    warnings: Vec<String>,
}

impl<'a, M: TextMeasure> Builder<'a, M> {
    fn new(view: &'a View<M>) -> Self {
        let doc = &view.doc;
        let mut ids = HashMap::new();
        let mut labels: HashMap<&str, Vec<NodeId>> = HashMap::new();
        for n in doc.descendants(doc.root()) {
            let Some(el) = doc.element(n) else {
                continue;
            };
            if let Some(id) = el.id.as_deref() {
                ids.entry(id).or_insert(n);
            }
            if el.tag == "label"
                && let Some(target) = attr(el, "for")
            {
                labels.entry(target).or_default().push(n);
            }
        }
        Builder {
            view,
            ids,
            labels,

            nodes: Vec::new(),
            emitted: HashMap::new(),
            warnings: Vec::new(),
        }
    }

    fn el(&self, n: NodeId) -> Option<&'a Element> {
        self.view.doc.element(n)
    }

    fn rendered(&self, n: NodeId) -> bool {
        self.view.reachable(n)
    }

    fn visible(&self, n: NodeId) -> bool {
        let frame = self.view.frame.as_ref();
        let styled = if self.view.doc.text(n).is_some() {
            self.view.doc.parent(n)
        } else {
            Some(n)
        };
        styled
            .and_then(|s| frame?.styles.style(s))
            .is_some_and(|s| s.visible)
    }

    fn aria_hidden(&self, el: &Element) -> bool {
        flag(el, "aria-hidden") == Some(true) || (el.tag == "input" && input_type(el) == "hidden")
    }

    fn shown(&self, n: NodeId) -> bool {
        self.rendered(n) && self.visible(n)
    }

    fn role(&self, n: NodeId, el: &Element) -> Option<Role> {
        if field::is_text_field(el) && is_secret(el) {
            return Some(Role::PasswordInput);
        }
        if let Some(roles) = el.get_attr("role") {
            for token in roles.split_ascii_whitespace() {
                match aria_role(&token.to_ascii_lowercase()) {
                    Some(Some(r)) => return Some(r),
                    Some(None) if !self.view.focusable(n) => return None,
                    _ => {}
                }
            }
        }
        self.tag_role(n, el).or_else(|| {
            let doc = &self.view.doc;
            doc.parent(n)
                .and_then(|p| doc.virtual_window(p))
                .map(|_| Role::ListItem)
        })
    }

    fn tag_role(&self, n: NodeId, el: &Element) -> Option<Role> {
        let doc = &self.view.doc;
        Some(match el.tag.as_str() {
            "button" => Role::Button,
            "a" if el.get_attr("href").is_some() => Role::Link,
            "input" => match input_type(el).as_str() {
                "checkbox" => Role::CheckBox,
                "radio" => Role::RadioButton,
                "submit" | "button" | "reset" | "image" => Role::Button,
                "range" => Role::Slider,
                "search" => Role::SearchInput,
                "email" => Role::EmailInput,
                "url" => Role::UrlInput,
                "tel" => Role::PhoneNumberInput,
                "number" => Role::NumberInput,
                "date" => Role::DateInput,
                "time" => Role::TimeInput,
                "datetime-local" => Role::DateTimeInput,
                "month" => Role::MonthInput,
                "week" => Role::WeekInput,
                "file" | "color" => Role::Button,
                _ => Role::TextInput,
            },
            "textarea" => Role::MultilineTextInput,
            "select" => Role::ComboBox,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Role::Heading,
            "ul" | "ol" | "menu" => Role::List,
            "li" => Role::ListItem,
            "label" => Role::Label,
            "nav" => Role::Navigation,
            "main" => Role::Main,
            "aside" => Role::Complementary,
            "article" => Role::Article,
            "form" => Role::Form,
            "search" => Role::Search,
            "p" => Role::Paragraph,
            "dialog" => Role::Dialog,
            "fieldset" => Role::Group,
            "legend" => Role::Legend,
            "blockquote" => Role::Blockquote,
            "figure" => Role::Figure,
            "hr" => Role::Splitter,
            "svg"
                if attr(el, "aria-label").is_some() || el.get_attr("aria-labelledby").is_some() =>
            {
                Role::Image
            }
            "summary" if self.view.disclosure(n) => Role::DisclosureTriangle,
            "img" => match el.get_attr("alt") {
                Some(alt) if alt.trim().is_empty() => return None,
                _ => Role::Image,
            },
            "section" => Role::Region,
            "header" | "footer" => {
                let scoped = doc.ancestors(n).any(|a| {
                    self.el(a).is_some_and(|e| {
                        matches!(
                            e.tag.as_str(),
                            "article" | "aside" | "main" | "nav" | "section"
                        )
                    })
                });
                if scoped {
                    return None;
                }
                if el.tag == "header" {
                    Role::Banner
                } else {
                    Role::ContentInfo
                }
            }
            _ => return None,
        })
    }

    fn text_of(&self, t: NodeId) -> Option<&'a str> {
        self.view.doc.text(t)
    }

    fn content(
        &self,
        n: NodeId,
        skip: Option<NodeId>,
        no_controls: bool,
        depth: usize,
        out: &mut String,
    ) {
        if depth > MAX_NAME_DEPTH || out.len() > MAX_NAME_BYTES {
            return;
        }
        for &c in self.view.doc.children(n) {
            if Some(c) == skip {
                continue;
            }
            if let Some(t) = self.text_of(c) {
                if self.shown(c) {
                    out.push_str(t);
                }
                continue;
            }
            let Some(el) = self.el(c) else {
                continue;
            };
            if self.aria_hidden(el) || !self.rendered(c) {
                continue;
            }
            if no_controls && Self::labelable(el) {
                continue;
            }
            if let Some(label) = attr(el, "aria-label") {
                out.push(' ');
                out.push_str(label);
                out.push(' ');
            } else if field::is_text_field(el) {
                if let Some(v) = public_value(el) {
                    out.push(' ');
                    out.push_str(v);
                    out.push(' ');
                }
            } else if el.tag == "img" {
                out.push(' ');
                out.push_str(el.get_attr("alt").unwrap_or(""));
                out.push(' ');
            } else if self.inline(c) {
                self.content(c, skip, no_controls, depth + 1, out);
            } else {
                out.push(' ');
                self.content(c, skip, no_controls, depth + 1, out);
                out.push(' ');
            }
        }
    }

    fn inline(&self, n: NodeId) -> bool {
        let Some(frame) = self.view.frame.as_ref() else {
            return true;
        };
        let display = |n: NodeId| frame.styles.style(n).map(|s| s.display);
        let item = self.view.doc.parent(n).and_then(display).is_some_and(|d| {
            matches!(
                d,
                BoxDisplay::Flex
                    | BoxDisplay::Grid
                    | BoxDisplay::InlineFlex
                    | BoxDisplay::InlineGrid
            )
        });
        !item && display(n).is_none_or(|d| matches!(d, BoxDisplay::Inline | BoxDisplay::Contents))
    }

    fn alternative(&self, n: NodeId) -> String {
        let Some(el) = self.el(n) else {
            return String::new();
        };
        if let Some(label) = attr(el, "aria-label") {
            return collapse(label);
        }
        if field::is_text_field(el) || el.tag == "textarea" {
            return public_value(el).map(collapse).unwrap_or_default();
        }
        if el.tag == "img" {
            return collapse(el.get_attr("alt").unwrap_or(""));
        }
        let mut out = String::new();
        self.content(n, None, false, 0, &mut out);
        collapse(&out)
    }

    fn referenced(&self, el: &Element, name: &str) -> Option<String> {
        let ids = el.get_attr(name)?;
        let parts: Vec<String> = ids
            .split_ascii_whitespace()
            .filter_map(|id| self.ids.get(id).copied())
            .map(|r| self.alternative(r))
            .filter(|s| !s.is_empty())
            .collect();
        let joined = collapse(&parts.join(" "));
        (!joined.is_empty()).then_some(joined)
    }

    fn labelable(el: &Element) -> bool {
        matches!(
            el.tag.as_str(),
            "input" | "textarea" | "select" | "button" | "meter" | "progress" | "output"
        )
    }

    fn name(&self, n: NodeId, el: &Element, role: Role) -> String {
        if let Some(s) = self.referenced(el, "aria-labelledby") {
            return s;
        }
        if let Some(label) = attr(el, "aria-label") {
            return collapse(label);
        }
        if Self::labelable(el) {
            let mut labels: Vec<NodeId> = el
                .id
                .as_deref()
                .and_then(|id| self.labels.get(id))
                .cloned()
                .unwrap_or_default();
            if let Some(outer) = self
                .view
                .doc
                .ancestors(n)
                .find(|a| self.el(*a).is_some_and(|e| e.tag == "label"))
                && !labels.contains(&outer)
            {
                labels.push(outer);
            }
            let mut out = String::new();
            for l in labels {
                out.push(' ');
                self.content(l, Some(n), false, 0, &mut out);
            }
            let s = collapse(&out);
            if !s.is_empty() {
                return s;
            }
        }
        if el.tag == "input" {
            match input_type(el).as_str() {
                "submit" | "reset" | "button" => {
                    let fallback = match input_type(el).as_str() {
                        "submit" => "Submit",
                        "reset" => "Reset",
                        _ => "",
                    };
                    return collapse(el.get_attr("value").unwrap_or(fallback));
                }
                "image" => return collapse(el.get_attr("alt").unwrap_or("")),
                _ => {}
            }
        }
        if el.tag == "img" {
            return collapse(el.get_attr("alt").unwrap_or(""));
        }
        if named_by_content(role) {
            let mut out = String::new();
            self.content(n, None, role == Role::Label, 0, &mut out);
            let s = collapse(&out);
            if !s.is_empty() {
                return s;
            }
        }
        if let Some(title) = attr(el, "title") {
            return collapse(title);
        }
        if is_text_role(role)
            && let Some(p) = attr(el, "placeholder")
        {
            return collapse(p);
        }
        String::new()
    }

    fn bounds(&self, owner: NodeId, rect: Rect) -> ak::Rect {
        ak_rect(
            self.view
                .project_bounds(owner, rect, Default::default(), None),
        )
    }

    fn push(&mut self, parent: Option<usize>, n: Option<NodeId>, id: u64, node: ak::Node) -> usize {
        let at = self.nodes.len();
        if let Some(p) = parent {
            self.nodes[p].1.push_child(ak::NodeId(id));
        }
        self.nodes.push((ak::NodeId(id), node));
        if let Some(n) = n {
            self.emitted.insert(n, at);
        }
        at
    }

    fn describe(el: &Element) -> String {
        match el.id.as_deref() {
            Some(id) => format!("<{} id={id:?}>", el.tag),
            None => format!("<{}> without an id", el.tag),
        }
    }

    fn element_node(&self, n: NodeId, el: &Element, role: Role) -> ak::Node {
        let view = self.view;
        let mut node = ak::Node::new(role);
        if view.eligible(n)
            && view
                .doc
                .overlay()
                .is_none_or(|o| crate::overlay::within(&view.doc, n, o.root.id()))
        {
            node.add_action(ak::Action::ShowContextMenu);
        }
        if let Some(parent) = view.doc.parent(n)
            && let Some(window) = view.doc.virtual_window(parent)
            && let Some(slot) = view.doc.children(parent).iter().position(|&id| id == n)
        {
            node.set_size_of_set(window.count);
            node.set_position_in_set(window.range.start + slot + 1);
            node.add_action(ak::Action::ScrollIntoView);
        }
        if let Some((owner, b)) = view.placed_box(n) {
            node.set_bounds(self.bounds(owner, b));
        }
        let name = self.name(n, el, role);
        if !name.is_empty() {
            if role == Role::Label {
                node.set_value(name.as_str());
            } else {
                node.set_label(name.as_str());
            }
        }
        let description = self
            .referenced(el, "aria-describedby")
            .or_else(|| attr(el, "title").map(collapse).filter(|t| *t != name));
        if let Some(d) = description {
            node.set_description(d);
        }
        if let Some(shortcut) = attr(el, "aria-keyshortcuts")
            .map(collapse)
            .filter(|s| !s.is_empty())
        {
            node.set_keyboard_shortcut(shortcut);
        }
        if view.inert(Some(n)) || flag(el, "aria-disabled") == Some(true) {
            node.set_disabled();
        }
        let text = field::is_text_field(el) || is_text_role(role);
        let read_only =
            el.get_attr("readonly").is_some() || flag(el, "aria-readonly") == Some(true);
        if role == Role::Slider
            && let Some(range) = crate::control::Range::from_element(el)
        {
            node.set_orientation(ak::Orientation::Horizontal);
            node.set_min_numeric_value(range.min);
            node.set_max_numeric_value(range.max);
            node.set_numeric_value(range.value);
            if let Some(step) = range.step {
                node.set_numeric_value_step(step);
            }
            if range.max > range.min && view.range_at(n).is_some() {
                node.set_numeric_value_jump(range.jump());
                node.add_action(ak::Action::SetValue);
                if range.value < range.max {
                    node.add_action(ak::Action::Increment);
                }
                if range.value > range.min {
                    node.add_action(ak::Action::Decrement);
                }
            }
        }
        if (text || role == Role::Slider) && read_only {
            node.set_read_only();
        }
        if el.get_attr("required").is_some() || flag(el, "aria-required") == Some(true) {
            node.set_required();
        }
        if toggles(role) {
            let checked = match attr(el, "aria-checked")
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("true") => ak::Toggled::True,
                Some("mixed") => ak::Toggled::Mixed,
                Some("false") => ak::Toggled::False,
                _ if view.doc.is_indeterminate(n) => ak::Toggled::Mixed,
                _ if view.doc.state(n).contains(crate::dom::State::CHECKED)
                    || el.get_attr("checked").is_some() =>
                {
                    ak::Toggled::True
                }
                _ => ak::Toggled::False,
            };
            node.set_toggled(checked);
        }
        let current = match attr(el, "aria-current")
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("page") => Some(ak::AriaCurrent::Page),
            Some("step") => Some(ak::AriaCurrent::Step),
            Some("location") => Some(ak::AriaCurrent::Location),
            Some("date") => Some(ak::AriaCurrent::Date),
            Some("time") => Some(ak::AriaCurrent::Time),
            Some("false") | None => None,
            Some(_) => Some(ak::AriaCurrent::True),
        };
        if let Some(c) = current {
            node.set_aria_current(c);
        }
        if view.doc.modal().is_some_and(|m| m.root.id() == n) {
            node.set_modal();
        }
        match attr(el, "aria-invalid")
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("grammar") => node.set_invalid(ak::Invalid::Grammar),
            Some("spelling") => node.set_invalid(ak::Invalid::Spelling),
            Some("false") | None => {}
            Some(_) => node.set_invalid(ak::Invalid::True),
        }
        if role == Role::ComboBox {
            if let Some(value) = attr(el, "aria-valuetext") {
                node.set_value(value);
            }
            if attr(el, "aria-haspopup") == Some("listbox") {
                node.set_has_popup(ak::HasPopup::Listbox);
            }
        }
        if let Some(e) = flag(el, "aria-expanded") {
            node.set_expanded(e);
        } else if role == Role::DisclosureTriangle {
            let open = view
                .doc
                .parent(n)
                .and_then(|p| view.doc.element(p))
                .is_some_and(|d| d.get_attr("open").is_some());
            node.set_expanded(open);
        }
        if let Some(s) = flag(el, "aria-selected") {
            node.set_selected(s);
        }
        if flag(el, "aria-modal") == Some(true) {
            node.set_modal();
        }
        if role == Role::Heading {
            let level = match el.tag.as_bytes() {
                [b'h', d @ b'1'..=b'6'] => (d - b'0') as usize,
                _ => attr(el, "aria-level")
                    .and_then(html_integer)
                    .filter(|l| (1..=9).contains(l))
                    .map_or(2, |l| l as usize),
            };
            node.set_level(level);
        }
        if role == Role::Link
            && let Some(href) = el.get_attr("href")
        {
            node.set_url(href);
        }
        if text && let Some(p) = attr(el, "placeholder") {
            node.set_placeholder(collapse(p));
        }
        match attr(el, "aria-orientation")
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("vertical") => node.set_orientation(ak::Orientation::Vertical),
            Some("horizontal") => node.set_orientation(ak::Orientation::Horizontal),
            _ => {}
        }
        let live = match attr(el, "aria-live")
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("assertive") => Some(ak::Live::Assertive),
            Some("polite") => Some(ak::Live::Polite),
            Some("off") => None,
            _ => match role {
                Role::Alert => Some(ak::Live::Assertive),
                Role::Status | Role::Log => Some(ak::Live::Polite),
                _ => None,
            },
        };
        if let Some(l) = live {
            node.set_live(l);
        }
        if view.focusable(n) {
            node.add_action(ak::Action::Focus);
        }
        if !view.inert(Some(n))
            && (view.activates(n, &crate::platform::Key::Enter)
                || view.activates(n, &crate::platform::Key::Space))
        {
            node.add_action(ak::Action::Click);
        }
        if field::is_text_field(el) && !view.inert(Some(n)) {
            node.add_action(ak::Action::SetTextSelection);
            if !read_only {
                node.add_action(ak::Action::SetValue);
            }
        }
        node
    }

    fn field_run(&mut self, at: usize, n: NodeId, el: &Element, handle: NodeRef) {
        let view = self.view;
        let secret = is_secret(el);
        let value = field::value_of(el);
        let shown = field::display_text(value, secret, el.tag == "textarea");
        let lengths = char_lengths(&shown);
        let run_id = handle.generation() | RUN_BIT;
        let mut run = ak::Node::new(Role::TextRun);
        if let Some(b) = view.frame.as_ref().and_then(|f| f.layout.get(n)) {
            let clipped = self.bounds(n, b.border_box);
            let content = self.bounds(n, b.content_box());
            let inner = ak::Rect::new(
                content.x0.max(clipped.x0),
                content.y0.max(clipped.y0),
                content.x1.min(clipped.x1).max(content.x0.max(clipped.x0)),
                content.y1.min(clipped.y1).max(content.y0.max(clipped.y0)),
            );
            run.set_bounds(inner);
        } else if let Some((owner, b)) = view.placed_box(n) {
            run.set_bounds(self.bounds(owner, b));
        }
        if let Some(f) = view.fields.get(&handle) {
            let at_char = |b: usize| {
                char_index(
                    &lengths,
                    field::to_display(value, secret, b.min(value.len())),
                )
            };
            let selection = ak::TextSelection {
                anchor: ak::TextPosition {
                    node: ak::NodeId(run_id),
                    character_index: at_char(f.anchor),
                },
                focus: ak::TextPosition {
                    node: ak::NodeId(run_id),
                    character_index: at_char(f.caret),
                },
            };
            self.nodes[at].1.set_text_selection(selection);
        }
        run.set_value(shown);
        run.set_character_lengths(lengths);
        self.push(Some(at), None, run_id, run);
    }

    fn build(mut self, title: &str, scale: f32) -> Built {
        let view = self.view;
        let doc = &view.doc;
        let mut root = ak::Node::new(Role::Window);
        if !title.is_empty() {
            root.set_label(title);
        }
        root.set_bounds(ak::Rect::new(
            0.0,
            0.0,
            view.viewport.0 as f64,
            view.viewport.1 as f64,
        ));
        if (scale - 1.0).abs() > f32::EPSILON {
            root.set_transform(ak::Affine::scale(scale as f64));
        }
        let root_at = self.push(None, Some(doc.root()), 0, root);
        let mut stack: Vec<(NodeId, usize, bool)> = doc
            .children(doc.root())
            .iter()
            .rev()
            .map(|c| (*c, root_at, false))
            .collect();
        if let Some(m) = doc.modal() {
            stack = vec![(m.root.id(), root_at, false)];
        }
        while let Some((n, parent, fold)) = stack.pop() {
            let Some(handle) = doc.handle(n) else {
                continue;
            };
            if let Some(t) = doc.text(n) {
                if fold || !self.shown(n) {
                    continue;
                }
                let text = collapse(t);
                if text.is_empty() {
                    continue;
                }
                let mut label = ak::Node::new(Role::Label);
                if let Some((owner, b)) = view.placed_box(n) {
                    label.set_bounds(self.bounds(owner, b));
                }
                label.set_value(text);
                self.push(Some(parent), Some(n), handle.generation(), label);
                continue;
            }
            let Some(el) = self.el(n) else {
                continue;
            };
            if self
                .view
                .frame
                .as_ref()
                .is_some_and(|f| f.layout.overlay == Some((n, None)))
                || self.aria_hidden(el)
            {
                continue;
            }
            let focusable = view.focusable(n) && self.rendered(n);
            let role = if self.shown(n) {
                self.role(n, el)
            } else {
                None
            };
            let role = match role {
                Some(Role::Label | Role::Region) if !focusable => {
                    let r = role.expect("matched");
                    let named = !self.name(n, el, r).is_empty();
                    named.then_some(r)
                }
                other => other,
            };
            let role = match (role, focusable) {
                (Some(r), _) => Some(r),
                (None, true) => Some(Role::GenericContainer),
                (None, false) => None,
            };
            let Some(role) = role else {
                for c in doc.children(n).iter().rev() {
                    stack.push((*c, parent, fold));
                }
                continue;
            };
            let node = self.element_node(n, el, role);
            if focusable {
                let name_missing = node.label().or(node.value()).is_none_or(str::is_empty);
                if role == Role::GenericContainer {
                    self.warnings.push(format!(
                        "focusable {} has no accessible role",
                        Self::describe(el)
                    ));
                } else if name_missing {
                    self.warnings.push(format!(
                        "focusable {} has no accessible name",
                        Self::describe(el)
                    ));
                }
            }
            let at = self.push(Some(parent), Some(n), handle.generation(), node);
            if field::is_text_field(el) {
                self.field_run(at, n, el, handle);
                continue;
            }
            if !presents_children(role) {
                continue;
            }
            let fold = fold || folds_text(role);
            for c in doc.children(n).iter().rev() {
                stack.push((*c, at, fold));
            }
        }
        if let Some(overlay) = doc.overlay()
            && let Some(trigger) = overlay.trigger.and_then(|h| doc.resolve(h))
            && let Some(&from) = self.emitted.get(&trigger)
            && let Some(&to) = self.emitted.get(&overlay.root.id())
            && let Some(id) = doc
                .element(overlay.root.id())
                .and_then(|el| el.id.as_deref())
            && doc
                .element(trigger)
                .and_then(|el| attr(el, "aria-controls"))
                == Some(id)
        {
            let target = self.nodes[to].0;
            self.nodes[from].1.push_controlled(target);
        }
        Built {
            nodes: self.nodes,
            emitted: self.emitted,
            warnings: self.warnings,
        }
    }
}

impl<M: TextMeasure> View<M> {
    fn access_stamp(&self, title: &str) -> Stamp {
        (self.frame_serial, self.doc.revision(), title.to_string())
    }

    pub fn accessibility(&mut self, title: &str, full: bool) -> ak::TreeUpdate {
        if (self.frame.is_none()
            || self.frame_revision != self.doc.revision()
            || self
                .last_frame_key
                .as_ref()
                .is_none_or(|key| key.doc_id != self.doc.doc_id()))
            && let Err(e) = self.update()
        {
            eprintln!("lattice: layout failed: {}", e.0);
        }
        let stamp = self.access_stamp(title);
        let unchanged = self.access.stamp.as_ref() == Some(&stamp);
        if unchanged && !full {
            return ak::TreeUpdate {
                nodes: Vec::new(),
                tree: None,
                tree_id: ak::TreeId::ROOT,
                focus: ak::NodeId(self.access.focus),
            };
        }
        let Built {
            nodes,
            emitted,
            warnings,
        } = Builder::new(self).build(title, self.scale);
        let focus = self
            .focused()
            .filter(|f| emitted.contains_key(f))
            .and_then(|f| self.doc.handle(f))
            .map_or(0, NodeRef::generation);
        let mut targets = HashMap::new();
        for n in emitted.keys() {
            if let Some(h) = self.doc.handle(*n) {
                targets.insert(h.generation(), h);
            }
        }
        let next: HashMap<ak::NodeId, ak::Node> = nodes.iter().cloned().collect();
        let changed: Vec<(ak::NodeId, ak::Node)> = if full {
            nodes
        } else {
            nodes
                .into_iter()
                .filter(|(id, node)| self.access.nodes.get(id) != Some(node))
                .collect()
        };
        self.access.nodes = next;
        self.access.targets = targets;
        self.access.stamp = Some(stamp);
        self.access.focus = focus;
        self.access.warnings = warnings;
        ak::TreeUpdate {
            nodes: changed,
            tree: full.then(|| ak::TreeInfo {
                root: ak::NodeId(0),
                toolkit_name: Some("Lattice".into()),
                toolkit_version: Some(env!("CARGO_PKG_VERSION").into()),
            }),
            tree_id: ak::TreeId::ROOT,
            focus: ak::NodeId(focus),
        }
    }

    pub fn accessibility_warnings(&self) -> &[String] {
        &self.access.warnings
    }

    fn access_target(&self, id: u64) -> Option<NodeId> {
        let handle = self.access.targets.get(&id)?;
        let node = self.doc.resolve(*handle)?;
        let styled = if self.doc.text(node).is_some() {
            self.doc.parent(node)?
        } else {
            node
        };
        let visible = self
            .frame
            .as_ref()
            .and_then(|f| f.styles.style(styled))
            .is_some_and(|s| s.visible);
        (self.reachable(node) && visible).then_some(node)
    }

    pub(super) fn access_action(&mut self, req: &AccessRequest, actions: &mut Vec<Action>) -> bool {
        let Some(node) = self.access_target(req.target) else {
            return false;
        };
        if self
            .doc
            .overlay()
            .is_some_and(|o| !crate::overlay::within(&self.doc, node, o.root.id()))
            || self.inert(Some(node))
        {
            return false;
        }
        match &req.action {
            AccessAction::ShowContextMenu => {
                self.eligible(node)
                    && self.context_request(
                        node,
                        super::ContextSource::Accessibility,
                        None,
                        actions,
                    )
            }
            AccessAction::Click => {
                if self
                    .doc
                    .element(node)
                    .is_some_and(|el| crate::control::input(el, "range"))
                {
                    return false;
                }
                let target = self
                    .chain(Some(node))
                    .into_iter()
                    .find(|n| self.focusable(*n));
                self.gestures.keyboard = true;
                if self.focus(target, true) {
                    actions.push(Action::FocusChanged(self.focused()));
                }
                if let Some(trigger) = target
                    && self
                        .doc
                        .element(trigger)
                        .and_then(|el| attr(el, "aria-haspopup"))
                        == Some("listbox")
                {
                    self.bring_into_view(trigger);
                }
                actions.push(Action::Click(node));
                true
            }
            AccessAction::Focus => {
                if !self.focusable(node) {
                    return false;
                }
                self.gestures.keyboard = true;
                if self.focus(Some(node), true) {
                    actions.push(Action::FocusChanged(self.focused()));
                }
                self.bring_into_view(node);
                true
            }
            AccessAction::ScrollIntoView => self.bring_into_view(node),
            AccessAction::Increment
            | AccessAction::Decrement
            | AccessAction::SetNumericValue(_) => {
                let Some(r) = self.range_at(node) else {
                    return false;
                };
                let value = match req.action {
                    AccessAction::Increment => r.value + r.increment(),
                    AccessAction::Decrement => r.value - r.increment(),
                    AccessAction::SetNumericValue(v) => v,
                    _ => unreachable!(),
                };
                self.range_change(node, r, value, actions)
            }
            AccessAction::SetValue(value) => {
                if value.len() > MAX_ACCESS_VALUE {
                    return false;
                }
                let Some(rules) = self.field_rules(node) else {
                    return false;
                };
                let Some(f) = self.field_at(node) else {
                    return false;
                };
                let kept = (f.anchor, f.caret);
                let end = f.value().len();
                f.select(0, end);
                match f.apply(&Edit::Insert(value.clone()), rules) {
                    Some(value) => {
                        actions.push(Action::Input {
                            target: node,
                            value,
                        });
                        true
                    }
                    None => {
                        f.select(kept.0, kept.1);
                        false
                    }
                }
            }
            AccessAction::SetSelection { anchor, focus } => {
                let Some(handle) = self.doc.handle(node) else {
                    return false;
                };
                let run = handle.generation() | RUN_BIT;
                if anchor.0 != run || focus.0 != run {
                    return false;
                }
                let Some(el) = self.doc.element(node).filter(|el| field::is_text_field(el)) else {
                    return false;
                };
                let secret = is_secret(el);
                let value = field::value_of(el);
                let lengths =
                    char_lengths(&field::display_text(value, secret, el.tag == "textarea"));
                let (Some(a), Some(c)) = (
                    char_offset(&lengths, anchor.1),
                    char_offset(&lengths, focus.1),
                ) else {
                    return false;
                };
                let a = field::from_display(value, secret, a);
                let c = field::from_display(value, secret, c);
                let Some(f) = self.field_at(node) else {
                    return false;
                };
                f.select(a, c);
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn character_lengths_split_long_clusters_and_map_back() {
        let long: String = std::iter::once('e')
            .chain(std::iter::repeat_n('\u{301}', 200))
            .collect();
        let text = format!("a{long}b");
        let lengths = char_lengths(&text);
        assert_eq!(
            lengths.iter().map(|l| *l as usize).sum::<usize>(),
            text.len()
        );
        assert!(lengths.len() > 3);
        assert_eq!(char_index(&lengths, 0), 0);
        assert_eq!(char_index(&lengths, 1), 1);
        assert_eq!(char_index(&lengths, text.len()), lengths.len());
        assert_eq!(char_offset(&lengths, lengths.len()), Some(text.len()));
        assert_eq!(char_offset(&lengths, lengths.len() + 1), None);
    }
}
