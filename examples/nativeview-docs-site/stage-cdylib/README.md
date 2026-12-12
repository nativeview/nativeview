# `nativeview-docs-site-stage-cdylib`

Thin `cdylib` leaf exporting `nv_get_interface` for `nativeview_docs_site::StageCaptureApp` (`[INV:app-export-leaf-only]`).

## Build

```bash
cargo build --locked -p nativeview-docs-site-stage-cdylib --release
```

## Usage

Load `libnativeview_docs_site_stage_cdylib.{dylib,so,dll}` in any NativeView host shell (`nativeview-skia-shell`, `nv_macos_shell`, `nv_gtk_shell`, `nv_windows_shell`, or `nativeview-tui-shell`) with `--demo camera` or `--demo motion` and `--theme dark` or `--theme light` (or `NV_DEMO` / `NV_COLOR_SCHEME`) to capture the compact `420x520` interactive stage widgets without outer page chrome.
