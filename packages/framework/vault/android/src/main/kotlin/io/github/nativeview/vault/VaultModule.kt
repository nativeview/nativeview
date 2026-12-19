package io.github.nativeview.vault

/**
 * Dynamic native loader for `libnativeview_vault.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_vault` automatically registers the Rust `Vault` service on the single
 * shared `libnv_runtime` router via `.init_array` with zero per-module JNI bridge code.
 */
object VaultModule {
    @Volatile
    private var loaded: Boolean = false

    /** Loads the shared runtime, JNI shell, and `nativeview_vault` module library once. */
    fun load() {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            System.loadLibrary("nv_runtime")
            System.loadLibrary("nv_android_shell")
            System.loadLibrary("nativeview_vault")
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
