package io.github.nativeview.sync

/**
 * Dynamic native loader for `libnativeview_sync.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_sync` automatically registers the stateful Rust `Sync` service and its
 * push event sink on the shared `libnv_runtime` router via `.init_array`.
 */
object SyncModule {
    @Volatile
    private var loaded: Boolean = false

    /**
     * Loads the shared runtime, JNI shell, and `nativeview_sync` module library once.
     * Safe to call multiple times from any thread; a failed load leaves the module unloaded.
     */
    fun load() {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            System.loadLibrary("nv_runtime")
            System.loadLibrary("nv_android_shell")
            System.loadLibrary("nativeview_sync")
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
