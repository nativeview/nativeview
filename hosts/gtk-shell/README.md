# GTK4 Native Host Shell (`hosts/gtk-shell`)

Thin runnable **GTK4** (Linux Wayland/X11, and macOS via Homebrew GTK) app shell linking the
reusable module-free backend in `packages/backends/gtk` (`nv::backend_gtk`) plus `PRIVATE`
Direct-FFI OS modules (`NvOsModules.cmake`).

## Architecture

- **`NvGtkHost` (`NvGtkHost.*`)** owns a `nv::host::HostSession` (runtime, app attach, `cdylib`
  load / hot reload, pairing, app-state files) and a `nv::host::RetainedTree<Adapter>`:
  - Each sync holds one `RuntimeSceneGuard` and visits only the runtime's dirty nodes
    (`dirty_indices`); a source change (attach / load / reload / pair) runs one full pass.
  - Runtime wakes are always queued onto the GTK main loop (`g_idle_source_new`), never run inline.
  - A **Pango** measurer is installed as the runtime's text measurer.
- **Widget mapping (`NvGtkReconciler.cpp`)**: the view tag is `WidgetKind | accessible role << 8`,
  so a kind or role change recreates the widget.
  - views → `GtkFixed`; text → `GtkLabel`; images → `GtkPicture` (content-keyed texture LRU);
  - single-line inputs → `GtkEntry`, multiline → `GtkTextView` (controlled text via
    `nv::host::ControlledText`: app values win, user echoes are absorbed);
  - scroll nodes and `overflow: scroll` → `GtkScrolledWindow` + inner `GtkFixed`;
  - `nv.canvas` nodes → `GtkDrawingArea` painting the flat `nv.res.draw_list` with Cairo (`NvGtkMedia.cpp`).
- **Style & accessibility (`NvGtkStyleA11y.cpp`)**: per-node CSS rules under host-scoped classes
  (`.nv-host-<id>-node-<node_id>`) in one `GtkCssProvider`; ARIA roles / states / properties map
  to `GtkAccessible`.
- **Input**: `GtkGestureClick` presses and link activation, text change / submit / focus / blur,
  and scroll offsets (kept in step with the runtime's `scroll_by`).
- **`NvGtkWindowManager`**: multi-window surfaces, one host per window.

## Prerequisites

**Ubuntu / Debian (22.04 / 24.04+):**

```bash
sudo apt-get update
sudo apt-get install -y build-essential cmake ninja-build pkg-config libgtk-4-dev xvfb
```

**Fedora:**

```bash
sudo dnf install -y gcc-c++ cmake ninja-build pkgconf-pkg-config gtk4-devel xorg-x11-server-Xvfb
```

**macOS (optional, via Homebrew):**

```bash
brew install gtk4 pkg-config cmake ninja
```

A Rust toolchain is required: the build compiles `libnv_runtime` through `NvRuntime.cmake`.

## Build & Test

Debug / untyped builds enable ASan + UBSan (`NV_HOST_SANITIZE`, see `NvHostStack.cmake`).

```bash
cmake -S hosts/gtk-shell -B hosts/gtk-shell/build -G Ninja
cmake --build hosts/gtk-shell/build

# Desktop session:
ctest --test-dir hosts/gtk-shell/build --output-on-failure
# Headless Linux CI:
xvfb-run -a ctest --test-dir hosts/gtk-shell/build --output-on-failure

# Also run the live Rust kitchen-sink cdylib (render, measure, press, hot reload):
cargo build -p nativeview-example-kitchen-sink
NV_TEST_KITCHEN_SINK_DYLIB="$(pwd)/target/debug/libnativeview_example_kitchen_sink.so" \
  xvfb-run -a ctest --test-dir hosts/gtk-shell/build --output-on-failure
```

## Preview app (`main.cpp`)

```bash
./hosts/gtk-shell/build/nv_gtk_shell                     # built-in counter demo
./hosts/gtk-shell/build/nv_gtk_shell --dylib target/debug/libnativeview_example_kitchen_sink.so
./hosts/gtk-shell/build/nv_gtk_shell --pair nv://host:port --pair-token <token>
```

Options: `--state <file>`, `--no-state`, `--reset-state`, `--schema <ver>`, `--width W`, `--height H`
(env: `NV_STATE_DISABLE=1`, `NV_STATE_PATH=<file>`, `NV_RESET_STATE=1`). App state persists
across launches unless the shell fell back to the built-in demo after a failed load or pair.
