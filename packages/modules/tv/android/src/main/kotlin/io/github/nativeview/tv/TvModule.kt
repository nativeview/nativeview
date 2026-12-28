package io.github.nativeview.tv

import io.github.nativeview.host.NvNativeModuleLoader

/**
 * Dynamic native loader for the standalone `nativeview_tv` library.
 *
 * Loading `nativeview_tv` dynamically links `libnv_runtime` and auto-registers the
 * Rust `Tv` spatial focus service on `libnv_runtime`'s router via its load-time constructor.
 */
object TvModule {
    private val loader = NvNativeModuleLoader("nativeview_tv", false, null)

    /** Loads `libnativeview_tv` from the default native library search path. */
    @JvmStatic
    fun load() = loader.load()

    /** Loads `libnativeview_tv` from an explicit absolute [path]. */
    @JvmStatic
    fun loadPath(path: String) = loader.loadPath(path)

    /** Loads `nv_runtime`, the Android JNI shell, and `nativeview_tv` from explicit paths. */
    @JvmStatic
    fun loadFromPaths(runtimePath: String, jniShellPath: String, modulePath: String) =
        loader.loadFromPaths(runtimePath, jniShellPath, modulePath)

    /** Returns true once `nativeview_tv` has been loaded in this JVM process. */
    @JvmStatic
    fun isLoaded(): Boolean = loader.isLoaded()
}
