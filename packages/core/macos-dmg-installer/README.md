# `nativeview-macos-dmg-installer`

Single-sourced macOS `.dmg` double-click self-installer shared by macOS NativeView hosts (`macos-shell` via C ABI and `skia-shell` via Rust API).

When an `.app` bundle has `NvAutoInstallFromDMG = true` in `Contents/Info.plist` and is launched from a read-only mounted `.dmg` (including macOS App Translocation), `maybe_auto_install_from_dmg()`:

1. Resolves the original mounted `.dmg` path via `SecTranslocateCreateOriginalPathForURL` when translocated.
2. Copies the bundle atomically via `/usr/bin/ditto` into `/Applications` (or `~/Applications` if `/Applications` is not writable — zero password prompt).
3. Strips `com.apple.quarantine` on the installed copy.
4. Spawns a detached helper to relaunch the installed `.app` and unmount the `.dmg` (`hdiutil detach`), returning `true` so the DMG process can exit immediately.
