# Lattice

Lattice is a native Rust desktop UI framework with real CSS styling, Flexbox and Grid layout, text shaping, incremental DOM reconciliation, accessibility, and explicit handling of sensitive input.

## Status

Lattice is early experimental software built on Linux Wayland. Windows and macOS platform backends are not implemented yet. Outside Linux, `platform::run` returns an error, while the headless DOM, style, layout, paint, rasterization, and accessibility layers compile and test normally.

## Architecture

- **DOM and reconciliation**: `src/dom.rs` and `src/ui.rs` provide an explicit retained document tree, keyed patching, and `ui::memo` so large lists rebuild only changed rows.
- **CSS and incremental restyle**: `src/css/` and `src/style/` parse a defined CSS subset, resolve custom properties, media queries, pseudo-elements, and state selectors, and restyle only affected subtrees on mutations.
- **Layout and visibility**: `src/layout/` integrates vendored Taffy for Block, Flex, and Grid layout with Parley and Skrifa text measurement, `content-visibility: auto` skipping, and incremental scroll layout splicing.
- **Paint, damage, GPU and CPU rendering**: `src/paint.rs`, `src/damage.rs`, `src/raster.rs`, and `src/gpu/` build a clipped display list, render via `wgpu` WGSL signed-distance-field shaders with a bounded `R8Unorm` glyph and SVG mask atlas and pooled offscreen layers, and keep CPU `Canvas` as the deterministic pixel reference and automatic `wl_shm` fallback. Disable the default `gpu` feature with `--no-default-features` for pure CPU builds.
- **Accessibility and sensitive input**: `src/view/access.rs` exposes an AccessKit tree, while `src/secret.rs` and `src/field.rs` keep masked password values in zeroized `Secret` storage out of debug output, accessibility trees, and IME surrounding text.

Unsupported CSS declarations and malformed rules are reported through diagnostics rather than silently panicking.
See [desktop CSS support](CSS.md) for the stylesheet audit, wrapping examples and rendering limits.

## Scheduling work

A program receives a typed `Context<Self::Msg>` in `update`. Send a message from a worker or an executor with a clone of `cx.sender()` or `runtime.sender()`. Use `cx.after(delay, message)` for a single delivery and `cx.every(interval, make_message)` for a repeating timer. Both return a result with a timer ID. Cancel the previous ID with `cx.cancel(id)` before replacing a debounce.

The queue accepts 1,024 messages and the runtime accepts 256 timers. A full or closed queue rejects the send and drops the message. Each pump processes up to 32 queued messages and 32 due timers. A late repeating timer fires once and starts its next interval from the pump time. Headless callers can use `runtime.advance(duration)` or `runtime.pump(instant)`. Custom window wrappers should forward the `App` methods as in [task picker](examples/task_picker.rs), including the reply from `tick`.

## Virtual lists

Use `ui::virtual_list(count, RowHeight::Fixed(48.0), build_row)` in a program. Give the list a constrained height, vertical scrolling and a single column with start alignment. Use CSS row gaps for spacing. Each call to `build_row` receives a zero-based index and returns an element or memo. Use `.list_keys(key_at, index_of)` with unique stable numeric keys for insertion, deletion and filtering. Without these functions, indices identify rows.

Use `RowHeight::Uniform` when CSS gives every row the same height. It replaces the initial estimate with the first mounted row's measured height for the entire list.

`RowHeight::Estimated` uses the estimate for unseen rows and keeps up to 4,096 measurements. Call `View::set_row_height` to report a known change outside the window. Use `View::scroll_to_index` to reveal a row. The list limits the logical count to 16,777,216, row heights to 1 through 65,536 CSS pixels, overscan to 64 rows per side and the mounted window to 2,048 rows. Only mounted rows have DOM and AccessKit nodes. Give nested controls and their ancestors stable keys or IDs for focus restoration. Prepending at scroll offset zero keeps the list at the top. Keep editable state in the program if it needs to survive unmounting.

### Returning to a collection

Run the [field journals example](examples/collection.rs) on Wayland. It uses system fonts and 10,000 fictional journals. Choose list or grid, focus a journal with Tab and try End, Enter and Escape. From detail you can reverse the order or remove the journal.

```sh
cargo run --locked --release --example collection -- light
```

Build one virtual row per group of items. On the list, set a unique ID and use `.collection_keys(item_count, columns, revision, key_at, position_of)` in place of `.list_keys`. The two functions work with zero-based item positions across all columns. Give each item a unique stable numeric key. Return `None` for missing keys. The runtime checks the reverse lookup against the forward lookup. Give each focusable control a unique ID.

When opening detail, call `cx.remember_item("books", key)` in the update that replaces the collection. The runtime reads the old visible row before patching. When returning, call `cx.focus_item("books", key, &format!("book-{key}"), "mode")` in the update that builds the collection. The last focus request wins. The runtime resolves the key in the current data and looks for the control inside that row. A missing item or control sends focus to the fallback ID. To reveal an item in an already mounted list, call `runtime.focus_item` with the same arguments and a boolean for visible focus.

Each runtime keeps one return position. A new save replaces it and a return consumes it. Call `cx.forget_item()` on lock or when leaving the collection. Replacing the document invalidates the position. It holds offsets, layout parameters, a container handle and size when available, and at most 4,096 row measurements. It holds no row builders, controls or images.

Change the revision whenever item order, membership, content or surrounding layout can change row geometry. Changes to columns, row height mode, viewport, media settings, style generation, font generation or scale also invalidate saved measurements. With matching geometry the runtime restores the row offset and horizontal scroll within the scroll limits. Otherwise it reveals the current row using fresh measurements.

Use `.memoize_rows(dependency)` for expensive builders. Include every input to the row in the equality comparison, including the keys, visible state, text and values captured by handlers. An equal dependency reuses the mounted row and its handlers. Unmounting releases them.

## Context requests and floating menus

Run the [Notes example](examples/context_menu.rs) on Wayland with no external assets.

```sh
cargo run --locked --release --example context_menu
```

Attach `.on_context(Msg::Open)` to a control. The nearest eligible handler gets a `view::ContextRequest` with a live node handle, source and logical viewport coordinates. Secondary clicks and touch holds use the press point. Menu, Shift+F10 and AccessKit ShowContextMenu use the visible center. Keep the application identity with the request and key each new menu. Check the identity again before acting. `Context::from_input()` distinguishes direct action delivery from timers and worker messages.

Add `.overlay(Anchor::Context(request), Msg::Close)` after styling the menu. Use `Anchor::Element(id)` for a mounted trigger or `Anchor::Point(x, y)` for an independent point. Keep one overlay in the document. Remove it in the close handler. Call `cx.focus` with the first item's ID on open. Closing restores the live trigger unless the program chooses another focus target. For a point anchor, choose the return target explicitly. Pointer focus stays logical until the next keyboard interaction.

Outside presses, focus loss, Tab and Escape dismiss the menu. Tab continues in its original direction. Arrow Up and Down, Home, End and an initial letter move between enabled menu items and options. Handle submenu keys with `.on_key`. A second secondary click on another eligible control can replace the menu. An invalid trigger suppresses paint and accessibility and requests dismissal on the next input.

A single touch can tap or hold for 500 ms within eight logical pixels of its starting point. Crossing that radius cancels the tap and hold even after returning. Text selection and scrollbar dragging take precedence. A second contact, a button chord, wheel input, leave, focus loss, resize, seat loss or cancellation interrupts pending activation. The engine tracks at most 16 contacts and one hold deadline. A contact overflow blocks new touches until cancellation or reset. Custom hosts must drive `App::tick` and `App::task_deadline`. Headless tests can advance the runtime clock directly.

## Running examples

Run the standalone task picker example on Linux Wayland with no external assets required:

```sh
cargo run --locked --release --example task_picker
```

Pass `dark` as an argument to start in dark mode, or press `Ctrl+T` while running to toggle themes. Set `LATTICE_RENDERER` to `auto`, `gpu`, or `cpu` to control Wayland rendering, defaulting to `auto` with automatic fallback to CPU `wl_shm`.

Run the smaller card grid example:

```sh
cargo run --locked --release --example window
```

### Sesame vault preview

Set `SESAME_UI` to a local desktop checkout with the opening screen and vault grid styles in `src/app.css`, `design/tokens.css` and the matching fonts in `design/fonts`. The native example builds its own controls and uses fictional accounts. Run one scene at a time from the Lattice root.

```sh
export SESAME_UI=/path/to/sesame-desktop
cargo run --locked --release --example sesame_preview -- light grid 1260x772
cargo run --locked --release --example sesame_preview -- dark long-grid 1260x772
cargo run --locked --release --example sesame_preview -- dark locked 1260x772
```

The small grid has 14 accounts. Search for `google` and choose Work to distinguish the two accounts. The long grid has 2,000 accounts. Try `northwind`, then change the sort order or switch to List view. The window uses one column at 960 CSS pixels or narrower and remembers your wide layout.

Press `/` or `Ctrl+K` to search. Press Down to focus the first match, then use the arrows, Home or End. Enter opens the focused account and Escape returns to it. You can also start in `list`, `long-list`, `search`, `empty`, `detail` or `long-detail`. With no scene the preview starts locked. Use only fictional input.

Right-click a card or list row, hold it, or focus it and press Menu or Shift+F10. Choose Open details, toggle the star or select Move to folder. Right opens the folder choices. Left or Escape goes back and Escape closes the menu. Changes stay in memory. Clipboard commands remain in the detail view.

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
