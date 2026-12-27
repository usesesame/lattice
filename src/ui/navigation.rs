use super::*;
use crate::css::sheet::{ContainerSize, MediaEnv};

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Environment {
    pub doc: u64,
    pub media: MediaEnv,
    pub style: u64,
    pub fonts: u64,
    pub scale: u32,
}

#[derive(Default)]
pub(super) struct Commands {
    pub save: Option<Option<(String, usize)>>,
    pub focus: Option<Target>,
}

pub(super) struct Target {
    list: String,
    key: usize,
    control: String,
    fallback: String,
}

impl<Msg> Context<Msg> {
    pub fn remember_item(&mut self, list: &str, key: usize) {
        self.navigation.save = Some(Some((list.to_owned(), key)));
    }

    pub fn forget_item(&mut self) {
        self.navigation.save = Some(None);
        self.navigation.focus = None;
    }

    pub fn focus_item(&mut self, list: &str, key: usize, control: &str, fallback: &str) {
        self.focus = None;
        self.cancel_press();
        self.navigation.focus = Some(Target {
            list: list.to_owned(),
            key,
            control: control.to_owned(),
            fallback: fallback.to_owned(),
        });
    }
}

#[derive(Clone, Copy)]
struct Resolved {
    list: NodeRef,
    row: usize,
    restored: bool,
}

#[derive(Default)]
pub(super) struct Navigation {
    saved: Option<(String, usize, lists::Position)>,
    container: Option<(NodeRef, ContainerSize)>,
    target: Option<Target>,
    mounted: Option<(Target, Option<Resolved>)>,
    environment: Option<Environment>,
}

impl Navigation {
    pub fn mount<Msg: 'static>(
        &mut self,
        list: &mut lists::List<Msg>,
        handle: NodeRef,
        id: Option<&str>,
    ) {
        let Some(target) = self.target.take_if(|t| Some(t.list.as_str()) == id) else {
            return;
        };
        let resolved = self.aim(list, handle, &target);
        self.mounted = Some((target, resolved));
    }

    fn aim<Msg: 'static>(
        &mut self,
        list: &mut lists::List<Msg>,
        handle: NodeRef,
        target: &Target,
    ) -> Option<Resolved> {
        let saved = self
            .saved
            .take()
            .filter(|(name, key, _)| name == &target.list && *key == target.key);
        if saved
            .as_ref()
            .is_none_or(|(_, _, p)| Some(p.environment) != self.environment)
        {
            self.container = None;
        }
        list.aim(target.key, saved.map(|(_, _, p)| p), self.environment)
            .map(|(row, restored)| Resolved {
                list: handle,
                row,
                restored,
            })
    }
}

impl<P: Program, M: TextMeasure> Runtime<P, M> {
    pub fn focus_item(
        &mut self,
        list: &str,
        key: usize,
        control: &str,
        fallback: &str,
        visible: bool,
    ) {
        if self.view.doc.modal().is_some() {
            return;
        }
        self.view.cancel_press();
        self.view.sync_document();
        self.tree.borrow_mut().navigation = Navigation {
            target: Some(Target {
                list: list.to_owned(),
                key,
                control: control.to_owned(),
                fallback: fallback.to_owned(),
            }),
            environment: Some(self.view.list_environment()),
            ..Default::default()
        };
        self.finish_navigation(visible);
    }

    pub(super) fn begin_navigation(&mut self) {
        self.view.sync_document();
        let commands = std::mem::take(&mut self.context.navigation);
        if self.view.doc.modal().is_some() && commands.focus.is_some() {
            return;
        }
        let mut tree = self.tree.borrow_mut();
        let env = self.view.list_environment();
        if let Some(save) = commands.save {
            tree.navigation.container = None;
            tree.navigation.saved = save.and_then(|(name, key)| {
                let node = self.find_id(&name)?;
                let list = tree.lists.get(&self.view.doc.handle(node)?)?;
                let position = list.position(
                    key,
                    self.view.scroll_offset(node).0,
                    self.view.doc.virtual_window(node),
                )?;
                tree.navigation.container = self.view.doc.ancestors(node).find_map(|n| {
                    Some((
                        self.view.doc.handle(n)?,
                        *self.view.frame()?.styles.container_sizes().get(&n)?,
                    ))
                });
                Some((name, key, position))
            });
        }
        tree.navigation.environment = Some(env);
        tree.navigation.target = commands.focus;
        tree.navigation.mounted = None;
    }

    pub(super) fn finish_navigation(&mut self, visible: bool) -> bool {
        let (target, resolved, container) = {
            let mut tree = self.tree.borrow_mut();
            let Tree {
                lists, navigation, ..
            } = &mut *tree;
            let (target, resolved) = if let Some(mounted) = navigation.mounted.take() {
                mounted
            } else if let Some(target) = navigation.target.take() {
                let resolved = self
                    .find_id(&target.list)
                    .and_then(|n| self.view.doc.handle(n))
                    .and_then(|handle| navigation.aim(lists.get_mut(&handle)?, handle, &target));
                (target, resolved)
            } else {
                return false;
            };
            navigation.saved = None;
            (target, resolved, navigation.container.take())
        };
        if let Some(Resolved { list, .. }) = resolved {
            self.view.end_glide(list);
        }
        let resolve = |doc: &Document| {
            let Resolved { list, row, .. } = resolved?;
            let n = doc.resolve(list)?;
            let window = doc.virtual_window(n)?;
            let root = *doc.children(n).get(row.checked_sub(window.range.start)?)?;
            doc.descendants(root).into_iter().find(|&n| {
                doc.element(n)
                    .is_some_and(|e| e.id.as_deref() == Some(&target.control))
            })
        };
        self.view.focus(resolve(&self.view.doc), visible);
        if let Some((handle, size)) = container
            && let Some(Resolved { list, .. }) = resolved
            && self
                .view
                .doc
                .ancestors(list.id())
                .any(|n| self.view.doc.handle(n) == Some(handle))
        {
            self.view.prime_container(handle, size);
        }
        let mut ready = self.view.update().is_ok();
        if ready
            && let Some(n) = resolve(&self.view.doc)
            && self.view.focusable(n)
            && (resolved.is_some_and(|r| !r.restored) || self.view.visible_bounds(n).is_none())
            && self.view.reveal_column(n)
        {
            ready = self.view.update().is_ok();
        }
        let item = resolve(&self.view.doc)
            .filter(|&n| ready && self.view.focusable(n) && self.view.visible_bounds(n).is_some());
        let next = item.or_else(|| self.find_id(&target.fallback));
        self.view.focus(next, visible);
        true
    }
}
