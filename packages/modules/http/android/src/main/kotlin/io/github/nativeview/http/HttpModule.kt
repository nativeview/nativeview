package io.github.nativeview.http

import io.github.nativeview.host.NvDefaultTransportFactory
import io.github.nativeview.host.NvNativeModuleLoader

/**
 * Dynamic native loader for `libnativeview_http.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_http` automatically registers the SSRF-hardened Rust `DirectHttpEngine`
 * on the single shared `libnv_runtime` router via `.init_array` with zero per-module JNI glue.
 */
object HttpModule {
    private val loader = NvNativeModuleLoader(
        "nativeview_http",
        true,
        NvDefaultTransportFactory::ensureHeadlessRuntimeTransport,
    )

    /**
     * Loads the shared runtime, JNI shell, and `nativeview_http` module library once.
     * Safe to call multiple times from any thread; a failed load leaves the module unloaded.
     */
    fun load() = loader.load()

    /** Loads the libraries from explicit filesystem paths (for desktop JVM test suites). */
    fun loadFromPaths(runtimePath: String, androidShellPath: String, modulePath: String) =
        loader.loadFromPaths(runtimePath, androidShellPath, modulePath)
}
