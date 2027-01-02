<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/hero-dark.png">
    <img src="docs/hero-light.png" alt="Write Rust. Style with CSS. Below the words, a small reading app with a slider, radio buttons, a switch and a page of text">
  </picture>
</h1>

<p align="center">
  <b>Lattice is a Rust library for desktop apps. There is no browser inside.</b><br>
  You describe the screen in Rust, you style it with the CSS you already know,<br>
  and Lattice draws every pixel itself.
</p>

<p align="center">
  <a href="#try-it"><b>Try it</b></a>
  &nbsp;·&nbsp;
  <a href="GUIDE.md">Guide</a>
  &nbsp;·&nbsp;
  <a href="CSS.md">CSS it understands</a>
  &nbsp;·&nbsp;
  <a href="https://github.com/usesesame/sesame-desktop">An app made with it</a>
</p>

## Why it exists

[Sesame](https://github.com/usesesame/sesame-desktop) is a password manager, and a
whole web browser is a lot to carry around next to somebody's passwords. So we
built the small part we needed: real CSS, real text, and nothing that can load a
web page.

Sesame runs on it every day. Lattice is still experimental and changes often, so pin
the version you use.

## Try it

You need [Rust](https://rustup.rs). On Debian or Ubuntu, also install the
[system packages](#run-the-tests).

```sh
cargo run --locked --release --example controls
```

That is the window in the picture. The controls example accepts `-- dark` as an
initial preference. The system theme can override it before the first frame or later.
The task picker keeps an explicit theme choice.

Then have a look at the others:

| Example | What you get |
| --- | --- |
| `task_picker` | Search and filter 2,000 rows |
| `picker` | A dropdown |
| `dialog` | A dialog with a form |
| `editing` | Text editing with undo |
| `collection` | 10,000 items as a list or a grid |
| `context_menu` | A menu on right click |

Lattice is at home on Linux with Wayland. [Platforms](PLATFORMS.md) says what works
on Windows and macOS.

## A whole app on one page

Your app is some data, a picture of that data, and a way to change it. Save this as
`examples/counter.rs` in the Lattice folder:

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

Start it with `cargo run --locked --example counter`.

Click the button, `update` changes the number, and `view` draws it again. The
[guide](GUIDE.md) goes on from here with forms, long lists, dialogs, menus and
timers.

## What it does for you

- **Layout you know.** Block, Flexbox and Grid. If you write CSS it doesn't
  understand, it tells you.
- **Only the work that is needed.** It redraws what changed. A list with 10,000 rows
  builds the ones you can see and up to four more on each side.
- **It runs anywhere it can draw.** It uses the graphics card, or the processor
  when there is no usable card.
- **Screen readers can follow along.** Lattice tells them what is on the screen and
  what people can do there.
- **It keeps secrets.** What people type in a password field stays out of logs and
  screen readers.

<details>
<summary><b>Look inside</b></summary>

<br>

| Folder | What it holds |
| --- | --- |
| `src/ui.rs`, `src/dom.rs` | Programs, elements and updates |
| `src/css/`, `src/style/` | Reading and applying CSS |
| `src/layout/` | Layout and text, with a copy of Taffy in `vendor/` |
| `src/paint.rs`, `src/raster.rs`, `src/gpu/` | Drawing |
| `src/view/` | Input, focus and accessibility |
| `src/platform/` | Windows on each system |
| `apps/sesame/` | The Sesame [preview](PREVIEW.md) |

</details>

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

A pull request also repeats Clippy and the tests with `--no-default-features`, which
leaves out graphics card support, and with `--features bench-metrics`.

## Find your way

| You want to | Go to |
| --- | --- |
| Build an app | [Guide](GUIDE.md) |
| Sign people out or lock the app | [Sessions](SESSIONS.md) |
| Know which CSS works | [CSS](CSS.md) |
| Use Windows or macOS | [Platforms](PLATFORMS.md) |
| Measure speed | [Benchmark](BENCHMARK.md) |
| Report a security problem | [Security](SECURITY.md) |

Lattice is under the [MIT licence](LICENSE), and so is the copy of Taffy in
`vendor/taffy`.
