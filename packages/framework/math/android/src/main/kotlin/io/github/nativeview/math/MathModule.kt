package io.github.nativeview.math

import io.github.nativeview.host.NvNativeModuleLoader

/**
 * Dynamic native loader for `libnativeview_math.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_math` automatically registers the stateless Rust `Math` service
 * on the single shared `libnv_runtime` router via `.init_array` with zero per-module JNI bridge
 * code.
 */
object MathModule {
    private val loader = NvNativeModuleLoader("nativeview_math")

    /**
     * Loads the shared runtime, JNI shell, and `nativeview_math` module library once.
     * Safe to call multiple times from any thread; a failed load leaves the module unloaded.
     */
    fun load() = loader.load()

    /** Loads the libraries from explicit filesystem paths (for desktop JVM test suites). */
    fun loadFromPaths(runtimePath: String, androidShellPath: String, modulePath: String) =
        loader.loadFromPaths(runtimePath, androidShellPath, modulePath)
}
