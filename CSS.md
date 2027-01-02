# The CSS that Lattice understands

You style a Lattice app with ordinary CSS. Lattice knows a large part of it, but it is not a browser. This page says what works, where
the edges are and how to check your own file.

- [Check your stylesheet](#check-your-stylesheet)
- [What works, and what doesn't](#what-works-and-what-doesnt)
- [Form controls](#form-controls)
- [Wrapping long words](#wrapping-long-words)
- [Scrolling](#scrolling)
- [Limits for pictures and effects](#limits-for-pictures-and-effects)

Two things never come from CSS. The **tree** is your Rust code, so there is no HTML, no scripts and nothing loaded from the web. The
**fonts** are yours to supply.

## Check your stylesheet

Before you wonder why something looks wrong, ask Lattice what it didn't understand:

```sh
cargo run --locked --release --example audit -- path/to/your.css
```

It lists rules and values it can't use. It fails only when a file can't be read or has nothing to check, so read the list.

| You see | It means |
| --- | --- |
| A warning about a rule | The whole rule was dropped. One selector it doesn't know is enough for that. |
| An unknown name | No such property here |
| A value that is invalid or unsupported | The property works, but not with this value |
| A stored property | Accepted without any effect. That is only `will-change`, in the [stored list](src/style/computed.rs). |
| A count of variables | Look at these in the running app. A variable can be missing or have the wrong type, and only a drawn frame shows that. |

The audit reads text. It doesn't match your selectors, try your media queries or look at pixels, so a clean list is not a promise that
it looks right. Rules inside a false `@supports` are not counted, and fonts need their own check.

## What works, and what doesn't

| | Works | Doesn't |
| --- | --- | --- |
| **Layout** | Block, Flexbox, Grid, and text and elements in a line | Floats, tables, columns |
| **Selectors** | Structure and state, `:is`, `:where`, `:not`, `::before`, `::after`, and `:has(.class, .other)` with up to 128 classes | Anything else inside `:has`, such as `>`, `.a.b` or a nested condition |
| **Modern CSS** | Layers, nesting, `!important`, `revert`, `@supports` with one selector, size container queries and `cqi` for widths | Style queries, vertical writing |
| **Placeholder text** | Color and opacity on `::placeholder` | Everything else on it, with a warning |
| **Fonts** | Tabular and proportional figures, feature and axis settings with up to 64 entries, optical sizing | Color emoji artwork is not tested, and widths can differ from a browser |
| **Motion** | The [properties in this list](src/motion/value.rs) | The rest change at once |
| **Cutting off** | `clip: rect()` with pixels or `auto` on absolute and fixed boxes, `clip-path: inset()` with one percentage | Other shapes |
| **Lists and details** | `list-style: none`, and your own content as a marker | Automatic markers |
| **Line breaking** | See [Wrapping](#wrapping-long-words) | `keep-all`, automatic hyphens, `line-break` |

Good to know:

- Without a container, `cqi` uses the window. Lattice goes through containers at most eight times for one layout.
- `clip` and `clip-path` also cut off clicks. An inset of half the box or more leaves nothing to see.
- Automatic optical sizing uses the font size. Turn it off with `font-optical-sizing: none`, and made-up bold or italic with
  `font-synthesis: none`. What you get depends on the font.
- `::-webkit-details-marker` accepts only `display: none`.
- Changing a class can mean restyling more than you expect when a `:has` rule looks at it.
- These are already how Lattice behaves, so it accepts them: `list-style: none`, `list-style-type: none`, `scroll-behavior: auto`,
  `-webkit-font-smoothing: antialiased` and `-moz-osx-font-smoothing: grayscale`.

For text, use `SystemText`. `FixedAdvance` is only for tests. It guesses widths and draws placeholders, so it can't show you real line
breaks or missing letters.

## Form controls

Lattice draws switches, checkboxes, radio buttons and ranges by itself. You choose the size, `accent-color` and a light or dark
`color-scheme`, or use `appearance: none` and draw your own. Text areas can be resized downwards. [The guide](GUIDE.md#form-controls) shows
the Rust side.

### Range

Click the track, drag the thumb, or touch and slide. A swipe up or down scrolls the page when it can.

| Key | Moves |
| --- | --- |
| Arrows | One step |
| Page Up, Page Down | About a tenth of the way |
| Home, End | To the ends |

- It goes from 0 to 100 in steps of 1 and starts in the middle, unless you say otherwise.
- A value goes to the nearest step, counted from the minimum. Halfway goes up. The last step that fits is the end.
- `step="any"` drags freely, and the keys move by one percent.
- Numbers it can't read become the defaults. Swapped ends become the minimum. A step of zero or less, or more than 2^50 steps, becomes 1.
- It keeps half a thumb free at each end.

### Radio buttons, switches and checkboxes

- Radios with the same name in the same form are one Tab stop. Arrows go around and skip the ones you can't choose. Space chooses.
- Give the group a name with `role="radiogroup"` and a label.
- A checkbox takes two values, `.checkbox(checked, indeterminate)`. Send both every time. The line for "some of them" wins over the tick, and
  you can draw it yourself with `:indeterminate::before`. Radio groups and progress bars don't have `:indeterminate`.
- A screen reader hears a valid `aria-checked` first, then indeterminate, then checked. It also hears the state of a control that is turned off.
- A label with `for` needs one unique ID. A label around a control needs exactly one control in it. A link or button inside handles its own
  click.

## Wrapping long words

Long addresses and file names can push a layout apart. `word-wrap` is another name for `overflow-wrap`. Both properties here are inherited.

| You write | A word that is too long | The narrowest the box can be |
| --- | --- | --- |
| Nothing | Sticks out | The longest word |
| `overflow-wrap: anywhere` | Breaks where it must | Almost nothing |
| `overflow-wrap: break-word` | Breaks where it must | The longest word |
| `word-break: break-all` | Breaks anywhere, even when it would fit on the next line | Almost nothing |
| `word-break: break-word` | The same as `anywhere` | Almost nothing |

`nowrap` and `pre` never wrap. `pre` and `pre-wrap` keep your line breaks. Letters that belong together, such as an emoji with a skin tone, stay
together.

Not tested yet: languages that need a dictionary to find words, punctuation rules of single languages, joined letters across a change of
style, and an ellipsis on several lines. One block of text can hold 1 MiB, and what comes after that may not be drawn.

## Scrolling

Scrollbars lie on top of the content and take no room, also with `scrollbar-gutter: stable`. A click on the track moves a page. Hiding a scrollbar
leaves the wheel and keys working. There is no bounce at the end. `overscroll-behavior` keeps the
page behind from moving.

A turn of the wheel glides, except in a text area or with reduced motion. Scrolling from your program or the keyboard is instant.

To style a scrollbar, use `scrollbar-width` and `scrollbar-color`. Without those, `::-webkit-scrollbar`, its `-track`, its `-thumb` and
`-thumb:hover` work too, with backgrounds, borders, round corners and shadows. For a thin thumb in a wide track, use a transparent border and
`background-clip: padding-box`. Styled bars stay visible. Other parts, such as the arrow buttons, give a warning.

`touch-action` accepts `auto`, `none` and one direction.

**Menus and popups** sit in a [layer over the window](tests/overlay.rs), eight pixels from the edge, and scroll inside when they are too tall. Give
them a width and let the content decide the height. They are painted last, and nothing around them cuts them off.

## Limits for pictures and effects

| What | Limit |
| --- | --- |
| Background | A color with one linear gradient, one centered conic gradient or one picture. Not several pictures. |
| Gradient | 1,024 stops |
| SVG in a `data:` address | ASCII, a view box and one self-closing `path` element, up to 8,192 bytes and 1,024 segments. Nothing from outside. It repeats at most 256 times. |
| Picture from your program | On an image or SVG element, with `contain` or `fill`. Plain RGBA, up to 256 pixels on a side. Stretched past 1,000 screen pixels it isn't drawn. |
| `mask` | One linear gradient with 16 stops |
| `filter` | `brightness`, once for the whole group |
| `backdrop-filter` | `blur` up to 32 pixels, on an area up to 2,097,152 pixels |
| Effects at once | 16 layers and 16,777,216 pixels on the processor, 64 MiB on the graphics card |

- **Lattice never opens a picture file.** Your program reads it and hands over the pixels.
- A position in a background is `center` or two percentages. A size is `auto` or two pixel lengths.
- Over the limit, the processor skips an effect and tells you in `Canvas::skipped_effects`. The graphics card returns an error.
- **A mask only hides things from the eye.** It doesn't protect anything private, and clicks still go through.
- A blur behind something can redraw the whole window when what is behind it changes.

## How we check this

```sh
cargo test --locked --release --example audit
cargo test --locked --release --test wrapping --test typography --test effects --test modern_css --test scroll --test motion
cargo test --locked --release --test gpu css_layers
cargo test --locked --release --test gpu wrapped_lines_reach_both_renderers
```

| To see | Look at |
| --- | --- |
| Wrapping | [tests/wrapping.rs](tests/wrapping.rs) with its [stylesheet](tests/fixtures/wrapping.css), and [tests/bidi.rs](tests/bidi.rs) for text in both directions |
| Fonts and text | [tests/typography.rs](tests/typography.rs), [tests/text.rs](tests/text.rs) |
| Modern CSS and motion | [tests/modern_css.rs](tests/modern_css.rs), [tests/motion.rs](tests/motion.rs) |
| Drawing | [tests/effects.rs](tests/effects.rs), [tests/stacking.rs](tests/stacking.rs), and [tests/gpu.rs](tests/gpu.rs), which compares the graphics card with the processor |
| Scrolling and menus | [tests/scroll.rs](tests/scroll.rs), [tests/overlay.rs](tests/overlay.rs) |
| Screen readers and passwords | [tests/access.rs](tests/access.rs), [tests/secret.rs](tests/secret.rs). Run these when you change a control. |

`tests/fonts/wrap.ttf` is a font we drew for these tests, so they don't depend on the fonts of your computer. If you measure text yourself, override
`min_content` and `inline_min_content` to tell a narrow box from one without width.
