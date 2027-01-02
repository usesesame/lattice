# Sign people out, and lock with the computer

This page is for apps that show private things. It covers:

- [ending a session](#end-a-session), which clears what Lattice holds for it
- [signing out after a while](#sign-out-after-a-while)
- [locking when the computer locks or sleeps](#lock-when-the-computer-does)
- [stopping work that outlives a session](#work-that-outlives-a-session)
- [writing your own host](#if-you-write-your-own-host)

## End a session

Call `cx.reset_session()` when someone signs out. In the same update, replace the private data you hold and ask for the focus on
the new screen.

Lattice then drops waiting messages, timers, clipboard requests and everything typed into fields. It calls
`Program::document_retired`, and draws your new view with new controls. The window keeps its size and settings.

- `Program::document_root` runs at the start and after each session. Return a fresh root with your theme and language, because the
  old one is thrown away.
- Old senders now answer `ScheduleError::Closed`. Get new ones with `cx.sender()`.
- **Cleared is not wiped.** [Passwords and other secrets](GUIDE.md#passwords-and-other-secrets) tells you what can stay in memory.
- **What you hold outside Lattice is yours to clear.** So are stopping other work and deciding who may do what. A function that is
  already running can finish.

**From another part of your app**, such as code that notices a sign-out on the server:

```rust
let end = runtime.reset_sender();
end.send(Msg::End);
```

It works once. It wakes the window and goes before everything that waits, even when the queue is full. The session is ended before
your message arrives, and `cx.from_input()` is false for it. Use `cx.reset_sender()` to get one for the next session.

To see it happen, leave the dialog of this example open:

```sh
cargo run --locked --release --example dialog -- dark --reset-after=10
```

## Sign out after a while

Return how long, and the message:

```rust
fn idle_reset(&self) -> Option<(std::time::Duration, Msg)> {
    self.signed_in.then_some((std::time::Duration::from_secs(300), Msg::End))
}
```

Return `None` on the signed out screen. A key, a click, a touch, scrolling, a screen reader action or typing through an input method
starts the time again. Moving the mouse, a key that repeats, switching windows and messages from other threads don't.

This measures your window only. When someone is busy in another app, your app still signs them out. On Wayland you can take that
into account with [LastInput](#count-other-apps-too-on-wayland).

## Lock when the computer does

`Monitor` tells your app when the computer locks, sleeps, wakes up or switches to another person. Turn it on before you start the
window, on Linux, Windows or macOS:

```rust
let monitor = latticeui::platform::session::Monitor::system()?;
let gate = monitor.gate();
runtime.watch_session(monitor, || Msg::End);
```

> [!IMPORTANT]
> If you need this, don't show anything private when `Monitor::system()` returns an error.

Each of those events ends the session. Unlocking the computer never signs anyone in to your app.

If the monitor loses its connection or the session is gone, the app takes no input until you start a new monitor and runtime.

Try it in the preview with `LATTICE_WATCH_SESSION=1`. It closes if it can't watch.

**On Linux**, Lattice asks logind about the session your app belongs to. An app that the user manager started belongs to none. It can
use `Monitor::system_or_user_display()`, which accepts only your one local Wayland or X11 login. A login session that starts or ends
anywhere on the system, or a change of display, then blocks the app until it starts again.

**On Windows**, a separate listener watches the session and the power. [How to check it](PLATFORMS.md#locking-with-windows)

**You already know when to lock?** Use `Monitor::from_host(HostState::Blocked)` on any system, and give the `HostSession` to the code that
knows. Call `notify(HostState::Active)` only when you are sure the session is active and unlocked. Call `notify(HostState::Blocked)` on
lock, disconnect, sleep or doubt. Each call ends what was allowed before, and dropping either end blocks for good.

## Work that outlives a session

Say you save something in the background and the computer locks. Should it still be saved? Ask the gate:

1. When you accept the work, keep `gate.generation()`. It must not be empty.
2. Before you write or return a result, check that the same generation is still active.

A lock makes it inactive as soon as the monitor notices it, even before the window wakes up. **The gate doesn't notice when your own app
signs someone out,** so stop that work yourself. Lattice also checks before it shows a frame on Wayland, Windows and
macOS. It can't take back a frame that was already shown or a write you already allowed.

## Count other apps too, on Wayland

`latticeui::platform::LastInput` says how long nobody has used the computer. Watching alone keeps nobody signed in. Your app has to ask, and
pass the answer on before its own time runs out.

1. Call `LastInput::watch()` when your app starts.
2. Before the deadline, call `idle_for()` in `update`, for example from a timer.
3. If you get an answer, pass on when the computer was last used. Without an answer, leave the deadline alone.

   ```rust
   let asked = std::time::Instant::now();
   if let Some(used) = self.last_input.idle_for().and_then(|idle| asked.checked_sub(idle)) {
       cx.used_elsewhere(used);
   }
   ```

It never learns what was typed or where the pointer is. When it can't tell, it returns `None`. That is always so on X11, because it needs
version 2 of `ext_idle_notifier_v1`. Films and calls that keep the screen awake don't count as use.

<details>
<summary>How exact the answer is</summary>

Lattice asks the desktop to report 20 seconds without input, and asks every four seconds whether it still answers.

- **While someone is at the computer** it reads 20 to 26 seconds, even if they pressed a key just now.
- **After they leave** it is up to six seconds too long.
- **It can be too short** when the desktop pauses, because input is then counted from when it goes on, and reported late. One pause at the
  last input and one when the report is due can make it up to 12 seconds too short. This assumes that a desktop that goes on sends its
  report within four seconds.
- **There is no answer** once more than six seconds have passed since the last question that was answered. A pause shorter than six seconds
  can be enough for that. Watching then starts over.
- **It also starts over** when the seat or the notifier goes away, or the seat gains or loses its keyboard, pointer or touch. The first
  answer then usually takes about 28 seconds, and comes only if someone uses the computer.
- It watches one seat and leaves out time asleep. It doesn't notice a second keyboard or mouse that comes or goes.

</details>

## If you write your own host

A host is the code that owns the window. Yours has to do these things:

- Call `tick` with a steady clock before you pass on input, and wake up at `task_deadline`. Otherwise the idle time isn't kept.
- Pass on `session_monitor`, `connect` and `shutdown`, along with the events and deadlines of the runtime.
- Respect `Reply::session_reset` from events and ticks. Throw old input away until the new view is on screen, but keep handling size, focus,
  settings and closing.

The Wayland host also stops a key that repeats, text that is being composed and clipboard transfers. It takes back a sensitive copy that it
still owns. It can't take back what another app has already read.

The Linux tests for the monitor start their own private bus and need `dbus-daemon`.
