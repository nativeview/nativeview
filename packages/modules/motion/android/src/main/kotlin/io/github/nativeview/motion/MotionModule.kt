package io.github.nativeview.motion

import io.github.nativeview.host.NvNativeModuleLoader

/**
 * Dynamic native loader for the standalone `nativeview_motion` library.
 *
 * Loading `nativeview_motion` dynamically links `libnv_runtime` and auto-registers the
 * Rust `Motion` physics/clock/drag solver on `libnv_runtime`'s router via its load-time constructor.
 */
object MotionModule {
    private val loader = NvNativeModuleLoader("nativeview_motion", false, null)

    /** Loads `libnativeview_motion` from the default native library search path. */
    @JvmStatic
    fun load() = loader.load()

    /** Loads `libnativeview_motion` from an explicit absolute [path]. */
    @JvmStatic
    fun loadPath(path: String) = loader.loadPath(path)

    /** Loads `nv_runtime`, the Android JNI shell, and `nativeview_motion` from explicit paths. */
    @JvmStatic
    fun loadFromPaths(runtimePath: String, jniShellPath: String, modulePath: String) =
        loader.loadFromPaths(runtimePath, jniShellPath, modulePath)

    /** Returns true once `nativeview_motion` has been loaded in this JVM process. */
    @JvmStatic
    fun isLoaded(): Boolean = loader.isLoaded()
}
