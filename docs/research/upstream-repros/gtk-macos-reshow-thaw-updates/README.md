# GTK4 macOS: re-showing a hidden toplevel logs `gdk_surface_thaw_updates: assertion 'surface->update_freeze_count > 0' failed`

**Verdict:** genuine upstream bug in the macOS GDK backend. Still present on GTK `main` (checked 2026-12).

## Versions
- gtk4 4.24.2 (Homebrew, `pkg-config gtk4`), macOS arm64, native macOS backend.

## Cause (`gdk/macos/gdkmacossurface.c`, main)
- `gdk_macos_surface_constructed` calls `gdk_surface_freeze_updates` once.
- `_gdk_macos_surface_show` calls `gdk_surface_thaw_updates` on **every** unmapped -> mapped transition.
- `gdk_macos_surface_hide` unmaps without freezing again.

So the first show balances the construction freeze and every later show (after a hide) thaws a
count that is already 0, which `gdk_surface_thaw_updates` reports as a CRITICAL. Rendering is not
affected (the count is guarded), but the log is noise and `G_DEBUG=fatal-criticals` aborts.

## Repro
`./run.sh` (needs a display; builds into `out/`).

Expected: no output besides the `mapped=` lines. Actual (4.24.2):
```
mapped=1
re-present
mapped=1
Gdk-CRITICAL **: gdk_surface_thaw_updates: assertion 'surface->update_freeze_count > 0' failed
```

## Where we hit it
`NvGtkWindowManager::native_show` after `native_hibernate` (flyout dismiss and re-open), and
`hosts/gtk-shell/tests/window_manager.cpp`, which maps / unmaps / re-maps a flyout window.
