# Linux, Windows and macOS

The same Lattice app runs on all three. This page tells you what to install, what is different on each system and what to try by hand before
you trust it.

| | Linux | Windows | macOS |
| --- | --- | --- | --- |
| **Install** | [Rust](https://rustup.rs) and the [packages in the readme](README.md#run-the-tests) | Rust with the MSVC toolchain, the Visual Studio C++ build tools and the Windows SDK | Rust, and the Xcode tools with `xcode-select --install` |
| **Window** | Wayland, or X11 when there is no Wayland | Windows 10 or 11 | AppKit |
| **Graphics** | Vulkan | Vulkan, then DirectX 12 | Metal |
| **Shortcuts** | Ctrl | Ctrl | Command |

On every system, Lattice draws with the processor when no graphics card works.

Start with the task picker:

```sh
cargo run --locked --release --example task_picker
```

- [Light, dark and motion](#light-dark-and-motion)
- [Your own title bar](#your-own-title-bar)
- [Copy and paste](#copy-and-paste)
- [Graphics card](#graphics-card)
- [Screen readers](#screen-readers)
- [Locking with Windows](#locking-with-windows)
- [Try it by hand](#try-it-by-hand)
- [Limits](#limits)

## Light, dark and motion

- **Light and dark** follow the system, also while the app is open. The controls example accepts `-- dark` as an initial preference. The
  system theme can override it before the first frame or later. The task picker keeps an explicit theme choice.
- **Your app** hears about a change in `App::system_theme_changed`, also before the first frame. The `Runtime` updates `prefers-color-scheme` for
  you. If you wrap it, pass the call on while the person follows the system.
- **Reduced motion** and the blinking of the text cursor are read at the start and whenever the window gets focus. Changed the setting? Switch
  back to the window to see it.

On a Mac, text fields work as people expect. Command with Left or Right goes to the ends, Option goes by word, Shift selects, and Option with
Backspace or Delete removes a word.

## Your own title bar

### On Windows

Windows keep the system frame unless you ask for your own. Implement `App::windows_title_bar` and leave room on the right for three equal
buttons: Minimize, Maximize or Restore, and Close. Sizes are in logical pixels.

`title_bar_changed` tells you about hover and maximize. Commands from the keyboard or a screen reader go back through `take_window_command`.

### On Linux

Every desktop has its own idea of which buttons go where. Lattice asks the desktop and hands you the list. See it work with:

```sh
cargo run --example title_bar
```

1. Read `TitleBarState::buttons` in `App::title_bar_changed`, and show `left` and `right` in that order.
2. Return each press from `App::take_window_command`.
3. Give each button a key. Otherwise a button that disappears while it is held can press the one that takes its place.
4. Return true from `App::drags_window` for the empty part of the bar. A press there also ends a paste that hasn't arrived.

The list is empty when the system draws its own buttons. Sway and Hyprland draw a frame without buttons, so you still get Close. Some older ones,
such as Plasma 5 and Sway 1.9, never say what they can do. When they draw the frame, the list is empty too.

## Copy and paste

> [!WARNING]
> Other programs can read what you copy, and may have saved it before it is gone. Lattice asks the system to keep secrets out of its history.
> Give `copy_secret` a time to request automatic removal. With `None` there is no expiry timer. A session reset or shutdown can still remove the
> copy. A crash or a busy clipboard can prevent cleanup.

| | Windows | macOS |
| --- | --- | --- |
| **A secret is kept out of** | History and cloud sync | Other devices, and it is marked as hidden and short-lived |
| **Cleaning up** | Only if the clipboard still holds our copy | The same, but something copied at that very moment can be lost |

- A copy or paste holds up to 4 MiB of text.
- A paste waits up to five seconds for the other app. You can keep typing. Typing in the field, a new selection, leaving the window or
  locking cancels it.
- On Windows, a slow app can keep the next paste waiting for longer. Wait until it answers, then try again.
- If a cut can't be written, your text stays. When you wrap the runtime, forward `cut_selection` so this works.
- To switch off copying and cutting, use `Program::allow_clipboard_export`. Password and secret fields never export, whatever you choose.

## Graphics card

Lattice tries the fast cards first, and then uses the processor. On Windows and macOS, it gives each try at setting up a card eight seconds. On
Linux there is no such limit.

| To | Do this |
| --- | --- |
| See what drew each frame | `cargo run --locked --release --example window_smoke` |
| Fail if the processor drew any | Add `-- --require-gpu` to that command |
| Use the processor | Set `LATTICE_RENDERER=cpu` |
| Try DirectX 12 first | In PowerShell, `$env:LATTICE_GPU_BACKEND = "dx12"`. Undo it with `Remove-Item Env:LATTICE_GPU_BACKEND`. |
| Build without graphics card support | Add `--no-default-features` |

In your own app, `App::presented` tells you what drew each frame. A driver that hangs can keep running in the background after Lattice gave up on it.

## Screen readers

Start Narrator or VoiceOver and open the task picker. Find "Filter tasks" and "Test passphrase". The second must be announced as a password
field. Use "Advance status" on the first task, and its status goes from Open to Review.

This test passes only when a screen reader asks for the contents of the window. Listen for yourself whether it says the right words.

```sh
cargo run --locked --release --example window_smoke -- --require-accessibility
```

On Windows, you can also run [this check](.github/check-windows-access.ps1) from Windows PowerShell after a release build of the task picker.

Lattice refuses an action when its target is gone, and holds up to 256 waiting actions.

## Locking with Windows

Run these on Windows 10 or 11. They use made-up data.

```powershell
cargo run --locked --release --example session_check -- --startup
cargo run --locked --release --example session_check -- --observe
```

During the second one, press Win+L, wait a few seconds and sign in again within two minutes. It checks that the vault stays locked and that
nothing old can reach the window.

To see it in the [Sesame preview](PREVIEW.md), set `$env:LATTICE_WATCH_SESSION = "1"` first. It closes at once if it can't watch the session.
Start editing something, lock Windows and come back. You should see the lock screen, and your draft is gone. Try it with the window minimized,
after sleep, and after you disconnect from Remote Desktop.

If Windows stops answering, input stays blocked until you restart the app. Something that was already saved or drawn can't be taken back.

`session_check -- --simulate` tries the same path on any system, without testing the system itself. [Sessions](SESSIONS.md) explains how your app uses this.

## Try it by hand

A passing test doesn't tell you how it feels on a real computer. Use made-up text.

**Window**

- [ ] In the task picker, search for "Paint". It finds 333 of 2000.
- [ ] Make the window narrower than 640 pixels. The details move below the list.
- [ ] Move it between screens with different scales. Minimize it, bring it back and close it.

**Title bar of the Sesame preview on Windows**

- [ ] Drag it, double-click it, and right-click it for the system menu. Alt+Space opens the same menu.
- [ ] Pull all four edges and corners.
- [ ] Press Close, move away and let go. Nothing happens.
- [ ] Close with an unsaved edit. It asks the same question as Alt+F4.
- [ ] On Windows 11, rest on Maximize to see the Snap Layouts.

**Title bar on Linux**

- [ ] Change the button layout of your desktop while `title_bar` is open. The buttons move at once.
- [ ] Drag the bar, and double-click it to maximize.

**Copy and paste in the Sesame preview**

- [ ] Cut, copy and paste a name with accents and an emoji. On Windows, also try Ctrl+Insert, Shift+Delete and Shift+Insert.
- [ ] On a Mac that asks about pasting, say no. Your selection stays.
- [ ] Copy a password. On Windows, Win+V must not show it.
- [ ] Wait 30 seconds or lock. It no longer pastes.
- [ ] Copy a password, then something else in another app, then lock. The newer text still pastes.

On a Mac, this tests the clipboard without touching yours:

```sh
cargo test --locked --release -p latticeui --lib -- platform::desktop::clipboard::macos
```

## Limits

- **Before you use a Windows or Mac app for real secrets,** try real keyboards, other writing systems, screen readers, changes of screen and a
  graphics card that fails on that system. A passing `window_smoke` doesn't prove any of those.
- Call `platform::run` once, from the main thread. It opens one window.
- Typing in other writing systems works only in ordinary fields, never in password fields. Lattice doesn't send the text around the cursor to
  the system.
- The libraries below Lattice can keep their own copies of what was typed.
- On a Mac, some lock messages arrive only while the main loop runs. Messages about sleep and a check every second keep running on their own.
