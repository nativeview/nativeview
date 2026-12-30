# `io.github.nativeview.compose` — Native View Engine Host Kit for Jetpack Compose

Android Library Gradle module (`io.github.nativeview.compose`) for embedding **Native View Engine (NV)** apps inside Jetpack Compose and Android `ComponentActivity` hosts through `libnv_runtime`.

## Architecture

Compose binds to `libnv_runtime` through the shared `io.github.nativeview:nativeview-host-java` runtime (included
build of `packages/core/host-java`) and `libnv_android_shell` (JNI):

- **`NvSurfaceController.kt`**: `NvRuntimeHost` (`NativeRuntimeHost` over `RuntimeSurface`; JVM
  fakes in tests), `NvSource` (app `.so` loaded by the runtime's `load_app_module`, hot-reloadable
  with `carryState`, or `nv pair` pairing), the observable `NvSceneSnapshot`, and input →
  `EventRing` events (press, text change, submit, focus / blur, scroll — which also syncs the
  runtime's scroll offsets for hit testing).
- **`NvScene.kt`**: `NvSceneCapture` turns each acquired frame (`SceneReader` over the
  generated `NvTables` specs) into an immutable snapshot in O(changed): on the frame right after
  the previous one it rebuilds only removed, content-dirty (incl. inherited typography), and moved
  (geometry only) nodes and reuses every other `NvNode`; a redelivered frame is a no-op; a gap or
  new `scene_epoch` rebuilds all. Kinds come from table presence; rects are parent-relative;
  pluggable component leaves (`image`, `svg`, `canvas`, `toggle`, `gauge`, `progress`, `date-text`,
  `charts` in `packages/modules/*/compose`) capture their own resource-backed state; runtime
  `scroll_offsets` are captured per container.
- **`NvSurface.kt`** / **`NvText.kt`**: `@Composable fun NvSurface(controller, modifier)` draws the
  snapshot (`BasicText`, `BasicTextField`, pluggable component leaves, scroll
  containers for every `nv.scroll.axes` value incl. both / none, boxes) and installs
  `NvComposeTextMeasurer`, so runtime layout measures text with Compose's own `TextMeasurer`.
  Nodes are keyed by `(scene epoch, node id)`, so no scroll / field / focus state leaks into a new
  epoch; runtime scroll offsets drive scroll-to / restore. `visibility: hidden` nodes keep their
  box but take no clicks, focus, or semantics; disabled inputs are disabled. Text fields are
  controlled: a keystroke the app rejects or rewrites snaps back to the runtime value, and lone
  surrogates are repaired (`Utf8.wellFormed`) before they are sent.
- The [standard Android pack](../../packs/standard-android/README.md) provides `NvHostActivity` and `NvAndroidDirectHosts` for apps that use Android services and video playback.

Props, commands, and app → host emitted events are not part of the runtime ABI (Model A apps own
their state); they are tracked in `docs/BACKLOG.md`.

## Build & Test

Run all JVM (JUnit 5) and Compose (Robolectric) unit tests:

```bash
cd packages/backends/compose
./run-tests.sh
```

Or invoke Gradle directly with a HotSpot/JBR JDK 17–21 and `ANDROID_HOME` configured (avoid Eclipse OpenJ9; see `docs/UPSTREAM.md`):

```bash
cd packages/backends/compose
JAVA_HOME=/Library/Java/JavaVirtualMachines/temurin-21.jdk/Contents/Home \
  ANDROID_HOME="$HOME/Library/Android/sdk" \
  ./gradlew testDebugUnitTest assembleDebug
```

## Usage Example

```kotlin
class MainActivity : ComponentActivity() {
    private lateinit var controller: NvSurfaceController

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val d = resources.displayMetrics.density
        val main = Handler(Looper.getMainLooper())
        controller = NvSurfaceController(
            NativeRuntimeHost(1, 360f, 800f, d, Executor { main.post(it) }),
            context = this,
        )
        controller.start(NvSource.App(applicationInfo.nativeLibraryDir + "/libnv_app.so"))
        setContent { NvSurface(controller, Modifier.fillMaxSize()) }
    }

    override fun onDestroy() {
        controller.close()
        super.onDestroy()
    }
}
```
