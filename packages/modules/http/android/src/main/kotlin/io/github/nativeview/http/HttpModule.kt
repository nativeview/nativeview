package io.github.nativeview.http

import io.github.nativeview.host.NvDefaultTransportFactory

/**
 * Dynamic native loader for `libnativeview_http.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_http` automatically registers the SSRF-hardened Rust `DirectHttpEngine`
 * on the single shared `libnv_runtime` router via `.init_array` with zero per-module JNI glue.
 */
object HttpModule {
    @Volatile
    private var loaded: Boolean = false

    /**
     * Loads the shared runtime, JNI shell, and `nativeview_http` module library once.
     * Safe to call multiple times from any thread; a failed load leaves the module unloaded.
     */
    fun load() {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            System.loadLibrary("nv_runtime")
            System.loadLibrary("nv_android_shell")
            System.loadLibrary("nativeview_http")
            loaded = true
            NvDefaultTransportFactory.ensureHeadlessRuntimeTransport()
        }
    }

    /** Loads the libraries from explicit filesystem paths (for desktop JVM test suites). */
    fun loadFromPaths(runtimePath: String, androidShellPath: String, modulePath: String) {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            System.load(runtimePath)
            System.load(androidShellPath)
            System.load(modulePath)
            loaded = true
            NvDefaultTransportFactory.ensureHeadlessRuntimeTransport()
        }
    }
}
