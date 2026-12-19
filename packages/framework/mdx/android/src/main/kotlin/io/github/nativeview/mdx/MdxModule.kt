package io.github.nativeview.mdx

/**
 * Dynamic native loader for `libnativeview_mdx.so` (and its shared `libnv_runtime.so` /
 * `libnv_android_shell.so` dependencies).
 */
object MdxModule {
    @Volatile
    private var loaded: Boolean = false

    fun load() {
        if (loaded) return
        synchronized(this) {
            if (loaded) return
            System.loadLibrary("nv_runtime")
            System.loadLibrary("nv_android_shell")
            System.loadLibrary("nativeview_mdx")
            loaded = true
        }
    }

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
