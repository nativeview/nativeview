package io.github.nativeview.query

import io.github.nativeview.host.NvNativeModuleLoader

/**
 * Dynamic native loader for `libnativeview_query.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_query` automatically registers the stateful Rust `Query` service
 * (with built-in HTTP RPC transport and push `slotsChanged` events) on `libnv_runtime`.
 */
object QueryModule {
    private val loader = NvNativeModuleLoader("nativeview_query")

    /** Loads the shared runtime, JNI shell, and `nativeview_query` module library once. */
    fun load() = loader.load()

    /** Loads the libraries from explicit filesystem paths (for desktop JVM test suites). */
    fun loadFromPaths(runtimePath: String, androidShellPath: String, modulePath: String) =
        loader.loadFromPaths(runtimePath, androidShellPath, modulePath)
}
