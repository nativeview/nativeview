package io.github.nativeview.gestures

import io.github.nativeview.host.NvNativeModuleLoader

/**
 * Dynamic native loader for `libnativeview_gestures.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_gestures` automatically registers the Rust `Gestures` service on the
 * single shared `libnv_runtime` router via `.init_array` with zero per-module JNI bridge code.
 */
object GesturesModule {
    private val loader = NvNativeModuleLoader("nativeview_gestures")

    /**
     * Loads the shared runtime, JNI shell, and `nativeview_gestures` module library once.
     * Safe to call multiple times from any thread.
     */
    fun load() = loader.load()

    /** Loads the libraries from explicit filesystem paths (for desktop JVM test suites). */
    fun loadFromPaths(runtimePath: String, androidShellPath: String, modulePath: String) =
        loader.loadFromPaths(runtimePath, androidShellPath, modulePath)
}
