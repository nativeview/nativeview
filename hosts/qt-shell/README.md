# NV Qt 6 Host Shell (`hosts/qt-shell`)

Thin runnable **Qt 6** desktop app shell linking the reusable module-free backends in `packages/backends/qt` (`nv::backend_qt` for `QWidget`, `nv::backend_qt_quick` for Qt Quick) plus `PRIVATE` Direct-FFI OS modules (`NvOsModules.cmake`).

## Architecture

- **`QtHost`** (`NvQtHost.*`): the shared host core: session, app modules (load / hot reload), paired thin clients, state files, queued UI-thread wakes guarded by an alive token, the `QTextLayout` text measurer, event dispatch (press / links / pointer / focus / text / scroll), and content resolution (text, cached images, canvas draw lists). Each front end implements only `sync_views`, `clear_views` and `after_sync`.
- Shared modules: `NvQtPaint` (boxes, borders, radii, images, text), `NvQtShadow` (CSS `box-shadow`: Qt SVG `feGaussianBlur` masks, cached per style, stretched as nine-patches), `NvQtText` (typography, sanitized scene strings), `NvQtDrawList` (flat `nv.res.draw_list` via `QPainter`), `NvQtImageCache` (content-keyed LRU), `NvQtSemantics` (accessibility roles / states / value / attributes).
- **`NvQtWidget`** (`NvQtWidget*`, `NvQtCustomWidgets.cpp`, `NvQtWidgetReconciler.cpp`): painted node widgets, native `QLineEdit` / `QPlainTextEdit` inputs, `QScrollArea` scroll views, accessible widgets.
- **`NvQtQuickItem`** (`NvQtQuick*`, `NvQtSGBuilder.cpp`; built when `Qt6::Quick` is found): QML `NvSurface` in `import Nv 1.0`. GUI-thread node records feed a retained `QSGNode` tree updated O(changed) in `updatePaintNode` (transform / opacity / clip / scroll nodes, solid rects, per-node HiDPI textures re-rasterized only on paint changes). Host-side picking in paint order, wheel scrolling with chaining, keyboard focus traversal, controlled text editing with IME, and a per-node `QAccessibleInterface` tree.
- **`NvQtWindowManager`**: multi-window surfaces.
- **`nv_qt_shell`** (`main.cpp`): standalone window; `--quick` selects the Qt Quick front end.

## Build, Run & Test

```bash
cargo build -p nativeview-example-kitchen-sink
cmake -S hosts/qt-shell -B hosts/qt-shell/build -G Ninja
cmake --build hosts/qt-shell/build
# nv_qt_shell_test (Widgets) + nv_qt_quick_test (Quick, software scene graph), ASan + UBSan.
NV_TEST_KITCHEN_SINK_DYLIB=$PWD/target/debug/libnativeview_example_kitchen_sink.dylib \
  ctest --test-dir hosts/qt-shell/build --output-on-failure
./hosts/qt-shell/build/nv_qt_shell --dylib target/debug/libnativeview_example_kitchen_sink.dylib [--quick]
```

Options: `--dylib <path>`, `--pair <uri> [--pair-token <token>]`, `--state <file>`, `--no-state`, `--reset-state`, `--schema <ver>`, `--width` / `--height`. Environment: `NV_STATE_DISABLE=1`, `NV_STATE_PATH=<file>`, `NV_RESET_STATE=1`. State is saved on window close, SIGINT / SIGTERM and shutdown; falling back to the built-in demo app disables persistence.
