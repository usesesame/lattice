use super::{El, HashMap, HashSet, Rc};
use crate::platform::Key;

#[derive(Clone, Default)]
pub struct CollectionOrder {
    revision: u64,
    keys: Rc<Vec<usize>>,
    positions: Rc<HashMap<usize, usize>>,
}

impl CollectionOrder {
    pub fn new(revision: u64, keys: Vec<usize>) -> Option<Self> {
        let positions: HashMap<_, _> = keys
            .iter()
            .copied()
            .enumerate()
            .map(|(i, k)| (k, i))
            .collect();
        (positions.len() == keys.len()).then(|| Self {
            revision,
            keys: Rc::new(keys),
            positions: Rc::new(positions),
        })
    }

    pub fn from_lookup(
        revision: u64,
        count: usize,
        key_at: impl Fn(usize) -> usize,
        position_of: impl Fn(usize) -> Option<usize>,
    ) -> Option<Self> {
        let mut keys = Vec::new();
        for i in 0..count {
            let key = key_at(i);
            if position_of(key) != Some(i) {
                return None;
            }
            keys.push(key);
        }
        Self::new(revision, keys)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn keys(&self) -> &[usize] {
        &self.keys
    }
    pub fn position(&self, key: usize) -> Option<usize> {
        self.positions.get(&key).copied()
    }

    pub fn navigate(&self, from: usize, columns: usize, key: &Key) -> Option<usize> {
        let current = self.position(from)?;
        let columns = columns.max(1);
        let last = self.keys.len() - 1;
        let left = current - current % columns;
        let next = match key {
            Key::Home => 0,
            Key::End => last,
            Key::Up => current.checked_sub(columns).unwrap_or(current),
            Key::Down if left.saturating_add(columns) <= last => {
                current.saturating_add(columns).min(last)
            }
            Key::Down => current,
            Key::Left => left,
            Key::Right => left.saturating_add(columns - 1).min(last),
            _ => return None,
        };
        Some(self.keys[next])
    }
}

impl<Msg: 'static> El<Msg> {
    pub fn collection(self, order: &CollectionOrder, columns: usize) -> Self {
        let keys = order.keys.clone();
        let positions = order.positions.clone();
        self.collection_keys(
            keys.len(),
            columns,
            order.revision,
            move |p| keys[p],
            move |key| positions.get(&key).copied(),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionChange {
    Focus(usize),
    Toggle(usize),
    Replace(usize),
    Extend(usize),
    All,
    Clear,
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    keys: Rc<HashSet<usize>>,
    anchor: Option<usize>,
    focus: Option<usize>,
}

impl Selection {
    pub fn keys(&self) -> &HashSet<usize> {
        &self.keys
    }
    pub fn anchor(&self) -> Option<usize> {
        self.anchor
    }
    pub fn focused(&self) -> Option<usize> {
        self.focus
    }
    pub fn matching(&self, order: &CollectionOrder) -> usize {
        self.keys
            .iter()
            .filter(|&&key| order.position(key).is_some())
            .count()
    }
    pub fn retain(&mut self, mut live: impl FnMut(usize) -> bool) {
        Rc::make_mut(&mut self.keys).retain(|&key| live(key));
        self.focus = self.focus.filter(|&k| live(k));
        self.anchor = self.anchor.filter(|&k| live(k));
    }
    pub fn apply(
        &mut self,
        order: &CollectionOrder,
        revision: u64,
        change: SelectionChange,
    ) -> bool {
        use SelectionChange::*;
        if order.revision != revision {
            return false;
        }
        match change {
            All | Clear => {
                self.keys = if change == All {
                    Rc::new(order.keys.iter().copied().collect())
                } else {
                    Rc::default()
                };
                self.anchor = None;
            }
            Focus(key) | Toggle(key) | Replace(key) | Extend(key) => {
                let Some(end) = order.position(key) else {
                    return false;
                };
                if change == Extend(key) {
                    let start = self
                        .anchor
                        .or(self.focus)
                        .and_then(|k| order.position(k))
                        .unwrap_or(end);
                    self.anchor = Some(order.keys[start]);
                    self.keys = Rc::new(
                        order.keys[start.min(end)..=start.max(end)]
                            .iter()
                            .copied()
                            .collect(),
                    );
                } else if change == Toggle(key) {
                    let keys = Rc::make_mut(&mut self.keys);
                    if !keys.insert(key) {
                        keys.remove(&key);
                    }
                    self.anchor = Some(key);
                } else if change == Replace(key) {
                    self.keys = Rc::new(HashSet::from([key]));
                    self.anchor = Some(key);
                }
                self.focus = Some(key);
            }
        }
        true
    }
}
