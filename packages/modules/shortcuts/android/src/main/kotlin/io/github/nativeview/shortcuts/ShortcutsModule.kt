package io.github.nativeview.shortcuts

import io.github.nativeview.host.NvNativeModuleLoader

/**
 * Dynamic native loader for the standalone `nativeview_shortcuts` library.
 *
 * Loading `nativeview_shortcuts` dynamically links `libnv_runtime` and auto-registers the
 * Rust `Shortcuts` service on `libnv_runtime`'s router via its load-time constructor.
 */
object ShortcutsModule {
    private val loader = NvNativeModuleLoader("nativeview_shortcuts", false, null)

    /** Loads `libnativeview_shortcuts` from the default native library search path. */
    @JvmStatic
    fun load() = loader.load()

    /** Loads `libnativeview_shortcuts` from an explicit absolute [path]. */
    @JvmStatic
    fun loadPath(path: String) = loader.loadPath(path)

    /** Loads `nv_runtime`, the Android JNI shell, and `nativeview_shortcuts` from explicit paths. */
    @JvmStatic
    fun loadFromPaths(runtimePath: String, jniShellPath: String, modulePath: String) =
        loader.loadFromPaths(runtimePath, jniShellPath, modulePath)

    /** Returns true once `nativeview_shortcuts` has been loaded in this JVM process. */
    @JvmStatic
    fun isLoaded(): Boolean = loader.isLoaded()
}
