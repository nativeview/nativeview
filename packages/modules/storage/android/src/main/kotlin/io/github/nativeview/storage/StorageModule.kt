package io.github.nativeview.storage

import io.github.nativeview.host.NvDefaultTransportFactory

/**
 * Dynamic native loader for `libnativeview_storage.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_storage` automatically registers the Rust `DirectStorageEngine` on the
 * single shared `libnv_runtime` router via `.init_array` with zero per-module JNI bridge code.
 * Set `NV_STORAGE_DATA_DIR` (e.g. `android.system.Os.setenv("NV_STORAGE_DATA_DIR", context.filesDir.path, true)`)
 * before calling [load] to back namespaces with on-disk WAL files.
 */
object StorageModule {
    @Volatile
    private var loaded: Boolean = false

    /**
     * Loads the shared runtime, JNI shell, and `nativeview_storage` module library once.
     * Safe to call multiple times from any thread; a failed load leaves the module unloaded.
     */
    fun load() {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            System.loadLibrary("nv_runtime")
            System.loadLibrary("nv_android_shell")
            System.loadLibrary("nativeview_storage")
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
