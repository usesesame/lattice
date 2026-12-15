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

`RowHeight::Estimated` uses the estimate for unseen rows and keeps up to 4,096 measurements. Call `View::set_row_height` to report a known change outside the window. Use `View::scroll_to_index` to reveal a row. The list limits the logical count to 16,777,216, row heights to 1 through 65,536 CSS pixels, overscan to 64 rows per side and the mounted window to 2,048 rows. Only mounted rows have DOM and AccessKit nodes. Give nested controls and their ancestors stable keys or IDs for focus restoration. Prepending at scroll offset zero keeps the list at the top. Keep editable state in the program if it needs to survive unmounting.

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
