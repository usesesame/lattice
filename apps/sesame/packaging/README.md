# Standalone Lattice packaging kit

This kit replaces `tauri-bundler` and `tauri-plugin-updater` for Sesame desktop builds on Lattice while keeping in-place upgrades working from installed Tauri 0.8.x releases.

## Windows NSIS installer

File: `windows/installer.nsi`

- Pins `perMachine` installation to `$PROGRAMFILES64\Sesame` with bundle ID `app.usesesame.desktop` and no directory picker or registry override.
- Parses `/P`, `/UPDATE`, `/R`, and `/ARGS`, skips interactive pages when `/P` is active, relaunches non-elevated via `ShellExecAsUser`, exits with code 3 via `SetErrorLevel 3` and `Quit` on downgrade, and calls `sesame-browser-host.exe unregister` on uninstall.
- Removes the WebView2 bootstrapper and never removes user vault data under `%APPDATA%` or `%LOCALAPPDATA%`.
- Requires the Unicode `ShellExecAsUser.dll` NSIS plugin in `Plugins/x86-unicode/`.
- Build with `makensis /DVERSION=0.9.0 /DBIN_DIR=dist\windows-x64 /DOUTFILE=Sesame_0.9.0_x64-setup.exe windows/installer.nsi` on Windows (or `-DVERSION=... -DBIN_DIR=... -DOUTFILE=...` on POSIX hosts), then apply the existing Authenticode, minisign, and candidate-receipt signing steps.

## Linux packages

Files: `linux/build-packages.sh`, `linux/sesame.desktop`, `linux/pre-remove.sh`

- Builds `.deb`, `.rpm`, and AppImage artifacts containing `/usr/bin/sesame`, `/usr/bin/sesame-browser-host`, the `app.usesesame.desktop` desktop entry, optional `app.usesesame.desktop.png` icon when present in `BIN_DIR`, and `pre-remove.sh`. Set `APPIMAGE_RUNTIME_FILE` to pin a pre-verified AppImage type2 runtime binary for offline or reproducible CI builds.
- Runs `/usr/bin/sesame-browser-host unregister` only on package removal, never during `.deb` or `.rpm` upgrades.
- Drops WebKitGTK, `bubblewrap`, `xdg-dbus-proxy`, and the custom WebKitGTK AppImage runtime build.
- In-app updates remain disabled on Linux per `LOOSE-01`.

## Tauri 0.8.x to Lattice upgrade rehearsal

1. Install a signed Tauri 0.8.2 build on a clean Windows test host and create a fictional vault.
2. Publish a signed Lattice test release using the `latest.json` format, minisign public key, and candidate receipt format. In Lattice, `apps/sesame/src/updater.rs` parses `latest.json`, enforces the release host allowlist, anti-downgrade, `SignedSizeGuard`, SHA-256 digest verification, and minisign `Ed` or `ED` verification through `Ed25519Verifier`, while `UpdateTransport::confirm_freshness` is the caller hook where the desktop host binds `sesame-app`'s candidate receipt and freshness verification and hands verified bytes to `Sesame`'s `src-tauri/src/adapters/platform/update_install.rs`.
3. Trigger an update from Tauri 0.8.2, verify `update_install.rs` launches the Lattice NSIS setup with `/P /UPDATE /R /ARGS`, confirm Lattice opens non-elevated and unlocks the existing vault, and confirm an older installer exits with code 3.
