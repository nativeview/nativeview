package io.github.nativeview.modules.lottie

import io.github.nativeview.host.NvNativeModuleLoader

/**
 * Dynamic native loader for `libnativeview_lottie.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_lottie` registers the Rust `Lottie` Direct-FFI service on the shared
 * `libnv_runtime` router via `.init_array` with zero per-module JNI bridge code.
 */
object LottieModule {
    private val loader = NvNativeModuleLoader("nativeview_lottie")

    /**
     * Loads the shared runtime, JNI shell, and `nativeview_lottie` module library once.
     * Safe to call multiple times from any thread.
     */
    fun load() = loader.load()

    /** Loads the libraries from explicit filesystem paths (for desktop JVM test suites). */
    fun loadFromPaths(runtimePath: String, androidShellPath: String, modulePath: String) =
        loader.loadFromPaths(runtimePath, androidShellPath, modulePath)
}
