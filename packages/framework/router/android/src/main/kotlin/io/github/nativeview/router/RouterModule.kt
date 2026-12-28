package io.github.nativeview.router

import io.github.nativeview.host.NvNativeModuleLoader

/**
 * Dynamic native loader for `libnativeview_router.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 *
 * Loading `libnativeview_router` automatically registers the stateful Rust `Router` service and
 * its retained `routeChanged` event sink on the shared `libnv_runtime` router via `.init_array`.
 */
object RouterModule {
    private val loader = NvNativeModuleLoader("nativeview_router")

    /** Loads the shared runtime, JNI shell, and `nativeview_router` module library once. */
    fun load() = loader.load()

    /** Loads the libraries from explicit filesystem paths (for desktop JVM test suites). */
    fun loadFromPaths(runtimePath: String, androidShellPath: String, modulePath: String) =
        loader.loadFromPaths(runtimePath, androidShellPath, modulePath)
}
