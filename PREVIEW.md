# Try the Sesame preview

Sesame's screens, running on Lattice, with made-up accounts. Everything you change stays in memory and is gone when you close it. Use only
made-up text, because copying uses your real clipboard.

- [Start it](#start-it)
- [Things to try](#things-to-try)
- [Scenes and settings](#scenes-and-settings)
- [Try a packaged preview](#try-a-packaged-preview)

## Start it

1. Get version 0.9.0 of Sesame for the desktop. The preview borrows its styles and fonts. Version 0.9.1 has them too, and 0.10.0 no
   longer does.

   ```sh
   git clone --depth 1 --branch v0.9.0 https://github.com/usesesame/sesame-desktop
   ```

2. Tell the preview where it is.

   ```sh
   export SESAME_UI=/path/to/sesame-desktop
   ```

   In PowerShell on Windows:

   ```powershell
   $env:SESAME_UI = "C:\Projects\sesame-desktop"
   ```

3. Start it from the Lattice folder.

   ```sh
   cargo run --locked --release --example sesame_preview -- light grid 1260x772
   ```

## Things to try

On a Mac, use Command in place of Ctrl.

| | How |
| --- | --- |
| **Search everything** | `/` or `Ctrl+K`, then Down and the arrows. Enter opens, Escape goes back. |
| **Search with your filters** | `Ctrl+F` in the vault |
| **Add or edit** | Choose Add, or open an account and choose the pencil. An empty password keeps the old one. |
| **See a save fail** | Type `file:///example` as the website |
| **Open the menu of an item** | Right-click, hold, or press Menu or Shift+F10 |
| **Choose several** | Choose Select, click one and Shift-click another. `Ctrl+A` takes all that match, also the ones you can't see. |
| **Change several** | Favourite, Move, Tag or Delete. Delete asks first. |
| **Lock** | `Ctrl+L`. Recently viewed items are cleared too. |
| **Light or dark** | `Ctrl+T` |

In the small grid, search for `google` and choose Work to tell the two accounts apart. In `long-grid` with its usual 2,000 accounts, `northwind` finds 100. Make the
window 960 pixels or narrower to get one column.

After you copy something, a short message tells you whether it worked. The preview never opens a website.

## Scenes and settings

The words after `--` are the look, the scene, the window size and the number of accounts:

```sh
cargo run --locked --release --example sesame_preview -- dark long-grid 1280x800 10000
```

| | Choices |
| --- | --- |
| Look | `light`, `dark` or `system` |
| Scene | `locked`, `grid`, `list`, `search`, `empty`, `detail`, `long-grid`, `long-list` or `long-detail`. Without one it starts locked. |
| Number | `100`, `2000` or `10000`, for `long-grid` and `long-list` |

| Setting | What it does |
| --- | --- |
| `LATTICE_PREVIEW_LARGE_TEXT=1` | Large text |
| `LATTICE_PREVIEW_REDUCED_MOTION=1` | Less motion |
| `LATTICE_FRAME_LOG=1` | Prints what drew each frame |
| `LATTICE_WATCH_SESSION=1` | Locks with your computer, and doesn't start if it can't |

## Try a packaged preview

This is for a folder that somebody gave you, without the Lattice code around it.

**On Windows**

1. Extract the whole folder into a new place. The app needs the `assets` folder beside it.
2. Open `Check and preview.cmd` for the guided checks, or `Sesame Preview.exe` to look around.

It stays closed if it can't tell when Windows locks. `Demo.cmd` opens it anyway. That one doesn't lock with Windows, but `Ctrl+L` still works.

**On a Mac**

1. Install Rust and the Xcode tools. The first build needs the internet.
2. Open Terminal in the extracted folder and run:

   ```sh
   bash "Check and preview.command"
   ```

**Afterwards,** answer the questions in the terminal, or press Enter to skip one. You get a numbered `Lattice results` text file, beside the
checker on Windows and in `target/release/examples` on a Mac. Nothing is sent. It holds the version, your system, the results and your answers, so read it
before you share it.

If it stops before that, tell us your system version, the chip if it is a Mac, the last step that worked and what happened next. Leave out what was on
your clipboard, account details and whole terminal logs.

## For developers

The screens and sample data are in [apps/sesame](apps/sesame/README.md), which also explains how to connect a test vault. To test Lattice alone, run
`cargo test --locked -p latticeui`.
