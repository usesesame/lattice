use super::*;

pub(super) fn node<M: TextMeasure>(rt: &Runtime<Desktop, M>, id: &str) -> Option<usize> {
    let doc = &rt.view().doc;
    doc.descendants(doc.root()).into_iter().find(|&n| {
        doc.element(n)
            .is_some_and(|el| el.id.as_deref() == Some(id))
    })
}

pub fn dispatch<M: TextMeasure>(rt: &mut Runtime<Desktop, M>, event: &Event) -> Reply {
    match event {
        Event::Modifiers(m) => rt.program.shift_click = m.shift,
        Event::Focus(_) => rt.program.shift_click = false,
        _ => {}
    }
    let focused = rt
        .view()
        .focused()
        .and_then(|n| rt.view().doc.element(n))
        .and_then(|el| el.id.as_deref());
    let editing = rt.program.editing() || matches!(focused, Some(SEARCH_ID | "tag-name"));
    if !editing
        && rt.program.bulk.is_some()
        && !rt.program.list.filter_open
        && !rt.program.list.sort_open
        && matches!(event,Event::Key(e) if e.pressed && !e.repeat && (e.modifiers.ctrl || e.modifiers.logo) && !e.modifiers.alt && matches!(e.key,Key::Char('a'|'A')))
        && let Some(n) = node(rt, "select-all")
    {
        return rt.apply(vec![latticeui::view::Action::Click(n)]);
    }
    if matches!(event,Event::Key(e) if plain(e) && e.key==Key::Char('/'))
        && rt.program.account_menu.is_none()
        && !rt.program.list.filter_open
        && !rt.program.list.sort_open
        && !editing
        && let Some(search) = node(rt, SEARCH_ID)
    {
        return rt.apply(vec![latticeui::view::Action::Click(search)]);
    }
    let resize_focus = if matches!(event, Event::Resized { .. }) {
        focused.and_then(|id| {
            id.strip_prefix("account-")
                .or_else(|| id.strip_prefix("check-"))?
                .parse::<usize>()
                .ok()
        })
    } else {
        None
    };
    let pointer = matches!(
        event,
        Event::PointerButton {
            button: latticeui::platform::Button::Left,
            pressed: false
        } | Event::TouchUp { .. }
    );
    let visible = !pointer
        && (resize_focus.is_none()
            || rt.view().focused().is_some_and(|n| {
                rt.view()
                    .doc
                    .state(n)
                    .contains(latticeui::dom::State::FOCUS_VISIBLE)
            }));
    let dark = rt.program.dark;
    rt.program.pointer_action = pointer;
    let mut reply = rt.dispatch(event);
    rt.program.pointer_action = false;
    if dark != rt.program.dark {
        apply_theme(rt);
    }

    if rt.program.page != Some(Page::Vault) {
        return reply;
    }
    let Some(i) = resize_focus else {
        return reply;
    };
    rt.focus_item("results", i, &format!("account-{i}"), SEARCH_ID, visible);
    reply.redraw = true;
    reply
}

pub fn start<M: TextMeasure>(runtime: &mut Runtime<Desktop, M>) {
    apply_theme(runtime);
    if runtime.program.page.is_none()
        && let Some(input) = node(runtime, PASSWORD_ID)
    {
        runtime.view_mut().focus(Some(input), true);
    }
}

pub fn apply_theme<M: TextMeasure>(runtime: &mut Runtime<Desktop, M>) {
    runtime.program.markers_dirty = true;
    let dark = runtime.program.dark;
    let view = runtime.view_mut();
    view.stylist.env.dark = dark;
    let root = view.doc.root();
    view.doc.set_attr(
        root,
        "data-theme",
        Some(if dark { "dark" } else { "light" }),
    );
}
