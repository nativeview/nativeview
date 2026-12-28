package io.github.nativeview.i18n

import io.github.nativeview.host.NvNativeModuleLoader

/**
 * Dynamic native loader for `libnativeview_i18n.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_i18n` automatically registers the Rust `I18n` service on the single
 * shared `libnv_runtime` router via `.init_array` with zero per-module JNI bridge code.
 */
object I18nModule {
    private val loader = NvNativeModuleLoader("nativeview_i18n")

    /**
     * Loads the shared runtime, JNI shell, and `nativeview_i18n` module library once.
     * Safe to call multiple times from any thread.
     */
    fun load() = loader.load()

    /** Loads the libraries from explicit filesystem paths (for desktop JVM test suites). */
    fun loadFromPaths(runtimePath: String, androidShellPath: String, modulePath: String) =
        loader.loadFromPaths(runtimePath, androidShellPath, modulePath)
}
