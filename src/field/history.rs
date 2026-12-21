use super::{Edit, Field, Rules, units};
use crate::secret::Secret;
use std::collections::VecDeque;

const LIMIT: usize = 64;
const BYTES: usize = 1024 * 1024;

#[derive(Clone, PartialEq)]
struct Snapshot {
    value: Secret,
    anchor: usize,
    caret: usize,
    upstream: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Group {
    Type,
    Backspace,
    Delete,
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Change {
    #[default]
    Separate,
    Group(Group, f64),
    Replay(bool),
}

#[derive(Clone, PartialEq, Default)]
pub(super) struct History {
    rules: Rules,
    undo: VecDeque<Snapshot>,
    redo: VecDeque<Snapshot>,
    last: Change,
    next: Change,
}

impl History {
    pub(super) fn clear(&mut self) {
        *self = Self {
            rules: self.rules,
            ..Default::default()
        };
    }

    pub(super) fn accepted(&mut self, field: &Field, value: Secret) -> bool {
        let next = std::mem::take(&mut self.next);
        let mut upstream = false;
        if value.capacity().max(field.value.capacity()) > BYTES
            || self
                .rules
                .max_units
                .is_some_and(|max| units(value.expose()) > max)
        {
            self.clear();
            return false;
        }
        let merge = matches!((self.last,next),(Change::Group(a,then),Change::Group(b,now)) if a==b && (0.0..=1.0).contains(&(now-then)));
        self.last = next;
        let dest = match next {
            Change::Replay(redo) => {
                let (from, to) = if redo {
                    (&mut self.redo, &mut self.undo)
                } else {
                    (&mut self.undo, &mut self.redo)
                };
                if let Some(snapshot) = from.pop_back() {
                    upstream = snapshot.upstream;
                }
                to
            }
            _ => {
                self.redo.clear();
                if merge {
                    return false;
                }
                &mut self.undo
            }
        };
        dest.push_back(Snapshot {
            value,
            anchor: field.anchor,
            caret: field.caret,
            upstream: field.upstream,
        });
        let mut bytes = self
            .undo
            .iter()
            .chain(&self.redo)
            .map(|s| s.value.capacity())
            .sum::<usize>();
        while self.undo.len() + self.redo.len() > LIMIT || bytes > BYTES {
            let stack = if self.undo.len() >= self.redo.len() {
                &mut self.undo
            } else {
                &mut self.redo
            };
            let Some(entry) = stack.pop_front() else {
                break;
            };
            bytes -= entry.value.capacity();
        }
        upstream
    }
}

impl Field {
    pub(crate) fn sync_controlled(&mut self, value: &str, rules: Option<Rules>) {
        if self.history.as_ref().map(|h| h.rules) != rules {
            self.history = None;
            self.sync(value);
            self.history = rules.map(|rules| {
                Box::new(History {
                    rules,
                    ..Default::default()
                })
            });
        } else {
            self.sync(value);
        }
    }

    pub(crate) fn boundary(&mut self) {
        if let Some(area) = &mut self.area {
            area.reveal();
        }
        if let Some(h) = &mut self.history {
            h.last = Change::Separate;
        }
        self.preferred_x = None;
    }

    pub(crate) fn replay(&mut self, redo: bool) -> Option<Secret> {
        let h = self.history.as_mut()?;
        let snapshot = if redo { h.redo.back() } else { h.undo.back() }?;
        h.next = Change::Replay(redo);
        self.pending = Some((snapshot.value.clone(), snapshot.anchor, snapshot.caret));
        Some(snapshot.value.clone())
    }

    pub(crate) fn keyboard(&mut self, edit: &Edit, rules: Rules, now: f64) -> Option<Secret> {
        let value = self.apply(edit, rules)?;
        if let Some(h) = &mut self.history {
            if self.anchor != self.caret {
                h.last = Change::Separate;
            }
            let group = match edit {
                Edit::Insert(s) if !s.expose().contains('\n') => Some(Group::Type),
                Edit::Backspace { word: false } if self.anchor == self.caret => {
                    Some(Group::Backspace)
                }
                Edit::Delete { word: false } if self.anchor == self.caret => Some(Group::Delete),
                _ => None,
            };
            if let Some(g) = group {
                h.next = Change::Group(g, now);
            }
        }
        Some(value)
    }

    pub(super) fn rejected(&mut self) {
        if let Some(h) = &mut self.history {
            h.next = Change::Separate;
            h.last = Change::Separate;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insert(f: &mut Field, s: &str) {
        let value = f.apply(&Edit::Insert(s.into()), Rules::default()).unwrap();
        f.sync(value.expose());
    }

    #[test]
    fn both_stacks_share_the_count_and_byte_budget() {
        let mut f = Field::default();
        f.sync_controlled("", Some(Rules::default()));
        for _ in 0..LIMIT + 8 {
            insert(&mut f, "a");
        }
        for _ in 0..LIMIT {
            let value = f.replay(false).unwrap();
            f.sync(value.expose());
        }
        assert!(f.replay(false).is_none());
        assert_eq!(f.value().len(), 8);
        let chunk = "x".repeat(BYTES / 4);
        for _ in 0..3 {
            insert(&mut f, &chunk);
        }
        assert!(f.replay(true).is_none());
        let h = f.history.as_ref().unwrap();
        assert_eq!(h.undo.len(), 3);
        let value = f.replay(false).unwrap();
        f.sync(value.expose());
        let h = f.history.as_ref().unwrap();
        assert!(
            h.undo
                .iter()
                .chain(&h.redo)
                .map(|s| s.value.capacity())
                .sum::<usize>()
                <= BYTES
        );
        insert(&mut f, &chunk.repeat(3));
        assert!(f.replay(false).is_none());
        assert!(f.replay(true).is_none());
    }

    #[test]
    fn pauses_and_backspaces_start_new_groups() {
        let mut f = Field::default();
        let rules = Rules::default();
        f.sync_controlled("", Some(rules));
        for (now, edit) in [
            (0., Edit::Insert("a".into())),
            (2., Edit::Insert("b".into())),
            (2.1, Edit::Insert("c".into())),
            (2.2, Edit::Backspace { word: false }),
            (2.3, Edit::Backspace { word: false }),
        ] {
            let value = f.keyboard(&edit, rules, now).unwrap();
            f.sync(value.expose());
        }
        for expected in ["abc", "a", ""] {
            let value = f.replay(false).unwrap();
            assert_eq!(value.expose(), expected);
            f.sync(value.expose());
        }
    }
}
