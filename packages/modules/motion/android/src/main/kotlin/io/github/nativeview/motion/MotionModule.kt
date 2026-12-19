package io.github.nativeview.motion

import java.util.concurrent.atomic.AtomicBoolean

/**
 * Dynamic native loader for the standalone `nativeview_motion` library.
 *
 * Loading `nativeview_motion` dynamically links `libnv_runtime` and auto-registers the
 * Rust `Motion` physics/clock/drag solver on `libnv_runtime`'s router via its load-time constructor.
 */
object MotionModule {
    private val loaded = AtomicBoolean(false)

    /** Loads `libnativeview_motion` from the default native library search path. */
    @JvmStatic
    fun load() {
        if (loaded.compareAndSet(false, true)) {
            try {
                System.loadLibrary("nativeview_motion")
            } catch (err: Throwable) {
                loaded.set(false)
                throw err
            }
        }
    }

    /** Loads `libnativeview_motion` from an explicit absolute [path]. */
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

    /** Loads `nv_runtime`, the Android JNI shell, and `nativeview_motion` from explicit paths. */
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

    /** Returns true once `nativeview_motion` has been loaded in this JVM process. */
    @JvmStatic
    fun isLoaded(): Boolean = loaded.get()
}
