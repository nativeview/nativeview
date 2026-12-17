# Windows host shell (`hosts/windows-shell`)

Thin runnable Win32 CLI + optional react-native-windows Fabric (`nv_rnw_component`) shell linking
the reusable module-free backend in `packages/backends/windows` (`nv::backend_windows`) plus
`PRIVATE` Direct-FFI OS modules (`NvOsModules.cmake`) and the `nativeview-accessibility-windows` UIA hook.

## Layers

| Files | Platform | Role |
|---|---|---|
| `VisualTree.cpp`, `nv/windows/visual_tree.hpp` | every OS | Retained model. `RetainedTree` mirrors the scene O(changed) into owned `WinNodeVisual`s: visual style, box shadows, inherited typography (`TextPaint`), text, images (URL / bytes), `nv.canvas` draw lists, text-input rows, scroll offsets, interaction, ARIA semantics, links. Also paint-order walk (z-index, scroll shift, clips, visibility, opacity), hit testing, image-fit and shadow damage reach. |
| `Host.cpp`, `nv/windows/host.hpp` | every OS | One runtime surface (`HostSession`): in-process app, `cdylib` with state-preserving hot reload, or paired `nv dev`. Also app-state files, props / hot patches, and input: press / link at a point, wheel → `scroll_by` + `Scroll` (edge chaining), hover `Pointer*`, cursors, text / submit / focus. On Windows it installs the DirectWrite measurer. |
| `WindowManager.cpp`, `nv/windows/window_manager.hpp` | every OS | Multi-window lifecycle: modal blockers, close veto, cascade close, quit on last close. Uses headless `NvWinHost`s off Windows. |
| `nv/windows/text_measurer.hpp` | Windows | DirectWrite paragraph measurer (`NvRuntimeMeasureParagraphFn`) and the `IDWriteTextLayout`s the painter draws: per-run family, size, weight, style, letter spacing, plus wrapping, alignment, decoration, line height, max lines. |
| `D2DShadow.cpp` | Windows | CSS `box-shadow` as Direct2D effect graphs (`Shadow` / `Flood` / `Composite` over command lists of the rounded shapes), built per node in box coordinates (outer around the border box, inset into the padding box). A moved box only changes the draw offset. Blurred shadows of bounded boxes also have Direct2D cache their output. |
| `D2DRenderer.cpp`, `NvWinD2DMedia.cpp` | Windows | Direct2D painter: rounded backgrounds and clips, borders, opacity layers, images and canvas `nv.res.draw_list` flat draw lists (clipped to the corner radius), text. Repaints only the damaged area. `D2DPaintCache` holds one target's resources: WIC images (`data:` / local `file:` / paths / inline bytes; UNC and remote hosts refused) and per-node DirectWrite layouts. Also headless BMP export. |
| `D2DPaintCache.cpp`, `VisualTreeDamage.cpp` | Windows / every OS | `filter` and `backdrop-filter`: content filters record the subtree into a command list and draw it through a per-node effect chain (`GaussianBlur`, `ColorMatrix`, `Morphology`, `DirectionalBlur`, drop shadow); backdrops replay the scene below the node, cropped, filtered and clipped to the border shape. Each use of a chain in a frame has its own graph (Direct2D evaluates graphs at `EndDraw`). `VisualTreeDamage.cpp` widens damage by filter spill and whole backdrops. |
| `HostWindow.cpp`, `nv/windows/host_window.hpp` | Windows | Per-monitor-DPI window. Runtime wakes are posted (`WM_APP_WAKE`) and dropped once the window is destroyed. Native child component overlays via `WinNativeViewComponent` (e.g. opt-in `text-input` `EDIT` leaf). Cursors, hover tracking, links open via `ShellExecuteW`. |
| `NvRnwComponentView.{hpp,cpp}` | Windows + RNW | Optional react-native-windows 0.83+ Composition Fabric component on top of `NvWinHost`. Built only as `nv_rnw_component` (`-DNV_WITH_RNW_FABRIC=ON`). The host never depends on it. |

## Build & test

On every OS (macOS / Linux run the portable model, controller and window-manager suites):

```bash
cmake -S hosts/windows-shell -B build/windows-shell -G Ninja
cmake --build build/windows-shell
ctest --test-dir build/windows-shell --output-on-failure
```

On Windows (MSVC + Ninja), the same commands also build `nv_windows_shell.exe`. The test then adds
the Direct2D / DirectWrite / WIC / live-window suite. `NV_TEST_KITCHEN_SINK_DYLIB=<path to
nativeview_example_kitchen_sink.dll>` runs the live Rust `cdylib` test. React-native-windows component:
add `-DNV_WITH_RNW_FABRIC=ON -DRNW_GENERATED_DIR=<rnw app>\Generated Files`.

## Run

```powershell
nv_windows_shell.exe                                  # built-in counter demo
nv_windows_shell.exe --dylib target\debug\nativeview_example_kitchen_sink.dll
nv_windows_shell.exe --pair nv://127.0.0.1:7878 --pair-token <token>
nv_windows_shell.exe --dylib app.dll --screenshot out.bmp --scale 2   # headless
```

The command line and app-state policy are shared with every native shell
(`nv/host/launch_options.hpp`; `wmain`, so paths are UTF-8 for any code page): `--state <file>`,
`--no-state`, `--reset-state`, `--schema <ver>`, `NV_STATE_DISABLE=1` (wins even over `--state`),
`NV_STATE_PATH=<file>`, `NV_RESET_STATE=1`.

- Paired apps keep their state on the server.
- `--reset-state` clears the file only once the requested app is running.
- When pairing or the dylib load fails, the window runs the built-in counter with persistence
  disabled, so the failed app's state is neither restored nor overwritten.
- `--screenshot` exits 1 instead.
