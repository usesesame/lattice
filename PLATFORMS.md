# Running Lattice on Windows and macOS

Install [stable Rust and the platform build tools](https://doc.rust-lang.org/book/ch01-01-installation.html). On Windows, use the MSVC toolchain with the Visual Studio C++ build tools and Windows SDK. On macOS, install the Xcode command line tools with `xcode-select --install`.

From the repository root, run the task picker.

```sh
cargo run --locked --release --example task_picker
```

Search for "Paint". The count should settle at 333 of 2000. Click a result, advance its status and change themes with Ctrl+T or Command+T. Resize below 640 logical pixels and check that the details move beneath the list. Try moving between displays with different scales, minimizing and restoring the window, then closing it.

## Appearance and editing

The task picker and vault examples follow the system light or dark appearance. Pass `light` or `dark` as the first argument to override it. Changing themes in the task picker pins your choice until you close the window. To follow the system with a named Sesame scene, use `system` as the first argument.

The desktop host calls `App::system_theme_changed` before the first frame when the window reports a theme and again when it changes. The default method does nothing. `Runtime` updates CSS `prefers-color-scheme`. A wrapper can forward the callback to its runtime while the user is following the system.

On Windows the host reads [animation preferences](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-systemparametersinfow) and [caret blink time](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getcaretblinktime) at startup and when the window regains focus. Turn off animations in Windows, then return to the preview to check reduced motion. A disabled blink setting leaves the caret steady.

On macOS the host reads [Reduce Motion](https://developer.apple.com/documentation/appkit/nsworkspace/accessibilitydisplayshouldreducemotion) and the insertion point blink intervals at startup and when focus returns. Change Reduce Motion in System Settings under Accessibility and Display, then switch back to Lattice. The [caret settings](src/platform/macos_settings.rs) use a single cycle for the on and off intervals. If neither preference is available, Lattice uses its default timing.

In a Mac text field, Command+Left and Command+Right move to the start and end. Option+Left and Option+Right move by word. Hold Shift to extend the selection. Option+Backspace and Option+Delete delete by word.

## Check screen reader access

Open the task picker with Narrator or VoiceOver running. Find "Filter tasks" and "Test passphrase". The latter should be announced as a password field. Use only fictional input. Invoke "Advance status" on the first task and check that its status changes from Open to Review.

The [native adapter](src/platform/desktop/access.rs) connects the existing AccessKit tree to the window before it appears. It publishes the first full tree after activation and a successful frame. Later frames send changes. The host rejects actions when the target is unavailable during a resize or a delayed frame. It accepts up to 256 queued requests and validates them through the same conversion as Wayland.

With a screen reader active, use this test to require both a tree request and an update. It waits up to 30 seconds for activation. A pass confirms that the adapter requested the tree. Check the spoken output separately.

```sh
cargo run --locked --release --example window_smoke -- --require-accessibility
```

On Windows, run the [UI Automation check](.github/check-windows-access.ps1) from Windows PowerShell after building the release task picker. It checks the password field and invokes the button through the operating system.

## Check GPU presentation

Windows tries Vulkan first, then DirectX 12. To try DirectX 12 first in PowerShell, set `$env:LATTICE_GPU_BACKEND = "dx12"`. Restore the default with `Remove-Item Env:LATTICE_GPU_BACKEND`. macOS uses Metal.

Run the window test to see which backend presented each frame. Add `--require-gpu` to fail the test if any frame used the CPU.

```sh
cargo run --locked --release --example window_smoke
cargo run --locked --release --example window_smoke -- --require-gpu
```

The test paints half the window, wakes the event loop from a worker, moves the paint to the other half, hides the window and closes when a worker asks. On Windows and macOS it also copies while hidden. It checks shutdown after a successful run and after a second startup attempt fails. Apps can implement `App::presented` to observe the backend after each successful presentation.

The [window renderer](src/gpu/surface/window.rs) tries discrete GPUs first within each backend, then integrated GPUs and other adapters. It excludes adapters reported as CPUs. A worker creates the device and pipelines. The window stays responsive while the host waits up to eight seconds for each attempt. A timeout or permanent failure moves on to the next adapter. A transient surface error keeps the current GPU. Lattice discards late results, but a blocked driver call can continue in the background.

The host uses the CPU when it exhausts the GPU choices or the app supplies no GPU display list. Set `LATTICE_RENDERER=cpu` to force that path. To test a build without GPU support, run the following command.

```sh
cargo run --locked --release --no-default-features --example task_picker
```

## Try a packaged preview

Use fictional input throughout. The preview keeps edits in memory and uses the system clipboard.

On Windows, extract the entire folder into a new directory. Open `Check and preview.cmd` for the guided checks or `Sesame Preview.exe` to open the preview directly. The app looks for `assets` beside the executable and checks for Windows session notifications before opening. If the check fails, the preview stays closed. `Demo.cmd` opens the fictional demo without system lock and sleep notifications. You can still press Ctrl+L to lock it.

On a Mac with stable Rust and the Xcode command line tools, open Terminal in the extracted source kit and run `bash "Check and preview.command"`. The first build needs internet access to download crates. The script runs the private pasteboard tests and a window check, then opens the preview. Use the standard Mac window controls and press Command+L to lock the preview. You can also test native macOS session monitoring with `LATTICE_WATCH_SESSION=1` or `cargo run --locked --release --example session_check -- --observe`.

Open a login and copy its username, password or website. A short message below the fields reports whether that copy worked. To see related results, click the folder beside the title. Your search stays in place. The preview does not open websites or contact them.

After the preview closes, answer the questions in the terminal. Press Enter for anything you skipped. The [checker](tools/desktop_checks.rs) saves a numbered `Lattice results` text file beside the checker on Windows and under `target/release/examples` on Mac. It records the kit build, system version, hardware family on Mac, probe results and your answers. The graphics probe reports its own renderer. The preview can fall back to the CPU independently.

Review the file before sharing it. The checker sends nothing. If the kit fails before it produces a report, include the system version, chip family on Mac, last step that worked and what happened next. Leave out clipboard contents, account details and full terminal logs.

## Run the Sesame preview on Windows or macOS

The [vault preview](README.md#sesame-vault-preview) uses fictional accounts. Point PowerShell at a local Sesame desktop checkout that includes the vault grid styles. Desktop commit `92d9b2c` has them. The older benchmark assets at `984cfa0` lack those styles and produce overlapping rows in grid view.

```powershell
$env:SESAME_UI = "C:\Projects\sesame-desktop"
cargo run --locked --release --example sesame_preview -- dark long-grid 1000x760
```

On macOS, point `SESAME_UI` at the same files and use Command+K for search.

```sh
export SESAME_UI=/path/to/sesame-desktop
cargo run --locked --release --example sesame_preview -- system long-grid 1000x760
```

Set `LATTICE_FRAME_LOG=1` to print the backend after each successful frame. The [native desktop package](apps/sesame/README.md) describes how to attach a disposable vault and refresh an open editor.

On Windows, press Ctrl+K. Search for "northwind". The preview should show 100 items. Narrow the window to switch from two columns to one.

## Check the Windows title bar

The Sesame preview draws one title bar. At startup it fits the window to the [monitor work area](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-monitorinfo). Drag its label to move the window, double-click to maximize and restore, and right-click to open the system menu. Alt+Space should open the same menu. Try all four resize edges and corners. Press Close and release outside it to cancel. With an unsaved edit open, Close should follow the same dismissal flow as Alt+F4.

Move the window between monitors with different display scales. Check the buttons at both scales and the top-right corner when maximized. On Windows 11 with Snap Layouts enabled, hover over Maximize to check the [Snap Layouts menu](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/ui/apply-snap-layout-menu).

Other windows keep the system frame by default. To draw a Windows title bar, implement `App::windows_title_bar` and reserve three equal buttons on the right for Minimize, Maximize or Restore, and Close. The height and button width are logical pixels. The [Windows host](src/platform/desktop/title_bar.rs) uses [native hit testing](https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-nchittest) for mouse actions. Use `title_bar_changed` for hover and maximize state and `take_window_command` for commands from keyboard or accessibility actions.

## Check the Linux window buttons

Run `cargo run --example title_bar`. The [example](examples/title_bar.rs) draws one title bar and prints the buttons Lattice asks it to show. The list follows the button layout from the [desktop settings portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Settings.html) and leaves out anything the compositor or window manager cannot do. It is empty when the system draws a title bar with buttons. sway and Hyprland offer to draw the frame but have no buttons for it, so the example keeps Close there. Some compositors never say what they can do, such as the ones in Plasma 5 and sway 1.9. When they draw the frame, the list is empty too. Change the layout while the example is open and the buttons should move without a restart. Drag the bar to move the window and double-click it to maximize.

To draw the buttons in your app, read `TitleBarState::buttons` in `App::title_bar_changed`, show `left` and `right` in order, and return each press from `App::take_window_command`. Give each button a key, so one that goes away while it is held cannot press the one that takes its place. Return true from `App::drags_window` for the empty part of the bar. A press there also ends a paste that has not arrived yet.

## Check the Windows clipboard

Use fictional text. Press Ctrl+K, type a search, select it with Ctrl+A and try Ctrl+C, Ctrl+X and Ctrl+V. Ctrl+Insert copies, Shift+Delete cuts and Shift+Insert pastes. A failed cut should leave the selection intact. Try pasting a name with accents and an emoji.

Open a fictional login and copy its password. Check that Win+V history omits it and that paste stops working after 30 seconds or Ctrl+L. Repeat the copy, then copy different text in another app before locking. The newer text should still paste. The [attached vault preview](apps/sesame/README.md) disables export even from editor fields. It still accepts paste.

The [Windows host](src/platform/desktop/clipboard.rs) accepts Unicode text up to 4 MiB in UTF-8. It requests [exclusion from history and cloud sync](https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-formats) for sensitive copies. Cleanup checks the owner and [clipboard sequence number](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getclipboardsequencenumber). Other programs can still read the clipboard. A busy clipboard or abrupt exit can prevent cleanup.

The host waits for [delayed clipboard data](https://learn.microsoft.com/en-us/windows/win32/dataxchg/wm-renderformat) on a [worker thread](src/platform/paste.rs). You can keep typing or lock the vault while another app prepares text. Changing the selection, editing the field, leaving the window or locking cancels the paste. Lattice ignores results after five seconds. Windows can keep the worker busy beyond that deadline. If a paste stalls, wait for the other app to respond before retrying.

If you wrap the runtime in an `App`, forward `cut_selection` so the runtime can wait for a successful write before deleting the selection. Use `Program::allow_clipboard_export` to disable outgoing copies and cuts. Masked and secret fields reject selection export even when the program allows it.

## Check the macOS clipboard

Use fictional input in the preview. Press Command+K and type a name with accents and an emoji. Try Command+A, Command+C, Command+X and Command+V. A failed cut should leave the selection intact. If macOS asks for [paste access](https://developer.apple.com/documentation/appkit/nspasteboard/accessbehavior-86972), try denying it and check that the selection stays intact.

Copy a fictional password from a login. Wait 30 seconds or press Command+L to lock the preview. Check that the password no longer pastes. Repeat the copy, then copy different text in another app before locking. The newer text should remain available. Attached vaults keep clipboard export disabled.

The [AppKit adapter](src/platform/desktop/clipboard/macos.rs) requests [local delivery](https://developer.apple.com/documentation/appkit/nspasteboard/contentsoptions) for sensitive copies and adds [concealed and transient markers](https://nspasteboard.org/). Other apps can still read or save the data. Cleanup checks the [pasteboard change count](https://developer.apple.com/documentation/appkit/nspasteboard/changecount). Checking and clearing are separate operations. A simultaneous replacement can race with cleanup, and a crash can leave data on the pasteboard.

Both hosts accept up to 4 MiB of UTF-8 text and cancel delayed pastes on intervening input, focus loss or session reset. To test the AppKit adapter on a Mac without replacing your clipboard, run the private pasteboard tests.

```sh
cargo test --locked --release -p latticeui --lib -- platform::desktop::clipboard::macos
```

## Check Windows session locking

Use a Windows 10 or 11 desktop. The [session check](apps/sesame/examples/session_check.rs) uses fictional data and needs no desktop assets. The first command checks registration, initial state and shutdown. During the second, press Win+L, wait a few seconds and sign back in within two minutes. It must observe a block and a return to an active session. It checks that the old sender can no longer reach the UI and the vault stays locked.

```powershell
cargo run --locked --release --example session_check -- --startup
cargo run --locked --release --example session_check -- --observe
```

To check the window, set `SESAME_UI` as above and run the monitored preview. If monitoring fails to start, it exits before opening a window.

```powershell
$env:LATTICE_WATCH_SESSION = "1"
cargo run --locked --release --example sesame_preview -- system grid 1000x760
```

Start editing a fictional item, lock Windows and sign back in. The preview should show the lock screen and discard the draft. Repeat with the window minimized and after sleep. If you use Remote Desktop, disconnect and reconnect to the same session. Check with Narrator that old controls disappear and cannot act after the reset.

The [Windows listener](src/platform/session/windows/native.rs) registers for [session changes](https://learn.microsoft.com/en-us/windows/win32/api/wtsapi32/nf-wtsapi32-wtsregistersessionnotification) and [suspend and resume](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registersuspendresumenotification) on a dedicated thread. It checks the [current process session](https://learn.microsoft.com/en-us/windows/win32/api/wtsapi32/ns-wtsapi32-wtsinfoex_level1_w) before releasing a block. It also checks the state every five seconds when there is no outstanding lock, disconnect, sleep or sign-out. After an unreadable state or a lost listener, restart the app. A notification cannot undo an admitted write or recall a submitted frame.

Run `cargo run --locked --release --example session_check -- --simulate` to exercise the host bridge on any platform. This does not test the operating system.

## How it works

Call `platform::run` once from the main thread. The [event loop](https://docs.rs/winit/0.30.13/winit/event_loop/struct.EventLoopBuilder.html) belongs to that thread. The [desktop host](src/platform/desktop/mod.rs) creates one window on resume and dispatches events to the same `App` interface as Wayland. It keeps task deadlines active when drawing is suspended.

Windows reports [per-window DPI changes](https://learn.microsoft.com/en-us/windows/win32/hidpi/wm-dpichanged). The host uses physical pixels for the surface and logical coordinates for layout and input. On macOS, [AppKit](https://developer.apple.com/documentation/appkit/nsapplication) owns event delivery. Command maps to Lattice's Ctrl shortcuts.

The [GPU surface](src/gpu/surface.rs) shares surface configuration, swapchain recovery and rendering across the three platforms. The window stays alive through an owned handle on Windows and macOS. Linux uses Wayland by default and falls back to X11 through dynamically loaded `libX11.so.6` when no Wayland compositor is reachable and `DISPLAY` is set, with both Vulkan Xlib surface presentation and `XPutImage` CPU fallback. On Windows and macOS the [CPU presenter](src/platform/desktop/presenter.rs) copies the retained canvas to a [softbuffer window buffer](https://docs.rs/softbuffer/0.4.8/softbuffer/struct.Buffer.html) on each repaint.

## Limits

A session reset discards pending accessibility actions, composition and modifiers. The window accepts session input again after it presents the replacement view. Linux, macOS and Windows each provide a built-in system session monitor. On macOS, the [session listener](src/platform/session/macos/native.rs) observes `NSDistributedNotificationCenter`, `NSWorkspace` notifications and `IORegisterForSystemPower` while verifying `CGSessionCopyCurrentDictionary` before releasing a block. Distributed and workspace notifications are delivered when the main run loop is active, while IOKit power callbacks and one-second `CGSessionCopyCurrentDictionary` checks remain active on the background thread.

Both desktop hosts enable [IME composition](https://docs.rs/winit/0.30.13/winit/event/enum.Ime.html) only when the app provides a text input target. Lattice excludes masked fields. The host never sends surrounding text to the OS. Native event libraries can hold their own copies of keystrokes.

Before using either host for sensitive workflows, test real keyboards, composition, screen readers, GPU recovery and display changes on that OS. A successful smoke test alone cannot establish those behaviors.
