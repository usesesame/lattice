# Sesame preview benchmark

This benchmark measures the real `Preview` application in `examples/shared/sesame.rs` across 100, 2,000 and 10,000 fictional logins using pinned CSS and WOFF2 fonts from Sesame desktop commit `984cfa0`.

## Prepare the pinned assets from a clean checkout

Export only the stylesheet and font files from Sesame desktop at commit `984cfa0` into an empty directory. This requires no private cache and touches no working tree files.

```bash
ASSETS=/tmp/sesame-assets-984cfa0
rm -rf "$ASSETS"
mkdir -p "$ASSETS"
git -C /path/to/sesame-desktop archive 984cfa0 design src/app.css | tar -x -C "$ASSETS"
```

The extracted directory contains `design/tokens.css`, `src/app.css` and the three WOFF2 fonts under `design/fonts/`. The benchmark rejects missing files, empty stylesheets, missing `@font-face` rules and any font loading warning.

## Run the release benchmark

Instrumentation lives behind the opt-in Cargo feature `bench-metrics`, so default builds of `latticeui` and `sesame_preview` carry no timing fields or counters. Run the benchmark from the Lattice repository root:

```bash
cargo run --locked --offline --release --features bench-metrics --example preview_bench -- --assets "$ASSETS"
```

Optional flags:

- `--sizes 100,2000,10000` sets the entry counts.
- `--warmups 2` sets the warmup iterations excluded from reported statistics.
- `--samples 5` sets the measured samples per action and size.
- `--scroll-step 180` sets the vertical wheel distance in CSS pixels.
- `--scale 1.0` sets the display scale factor within `0.25..=4.0`, such as `2.0` for 2x HiDPI.
- `--target cpu` selects `cpu`, `gpu`, or `compare` for paired CPU versus GPU medians and p95.
- `--dark` runs the dark theme instead of the default light theme.

## What is measured

Every action drives the normal `Runtime::dispatch` and `Runtime::draw` event path at 1360 by 860 CSS pixels and scale 1.0, and checks postconditions after every warmup and sample:

- `select_change`: alternates clicking the first two visible `.entry-row-main` buttons with the detail pane open and verifies the selected index, selected title, detail heading text, single `.entry-row.selected` DOM node and nonempty draw damage.
- `search_type`: types `"nor"` one character at a time into `#vault-search` with a draw after each character and verifies the query, reduced match count, logical list size, mounted row titles, panel heading count text and nonempty draw damage.
- `search_clear`: presses `Escape` while `#vault-search` is focused and verifies that the query clears, the full count returns in program state and list metadata, the mounted titles match their indices, the panel heading updates and draw damage is nonempty.
- `scroll_fixed`: sends a fixed vertical scroll event over `.entry-list` and verifies the actual vertical offset increase, mounted titles and nonempty draw damage.

CPU timings cover event dispatch through completed CPU rasterization into `Canvas`. GPU timings cover event dispatch, `View::prepare`, headless GPU command encode and submit, and GPU completion wait, with CPU staging readback reported separately. Neither target includes Wayland upload, swapchain present, compositor compositing, or presentation on screen.
