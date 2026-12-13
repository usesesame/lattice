# Lattice

Lattice is a native Rust desktop UI framework with real CSS styling, Flexbox and Grid layout, text shaping, incremental DOM reconciliation, accessibility, and explicit handling of sensitive input.

## Status

Lattice is early experimental software built on Linux Wayland. Windows and macOS platform backends are not implemented yet. Outside Linux, `platform::run` returns an error, while the headless DOM, style, layout, paint, rasterization, and accessibility layers compile and test normally.

## Architecture

- **DOM and reconciliation**: `src/dom.rs` and `src/ui.rs` provide an explicit retained document tree, keyed patching, and `ui::memo` so large lists rebuild only changed rows.
- **CSS and incremental restyle**: `src/css/` and `src/style/` parse a defined CSS subset, resolve custom properties, media queries, pseudo-elements, and state selectors, and restyle only affected subtrees on mutations.
- **Layout and visibility**: `src/layout/` integrates vendored Taffy for Block, Flex, and Grid layout with Parley and Skrifa text measurement, `content-visibility: auto` skipping, and incremental scroll layout splicing.
- **Paint, damage, and CPU rasterization**: `src/paint.rs`, `src/damage.rs`, and `src/raster.rs` build a clipped display list, merge incremental damage rectangles, and rasterize updated regions into a `Canvas`.
- **Accessibility and sensitive input**: `src/view/access.rs` exposes an AccessKit tree, while `src/secret.rs` and `src/field.rs` keep masked password values in zeroized `Secret` storage out of debug output, accessibility trees, and IME surrounding text.

Unsupported CSS declarations and malformed rules are reported through diagnostics rather than silently panicking.

## Running examples

Run the standalone task picker example on Linux Wayland with no external assets required:

```sh
cargo run --locked --release --example task_picker
```

Pass `dark` as an argument to start in dark mode, or press `Ctrl+T` while running to toggle themes.

Run the smaller card grid example:

```sh
cargo run --locked --release --example window
```

## Testing and checks

On Debian or Ubuntu, install `pkg-config`, `libfontconfig1-dev`, `libxkbcommon0`, `xkb-data`, and `fonts-dejavu-core` before building and running tests.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --all-targets --features bench-metrics -- -D warnings
cargo test --locked --release --no-fail-fast
cargo test --locked --release --features bench-metrics --no-fail-fast
```

## Benchmarks

See [BENCHMARK.md](BENCHMARK.md) for how to run the reproducible release benchmark against pinned Sesame preview assets without relying on a private cache.

## Security

See [SECURITY.md](SECURITY.md) for vulnerability reporting and scope.

## License

Lattice is licensed under the [MIT License](LICENSE). Third-party vendored code in `vendor/taffy` is also licensed under MIT.
