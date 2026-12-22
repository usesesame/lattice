# Native Sesame desktop

This package contains the native desktop model and screens. Its [window](src/window.rs) runs on Linux Wayland, Windows and macOS. The preview uses fictional data. It reads desktop styles and fonts from a local checkout. Use only fictional input.

Run these commands from the workspace root.

```sh
export SESAME_UI=/path/to/sesame-desktop
cargo run --locked --release --example sesame_preview -- light grid 1260x772
cargo test --locked --release -p sesame-native-ui --lib --example sesame_preview
```

See the [preview guide](../../README.md#sesame-vault-preview) for other scenes and controls.

## Windows launcher

The [graphical launcher](examples/windows_preview.rs) shares the [preview code](examples/shared/launch.rs) with the command line example. It always requests session monitoring unless started with the single argument `--demo`. It ignores `SESAME_UI` and resolves the assets beside the executable.

Build from the workspace root with `cargo build --locked --release --example windows_preview`. For the icon and file properties, compile [preview.rc](windows/preview.rc) with the Windows resource compiler and the Sesame desktop `src-tauri/icons` directory on its include path. Pass the resulting resource to the linker with `cargo rustc --locked --release -p sesame-native-ui --example windows_preview -- -C link-arg=preview.res`. Use an absolute resource path if your compiler writes it elsewhere.

Copy the executable as `Sesame Preview.exe`. Beside it, put the desktop files `design/tokens.css`, `design/fonts` with their licenses and `src/app.css` under `assets`, keeping their relative paths. See the [platform checks](../../PLATFORMS.md#try-a-packaged-preview).

## Where to make changes

- [Desktop](src/lib.rs) owns the model. [Program](src/program.rs) routes input and replies. [Navigation](src/navigation.rs) defines each destination and its sidebar entry. A locked window has no active page.
- [The collection](src/collection.rs) owns list order and filters. [The vault](src/vault.rs) renders rows and cards. [Details](src/details.rs), [bulk actions](src/bulk.rs) and [the account menu](src/account_menu.rs) use the same row indices.
- [The editor](src/editor.rs) handles drafts, validation and confirmation. [Its view](src/editor/view.rs) builds the modal. [The store](src/store.rs) tracks outstanding requests and applies replies only to their original operation.
- [Application](src/window.rs) connects the model to the runtime. The [preview launcher](examples/sesame_preview.rs) chooses assets, scene, window size and platform options. [Sample data](src/sample.rs) stays in this package.

## Starting locked

Use `Application::locked_records(dark, vault, monitor)` to start with an empty window and a master password prompt. The constructor calls `vault.lock()` before starting the worker. Supply a trusted [session monitor](../../README.md#ending-a-session). The bundled preview still uses fictional data.

Implement [RecordVault::unlock](src/backend/records.rs) in the host. The worker passes the password as a `Secret` and a function called `live`. Authenticate with the host's existing password checks and attempt limits. Return a complete `Snapshot` only after successful authentication. Use `Failure::Denied` for rejected credentials and `Failure::Busy` for a temporary delay. The default implementation refuses the request. This path never calls the disposable vault's `reopen` method.

Check `live()` before admitting a session. Cancel, idle lock and session changes invalidate the request. The worker discards late results and calls `lock` on errors, invalid records and undeliverable approvals. Make `lock` safe to repeat and keep it independent of the window thread. A running host call can outlast cancellation.

If the host owns temporary permissions, implement `RecordVault::session_revoker`. Return a callback that can invalidate them immediately. The window calls it when it retires the session, even when the worker queue is full. Keep it safe to repeat and never wait for the worker or perform I/O in it. The worker calls `lock` separately. A trusted host that receives desktop events must also revoke access at the source, since the window may be suspended.

The [unlock tests](src/store/tests/unlock.rs) cover input, cancellation and repeated authentication. Run them with `cargo test --locked --release -p sesame-native-ui --lib -- store::tests::unlock`.

## Adding sign-in and secure notes

Use `Application::with_sign_in` to connect a [SignIn](src/backend.rs) host and an optional [SecureNotes](src/backend/records.rs) adapter to the same vault and monitor. Set `create` only when starting a new disposable profile. The host owns authentication, recovery confirmation, attempt limits and PIN changes. Check the session before admitting a change and reject stale revisions before writing.

Return note summaries without bodies and use the same snapshot revision for notes and logins. Search returns IDs in relevance order. Report other kinds in the catalog's unsupported list. The note adapter handles authorized reads, renames and replacements. The preview hides an open note after 15 seconds of inactivity and discards unsaved edits when the selection changes.

## Testing a save against Sesame storage

On Linux, run `bash apps/sesame/host-check/run.sh /path/to/Sesame` from the Lattice root. Use a local desktop checkout containing the commit pinned in the [runner](host-check/run.sh). Cargo needs the [locked crates](host-check/Cargo.lock) cached for offline use. The runner reads the commit directly and removes its temporary files on exit.

The [tests](host-check/src/lib.rs) open a fictional vault in a headless window, edit an existing login, lock and reopen it from disk. They also check password confirmation and competing edits. The [lock tests](host-check/src/locking.rs) pause a confirmed save before writing and after commit. They use an in-memory clipboard and local approval and scan state. The [test host](host-check/src/host.rs) serializes writes within one process and rejects any change to the vault revision since the draft opened. It cannot coordinate with a separate process.

## Refreshing an open vault

For an already open disposable vault, pass the initial `Snapshot` to `Desktop::with_records` and implement `reopen` for its test button. Both startup paths use `refresh` for subsequent snapshots. If you used the earlier record list, move it into `Snapshot::records` and supply `Snapshot::folders`. Clone a `Collection` when you need to reuse it.

Give every login and folder a stable, nonblank ID. Never reuse an ID for a different object. Set `record.row.fields.folder` to a folder ID or `None`. Folder names must be distinct after lowercasing. The picker reserves "No folder", "All items" and "Favourites". It rejects blank names, surrounding whitespace, control characters and directional overrides. Increase a login's revision whenever its data changes. Without the note adapter, search returns login IDs.

On a change, send `Msg::Refresh` through `window.runtime.sender()` and handle a full or closed queue. The worker combines repeated requests during a save or refresh. A missing ID means deletion. The [store](src/store.rs) rejects the whole update if an ID repeats, a folder reference is missing, a revision goes backwards or data changes at the same revision. A failed refresh keeps the draft open and blocks saving. A successful retry still requires a separate save.

The editor follows a renamed folder by ID. If the folder disappears, choose another or select "No folder". When the host reports a save conflict, the editor keeps the draft open and refreshes the list. Reopen the login to edit the latest version. Lock clears the editor and retires outstanding requests.

The host receives a `Draft<String, String>` with the original login ID and revision for edits. Check authorization, the current revision, the destination and the supplied `live` function at the write boundary. Return the same login ID with a higher revision for edits or a fresh ID for creation. Return the requested folder ID in either case. The UI can reject an inconsistent reply but cannot undo a write the host already admitted. The [worker tests](src/store/tests.rs) show a fictional adapter.

## Connecting an existing disposable vault

A separate host can depend on this package and implement [Vault](src/backend.rs). Pass the initial rows and the adapter to `Desktop::with_vault`, then build `Application::new(model)`. Pass a [session monitor](../../README.md#ending-a-session) to `watch_session` before calling `window` or `into_runtime`. Both paths bind the same monitor to the worker and the UI. Linux, macOS and Windows provide a system source. Other hosts must supply their own trusted source. The [session check](examples/session_check.rs) exercises the preview with fictional rows.

The [worker](src/worker.rs) serializes requests on one thread. Keep row indices stable until reopen. Return matching indices for search and a complete row with its new revision after save. The adapter owns authorization, revision checks and the write. Check the supplied `live` function again immediately before admitting a write. Lock can run more than once. A write already admitted can finish after lock. The old reply cannot update the reopened window.

The fixture uses a test helper to reopen. It does not implement desktop authentication. Bulk changes and clipboard release remain disabled for attached vaults. The shipping desktop and its storage dependencies live outside this workspace.
