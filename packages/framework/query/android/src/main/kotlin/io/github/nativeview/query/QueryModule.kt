package io.github.nativeview.query

/**
 * Dynamic native loader for `libnativeview_query.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_query` automatically registers the stateful Rust `Query` service
 * (with built-in HTTP RPC transport and push `slotsChanged` events) on `libnv_runtime`.
 */
object QueryModule {
    @Volatile
    private var loaded: Boolean = false

    /** Loads the shared runtime, JNI shell, and `nativeview_query` module library once. */
    fun load() {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            System.loadLibrary("nv_runtime")
            System.loadLibrary("nv_android_shell")
            System.loadLibrary("nativeview_query")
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
