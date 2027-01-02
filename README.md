# Lattice

Lattice is a Rust library for building desktop apps. You write the screen in
Rust and style it with CSS. There is no browser inside.

Sesame, a [password manager](https://github.com/usesesame/sesame-desktop), is
built on it.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/controls-dark.png">
  <img src="docs/controls-light.png" alt="The reading preferences example, with a slider, radio buttons, a switch and a checkbox beside a page of text">
</picture>

Lattice is experimental and can change at any time. It runs on Linux with
Wayland. Windows and macOS support is newer, and the
[platform guide](PLATFORMS.md) says what works there.

## Try it

You need [Rust](https://rustup.rs). On Debian or Ubuntu, also install the
[system packages](#run-the-tests).

```sh
cargo run --locked --release --example controls
```

Add `-- dark` for the dark colours. Other examples to try:

| Example | What it shows |
| --- | --- |
| `task_picker` | Search and filter 2,000 rows |
| `picker` | A dropdown |
| `dialog` | A dialog with a form |
| `editing` | Text editing with undo |
| `collection` | 10,000 items as a list or a grid |
| `context_menu` | A menu on right click |

## A small program

A program holds your data, draws it and changes it when a message arrives.

```rust
use latticeui::{
    css::sheet::{MediaEnv, Stylesheet},
    platform::{self, WindowOptions},
    style::cascade::Stylist,
    text::SystemText,
    ui::{Context, El, Program, Runtime, el},
};

struct Counter(u32);

#[derive(Clone)]
enum Msg {
    Add,
}

impl Program for Counter {
    type Msg = Msg;

    fn view(&self) -> El<Msg> {
        el("main")
            .child(el("p").text(format!("Clicked {} times", self.0)))
            .child(el("button").on_click(Msg::Add).text("Click me"))
    }

    fn update(&mut self, _: Msg, _: &mut Context<Msg>) {
        self.0 += 1;
    }
}

fn main() {
    let mut css = Stylist::new(MediaEnv { width: 400., height: 200., ..Default::default() });
    css.add_stylesheet(Stylesheet::parse("main { padding: 32px; font: 16px sans-serif }"));
    let mut runtime = Runtime::new(Counter(0), css, SystemText::new());
    let window = WindowOptions::new("Counter", "com.example.counter", 400, 200);
    platform::run(window, &mut runtime).unwrap();
}
```

The [guide](GUIDE.md) continues from here, with forms, long lists, dialogs, menus
and timers.

## What it does

- Lays out pages with block, Flexbox and Grid, using real CSS. The
  [CSS guide](CSS.md) lists what is supported, and anything else gives a warning.
- Redraws only what changed, and builds only the visible rows of a long list.
- Draws with the graphics card, and with the processor when there is no usable
  one.
- Tells screen readers what is on the screen.
- Keeps what people type in password fields out of logs and screen readers.

## Where things are

| Folder | What it holds |
| --- | --- |
| `src/ui.rs`, `src/dom.rs` | Programs, elements and updates |
| `src/css/`, `src/style/` | Reading and applying CSS |
| `src/layout/` | Layout and text, with a copy of Taffy in `vendor/` |
| `src/paint.rs`, `src/raster.rs`, `src/gpu/` | Drawing |
| `src/view/` | Input, focus and accessibility |
| `src/platform/` | Windows on each system |
| `apps/sesame/` | The Sesame [preview](PREVIEW.md) |

## Run the tests

On Debian or Ubuntu, install these first:

```sh
sudo apt-get install pkg-config libfontconfig1-dev libxkbcommon0 xkb-data \
  fonts-dejavu-core mesa-vulkan-drivers
```

Then run:

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --release --no-fail-fast
```

A pull request runs them again with `--no-default-features`, which leaves out
graphics card support, and with `--features bench-metrics`.

## Read more

- [Guide](GUIDE.md): how to build an app.
- [CSS](CSS.md): what is supported.
- [Platforms](PLATFORMS.md): Windows and macOS.
- [Benchmark](BENCHMARK.md): how to measure speed.
- [Security](SECURITY.md): how to report a problem.

## Licence

Lattice is under the [MIT licence](LICENSE), and so is the copy of Taffy in
`vendor/taffy`.
