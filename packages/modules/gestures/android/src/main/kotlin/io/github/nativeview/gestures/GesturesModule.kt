package io.github.nativeview.gestures

/**
 * Dynamic native loader for `libnativeview_gestures.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_gestures` automatically registers the Rust `Gestures` service on the
 * single shared `libnv_runtime` router via `.init_array` with zero per-module JNI bridge code.
 */
object GesturesModule {
    @Volatile
    private var loaded: Boolean = false

    /**
     * Loads the shared runtime, JNI shell, and `nativeview_gestures` module library once.
     * Safe to call multiple times from any thread.
     */
    fun load() {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            System.loadLibrary("nv_runtime")
            System.loadLibrary("nv_android_shell")
            System.loadLibrary("nativeview_gestures")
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
