package io.github.nativeview.mdx

import io.github.nativeview.host.NvNativeModuleLoader

/**
 * Dynamic native loader for `libnativeview_mdx.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 */
object MdxModule {
    private val loader = NvNativeModuleLoader("nativeview_mdx")

    fun load() = loader.load()

    fun loadFromPaths(runtimePath: String, androidShellPath: String, modulePath: String) =
        loader.loadFromPaths(runtimePath, androidShellPath, modulePath)
}
