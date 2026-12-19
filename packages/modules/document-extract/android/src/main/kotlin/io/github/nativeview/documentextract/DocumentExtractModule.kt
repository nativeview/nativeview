package io.github.nativeview.documentextract

/**
 * Dynamic native loader for `libnativeview_document_extract.so` (and its shared `libnv_runtime.so`
 * / `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_document_extract` automatically registers the stateless Rust
 * `DocumentExtract` service on the single shared `libnv_runtime` router via `.init_array` with
 * zero per-module JNI bridge code.
 */
object DocumentExtractModule {
    @Volatile
    private var loaded: Boolean = false

    /**
     * Loads the shared runtime, JNI shell, and `nativeview_document_extract` module library once.
     * Safe to call multiple times from any thread; a failed load leaves the module unloaded.
     */
    fun load() {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            System.loadLibrary("nv_runtime")
            System.loadLibrary("nv_android_shell")
            System.loadLibrary("nativeview_document_extract")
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
