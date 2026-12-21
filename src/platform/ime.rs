use crate::secret::Secret;

pub const MAX_SURROUNDING: usize = 4000;
pub const MAX_IME_TEXT: usize = 4000;
const MAX_COORD: f32 = (1 << 20) as f32;

#[derive(Clone, PartialEq, Eq)]
pub struct Preedit {
    pub text: Secret,
    pub cursor: Option<(usize, usize)>,
}

impl std::fmt::Debug for Preedit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Preedit")
            .field("cursor", &self.cursor)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum ImeEvent {
    Done {
        preedit: Option<Preedit>,
        commit: Option<Secret>,
        delete: (usize, usize),
    },
    Reset,
}

impl std::fmt::Debug for ImeEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ImeEvent::Done {
                preedit,
                commit,
                delete,
            } => f
                .debug_struct("Done")
                .field("preedit", &preedit.is_some())
                .field("commit", &commit.is_some())
                .field("delete", delete)
                .finish(),
            ImeEvent::Reset => f.write_str("Reset"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Purpose {
    #[default]
    Normal,
    Email,
    Url,
    Phone,
    Number,
}

impl Purpose {
    pub fn for_type(input_type: Option<&str>) -> Purpose {
        match input_type.map(|t| t.trim().to_ascii_lowercase()).as_deref() {
            Some("email") => Purpose::Email,
            Some("url") => Purpose::Url,
            Some("tel") => Purpose::Phone,
            Some("number") => Purpose::Number,
            _ => Purpose::Normal,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CursorRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl CursorRect {
    pub fn around(x: f32, y: f32, width: f32, height: f32) -> CursorRect {
        let coord = |v: f32| {
            if v.is_finite() {
                v.clamp(-MAX_COORD, MAX_COORD)
            } else {
                0.0
            }
        };
        let (x0, y0) = (coord(x).floor(), coord(y).floor());
        let (x1, y1) = (coord(x + width).ceil(), coord(y + height).ceil());
        CursorRect {
            x: x0 as i32,
            y: y0 as i32,
            width: (x1 - x0).max(1.0) as i32,
            height: (y1 - y0).max(1.0) as i32,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct TextInput {
    pub field: u64,
    pub purpose: Purpose,
    pub text: String,
    pub cursor: usize,
    pub anchor: usize,
    pub rect: CursorRect,
    pub from_input_method: bool,
}

impl std::fmt::Debug for TextInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextInput")
            .field("field", &self.field)
            .field("purpose", &self.purpose)
            .field("cursor", &self.cursor)
            .field("anchor", &self.anchor)
            .field("rect", &self.rect)
            .field("from_input_method", &self.from_input_method)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Request {
    Enable,
    Disable,
    SurroundingText {
        text: String,
        cursor: i32,
        anchor: i32,
    },
    ChangeCauseOther,
    ContentType(Purpose),
    CursorRect(CursorRect),
    Commit,
}

impl std::fmt::Debug for Request {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Request::Enable => f.write_str("Enable"),
            Request::Disable => f.write_str("Disable"),
            Request::SurroundingText { cursor, anchor, .. } => f
                .debug_struct("SurroundingText")
                .field("cursor", cursor)
                .field("anchor", anchor)
                .finish_non_exhaustive(),
            Request::ChangeCauseOther => f.write_str("ChangeCauseOther"),
            Request::ContentType(p) => f.debug_tuple("ContentType").field(p).finish(),
            Request::CursorRect(r) => f.debug_tuple("CursorRect").field(r).finish(),
            Request::Commit => f.write_str("Commit"),
        }
    }
}

fn floor_char(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn ceil_char(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

pub fn surrounding(value: &str, anchor: usize, caret: usize) -> (String, usize, usize) {
    let anchor = floor_char(value, anchor);
    let caret = floor_char(value, caret);
    let (lo, hi) = (anchor.min(caret), anchor.max(caret));
    let (lo, hi) = if hi - lo <= MAX_SURROUNDING {
        (lo, hi)
    } else {
        (caret, caret)
    };
    let budget = MAX_SURROUNDING - (hi - lo);
    let after_room = value.len() - hi;
    let before = (budget / 2).min(lo);
    let after = (budget - before).min(after_room);
    let before = (budget - after).min(lo);
    let start = ceil_char(value, lo - before);
    let end = floor_char(value, hi + after);
    let text: String = value[start..end]
        .chars()
        .map(|c| if c == '\0' { ' ' } else { c })
        .collect();
    let local = |at: usize| at.clamp(start, end) - start;
    (text, local(caret), local(anchor))
}

fn take_text(text: Option<String>) -> Option<Secret> {
    let text = Secret::from(text?);
    (!text.is_empty() && text.len() <= MAX_IME_TEXT).then_some(text)
}

fn offset(text: &str, at: i32) -> usize {
    floor_char(text, usize::try_from(at).unwrap_or(0))
}

#[derive(Default)]
pub struct Session {
    entered: bool,
    sent: Option<TextInput>,
    commits: u32,
    preedit: Option<Preedit>,
    commit: Option<Secret>,
    delete: (usize, usize),
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("entered", &self.entered)
            .field("enabled", &self.sent.is_some())
            .field("commits", &self.commits)
            .finish_non_exhaustive()
    }
}

impl Session {
    pub fn new() -> Session {
        Session::default()
    }

    pub fn enabled(&self) -> bool {
        self.sent.is_some()
    }

    pub fn commits(&self) -> u32 {
        self.commits
    }

    fn clear_pending(&mut self) {
        self.preedit = None;
        self.commit = None;
        self.delete = (0, 0);
    }

    pub fn enter(&mut self) {
        self.entered = true;
        self.sent = None;
        self.clear_pending();
    }

    pub fn leave(&mut self) -> ImeEvent {
        self.entered = false;
        self.sent = None;
        self.clear_pending();
        ImeEvent::Reset
    }

    fn commit_request(&mut self, out: &mut Vec<Request>) {
        out.push(Request::Commit);
        self.commits = self.commits.wrapping_add(1);
    }

    fn state(want: &TextInput, out: &mut Vec<Request>) {
        out.push(Request::SurroundingText {
            text: want.text.clone(),
            cursor: i32::try_from(want.cursor).unwrap_or(0),
            anchor: i32::try_from(want.anchor).unwrap_or(0),
        });
    }

    #[cfg(target_os = "linux")]
    pub(super) fn reset_session(&mut self) -> Vec<Request> {
        self.clear_pending();
        self.sync(None)
    }

    pub fn sync(&mut self, want: Option<TextInput>) -> Vec<Request> {
        let mut out = Vec::new();
        if !self.entered {
            return out;
        }
        let restart = match (&self.sent, &want) {
            (None, None) => return out,
            (Some(_), None) => {
                out.push(Request::Disable);
                self.commit_request(&mut out);
                self.sent = None;
                return out;
            }
            (None, Some(_)) => false,
            (Some(s), Some(w)) => s.field != w.field || s.purpose != w.purpose,
        };
        let Some(want) = want else {
            return out;
        };
        if restart {
            out.push(Request::Disable);
            self.commit_request(&mut out);
            self.sent = None;
        }
        match &self.sent {
            None => {
                out.push(Request::Enable);
                out.push(Request::ContentType(want.purpose));
                Session::state(&want, &mut out);
                out.push(Request::CursorRect(want.rect));
            }
            Some(s) => {
                if (&s.text, s.cursor, s.anchor) != (&want.text, want.cursor, want.anchor) {
                    Session::state(&want, &mut out);
                    if !want.from_input_method {
                        out.push(Request::ChangeCauseOther);
                    }
                }
                if s.rect != want.rect {
                    out.push(Request::CursorRect(want.rect));
                }
                if out.is_empty() {
                    return out;
                }
            }
        }
        self.commit_request(&mut out);
        self.sent = Some(want);
        out
    }

    pub fn preedit_string(&mut self, text: Option<String>, begin: i32, end: i32) {
        self.preedit = take_text(text).map(|text| {
            let cursor = (begin != -1 || end != -1).then(|| {
                let (a, b) = (offset(text.expose(), begin), offset(text.expose(), end));
                (a.min(b), a.max(b))
            });
            Preedit { text, cursor }
        });
    }

    pub fn commit_string(&mut self, text: Option<String>) {
        self.commit = take_text(text);
    }

    pub fn delete_surrounding_text(&mut self, before: u32, after: u32) {
        let len = |v: u32| usize::try_from(v).unwrap_or(usize::MAX);
        self.delete = (len(before), len(after));
    }

    pub fn done(&mut self, serial: u32) -> Option<ImeEvent> {
        let preedit = self.preedit.take();
        let commit = self.commit.take();
        let delete = std::mem::take(&mut self.delete);
        if !self.entered || self.sent.is_none() || serial != self.commits {
            return None;
        }
        Some(ImeEvent::Done {
            preedit,
            commit,
            delete,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(field: u64, text: &str, caret: usize) -> TextInput {
        TextInput {
            field,
            purpose: Purpose::Normal,
            text: text.into(),
            cursor: caret,
            anchor: caret,
            rect: CursorRect::default(),
            from_input_method: false,
        }
    }

    #[test]
    fn nothing_is_sent_before_enter_or_after_leave() {
        let mut s = Session::new();
        assert!(s.sync(Some(want(1, "ab", 2))).is_empty());
        assert_eq!(s.commits(), 0);
        s.enter();
        assert_eq!(s.sync(Some(want(1, "ab", 2)))[0], Request::Enable);
        assert_eq!(s.leave(), ImeEvent::Reset);
        assert!(s.sync(Some(want(1, "ab", 2))).is_empty());
        assert!(!s.enabled());
        s.enter();
        assert_eq!(s.sync(Some(want(1, "ab", 2)))[0], Request::Enable);
    }

    #[test]
    fn only_changed_state_is_sent_and_each_change_is_committed() {
        let mut s = Session::new();
        s.enter();
        let first = s.sync(Some(want(1, "ab", 2)));
        assert_eq!(first.len(), 5);
        assert_eq!(first.last(), Some(&Request::Commit));
        assert!(s.sync(Some(want(1, "ab", 2))).is_empty());
        let moved = s.sync(Some(want(1, "ab", 1)));
        assert_eq!(
            moved,
            vec![
                Request::SurroundingText {
                    text: "ab".into(),
                    cursor: 1,
                    anchor: 1
                },
                Request::ChangeCauseOther,
                Request::Commit
            ]
        );
        let mut from_im = want(1, "abc", 3);
        from_im.from_input_method = true;
        assert!(!s.sync(Some(from_im)).contains(&Request::ChangeCauseOther));
        let mut rect = want(1, "abc", 3);
        rect.from_input_method = true;
        rect.rect.x = 9;
        assert_eq!(
            s.sync(Some(rect)),
            vec![
                Request::CursorRect(CursorRect {
                    x: 9,
                    ..CursorRect::default()
                }),
                Request::Commit
            ]
        );
        assert_eq!(s.commits(), 4);
        assert_eq!(
            s.sync(None),
            vec![Request::Disable, Request::Commit],
            "losing focus disables"
        );
        assert!(s.sync(None).is_empty());
        assert_eq!(s.commits(), 5);
    }

    #[test]
    fn a_new_field_is_disabled_before_the_next_enable() {
        let mut s = Session::new();
        s.enter();
        s.sync(Some(want(1, "ab", 2)));
        let next = s.sync(Some(want(2, "ab", 2)));
        assert_eq!(
            &next[..3],
            &[Request::Disable, Request::Commit, Request::Enable]
        );
        let mut email = want(2, "ab", 2);
        email.purpose = Purpose::Email;
        let next = s.sync(Some(email));
        assert_eq!(
            &next[..3],
            &[Request::Disable, Request::Commit, Request::Enable]
        );
        assert!(next.contains(&Request::ContentType(Purpose::Email)));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reset_rejects_stale_composition_for_a_reused_field() {
        let mut s = Session::new();
        s.enter();
        s.sync(Some(want(1, "", 0)));
        s.commit_string(Some("old".into()));
        s.preedit_string(Some("old".into()), 0, 3);
        s.delete_surrounding_text(1, 1);
        assert_eq!(s.reset_session(), vec![Request::Disable, Request::Commit]);
        s.sync(Some(want(1, "", 0)));
        let blank = Some(ImeEvent::Done {
            preedit: None,
            commit: None,
            delete: (0, 0),
        });
        assert_eq!(s.done(3), blank);
        s.commit_string(Some("late".into()));
        assert_eq!(s.done(1), None);
        assert_eq!(s.done(3), blank);
    }

    #[test]
    fn done_applies_only_with_the_current_serial_while_enabled() {
        let mut s = Session::new();
        s.enter();
        s.commit_string(Some("x".into()));
        assert_eq!(s.done(0), None, "nothing is enabled yet");
        s.sync(Some(want(1, "", 0)));
        s.commit_string(Some("x".into()));
        s.delete_surrounding_text(u32::MAX, 2);
        s.preedit_string(Some("ab".into()), 1, 9);
        assert_eq!(s.done(0), None, "an older serial is ignored");
        assert_eq!(
            s.done(1),
            Some(ImeEvent::Done {
                preedit: None,
                commit: None,
                delete: (0, 0)
            }),
            "state is reset at every done"
        );
        s.commit_string(Some("x".into()));
        s.delete_surrounding_text(u32::MAX, 2);
        s.preedit_string(Some("ab".into()), 1, 9);
        let Some(ImeEvent::Done {
            preedit: Some(p),
            commit: Some(c),
            delete,
        }) = s.done(1)
        else {
            panic!("a current done applies");
        };
        assert_eq!(
            (p.text.expose(), p.cursor, c.expose()),
            ("ab", Some((1, 2)), "x")
        );
        assert_eq!(delete, (u32::MAX as usize, 2));
        s.sync(None);
        s.commit_string(Some("x".into()));
        assert_eq!(s.done(2), None, "a disabled input ignores events");
    }

    #[test]
    fn preedit_cursors_and_oversized_strings_are_bounded() {
        let mut s = Session::new();
        s.enter();
        s.sync(Some(want(1, "", 0)));
        s.preedit_string(Some("a\u{1F600}b".into()), 3, -7);
        s.commit_string(Some("y".repeat(MAX_IME_TEXT + 1)));
        let Some(ImeEvent::Done {
            preedit: Some(p),
            commit,
            ..
        }) = s.done(1)
        else {
            panic!("done");
        };
        assert_eq!(p.cursor, Some((0, 1)));
        assert_eq!(commit, None);
        s.preedit_string(Some("ab".into()), -1, -1);
        s.commit_string(Some(String::new()));
        let Some(ImeEvent::Done {
            preedit: Some(p),
            commit,
            ..
        }) = s.done(1)
        else {
            panic!("done");
        };
        assert_eq!((p.cursor, commit), (None, None));
        s.preedit_string(Some("y".repeat(MAX_IME_TEXT + 1)), 0, 0);
        s.preedit_string(None, 0, 0);
        assert!(matches!(
            s.done(1),
            Some(ImeEvent::Done { preedit: None, .. })
        ));
    }

    #[test]
    fn the_surrounding_window_holds_the_selection_and_whole_characters() {
        assert_eq!(surrounding("a\0b", 3, 1), ("a b".into(), 1, 3));
        let long: String = "\u{1F600}".repeat(2000);
        let (text, cursor, anchor) = surrounding(&long, 4000, 4004);
        assert!(text.len() <= MAX_SURROUNDING);
        assert_eq!(text.len() % 4, 0);
        assert_eq!(&text[anchor..cursor], "\u{1F600}");
        let (text, cursor, anchor) = surrounding(&long, 0, 0);
        assert_eq!((text.len(), cursor, anchor), (MAX_SURROUNDING, 0, 0));
        let end = long.len();
        let (text, cursor, _) = surrounding(&long, end, end);
        assert_eq!((text.len(), cursor), (MAX_SURROUNDING, MAX_SURROUNDING));
        let (text, cursor, anchor) = surrounding(&long, 0, end - 3);
        assert_eq!((text.len(), cursor, anchor), (MAX_SURROUNDING, 3996, 0));
        let (text, cursor, anchor) = surrounding(&long, end, 4);
        assert_eq!((text.len(), cursor, anchor), (MAX_SURROUNDING, 4, 4000));
    }

    #[test]
    fn debug_output_holds_no_text() {
        let p = Preedit {
            text: Secret::from("hunter2"),
            cursor: Some((1, 1)),
        };
        let e = ImeEvent::Done {
            preedit: Some(p.clone()),
            commit: Some(Secret::from("hunter2")),
            delete: (1, 0),
        };
        let r = Request::SurroundingText {
            text: "hunter2".into(),
            cursor: 0,
            anchor: 0,
        };
        let t = want(1, "hunter2", 0);
        let mut s = Session::new();
        s.enter();
        s.commit_string(Some("hunter2".into()));
        s.preedit_string(Some("hunter2".into()), 0, 0);
        for text in [
            format!("{p:?}"),
            format!("{e:?}"),
            format!("{r:?}"),
            format!("{t:?}"),
            format!("{s:?}"),
        ] {
            assert!(!text.contains("hunter"), "{text}");
        }
    }
}
