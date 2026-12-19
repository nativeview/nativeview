package io.github.nativeview.graphlayout

/**
 * Dynamic native loader for `libnativeview_graph_layout.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_graph_layout` automatically registers the Rust `GraphLayout` service
 * on the shared `libnv_runtime` router via `.init_array` with zero per-module JNI bridge code.
 */
object GraphLayoutModule {
    @Volatile
    private var loaded: Boolean = false

    /**
     * Loads the shared runtime, JNI shell, and `nativeview_graph_layout` module library once.
     * Safe to call multiple times from any thread.
     */
    fun load() {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            System.loadLibrary("nv_runtime")
            System.loadLibrary("nv_android_shell")
            System.loadLibrary("nativeview_graph_layout")
            loaded = true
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
        }
    }
}
