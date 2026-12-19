package io.github.nativeview.router

/**
 * Dynamic native loader for `libnativeview_router.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_router` automatically registers the stateful Rust `Router` service and
 * its retained `routeChanged` event sink on the shared `libnv_runtime` router via `.init_array`.
 */
object RouterModule {
    @Volatile
    private var loaded: Boolean = false

    /** Loads the shared runtime, JNI shell, and `nativeview_router` module library once. */
    fun load() {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            System.loadLibrary("nv_runtime")
            System.loadLibrary("nv_android_shell")
            System.loadLibrary("nativeview_router")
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
