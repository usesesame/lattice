# Lattice

Lattice is a native Rust desktop UI framework with real CSS styling, Flexbox and Grid layout, text shaping, incremental DOM reconciliation, accessibility, and explicit handling of sensitive input.

## Status

Lattice is experimental. It opens windows on Linux Wayland and has initial Windows and macOS support. The [new hosts](PLATFORMS.md) handle drawing, input, resizing and scheduled work. They connect the accessibility tree to Windows UI Automation and macOS accessibility and follow light and dark mode. Both hosts support text clipboard transfers, reduced motion and caret preferences. See the [Windows](PLATFORMS.md#check-the-windows-clipboard) and [macOS](PLATFORMS.md#check-the-macos-clipboard) checks. Use fictional data for testing.

## Architecture

- **DOM and reconciliation**: `src/dom.rs` and `src/ui.rs` provide an explicit retained document tree, keyed patching, and `ui::memo` so large lists rebuild only changed rows.
- **CSS and incremental restyle**: `src/css/` and `src/style/` parse a defined CSS subset, resolve custom properties, media queries, pseudo-elements, and state selectors, and restyle only affected subtrees on mutations.
- **Layout and visibility**: `src/layout/` integrates vendored Taffy for Block, Flex, and Grid layout with Parley and Skrifa text measurement, `content-visibility: auto` skipping, and incremental scroll layout splicing.
- **Paint, damage, GPU and CPU rendering**: `src/paint.rs`, `src/damage.rs`, `src/raster.rs`, and `src/gpu/` build a clipped display list, render via `wgpu` WGSL signed-distance-field shaders with a bounded `R8Unorm` atlas for glyphs, SVG masks and small pictures and pooled offscreen layers, and keep CPU `Canvas` as the deterministic pixel reference and fallback via `wl_shm` on Wayland or `softbuffer` on Windows and macOS. Disable the default `gpu` feature with `--no-default-features` for pure CPU builds.
- **Accessibility and sensitive input**: `src/view/access.rs` exposes an AccessKit tree, while `src/secret.rs` and `src/field.rs` keep masked password values in zeroized `Secret` storage out of debug output, accessibility trees, and IME surrounding text.

Unsupported CSS declarations and malformed rules are reported through diagnostics rather than silently panicking.
See [desktop CSS support](CSS.md) for the stylesheet audit, wrapping examples and rendering limits.

## Form controls

Run the [reading preferences example](examples/controls.rs) with `cargo run --locked --release --example controls`. Append `-- dark` for the dark palette. The sample updates as you change text size, typeface, spacing or the author line.

```rust
el("input").id("size").range(14., 28., 1., size).on_input(Msg::Size)
el("input").radio("typeface", serif).on_click(Msg::Serif(true))
el("input").switch(spacing).on_click(Msg::Spacing)
el("input").checkbox(byline, false).on_click(Msg::Byline)
```

The program owns each value. Render the new value in response to the message. A range takes minimum, maximum, step and current value. Its input message carries a numeric string. Use `appearance: auto` or `accent-color` and set the input dimensions in CSS. Wrap a control in a label or use a label with `for` and a unique control ID. See [control behavior](CSS.md#native-form-controls) for keyboard, touch and accessibility details.

### Picking one value

Run the [ferry timetable](examples/picker.rs) with `cargo run --locked --release --example picker`. Append `-- dark` for the dark palette. Choose a destination and service to change the departure board.

Keep a `ui::Picker<T>` in your program and the selected value in your model. Give the picker a unique ID and each choice a distinct value. This example uses a `Msg::Day(PickerEvent)` variant.

```rust
let days = Picker::new("days", "Service", [
    Choice::new(false, "Weekdays"),
    Choice::new(true, "Weekends"),
]);
```

In `view`, mount the trigger before the popup. Keep both in the same modal when using a dialog. Use CSS to style the trigger, list and options by role. You can append an icon to the trigger and use `view_with` to decorate each option.

```rust
let day = self.days.view(Some(&self.weekend), Msg::Day);
el("main").child(day.trigger).children(day.popup)
```

In the update handler, apply the returned value only when a choice commits.

```rust
if let Some(next) = self.days.update(event, cx) {
    self.weekend = next;
}
```

Use `Choice::disabled` for unavailable entries. Call `set_disabled(true)` to disable the control or `dismiss()` before hiding it. Replace the picker when the choices change. It rejects events from earlier openings and replaced instances. The list mounts every option while open. Use a virtual list for large collections.

Enter, Space or an arrow opens the list. Type a prefix, repeat an initial to cycle, or use the arrow, page, Home and End keys. Enter and Space commit. Escape cancels. Tab cancels and moves on.

## Scheduling work

A program receives a typed `Context<Self::Msg>` in `update`. Send a message from a worker or an executor with a clone of `cx.sender()` or `runtime.sender()`. Use `cx.after(delay, message)` for a single delivery and `cx.every(interval, make_message)` for a repeating timer. Both return a result with a timer ID. Cancel the previous ID with `cx.cancel(id)` before replacing a debounce.

The queue accepts 1,024 messages and the runtime accepts 256 timers. A full or closed queue rejects the send and drops the message. Each pump processes up to 32 queued messages and 32 due timers. A late repeating timer fires once and starts its next interval from the pump time. Headless callers can use `runtime.advance(duration)` or `runtime.pump(instant)`. Custom window wrappers should forward the `App` methods as in [task picker](examples/task_picker.rs), including the reply from `tick`.

## Virtual lists

Use `ui::virtual_list(count, RowHeight::Fixed(48.0), build_row)` in a program. Give the list a constrained height, vertical scrolling and a single column with start alignment. Use CSS row gaps for spacing. Each call to `build_row` receives a zero-based index and returns an element or memo. Use `.list_keys(key_at, index_of)` with unique stable numeric keys for insertion, deletion and filtering. Without these functions, indices identify rows.

Use `RowHeight::Uniform` when CSS gives every row the same height. It replaces the initial estimate with the first mounted row's measured height for the entire list.

`RowHeight::Estimated` uses the estimate for unseen rows and keeps up to 4,096 measurements. Call `View::set_row_height` to report a known change outside the window. Use `View::scroll_to_index` to reveal a row. The list limits the logical count to 16,777,216, row heights to 1 through 65,536 CSS pixels, overscan to 64 rows per side and the mounted window to 2,048 rows. Only mounted rows have DOM and AccessKit nodes. Give nested controls and their ancestors stable keys or IDs for focus restoration. Prepending at scroll offset zero keeps the list at the top. Keep editable state in the program if it needs to survive unmounting.

### Selecting across virtual rows

The [field journals](examples/collection.rs) example keeps the detail key separate from a `Selection`. Click a checkbox, extend with Shift and the arrow keys, select all with Ctrl+A or clear with Escape. Open a journal with Enter to reverse the order or remove it.

Build a `CollectionOrder` once per display order. Pass the same order to the list and the selection. Only the keys and a reverse index need to cover the whole result set.

```rust
use latticeui::ui::{CollectionOrder, Selection, SelectionChange};

let order = CollectionOrder::new(1, vec![91, 17, 52]).unwrap();
let mut selection = Selection::default();
let revision = order.revision();
assert!(selection.apply(&order, revision, SelectionChange::Toggle(52)));
assert!(selection.apply(&order, revision, SelectionChange::Extend(91)));
assert_eq!(selection.keys().len(), 3);
```

Use `.collection(&order, columns)` on the virtual list. Give each item a stable key that you never reassign. Advance the revision on reorder or filtering and capture it with each message. Construction rejects duplicate keys. `from_lookup` also checks each reverse lookup. A stale revision or missing target returns false without changing selection.

`Focus` moves the cursor. `Toggle` and `Replace` also set the anchor. `Extend` replaces the set with the inclusive range in display order. Without an anchor it starts from focus. If the starting key is absent it starts at the target. `All` replaces the set with this order and `Clear` empties it. Both reset the anchor and keep focus. Use `matching` for the visible result count and `retain` when keys are permanently removed. A filter alone leaves hidden keys selected. Include each row's own checked bits in its memoization dependencies.

### Returning to a collection

Run the [field journals example](examples/collection.rs). It uses system fonts and 10,000 fictional journals. Choose list or grid, focus a journal with Tab and try End, Enter and Escape. From detail you can reverse the order or remove the journal.

```sh
cargo run --locked --release --example collection -- light
```

Build one virtual row per group of items. On the list, set a unique ID and use `.collection_keys(item_count, columns, revision, key_at, position_of)` in place of `.list_keys`. The two functions work with zero-based item positions across all columns. Give each item a unique stable numeric key. Return `None` for missing keys. The runtime checks the reverse lookup against the forward lookup. Give each focusable control a unique ID.

When opening detail, call `cx.remember_item("books", key)` in the update that replaces the collection. The runtime reads the old visible row before patching. When returning, call `cx.focus_item("books", key, &format!("book-{key}"), "mode")` in the update that builds the collection. The last focus request wins. The runtime resolves the key in the current data and looks for the control inside that row. A missing item or control sends focus to the fallback ID. To reveal an item in an already mounted list, call `runtime.focus_item` with the same arguments and a boolean for visible focus.

Each runtime keeps one return position. A new save replaces it and a return consumes it. Call `cx.forget_item()` on lock or when leaving the collection. Replacing the document invalidates the position. It holds offsets, layout parameters, a container handle and size when available, and at most 4,096 row measurements. It holds no row builders, controls or images.

Change the revision whenever item order, membership, content or surrounding layout can change row geometry. Changes to columns, row height mode, viewport, media settings, style generation, font generation or scale also invalidate saved measurements. With matching geometry the runtime restores the row offset and horizontal scroll within the scroll limits. Otherwise it reveals the current row using fresh measurements.

Use `.memoize_rows(dependency)` for expensive builders. Include every input to the row in the equality comparison, including the keys, visible state, text and values captured by handlers. An equal dependency reuses the mounted row and its handlers. Unmounting releases them.

## Modal dialogs

Run the [journal dialog](examples/dialog.rs) with `cargo run --locked --release --example dialog`. It uses system fonts. Return the dialog as a keyed child of the window root while it is open.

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

The arguments identify the title, initial field, return fallback and dismissal message. Lattice focuses the first available control if the requested field is missing. Tab stays inside. Escape and a window close request send the dismissal message. Remove the dialog on close and Lattice restores the live invoker or the fallback. A menu inside it can use `.overlay` and closes first. Place the backdrop and dialog with CSS. Give the fields a scrollable container and keep the buttons outside that container.

For a confirmation over an editor, keep the editor mounted. Append another keyed modal as its sibling and paint it above the editor. Open dialogs in the same order as their paint order. Only the last opened dialog accepts input and appears in the accessibility tree. Closing it restores its invoker in the editor. If that control disappeared, Lattice tries the confirmation's fallback in the editor. Removing both dialogs together returns focus to the original page.

In the journal example, change the name and press Escape. Press Escape again to keep editing. Ctrl+L ends the session at either level. To try a reset from a host thread, run `cargo run --locked --release --example dialog -- dark --reset-after=10` and leave the dialog open. The timer starts again when you start a new session.

Use a password input with `.secret_value` and `.on_secret_input` for sensitive text. Keep validation and save authorization in the program. Clear drafts when dismissing the dialog and in `Program::document_retired` for document replacement and shutdown.

Lattice caches the text it has shaped. Call `Context::forget_text` when a visible secret is hidden, so the caches and the last layout drop it even while the window is minimized. A session reset does this itself. Forgotten text, document nodes and drawn pixels are freed without being wiped, so an app that shows secrets should install a global allocator that wipes memory as it is freed.

Wrap the `Runtime` in your own `App` and return true from `App::excluded_from_capture` to keep a window out of screenshots on Windows. Lattice sets this before it shows the window and returns an error without showing it if Windows refuses. Other systems ignore it.

## Editing text

Run `cargo run --locked --release --example editing`. Add `-- dark` for the dark palette. The example saves one entry in memory until the window closes.

```rust
el("textarea")
    .key(document_id)
    .attr("value", notes)
    .attr("maxlength", "20000")
    .edit_history()
    .on_input(Msg::Notes)
```

A textarea wraps long lines at spaces or grapheme boundaries. Only explicit line breaks enter the value. Set `.attr("wrap", "off")` for horizontal scrolling. Home and End move within a visible line. Ctrl+Home and Ctrl+End reach the ends of the value. Shift extends a selection. The wheel scrolls through lines without moving the caret. Page Up and Page Down move by one field height.

Use `.edit_history()` only for ordinary controlled text with its own `.on_input` handler. Ctrl+Z proposes an undo. Ctrl+Shift+Z and Ctrl+Y propose a redo. The program accepts a proposal by returning that value in its next view. A rejected proposal leaves the history in place. Adjacent typing or deletion groups until a move, a change of operation or a pause longer than one second.

History is off by default. Lattice keeps at most 64 earlier or later values and a total of 1 MiB of text buffers per enabled field. A larger value clears both directions. Masked inputs, secret values and secret callbacks cannot opt in. Changing a value outside the edit, changing editing permissions, removing the field or ending the session drops the history. Give each document a distinct field key even if two documents have identical text.

## Ending a session

Call `cx.reset_session()` when a program ends its session. Replace the model's private data in that update and request focus for the new screen after the reset. The runtime drops queued work, timers, pending clipboard requests and field state. It calls `Program::document_retired` before rebuilding the view with fresh control identities. The window keeps its size, settings and clock. Calling reset twice in the same update has no additional effect.

The runtime calls `Program::document_root` on startup and after retiring a session. Return a fresh root element with any required theme or language attributes. Old document attributes are discarded.

Give a trusted host a separate signal with `let end = runtime.reset_sender();`. The host calls `end.send(Msg::End)` once. The request wakes the window and takes priority even when the ordinary worker queue is full. Lattice starts the reset before delivering that message with `cx.from_input()` false. Old senders return `ScheduleError::Closed`. Inside the window loop, use `cx.reset_sender()` to arm the host for the next session. Obtain fresh worker senders with `cx.sender()`. A running callback can finish. The application still owns cancellation of external work, authorization and any data held outside the runtime.

To expire an inactive session, return a duration and a reset message from your program.

```rust
fn idle_reset(&self) -> Option<(std::time::Duration, Msg)> {
    self.signed_in.then_some((std::time::Duration::from_secs(300), Msg::End))
}
```

The runtime arms the deadline when the program enables it. A key press, pointer press, touch down, scroll, accepted accessibility action or input method edit renews it. Key repeats, pointer motion, window focus changes and worker messages leave it alone. On expiry the runtime resets the session before sending the message. An explicit host reset takes priority. Return `None` on the signed out screen. A policy that remains enabled after reset waits for fresh activity before starting again.

On Wayland, `latticeui::platform::LastInput` tells how long the computer has gone without input, so that work in other apps can renew the deadline through `Context::used_elsewhere`. Call `LastInput::watch()` at startup and `idle_for()` when you need the answer. It never reads what was typed or where the pointer is. Without an answer it returns `None`.

It asks the desktop to report 20 seconds without input, and every four seconds whether it still answers. While no report comes, someone used the computer within about the last 20 seconds, and `idle_for()` counts from the start of them. So it reads 20 to 26 seconds while someone is at the computer. Once they leave, it is up to six seconds too long.

It can also be too short, because a desktop that pauses counts input from when it continues and reports late. The answer can then be too short by more than the pause itself, because the delay before the report counts too. One pause at the last input and another when the report is due can together make it up to 12 seconds too short. This assumes that a desktop that continues sends a report that is due within four seconds.

There is no answer once more than six seconds have passed since the last answered question was sent. Those six seconds include the wait before the next question, so a pause of less than six seconds can be enough. Watching then starts over. It also starts over when the seat or the notifier goes away or the seat gains or loses its keyboard, pointer or touch. Then, and after `watch()`, the first answer usually comes after about 28 seconds, and only if someone uses the computer. A second keyboard or mouse that leaves the seat's kinds of devices the same is not seen. Time asleep is left out, and only one seat is watched.

This needs version 2 of `ext_idle_notifier_v1`, which leaves out films and calls that keep the screen awake. On X11 there is no answer.

On Windows and Linux, opt in before starting the window. Windows uses a [separate listener](PLATFORMS.md#check-windows-session-locking) for session and power changes. Linux subscribes to logind on the system bus for the session that owns this process. Apps started by the Linux user manager can opt into `Monitor::system_or_user_display()`. If the process has no session, this accepts only the caller's single local Wayland or X11 login. Starting or ending any login session on the system, or changing the display, ends fallback monitoring and blocks access until restart. If monitoring is required, handle a startup error before showing private data.

```rust
let monitor = latticeui::platform::session::Monitor::system()?;
let gate = monitor.gate();
runtime.watch_session(monitor, || Msg::End);
```

A lock request, a change to the locked or active state, sleep and resume reset the session. Releasing a block never signs the user in. After the service disappears, the session ends or the monitor loses its connection, input stays blocked until the application starts a new monitor and runtime. A custom `App` wrapper must forward `session_monitor`, `connect` and `shutdown` along with the runtime events and deadlines.

A host that already tracks session state can use `Monitor::from_host(HostState::Blocked)` on any platform. Keep the returned `HostSession` with the trusted event source. Call `notify(HostState::Active)` only after confirming the session is active and unlocked. Call `notify(HostState::Blocked)` on lock, disconnect, sleep or uncertainty. Every notification retires the previous generation. Dropping either end permanently revokes its permits.

For work that can outlive a session, capture a nonempty `gate.generation()` when accepting the job. Check that the same generation is still active before admitting a write or returning a result. A pending reset invalidates it even before the UI thread wakes. The Wayland, Windows and macOS presenters check for pending resets before submitting a frame. A notification cannot recall a submitted frame or undo an admitted write.

Set `LATTICE_WATCH_SESSION=1` to try this in the Windows or Linux preview. The preview exits if it cannot establish monitoring. Linux monitor tests launch a temporary private bus with `dbus-daemon`.

A custom host calls `tick` with its monotonic clock before dispatching input and wakes at `task_deadline`. This measures activity in one window. Use the host reset signal for system lock or suspend.

Custom window hosts must honor `Reply::session_reset` from events and ticks. Discard old input until the new view has been presented. Continue handling window size, focus, settings and close requests. The Wayland host also cancels key repeat, pending text composition and clipboard transfers, and releases a sensitive clipboard source it still owns. It cannot revoke copies a recipient already read.

## Context requests and floating menus

Run the [Notes example](examples/context_menu.rs) with no external assets.

```sh
cargo run --locked --release --example context_menu
```

Attach `.on_context(Msg::Open)` to a control. The nearest eligible handler gets a `view::ContextRequest` with a live node handle, source and logical viewport coordinates. Secondary clicks and touch holds use the press point. Menu, Shift+F10 and AccessKit ShowContextMenu use the visible center. Keep the application identity with the request and key each new menu. Check the identity again before acting. `Context::from_input()` distinguishes direct action delivery from timers and worker messages.

Add `.overlay(Anchor::Context(request), Msg::Close)` after styling the menu. Use `Anchor::Element(id)` for a mounted trigger or `Anchor::Point(x, y)` for an independent point. Keep one overlay in the document. Remove it in the close handler. Call `cx.focus` with the first item's ID on open. Closing restores the live trigger unless the program chooses another focus target. For a point anchor, choose the return target explicitly. Pointer focus stays logical until the next keyboard interaction.

Outside presses, focus loss, Tab and Escape dismiss the menu. To switch between menus in one click or tap, give their trigger buttons the same nonempty `data-overlay-group` value and use `Anchor::Element`. The other button receives its normal press and release, so its click handler can replace the open menu. Tab continues in its original direction. Arrow Up and Down, Home, End, Page Up, Page Down and typed prefixes move between enabled menu items and options. Handle submenu keys with `.on_key`. A second secondary click on another eligible control can replace the menu. An invalid trigger suppresses paint and accessibility and requests dismissal on the next input.

A single touch can tap or hold for 500 ms within eight logical pixels of its starting point. Crossing that radius cancels the tap and hold even after returning. A mouse press ends the same way when the pointer leaves its control. A host that merges waiting mouse moves sends the skipped places as `PointerPassed`, so the press still counts them. Text selection and scrollbar dragging take precedence. A second contact, a button chord, wheel input, leave, focus loss, resize, seat loss or cancellation interrupts pending activation. The engine tracks at most 16 contacts and one hold deadline. A contact overflow blocks new touches until cancellation or reset. Custom hosts must drive `App::tick` and `App::task_deadline`. Headless tests can advance the runtime clock directly.

## Running examples

Run the standalone task picker on Linux Wayland, Windows or macOS. It needs no external assets.

```sh
cargo run --locked --release --example task_picker
```

The task picker follows the system theme on Windows and macOS. Pass `light` or `dark` to choose a theme, or press Ctrl+T on Windows and Linux or Command+T on macOS to change it. Windows tries Vulkan and then DirectX 12. Linux uses Vulkan and macOS uses Metal. The task picker falls back to CPU rendering if it runs out of usable GPUs. Set `LATTICE_RENDERER=cpu` to force CPU rendering. The [platform guide](PLATFORMS.md) explains how to check which backend presented a frame.

Run the smaller card grid example:

```sh
cargo run --locked --release --example window
```

### Sesame vault preview

The [native desktop package](apps/sesame/README.md) contains the screens, sample data and vault adapters. The [platform guide](PLATFORMS.md#run-the-sesame-preview-on-windows-or-macos) covers startup on Windows and macOS. It depends on Lattice. Run `cargo test --locked -p latticeui` to test the framework alone.

Set `SESAME_UI` to a local desktop checkout with the opening screen and vault grid styles in `src/app.css`, `design/tokens.css` and the matching fonts in `design/fonts`. The native example builds its own controls and uses fictional accounts. Run one scene at a time from the Lattice root.

```sh
export SESAME_UI=/path/to/sesame-desktop
cargo run --locked --release --example sesame_preview -- light grid 1260x772
cargo run --locked --release --example sesame_preview -- dark long-grid 1260x772
cargo run --locked --release --example sesame_preview -- dark locked 1260x772
cargo run --locked --release --example sesame_preview -- light long-grid 1280x800 10000
```

The small grid has 14 accounts. Search for `google` and choose Work to distinguish the two accounts. The long grid has 2,000 accounts. Try `northwind`, then change the sort order or switch to List view. The window uses one column at 960 CSS pixels or narrower and remembers your wide layout.

Press `/` or `Ctrl+K` outside a text field to search the whole vault from any unlocked page. In the vault, `Ctrl+F` keeps your filters. On a Mac use Command in place of Ctrl. Press Down to focus the first match, then use the arrows, Home or End. Enter opens the focused account and Escape returns to it. You can also start in `list`, `long-list`, `search`, `empty`, `detail` or `long-detail`. With no scene the preview starts locked. Use only fictional input.

Recently viewed items appear above the open item. Locking clears this history.

Choose Add or open an account and choose the pencil to edit it. A blank password on an edit keeps the old password. The preview saves fictional changes in memory. Enter an invalid website such as `file:///example` to try a failed save. Cancel or press Escape to discard changes or keep editing.

Right-click a card or list row, hold it, or focus it and press Menu or Shift+F10. Choose Open details, toggle the star or select Move to folder. Right opens the folder choices. Left or Escape goes back and Escape closes the menu. Changes stay in memory. Clipboard commands remain in the detail view.

The optional final argument for `long-grid` and `long-list` accepts `100`, `2000` or `10000`. Set `LATTICE_PREVIEW_LARGE_TEXT=1` for a 20 pixel root font or `LATTICE_PREVIEW_REDUCED_MOTION=1` to reduce motion.

Choose Select and click a card, then Shift-click another card or use Shift with the arrows. The count includes hidden selections. Select all or Ctrl+A replaces them with every match, including unmounted accounts. Repeat to clear. In a text field Ctrl+A selects text. Favourite, Move, Tag and Delete act on the counted accounts. Move and Tag require submission and Delete requires confirmation. Escape closes the destination menu first, then the editor, then selection. A completed action focuses the last focused account if it still matches, otherwise the search field.

Press `Ctrl+L` to lock and `Ctrl+T` to switch themes. Try the sidebar, the collection buttons, the grid and list switch, or General and Data in Settings. Their highlights follow the selected button. Keyboard navigation shows a focus outline. The opening scene and highlights respect reduced motion.

## Testing and checks

On Debian or Ubuntu, install `pkg-config`, `libfontconfig1-dev`, `libxkbcommon0`, `xkb-data`, `fonts-dejavu-core`, and `mesa-vulkan-drivers` before building and running tests.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --all-targets --no-default-features -- -D warnings
cargo clippy --locked --all-targets --features bench-metrics -- -D warnings
cargo test --locked --release --no-fail-fast
cargo test --locked --release --no-default-features --no-fail-fast
cargo test --locked --release --features bench-metrics --no-fail-fast
```

## Benchmarks

See [BENCHMARK.md](BENCHMARK.md) for how to run the reproducible release benchmark against pinned Sesame preview assets without relying on a private cache.

## Security

See [SECURITY.md](SECURITY.md) for vulnerability reporting and scope.

## License

Lattice is licensed under the [MIT License](LICENSE). Third-party vendored code in `vendor/taffy` is also licensed under MIT.
