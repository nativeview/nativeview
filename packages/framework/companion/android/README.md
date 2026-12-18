# Android Companion Shell (`packages/framework/companion/android`)

Android Companion Shell library combining:

1. **Unified Rust `staticlib` / `cdylib` (`nativeview-companion-android` → `libnv_companion_android.a` linked into `libnv_android_shell.so`)**:
   - Links directly into `libnv_android_shell.so` via `-DNV_ENABLE_COMPANION=ON -DNV_RUNTIME_PREBUILT_LIB=.../libnv_companion_android.a` (`WHOLE_ARCHIVE` symbol retention in `packages/core/host-java/jni/CMakeLists.txt`), keeping strictly one process-wide `nativeview-runtime` and `DirectHostRegistry` on Android (with standalone `cdylib` fallback reserved for isolated JVM tests).
   - Exports `Java_io_github_nativeview_companion_NvCompanionBridge_*` (`nativeCreate`, `nativeDestroy`, `nativeAttachPrimary`, `nativeAttachDevSheet`, `nativeOpenUrl`, `nativeGoHome`, `nativeReload`, `nativeIsGuestActive`, `nativePoll`, `nativeLastError`, `nativeRegisterHttpHost`, `nativeUnregisterHttpHost`).
   - Exports `Java_io_github_nativeview_camera_NativeBarcodeDecoder_nativeDecodeQrLumaDirect` backed by pure-Rust `rqrr` (`nativeview-camera`, zero Play Services dependency, zero-copy `DirectByteBuffer` I/O).
   - Registers the SSRF-hardened Rust `DirectHttpEngine` (`interface_id = 0x0023`) into `DirectHostRegistry` and `DirectWireBridgeRegistry`.
2. **Kotlin / Jetpack Compose Android Library (`io.github.nativeview:nativeview-companion-android`)**:
   - `NvCompanionBridge`: JNI wrapper and `CompanionSession` handle loading `nv_android_shell` first (refusing split-brain fallback if `nv_android_shell` is loaded without companion symbols, falling back to `nv_companion_android` only for standalone JVM tests).
   - `NvCompanionActivity` & `CompanionHost`: primary `NvSurfaceController` attached via `nativeAttachPrimary`, `ACTION_VIEW` deep links (`nv://open`, `nv://pair`, `nv://home`, `https://nativeview.org/...` App Links), `SensorManager` accelerometer shake detector opening a Compose `ModalBottomSheet` hosting a secondary `NvSurfaceController` attached via `nativeAttachDevSheet`.
   - `CompanionModules`: wires `video`, `webview`, `camera` (`PreviewView` / `CameraXViewfinder` + Y-plane QR scan), `media-picker`, `notifications`, `share`, `web-auth`, and `http` into the Companion host Activity while keeping `packages/core/host-java` framework-free and `packages/packs/standard-android` within its LOC ceiling.
