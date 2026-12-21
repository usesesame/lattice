use crate::dom::Element;
use crate::platform::ime::Preedit;
use crate::secret::Secret;
use icu_segmenter::GraphemeClusterSegmenter;

pub(crate) mod area;
mod history;

pub const BULLET: char = '\u{2022}';

pub fn is_text_field(el: &Element) -> bool {
    el.tag == "textarea"
        || el.tag == "input"
            && el.get_attr("type").is_none_or(|t| {
                !matches!(
                    t.trim().to_ascii_lowercase().as_str(),
                    "checkbox"
                        | "radio"
                        | "button"
                        | "submit"
                        | "reset"
                        | "image"
                        | "file"
                        | "color"
                        | "range"
                        | "hidden"
                        | "date"
                        | "time"
                        | "datetime-local"
                        | "month"
                        | "week"
                )
            })
}

pub fn is_masked(el: &Element) -> bool {
    el.get_attr("type")
        .is_some_and(|t| t.trim().eq_ignore_ascii_case("password"))
}

pub fn value_of(el: &Element) -> &str {
    match &el.secret {
        Some(s) => s.expose(),
        None => el.get_attr("value").unwrap_or(""),
    }
}

pub fn boundaries(text: &str) -> Vec<usize> {
    let mut out: Vec<usize> = GraphemeClusterSegmenter::new().segment_str(text).collect();
    if out.first() != Some(&0) {
        out.insert(0, 0);
    }
    if out.last() != Some(&text.len()) {
        out.push(text.len());
    }
    out
}

fn floor(bounds: &[usize], at: usize) -> usize {
    match bounds.binary_search(&at) {
        Ok(i) => bounds[i],
        Err(0) => 0,
        Err(i) => bounds[i - 1],
    }
}

fn ceil(bounds: &[usize], at: usize) -> usize {
    match bounds.binary_search(&at) {
        Ok(i) => bounds[i],
        Err(i) => bounds.get(i).or(bounds.last()).copied().unwrap_or(0),
    }
}

fn index_of(bounds: &[usize], at: usize) -> usize {
    match bounds.binary_search(&at) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    }
}

pub fn display(value: &str, masked: bool) -> String {
    display_text(value, masked, false)
}

pub(crate) fn display_text(value: &str, masked: bool, multiline: bool) -> String {
    if masked {
        let n = boundaries(value).len().saturating_sub(1);
        std::iter::repeat_n(BULLET, n).collect()
    } else {
        shown(value, multiline)
    }
}

pub fn floor_char(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

pub fn composed(value: &str, from: usize, to: usize, preedit: &str) -> String {
    let to = floor_char(value, to);
    let from = floor_char(value, from.min(to));
    let mut out = shown(&value[..from], false);
    out.push_str(&shown(preedit, false));
    out.push_str(&shown(&value[to..], false));
    out
}

pub fn to_display(value: &str, masked: bool, at: usize) -> usize {
    if masked {
        index_of(&boundaries(value), at) * BULLET.len_utf8()
    } else {
        floor(&boundaries(value), at)
    }
}

pub fn from_display(value: &str, masked: bool, at: usize) -> usize {
    let bounds = boundaries(value);
    if masked {
        let i = (at / BULLET.len_utf8()).min(bounds.len().saturating_sub(1));
        bounds[i]
    } else {
        floor(&bounds, at)
    }
}

pub fn stops(value: &str, masked: bool) -> (Vec<usize>, Vec<usize>) {
    let bounds = boundaries(value);
    let shown = if masked {
        (0..bounds.len()).map(|i| i * BULLET.len_utf8()).collect()
    } else {
        bounds.clone()
    };
    (bounds, shown)
}

fn shown(value: &str, multiline: bool) -> String {
    value
        .chars()
        .map(|c| match c {
            '\n' if multiline => c,
            '\u{2028}' | '\u{2029}' => '\u{2007}',
            c if c.is_control() && c.len_utf8() == 1 => ' ',
            c if c.is_control() => '\u{a0}',
            c => c,
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Start,
    End,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Edit {
    Move {
        to: Motion,
        extend: bool,
    },
    SelectAll,
    Insert(Secret),
    Backspace {
        word: bool,
    },
    Delete {
        word: bool,
    },
    Compose {
        before: usize,
        after: usize,
        text: Secret,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    pub multiline: bool,
    pub masked: bool,
    pub read_only: bool,
    pub max_units: Option<usize>,
}

#[derive(Clone, Default, PartialEq)]
pub struct Field {
    value: Secret,
    pub anchor: usize,
    pub caret: usize,
    pub scroll: f32,
    pending: Option<(Secret, usize, usize)>,
    paste_selection: Option<(usize, usize)>,
    history: Option<Box<history::History>>,
    pub(crate) preferred_x: Option<f32>,
    pub(crate) upstream: bool,
    pub(crate) area: Option<Box<area::Area>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    pub anchor: usize,
    pub caret: usize,
    pub focused: bool,
    pub scroll: f32,
    pub preedit: Option<Preedit>,
    pub caret_dim: f32,
}

fn kept(c: char) -> bool {
    !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}')
}

pub fn clean(text: &str) -> String {
    text.chars().filter(|c| kept(*c)).collect()
}

pub fn clean_secret(text: &str) -> Secret {
    clean_input(text, false)
}

fn clean_input(text: &str, multiline: bool) -> Secret {
    let mut out = Secret::with_capacity(text.len());
    for c in text.chars().filter(|c| kept(*c) || multiline && *c == '\n') {
        out.push(c);
    }
    out
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

fn fit(mut text: Secret, max: Option<usize>, used: usize) -> Secret {
    let Some(max) = max else {
        return text;
    };
    let room = max.saturating_sub(used);
    if units(text.expose()) > room {
        let mut cut = 0;
        let mut taken = 0;
        for pair in boundaries(text.expose()).windows(2) {
            taken += units(&text.expose()[pair[0]..pair[1]]);
            if taken > room {
                break;
            }
            cut = pair[1];
        }
        text.truncate(cut);
    }
    text
}

fn wordy(text: &str) -> bool {
    text.chars().any(|c| c.is_alphanumeric() || c == '_')
}

impl std::fmt::Debug for Edit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Edit::Move { to, extend } => f
                .debug_struct("Move")
                .field("to", to)
                .field("extend", extend)
                .finish(),
            Edit::SelectAll => f.write_str("SelectAll"),
            Edit::Insert(_) => f.write_str("Insert(..)"),
            Edit::Backspace { word } => f.debug_struct("Backspace").field("word", word).finish(),
            Edit::Delete { word } => f.debug_struct("Delete").field("word", word).finish(),
            Edit::Compose { before, after, .. } => f
                .debug_struct("Compose")
                .field("before", before)
                .field("after", after)
                .finish_non_exhaustive(),
        }
    }
}

impl std::fmt::Debug for Field {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Field")
            .field("anchor", &self.anchor)
            .field("caret", &self.caret)
            .field("scroll", &self.scroll)
            .field("pending", &self.pending.is_some())
            .finish()
    }
}

impl Field {
    pub fn new(value: &str) -> Field {
        let end = value.len();
        Field {
            value: Secret::from(value),
            anchor: end,
            caret: end,
            scroll: 0.0,
            ..Default::default()
        }
    }

    pub fn value(&self) -> &str {
        self.value.expose()
    }

    pub fn pending(&self) -> Option<(&Secret, usize, usize)> {
        self.pending.as_ref().map(|(v, a, c)| (v, *a, *c))
    }

    pub fn selection(&self) -> (usize, usize) {
        (self.anchor.min(self.caret), self.anchor.max(self.caret))
    }

    pub fn select(&mut self, anchor: usize, caret: usize) {
        self.boundary();
        self.upstream = false;
        let bounds = boundaries(self.value.expose());
        self.anchor = floor(&bounds, anchor.min(self.value.len()));
        self.caret = floor(&bounds, caret.min(self.value.len()));
    }

    pub fn sync(&mut self, dom: &str) {
        let pending = self.pending.take();
        if dom == self.value.expose() {
            if pending.is_some() {
                self.rejected();
            }
            return;
        }
        self.paste_selection = None;
        if let Some(area) = &mut self.area {
            area.invalidate();
        }
        let caret = match pending {
            Some((value, anchor, caret)) if value.expose() == dom => {
                let previous = std::mem::replace(&mut self.value, value);
                self.preferred_x = None;
                if let Some(mut history) = self.history.take() {
                    self.upstream = history.accepted(self, previous);
                    self.history = Some(history);
                } else {
                    self.upstream = false;
                }
                self.anchor = anchor;
                self.caret = caret;
                return;
            }
            Some((_, _, caret)) => caret,
            None => self.caret,
        };
        if let Some(h) = &mut self.history {
            h.clear();
        }
        self.value = Secret::from(dom);
        let caret = caret.min(self.value.len());
        self.select(caret, caret);
    }

    fn target(&self, bounds: &[usize], to: Motion, masked: bool) -> usize {
        let i = index_of(bounds, self.caret);
        let last = bounds.len().saturating_sub(1);
        let grapheme = |k: usize| &self.value.expose()[bounds[k]..bounds[k + 1]];
        match to {
            Motion::Left => bounds[i.saturating_sub(1)],
            Motion::Right => bounds[(i + 1).min(last)],
            Motion::Start => 0,
            Motion::End => self.value.len(),
            Motion::WordLeft if masked => 0,
            Motion::WordRight if masked => self.value.len(),
            Motion::WordLeft => {
                let mut k = i;
                while k > 0 && !wordy(grapheme(k - 1)) {
                    k -= 1;
                }
                while k > 0 && wordy(grapheme(k - 1)) {
                    k -= 1;
                }
                bounds[k]
            }
            Motion::WordRight => {
                let mut k = i;
                while k < last && !wordy(grapheme(k)) {
                    k += 1;
                }
                while k < last && wordy(grapheme(k)) {
                    k += 1;
                }
                bounds[k]
            }
        }
    }

    pub(crate) fn request_paste(&mut self) {
        self.paste_selection = Some(self.selection());
    }

    pub(crate) fn paste(&mut self, text: &Secret, rules: Rules) -> Option<Secret> {
        if self.paste_selection.take()? != self.selection() {
            return None;
        }
        self.apply_edit(&Edit::Insert(text.clone()), rules, false)
    }

    pub fn apply(&mut self, edit: &Edit, rules: Rules) -> Option<Secret> {
        self.apply_edit(edit, rules, true)
    }

    fn apply_edit(
        &mut self,
        edit: &Edit,
        rules: Rules,
        allow_empty_replacement: bool,
    ) -> Option<Secret> {
        let bounds = boundaries(self.value.expose());
        let (start, end) = self.selection();
        let replace = |field: &Field, from: usize, to: usize, with: &str| {
            (field.value.spliced(from, to, with), from + with.len())
        };
        let (value, caret) = match edit {
            Edit::Move { to, extend } => {
                let at = if !extend && start != end && matches!(to, Motion::Left | Motion::Right) {
                    if *to == Motion::Left { start } else { end }
                } else {
                    self.target(&bounds, *to, rules.masked)
                };
                self.boundary();
                self.upstream = false;
                self.caret = at;
                if !extend {
                    self.anchor = at;
                }
                return None;
            }
            Edit::SelectAll => {
                self.boundary();
                self.upstream = false;
                self.anchor = 0;
                self.caret = self.value.len();
                return None;
            }
            _ if rules.read_only => return None,
            Edit::Insert(text) => {
                let value = self.value.expose();
                let used = units(value) - units(&value[start..end]);
                let text = fit(
                    clean_input(text.expose(), rules.multiline),
                    rules.max_units,
                    used,
                );
                if text.is_empty() && (start == end || !allow_empty_replacement) {
                    return None;
                }
                replace(self, start, end, text.expose())
            }
            Edit::Compose {
                before,
                after,
                text,
            } => {
                let value = self.value.expose();
                let from = start.saturating_sub(*before);
                let to = end.saturating_add(*after).min(value.len());
                if !value.is_char_boundary(from) || !value.is_char_boundary(to) {
                    return None;
                }
                let used = units(value) - units(&value[from..to]);
                let text = fit(
                    clean_input(text.expose(), rules.multiline),
                    rules.max_units,
                    used,
                );
                if text.is_empty() && from == to {
                    return None;
                }
                replace(self, from, to, text.expose())
            }
            Edit::Backspace { word } => {
                if start != end {
                    replace(self, start, end, "")
                } else {
                    let to = if *word {
                        Motion::WordLeft
                    } else {
                        Motion::Left
                    };
                    let from = self.target(&bounds, to, rules.masked);
                    if from == start {
                        return None;
                    }
                    replace(self, from, start, "")
                }
            }
            Edit::Delete { word } => {
                if start != end {
                    replace(self, start, end, "")
                } else {
                    let to = if *word {
                        Motion::WordRight
                    } else {
                        Motion::Right
                    };
                    let until = self.target(&bounds, to, rules.masked);
                    if until == start {
                        return None;
                    }
                    let (v, _) = replace(self, start, until, "");
                    (v, start)
                }
            }
        };
        if value == self.value {
            return None;
        }
        let caret = ceil(&boundaries(value.expose()), caret);
        self.pending = Some((value.clone(), caret, caret));
        Some(value)
    }

    pub fn place(&mut self, at: usize, extend: bool) {
        self.boundary();
        self.upstream = false;
        let at = floor(&boundaries(self.value.expose()), at.min(self.value.len()));
        self.caret = at;
        if !extend {
            self.anchor = at;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(value: &str, caret: usize) -> Field {
        let mut f = Field::new(value);
        f.select(caret, caret);
        f
    }

    fn run(f: &mut Field, e: Edit, rules: Rules) -> Option<String> {
        let out = f.apply(&e, rules);
        if let Some(v) = &out {
            f.sync(v.expose());
        }
        out.map(|v| v.expose().to_string())
    }

    #[test]
    fn boundaries_keep_clusters_whole() {
        assert_eq!(boundaries(""), vec![0]);
        assert_eq!(boundaries("ab"), vec![0, 1, 2]);
        let family = "a\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}b";
        let b = boundaries(family);
        assert_eq!(b.len(), 4);
        assert_eq!(boundaries("e\u{301}x"), vec![0, 3, 4]);
    }

    #[test]
    fn moves_and_deletes_by_grapheme_and_word() {
        let mut f = field("one two", 7);
        run(
            &mut f,
            Edit::Move {
                to: Motion::WordLeft,
                extend: false,
            },
            Rules::default(),
        );
        assert_eq!(f.caret, 4);
        run(
            &mut f,
            Edit::Move {
                to: Motion::WordLeft,
                extend: false,
            },
            Rules::default(),
        );
        assert_eq!(f.caret, 0);
        run(
            &mut f,
            Edit::Move {
                to: Motion::WordRight,
                extend: true,
            },
            Rules::default(),
        );
        assert_eq!((f.anchor, f.caret), (0, 3));
        assert_eq!(
            run(&mut f, Edit::Insert("1".into()), Rules::default()).as_deref(),
            Some("1 two")
        );
        assert_eq!(f.caret, 1);
        let mut f = field("ae\u{301}", 4);
        assert_eq!(
            run(&mut f, Edit::Backspace { word: false }, Rules::default()).as_deref(),
            Some("a")
        );
        let mut f = field("say hi", 6);
        assert_eq!(
            run(&mut f, Edit::Backspace { word: true }, Rules::default()).as_deref(),
            Some("say ")
        );
        let mut f = field("say hi", 0);
        assert_eq!(
            run(&mut f, Edit::Delete { word: true }, Rules::default()).as_deref(),
            Some(" hi")
        );
        assert_eq!(f.caret, 0);
        let masked = Rules {
            masked: true,
            ..Rules::default()
        };
        let mut f = field("pa ss", 5);
        assert_eq!(
            run(&mut f, Edit::Backspace { word: true }, masked).as_deref(),
            Some("")
        );
    }

    #[test]
    fn the_app_decides_the_value() {
        let mut f = field("ab", 2);
        assert_eq!(
            f.apply(&Edit::Insert("c".into()), Rules::default())
                .as_ref()
                .map(Secret::expose),
            Some("abc")
        );
        f.sync("ab");
        assert_eq!((f.value(), f.caret), ("ab", 2));
        f.sync("x");
        assert_eq!((f.anchor, f.caret), (1, 1));
        let mut f = field("ab", 1);
        f.apply(&Edit::Insert("Z".into()), Rules::default());
        f.sync("aZb");
        assert_eq!(f.caret, 2);
    }

    #[test]
    fn limits_and_cleaning_follow_html() {
        let max = Rules {
            max_units: Some(3),
            ..Rules::default()
        };
        let mut f = field("ab", 2);
        assert_eq!(run(&mut f, Edit::Insert("\u{1F600}c".into()), max), None);
        assert_eq!(
            run(&mut f, Edit::Insert("cd".into()), max).as_deref(),
            Some("abc")
        );
        let mut f = field("", 0);
        assert_eq!(
            run(
                &mut f,
                Edit::Insert("a\nb\u{7}\u{2028}c".into()),
                Rules::default()
            )
            .as_deref(),
            Some("abc")
        );
        let ro = Rules {
            read_only: true,
            ..Rules::default()
        };
        let mut f = field("ab", 2);
        assert_eq!(run(&mut f, Edit::Backspace { word: false }, ro), None);
        run(
            &mut f,
            Edit::Move {
                to: Motion::Start,
                extend: true,
            },
            ro,
        );
        assert_eq!((f.anchor, f.caret), (2, 0));
    }

    #[test]
    fn masked_offsets_map_one_bullet_per_grapheme() {
        let v = "e\u{301}\u{1F600}x";
        assert_eq!(display(v, true), "\u{2022}\u{2022}\u{2022}");
        assert_eq!(to_display(v, true, 3), 3);
        assert_eq!(to_display(v, true, 7), 6);
        assert_eq!(from_display(v, true, 6), 7);
        assert_eq!(from_display(v, true, 99), v.len());
        assert_eq!(to_display(v, false, 2), 0);
    }
}
