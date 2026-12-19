package io.github.nativeview.i18n

/**
 * Dynamic native loader for `libnativeview_i18n.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_i18n` automatically registers the Rust `I18n` service on the single
 * shared `libnv_runtime` router via `.init_array` with zero per-module JNI bridge code.
 */
object I18nModule {
    @Volatile
    private var loaded: Boolean = false

    /**
     * Loads the shared runtime, JNI shell, and `nativeview_i18n` module library once.
     * Safe to call multiple times from any thread.
     */
    fun load() {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            System.loadLibrary("nv_runtime")
            System.loadLibrary("nv_android_shell")
            System.loadLibrary("nativeview_i18n")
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
