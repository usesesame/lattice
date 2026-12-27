# Desktop CSS support

Lattice applies CSS to a Rust document tree. Use `SystemText` for text layout and painting. `FixedAdvance` is a test double that estimates word widths and emits placeholder text. It cannot demonstrate line breaking or glyph coverage.

## Check a stylesheet

Run these commands from the repository root. Replace the fixture path with one or more local CSS files to check your own styles.

```sh
cargo run --locked --release --example audit -- tests/fixtures/wrapping.css
cargo test --locked --release --example audit
cargo test --locked --release --test wrapping --test typography --test effects --test modern_css --test scroll --test motion
cargo test --locked --release --test gpu css_layers
cargo test --locked --release --test gpu wrapped_lines_reach_both_renderers
```

The audit fails if any input is unreadable or has no checkable declarations. It reports diagnostics for readable sheets without making them a build failure. It counts declarations in parsed style rules and keyframes separately. It counts custom property definitions without treating their arbitrary tokens as longhand values. Font sources need a separate load check.

- Sheet warnings include rejected rules and malformed syntax. Declarations inside dropped rules and false `@supports` branches never reach the inventory.
- Unknown names have no property handler. Invalid or unsupported values fail the declaration check. The [stored list](src/style/computed.rs) contains only `will-change`. It has no rendering effect. A separate count identifies declarations that request an existing native default.
- Variable counts overlap with diagnostics. A variable can be missing, resolve to the wrong type or belong to an unsupported property. Check the actual frame warnings after rendering each relevant state.
- Accepted literals have passed a syntax check. The audit never constructs a tree, matches selectors, tests media conditions or compares pixels. A passing test covers its specific fixture only.

The [fixture](tests/fixtures/wrapping.css) has four declarations. The [wrapping tests](tests/wrapping.rs) apply it to nested text and check two rows of five glyphs. The original geometric font in `tests/fonts/wrap.ttf` uses a 600 unit advance per 1,000 units, zero width marks and joiner, and distinct glyph IDs. Two tabular alternatives advance 800 units. It includes the Latin, Hebrew, CJK and emoji characters used here. The test checks the actual font bytes and glyph IDs. This measures cluster boundaries and advances, without relying on system fallback or testing color emoji artwork.

## Wrapping

Both properties inherit. `word-wrap` is an alias of `overflow-wrap`. These rules follow [CSS Text on word breaking](https://www.w3.org/TR/css-text-3/#word-break-property) and [overflow wrapping](https://www.w3.org/TR/css-text-3/#overflow-wrap-property).

| Declaration | What happens when the line fills | Minimum content width |
| --- | --- | --- |
| Both properties at `normal` | Use ordinary language and punctuation breaks. A long word can overflow. | Ordinary opportunities count. |
| `overflow-wrap: anywhere` | Prefer an ordinary break. Otherwise break between grapheme clusters. | Emergency breaks count. |
| `overflow-wrap: break-word` | Use the same emergency breaks. | Emergency breaks do not count. |
| `word-break: break-all` | Allow ordinary breaks between eligible letters and numbers, even when the word would fit on the next line. | Those breaks count. |
| `word-break: break-word` | Use normal word breaking with anywhere, regardless of the specified overflow wrapping. | Emergency breaks count. |

`nowrap` and `pre` suppress soft breaks. `pre` and `pre-wrap` preserve newlines. Single-line fields keep their own horizontal scrolling and masking. Invalid literals leave previous declarations in effect. An invalid computed value after substitution falls back to inheritance for these properties. Custom text measurers can override `min_content` and `inline_min_content` to distinguish intrinsic sizing from a real zero width.

[GPU tests](tests/gpu.rs) compare the same mixed paragraph against CPU pixels at both scales. They allow two channel levels of rounding error in 8-bit premultiplied output and check ink at independent positions. [Text tests](tests/text.rs) cover ellipsis and fractional widths. [Bidi tests](tests/bidi.rs) cover isolation and hanging spaces. Unverified combinations include dictionary segmentation, language-specific punctuation, ligatures across style changes and ellipsis on several overflowing lines. `keep-all`, automatic hyphenation and `line-break` are outside this subset. Each text or inline layout has a one MiB text budget and the cutoff respects UTF-8 boundaries. Text beyond that limit can be absent from paint.

## Selectors and layout

[Selector matching](src/css/selector.rs) includes structural and state tests, `:is`, `:where`, `:not`, generated before and after boxes and `:has(.class, .other)` for up to 128 descendant class alternatives within the selector cost limits. A class or tree change triggers a full cascade when an affected ancestor can match the subject of this relational selector. Relative combinators, compound selectors and nested conditions inside `:has` are unsupported. Unsupported selectors can drop the entire rule. The audit reports these drops. Text fields accept color and opacity on `::placeholder`. Other properties on this pseudo-element produce a warning.

[Modern CSS tests](tests/modern_css.rs) cover layers, nesting, importance, rollback, single-selector support checks and mixed arithmetic in size queries. For horizontal layout, `cqi` in a width expression uses one percent of the nearest size container's content width. Without a container it uses the viewport. Style queries and vertical writing modes are outside this subset. [Layout](src/lib.rs) limits container passes to eight. [Motion tests](tests/motion.rs) check a container-driven opacity transition, including its initial sample. Only the [listed properties](src/motion/value.rs) animate.

Block, flex and grid share a limited inline layout model. Floats, table layout, columns and general shorthand resets are outside the tested cases. The legacy `clip: rect()` accepts pixel lengths and `auto` on absolute and fixed boxes. A single nonnegative uniform percentage in `clip-path: inset()` clips ordinary boxes and their descendants. Half the box or more leaves no painted area. Both clips restrict hits and leave layout intact. See [effects](tests/effects.rs) and [stacking](tests/stacking.rs).

## Type and controls

[Typography tests](tests/typography.rs) exercise numeric variants, feature settings and variable axes on registered fonts. Numeric variants accept normal, tabular and proportional figures. Feature and variation lists accept up to 64 settings. Automatic optical sizing requests the font size on the optical axis. Use `font-optical-sizing: none` to disable it and `font-synthesis: none` to disable synthetic styling. The legibility hint requests kerning and standard ligatures. The selected font determines which settings have an effect. Plaintext direction uses a block base direction. Color emoji artwork and matching every platform's font metrics are outside this scope.

[Scroll tests](tests/scroll.rs) cover wheel chaining, overlay thumbs, dragging, keyboard scrolling and focus. Overscroll containment stops propagation on the selected axis. There is no bounce effect. Overlay bars take no layout space even with [stable gutters](https://www.w3.org/TR/css-overflow-3/#scrollbar-gutter-property). The native overlay uses the same width for `auto` and `thin`. Hovering keeps the thumb visible. Clicking the track pages the view. Hiding a scrollbar leaves wheel and keyboard scrolling available.

A [non-auto scrollbar width or color](https://drafts.csswg.org/css-scrollbars-1/#scrollbar-width-compat) takes precedence over WebKit styling. When both are `auto`, Lattice supports `::-webkit-scrollbar`, `::-webkit-scrollbar-track`, `::-webkit-scrollbar-thumb` and `::-webkit-scrollbar-thumb:hover`. The bar takes a length for vertical width and horizontal height. Parts support backgrounds, borders, rounded corners, shadows and hiding. Use `background-clip: padding-box` with a transparent border to inset the fill. Custom bars stay visible while the content overflows. Other parts and states such as scrollbar buttons produce a selector warning.

Lattice draws no automatic disclosure marker. It accepts `::-webkit-details-marker` with `display: none` and warns about other styles. Use explicit content for a visible marker.

Wayland forwards touch contacts to the [gesture recognizer](src/view/gesture.rs). Panning honors auto, none and single-axis touch actions. Custom hosts can still call `View::begin_touch_pan`, `touch_pan_by` and `end_touch_pan` directly.

A [viewport overlay](tests/overlay.rs) uses a fixed border box with an eight CSS pixel margin, a constrained width and internal vertical scrolling. Give it a preferred width and let its content determine height. Layout measures it before paint. The overlay paints last, outside ancestor clips and transforms. Its own transforms and rounded clips apply to paint and hit tests. Accessible rectangles are axis-aligned. The CPU canvas repaints changed ink including old shadows. Opening and closing can still require layout and a new display list. The GPU submits the scene for each changed frame.

## Native form controls

A horizontal `input[type=range]` uses the content box and reserves half a thumb at each end. Click the track, drag the thumb, or tap and slide horizontally. A vertical swipe starts a scroll when a parent can scroll. Arrow keys move one step, Page Up and Page Down move about a tenth of the span and Home and End reach the limits. A finite numeric AccessKit SetValue request uses the same step rules. Increment and Decrement move by one step. The application receives changes through `.on_input`.

The range defaults to 0 through 100 with a step of 1 and starts at the midpoint. Values snap to the nearest step from the minimum. Ties round up. The last reachable step is the upper limit. Malformed numbers use the defaults. Reversed bounds collapse to the minimum. A nonpositive step or a grid of more than 2^50 steps uses step 1. Set the step attribute to `any` for continuous dragging and a keyboard increment of one percent.

Named radios in the same form share one Tab stop. The checked available option takes precedence. The arrows wrap and skip disabled options. Render the selected option using `.radio(name, checked)`. Add `role="radiogroup"` and a label on the container to name the group. Use `.switch(checked)` for a binary switch. Each sends its click message. Space activates the focused choice. An explicit label targets one unique ID. A wrapping label must contain one control. A nested link or button handles its own click.

Use `el("input").checkbox(checked, indeterminate)` to supply both states on every update. An input of type checkbox matches `:indeterminate` when its mixed bit is set. It can also match `:checked`. The mixed bar takes precedence in native painting. With `appearance: none`, the stylesheet can draw the mark with `:indeterminate::before`. AccessKit uses an explicit valid `aria-checked` first, then mixed, then checked. A disabled control still exposes its state. This selector does not cover radio groups or progress elements.

The native control subset includes appearance auto and none, accent color for switches, checkboxes, radio buttons and range inputs, single light or dark color schemes and vertical resizing. The program supplies the values and handles changes. The native defaults counted by the audit are marker-free lists, instant scrolling from the program and the keyboard, and grayscale text rasterization. A turn of the mouse wheel glides to its end, except in a text area or with reduced motion. Only `list-style: none`, `list-style-type: none`, `scroll-behavior: auto`, `-webkit-font-smoothing: antialiased` and `-moz-osx-font-smoothing: grayscale` qualify. No other marker or smoothing mode follows from those defaults.

## Painting and resource limits

[Paint tests](tests/effects.rs) and [GPU comparisons](tests/gpu.rs) exercise the following cases at the boundary between the display list and rasterization.

- A background can combine a solid color with one linear gradient, centered conic gradient or supported local image. Gradients have at most 1,024 stops. Arbitrary image stacks are unsupported.
- The [data image reader](src/svg/data.rs) accepts a restricted ASCII SVG data URL with a view box and one self-closing path. It checks attributes, limits paths to 8,192 bytes and 1,024 segments and rejects external resources. Position accepts center or two percentages. Size accepts auto or two nonnegative pixel lengths. Repeat is limited to 256 tiles. A host can also supply a graphic directly on an image or SVG element and use contain or fill fitting. That graphic holds vector shapes, a picture made of plain RGBA pixels up to 256 pixels on a side, or shapes on top of a picture. A picture stretched past 1,000 device pixels on a side is not drawn. The host decodes image files itself, because the engine reads none. The engine never loads an image from its source attribute.
- A brightness filter applies once to the composited group. A single linear gradient mask uses up to 16 stops and affects alpha without changing hit targets. CPU effects have a 16 layer and 16,777,216 pixel budget. The GPU layer pool uses at most 64 MiB with depth 16. The CPU skips over-budget effects and reports them through `Canvas::skipped_effects`. A failed GPU effect allocation returns an error. A mask is a visual effect and cannot protect sensitive content.
- Backdrop blur samples prior paint in two passes. The accepted blur is zero through 32 CSS pixels. Device sigma is capped at 32 and the sample region at 2,097,152 pixels. Changes behind a blur can require a full redraw. Transformed regions use bounding boxes. Arbitrary chains of [filter effects](https://drafts.csswg.org/filter-effects-2/) and exact browser compositing are outside these tests.

HTML parsing, scripting, remote fetching and full browser defaults are outside a native Rust document model. Supply local fonts, explicit tree structure, control behavior and accessible names. Use [accessibility tests](tests/access.rs) and [masked field tests](tests/secret.rs) alongside pixel assertions when changing controls.
