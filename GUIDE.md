# Build an app with Lattice

You have seen [a whole app on one page](README.md#a-whole-app-on-one-page). This guide adds the parts a real
app needs. Each one comes with an example you can run.

| I want to | Go to | Run |
| --- | --- | --- |
| Use sliders, switches and checkboxes | [Form controls](#form-controls) | `controls` |
| Let people pick from a list | [A dropdown](#a-dropdown) | `picker` |
| Edit longer text, with undo | [Editing text](#editing-text) | `editing` |
| Open a dialog | [Dialogs](#dialogs) | `dialog` |
| Add a right-click menu | [Menus](#menus) | `context_menu` |
| Show thousands of rows | [Long lists](#long-lists) | `task_picker` |
| Select many rows, or come back to the same place | [Selecting](#select-many-rows), [Returning](#come-back-to-the-same-place) | `collection` |
| Do something later or on another thread | [Timers and other threads](#timers-and-other-threads) | `task_picker` |
| Sign people out, or lock with the computer | [Sessions](SESSIONS.md) | `session_check` |

Start an example like this. Most take `-- dark` at the end for the dark look.

```sh
cargo run --locked --release --example controls
```

**One idea behind everything:** your program holds the values. A control tells you what the person did, you
change your data, and the next `view` shows it. Nothing changes on screen by itself.

## Form controls

[The example](examples/controls.rs) is a page of reading preferences that updates as you change it.

```rust
el("input").id("size").range(14., 28., 1., size).on_input(Msg::Size)
el("input").radio("typeface", serif).on_click(Msg::Serif(true))
el("input").switch(spacing).on_click(Msg::Spacing)
el("input").checkbox(byline, false).on_click(Msg::Byline)
```

- A range takes the minimum, maximum, step and current value. Its message carries the new number as text.
- Give controls their size in CSS. Use `appearance: auto` or `accent-color` for their look.
- Give every control a name. Wrap it in a label, or use a label with `for` and the control's unique ID.

[Form controls in CSS](CSS.md#form-controls) explains keys, touch and screen readers.

### A dropdown

[The example](examples/picker.rs) is a ferry timetable. Keep a `Picker` in your program, and the chosen value in
your data:

```rust
let days = Picker::new("days", "Service", [
    Choice::new(false, "Weekdays"),
    Choice::new(true, "Weekends"),
]);
```

Show the button first and the list after it:

```rust
let day = self.days.view(Some(&self.weekend), Msg::Day);
el("main").child(day.trigger).children(day.popup)
```

Then take the value when someone chooses. `Msg::Day` carries a `PickerEvent`.

```rust
if let Some(next) = self.days.update(event, cx) {
    self.weekend = next;
}
```

Good to know:

- Each picker needs a unique ID, and each choice its own value. In a dialog, keep the button and the list in the
  same dialog.
- `Choice::disabled` greys out one choice, and `set_disabled(true)` the whole control. Call `dismiss()` before you
  hide it.
- When the choices change, make a new picker. It ignores clicks that were meant for the old one.
- Style the button, list and options by their role in CSS. `view_with` lets you decorate each option.
- An open list builds every choice. For a very long one, use a [long list](#long-lists).

It works from the keyboard too. Enter, Space or an arrow opens it. Arrows, Page Up, Page Down, Home, End and typing the
first letters move. Enter and Space choose, Escape cancels, and Tab cancels and moves on.

## Editing text

[The example](examples/editing.rs) is a small journal that keeps one entry until you close it.

```rust
el("textarea")
    .key(document_id)
    .attr("value", notes)
    .attr("maxlength", "20000")
    .edit_history()
    .on_input(Msg::Notes)
```

Long lines wrap by themselves, and only real line breaks end up in the value. Use `.attr("wrap", "off")` to scroll
sideways instead.

**Undo** is off until you call `.edit_history()`. Ctrl+Z then sends you the earlier text through `.on_input`, and
Ctrl+Shift+Z or Ctrl+Y the later one. Show that text in your next view to accept it. Letters typed in a row count as
one step, until the person moves, does something else or pauses for more than a second.

- Give every document its own key, even if two hold the same text. Otherwise undo could bring back text from the
  wrong one.
- Undo and redo of a field share 64 steps and 1 MiB of text. A bigger value clears the history.
- The history also goes when you change the value yourself, change whether the field can be edited, remove it or end
  the session.
- Password fields, secret values and secret callbacks can't have a history.

Home and End move inside the visible line, and Ctrl+Home and Ctrl+End go to the start and end of the text. Shift selects.
Page Up and Page Down move by the height of the field, and the wheel scrolls without moving the caret.

## Dialogs

[The example](examples/dialog.rs) renames a journal. While the dialog is open, return it as a child of the window root
with its own key:

```rust
el("section")
    .key("rename-dialog")
    .modal("heading", "name", "rename", Msg::Cancel)
    .child(el("h2").id("heading").text("Rename journal"))
    .child(el("input").id("name").attr("aria-label", "Journal name")
        .attr("value", draft).on_input(Msg::Change))
    .child(el("button").on_click(Msg::Cancel).text("Cancel"))
    .child(el("button").on_click(Msg::Save).text("Save"))
```

`.modal` takes four things: the ID of the title, the field to start in, the control to go back to if the one that opened
the dialog is gone, and the message for closing.

Lattice then keeps Tab inside, and sends your closing message on Escape or when the person closes the window. To close the
dialog, stop returning it. The focus goes back to where it was.

- Place the dialog and the dimmed background with CSS. Let the fields scroll and keep the buttons outside that part.
- A menu inside a dialog can use `.overlay`, and closes first.

**A dialog over a dialog**, such as "Discard changes?", is a second keyed child after the first. Keep the first one there.
Open them in the order they are painted. Only the newest one takes input and is read to screen readers.

Try it in the example: change the name, press Escape, then press Escape again to keep editing.

### Passwords and other secrets

Use a password input with `.secret_value` and `.on_secret_input`. Your program still has to check the value and decide
whether saving is allowed.

- **Clear what was typed** when the dialog closes, and in `Program::document_retired`, which runs when the document is
  replaced or the app stops.
- **Call `Context::forget_text` when a visible secret is hidden.** Lattice remembers text it has drawn, and this makes it
  forget, even in a minimized window. Ending a session does it for you.
- **Forgotten is not wiped.** Lattice frees the memory for text, nodes and pixels without overwriting it. An app that shows
  secrets should use a global allocator that wipes memory as it is freed.
- **Keep the window out of screenshots on Windows** by wrapping the `Runtime` in your own `App` and returning true from
  `App::excluded_from_capture`. If Windows refuses, Lattice returns an error and never shows the window. Other systems ignore
  this.

## Menus

[The example](examples/context_menu.rs) is a list of notes with a right-click menu.

1. Put `.on_context(Msg::Open)` on the thing people click. It is also sent for a long touch, the Menu key, Shift+F10 and
   screen readers.
2. Keep the `ContextRequest` you get, together with what it was about. Give each new menu its own key.
3. Show the menu with `.overlay(Anchor::Context(request), Msg::Close)`, after its styles. Call `cx.focus` with the ID of the
   first item.
4. Stop returning it in your close handler.

**Check again before you act.** The note may have changed or gone while the menu was open. `Context::from_input()` tells you
whether a message came from the person, and not from a timer or another thread.

Other ways to place a menu are `Anchor::Element(id)` under a button and `Anchor::Point(x, y)` anywhere. For a point, choose
yourself where the focus goes afterwards. Only one overlay can be open at a time.

A click outside, leaving the window, Tab and Escape close it. Arrows, Home, End, Page Up, Page Down and typing move between
the items. Handle the keys of a submenu with `.on_key`. If the thing behind the menu is gone, Lattice hides the menu and asks
you to close it at the next input.

To let people jump from one open menu to the next with one click, give both buttons the same `data-overlay-group` and use
`Anchor::Element`.

<details>
<summary>How touch and mouse presses are told apart</summary>

- A touch is a tap, or a hold after 500 ms, as long as it stays within eight logical pixels of where it began. Moving further
  cancels both, even if the finger comes back.
- A mouse press ends when the pointer leaves the control.
- Selecting text and dragging a scrollbar come first.
- A second finger, a second button, the wheel, leaving the window, a resize or a cancelled touch stops what was about to
  happen.
- Lattice follows at most 16 fingers and one hold. More than that blocks new touches until they are cancelled or reset.

If you write your own host, call `App::tick` and `App::task_deadline`, and send the places you skipped as `PointerPassed` when you
merge mouse moves. A test without a window can move the clock itself.

</details>

## Long lists

[The task picker](examples/task_picker.rs) searches 2,000 rows. Only the rows you can see exist, with up to four extra on each side, so a
list of thousands stays quick.

```rust
ui::virtual_list(count, RowHeight::Fixed(48.0), build_row)
```

`build_row` gets the position, counted from zero, and returns an element or a memo. In CSS, give the list a limited height,
vertical scrolling and a single column with start alignment. Use a row gap for spacing.

| If your rows | Use |
| --- | --- |
| have a height you know | `RowHeight::Fixed` |
| are all as high as CSS makes them | `RowHeight::Uniform`. Lattice measures the first one and uses it for all. |
| differ | `RowHeight::Estimated`. Lattice measures the rows it shows and remembers up to 4,096. |

- **Give rows lasting numbers** with `.list_keys(key_at, index_of)` if you add, remove or filter them. Otherwise a row is known
  only by its position.
- **Keep what people type in your program.** A row that scrolls away is gone.
- Give buttons inside a row, and what they are in, lasting keys or IDs, so the focus can come back to them.
- `View::scroll_to_index` shows a row. `View::set_row_height` tells Lattice about a change it can't see.
- `.memoize_rows(dependency)` skips rows that didn't change. Put everything a row uses into the dependency: keys, state, text and
  values its handlers hold. Rows that are equal keep their old handlers.

Limits: 16,777,216 rows, heights from 1 to 65,536 CSS pixels, 64 extra rows on each side and 2,048 rows at once. Screen readers
see only the rows that exist. Adding rows at the top while the list is at the top keeps it there.

### Select many rows

[The field journals](examples/collection.rs) have a list and a grid of 10,000 journals. Click a checkbox, hold Shift with the
arrows, press Ctrl+A for all and Escape for none.

```rust
use latticeui::ui::{CollectionOrder, Selection, SelectionChange};

let order = CollectionOrder::new(1, vec![91, 17, 52]).unwrap();
let mut selection = Selection::default();
let revision = order.revision();
assert!(selection.apply(&order, revision, SelectionChange::Toggle(52)));
assert!(selection.apply(&order, revision, SelectionChange::Extend(91)));
assert_eq!(selection.keys().len(), 3);
```

Make one `CollectionOrder` each time the order changes, and give the same one to the selection and to the list with
`.collection(&order, columns)`.

| Change | What it does |
| --- | --- |
| `Focus` | Moves the cursor |
| `Toggle` | Selects or unselects one row, and starts the next range there |
| `Replace` | Selects only this row, and starts the next range there |
| `Extend` | Selects everything from that start to this row |
| `All`, `Clear` | Selects every row in this order, or none |

- Never give an old key to a new item.
- Raise the revision when you sort or filter, and send it along with each message. A message from before is then refused and
  changes nothing.
- Filtering leaves hidden rows selected. `selection.keys().len() - selection.matching(&order)` is how many. Use `retain` when items are
  gone for good.
- If you use `.memoize_rows`, include each row's own checked state.

### Come back to the same place

Someone opens the 4,000th journal and goes back. They should be where they were.

1. Build one row for each group of items. Give the list a unique ID, and use
   `.collection_keys(item_count, columns, revision, key_at, position_of)` in place of `.list_keys`. Return `None` for a key that
   is missing.
2. When you open an item, call `cx.remember_item("books", key)` in the update that hides the list.
3. When you go back, call `cx.focus_item("books", key, &format!("book-{key}"), "mode")` in the update that shows it again. The last
   name is where the focus goes if the item is gone.

Lattice remembers one place, and uses it once. Call `cx.forget_item()` when you lock the app or leave the list.

Raise the revision whenever the order, the items, their content or the layout around them can change a row's height. If
everything is as it was, the list returns to the exact spot. If not, it shows the item with fresh measurements. To show an item in
a list that is already there, use `runtime.focus_item`.

## Timers and other threads

`update` gets a `Context`. Use it to ask for a message later:

```rust
cx.after(delay, message);
cx.every(interval, make_message);
```

Both return `Result<TimerId, ScheduleError>`. Keep the ID when it works, and handle the error when it doesn't. To wait until someone stops
typing, stop the last timer before you start a new one:

```rust
if let Some(id) = self.waiting.take() {
    cx.cancel(id);
}
match cx.after(delay, Msg::Search) {
    Ok(id) => self.waiting = Some(id),
    Err(_) => self.search_now(),
}
```

From another thread, send with a copy of `cx.sender()` or `runtime.sender()`. The window wakes up by itself.

**A send can fail.** There is room for 1,024 messages and 256 timers. When it is full or the session has ended, the message is
refused and lost, so look at the result.

Each round handles up to 32 messages and 32 timers. A repeating timer that is late fires once, and counts its next wait from
then.

Without a window, call `runtime.advance(duration)` or `runtime.pump(instant)`. If you wrap the `App` yourself, pass on its methods as the
[task picker](examples/task_picker.rs) does, and also the reply from `tick`.
