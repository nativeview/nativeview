package io.github.nativeview.sync

import io.github.nativeview.host.NvNativeModuleLoader

/**
 * Dynamic native loader for `libnativeview_sync.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_sync` automatically registers the stateful Rust `Sync` service and its
 * push event sink on the shared `libnv_runtime` router via `.init_array`.
 */
object SyncModule {
    private val loader = NvNativeModuleLoader("nativeview_sync")

    /**
     * Loads the shared runtime, JNI shell, and `nativeview_sync` module library once.
     * Safe to call multiple times from any thread; a failed load leaves the module unloaded.
     */
    fun load() = loader.load()

    /** Loads the libraries from explicit filesystem paths (for desktop JVM test suites). */
    fun loadFromPaths(runtimePath: String, androidShellPath: String, modulePath: String) =
        loader.loadFromPaths(runtimePath, androidShellPath, modulePath)
}
