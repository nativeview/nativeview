# Android Host Shell (`hosts/android-shell`)

`libnv_android_shell` is the JNI half of `io.github.nativeview.host.NativeRuntime`: it binds Java/Kotlin hosts
to `libnv_runtime` through `nv::host::RuntimeSession`.
The standalone zero-Gradle APK (`android-app/`) renders the runtime scene on native Android Views.

| File | Contents |
|---|---|
| `NvAndroidRuntimeJni.cpp` | create / destroy (owner thread only), app attach via the runtime's `load_app_module` / `load_app_module_symbol` (hot reload, optional state carry; loaded in place on Android) / detach, `submitFrame`, viewport, tick, hit test, `scrollBy`, pairing |
| `NvAndroidSceneJni.cpp` | packed scene frame in the generated `NvJniFrame` layout (`long[]` header + cached `DirectByteBuffer` slabs: deltas incl. `moved_indices` / `dirty_resources`, `scroll_offsets`, tables with their sparse row index), per-call resource views |
| `NvAndroidEventsJni.cpp` | `NV0V` v2 `EventRing` (`EventRingWriter`; header, arena spans, framing flags, and UTF-8 validated) → 64-byte-aligned `NvEventBatch`, host text measurer and wake listener callbacks into Java (runtime threads attached once as daemons) |
| `android-app/` | `NvMainActivity` (standalone zero-Gradle Activity hosting `io.github.nativeview.android.NvAndroidViewSurface`, pairing intent, keys); reusable pure-Android Views (`NvAndroidViewSurface`, `NvSceneRenderer`, `NvComponentSync`, `NvAndroidPaintView`, `NvViewStyle`, `NvTextMeasurer`, `NvOverlayLayer`, `NvWindowInsetsBridge`, `NvBackCloseRequest`) live in `packages/backends/android/`, with canvas/SVG components in `packages/modules/{canvas,svg}/android/` |

Contracts locked at compile time: the packed frame layout is generated once (`nv codegen abi`:
`NvJniFrame.java` + `nv_jni_frame.generated.hpp`), and CMake turns every `STATUS_*`, the
runtime schema hash, and the frame `LAYOUT_HASH` of the generated Java into unconditional
`static_assert`s (`nv_java_contract.generated.hpp`). Every JNI entry returns a non-negative
`STATUS_*` (values go through out arrays), checks and clears pending Java exceptions after each
JNI call that can raise, and releases the held scene first, so the runtime is never `Busy`
because of Java.

`NvSceneRenderer` is O(changed): a frame directly following the previous one in the same
`scene_epoch` touches only removed ids, content-dirty nodes (incl. inherited typography), parents
whose children changed, moved nodes (geometry), and the views bound to its `dirty_resources`
(indexed by resource id); a redelivered frame is a no-op; a new epoch drops every view first; any
other gap reconciles all live nodes. Runtime `scroll_offsets` drive scroll-to / restore. Inputs
honor `nv.interaction.disabled`, keep the caret when the app rewrites the value, repair lone
surrogates, and submit once per Enter. Renderer-caused focus / scroll / text callbacks are
suppressed while a frame is applied, and keys go to the focused View's node. Its unit suites run
under Robolectric in `packages/backends/android`.

## Standalone APK & Emulator Launcher (`cargo nv build/run -t android`)

```bash
# Build + verify the signed zero-Gradle APK (`--shell view`, the Android default)
cargo nv build -p nativeview-example-kitchen-sink -t android --shell view

# Build, install, and launch on an online Android emulator/device (optionally pass `--device <SERIAL>`)
cargo nv run -p nativeview-example-kitchen-sink -t android --shell view
```

1. Cross-compiles `libnv_runtime.a` and the app crate for `aarch64-linux-android` (NDK Clang).
2. Builds `libnv_android_shell.so` in the shared cache (`<target_dir>/nv-hosts/android-shell-arm64-v8a-<profile>/`) via NDK CMake (`-DNV_SKIP_CODEGEN=ON -DNV_RUNTIME_PREBUILT_LIB=...`).
3. Compiles `io.github.nativeview.host` (with its generated `io.github.nativeview.host.generated` ABI / tables) and the Activity against `android.jar`, dexes via `d8` (automatically switching off OpenJ9 onto a HotSpot/JBR JDK), packages, aligns, and signs `<target_dir>/nv-apps/<lib>/android-view/<lib>-<profile>.apk`.
4. `cargo nv run` installs via `adb install -r` and launches `<app_id>/io.github.nativeview.android.NvMainActivity`.

Pairing: launch with `--es pair_connect ws://host:port/nativeview-wire --es pair_token <token>` or an
`nv://pair?endpoint=...&token=...` link (TLS transports need `cert_sha256` in the URI).

## End-to-end JNI suites (CTest, desktop JVM)

The same JNI library builds for the desktop and runs under a real JVM (`-Xcheck:jni`, so any JNI
misuse aborts) against real `NV02` frames from `nativeview-host-fixtures` (production `NodeStore` +
standard tables, image and canvas resources):

```bash
cmake -S hosts/android-shell -B /tmp/nv-android-host-test \
  && cmake --build /tmp/nv-android-host-test \
  && ctest --test-dir /tmp/nv-android-host-test --output-on-failure
```

- `android_scene_jni_test`: packed frames over every standard table, resources (URL, inline bytes,
  canvas draw list mirrored raw), deltas (edit, image swap, removal), validation of bad input,
  viewport, host text measurer (install / throwing / NaN / removal), hit test (miss and NaN are
  node 0), scroll clamping, `dirty_resources`, `SceneSemantics` (kinds, inherited typography),
  `RuntimeSurface` re-entrancy, `load_app_module` hot reload (v1 → v2, bad interface, non-ASCII
  missing library), `scene_epoch` across reload / pairing / detach, pairing replacing a running app
  (invalid URIs keep it), recycled and ephemeral `dirty_resources`, off-thread destroy refused.
- `android_events_jni_test`: every `EventRingWriter` payload (incl. key, pointer, layout, table
  events in the canonical field order) reaches a real attached app byte-exact; malformed rings
  never reach it; the app's re-render after the batch.
- `android_pair_jni_test`: loopback RFC 6455 pairing server, wake listener on a runtime thread,
  keyframe render, cross-thread `pairIsConnected`, URI validation, disconnect.
