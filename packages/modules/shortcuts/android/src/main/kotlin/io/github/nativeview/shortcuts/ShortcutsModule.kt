package io.github.nativeview.shortcuts

import java.util.concurrent.atomic.AtomicBoolean

/**
 * Dynamic native loader for the standalone `nativeview_shortcuts` library.
 *
 * Loading `nativeview_shortcuts` dynamically links `libnv_runtime` and auto-registers the
 * Rust `Shortcuts` service on `libnv_runtime`'s router via its load-time constructor.
 */
object ShortcutsModule {
    private val loaded = AtomicBoolean(false)

    /** Loads `libnativeview_shortcuts` from the default native library search path. */
    @JvmStatic
    fun load() {
        if (loaded.compareAndSet(false, true)) {
            try {
                System.loadLibrary("nativeview_shortcuts")
            } catch (err: Throwable) {
                loaded.set(false)
                throw err
            }
        }
    }

    /** Loads `libnativeview_shortcuts` from an explicit absolute [path]. */
    @JvmStatic
    fun loadPath(path: String) {
        if (loaded.compareAndSet(false, true)) {
            try {
                System.load(path)
            } catch (err: Throwable) {
                loaded.set(false)
                throw err
            }
        }
    }

    /** Loads `nv_runtime`, the Android JNI shell, and `nativeview_shortcuts` from explicit paths. */
    @JvmStatic
    fun loadFromPaths(runtimePath: String, jniShellPath: String, modulePath: String) {
        if (loaded.compareAndSet(false, true)) {
            try {
                System.load(runtimePath)
                System.load(jniShellPath)
                System.load(modulePath)
            } catch (err: Throwable) {
                loaded.set(false)
                throw err
            }
        }
    }

    /** Returns true once `nativeview_shortcuts` has been loaded in this JVM process. */
    @JvmStatic
    fun isLoaded(): Boolean = loaded.get()
}
