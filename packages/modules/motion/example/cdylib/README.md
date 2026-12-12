# `nativeview-example-motion-showcase-cdylib`

Thin `cdylib` leaf exporting `nv_get_interface` for `nativeview-example-motion-showcase` (`[INV:app-export-leaf-only]`).

## Build

```bash
cargo build --manifest-path packages/modules/motion/example/cdylib/Cargo.toml --release
```

## Usage

Load the built `libnativeview_motion_showcase_cdylib.{dylib,so,dll}` in any NativeView desktop or TUI host shell (such as `nativeview-skia-shell`, `nv_macos_shell`, `nv_gtk_shell`, `nv_windows_shell`, or `nativeview-tui-shell`).
