package io.github.nativeview.modules.svg

import io.github.nativeview.host.NvNativeModuleLoader

/**
 * Dynamic native loader for `libnativeview_svg.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_svg` registers the Rust `Svg` Direct-FFI service on the shared
 * `libnv_runtime` router via `.init_array` with zero per-module JNI bridge code.
 */
object SvgModule {
    private val loader = NvNativeModuleLoader("nativeview_svg")

    /**
     * Loads the shared runtime, JNI shell, and `nativeview_svg` module library once.
     * Safe to call multiple times from any thread.
     */
    fun load() = loader.load()

    /** Loads the libraries from explicit filesystem paths (for desktop JVM test suites). */
    fun loadFromPaths(runtimePath: String, androidShellPath: String, modulePath: String) =
        loader.loadFromPaths(runtimePath, androidShellPath, modulePath)
}
