package io.github.nativeview.companion

import io.github.nativeview.host.generated.NvRuntimeAbi

/**
 * Abstraction over [NvCompanionBridge]'s JNI entrypoints so JVM / Robolectric unit tests can
 * drive [CompanionSession], [CompanionHost], and [NvCompanionActivity] deterministically without
 * requiring a native `.so` on the test host.
 */
interface CompanionBridgeOps {
    fun create(dataRoot: String, allowLocalDev: Boolean): Long
    fun destroy(handle: Long)
    fun attachPrimary(handle: Long, runtimeHandle: Long): Int
    fun attachDevSheet(handle: Long, runtimeHandle: Long): Int
    fun openUrl(handle: Long, url: String): Int
    fun goHome(handle: Long): Int
    fun reload(handle: Long): Int
    fun isGuestActive(handle: Long): Boolean
    fun poll(handle: Long): Int
    fun lastError(): String
    fun registerHttpHost(allowLocalDev: Boolean): Int
    fun unregisterHttpHost(): Int
}

/**
 * JNI bridge to the unified Android Companion runtime (`libnv_android_shell.so` with
 * `libnv_companion_android.a` linked in via `-DNV_ENABLE_COMPANION=ON`), falling back to
 * standalone `libnv_companion_android` only when `libnv_android_shell` is absent (desktop JVM
 * unit tests) so Android never loads two duplicate `nativeview-runtime` / `DirectHostRegistry`
 * instances in-process.
 */
object NvCompanionBridge : CompanionBridgeOps {
    const val SHELL_LIBRARY_NAME: String = "nv_android_shell"
    const val NATIVE_LIBRARY_NAME: String = "nv_companion_android"

    @Volatile
    private var loadAttempted: Boolean = false

    @Volatile
    var isNativeLoaded: Boolean = false
        private set

    @Volatile
    var loadedLibraryName: String? = null
        private set

    @Volatile
    var loadError: Throwable? = null
        private set

    /**
     * Loads Companion JNI symbols once (idempotent, thread-safe):
     * 1. Attempts `System.loadLibrary("nv_android_shell")` first and probes `nativeIsGuestActive(0L)`.
     *    If `nv_android_shell` loaded WITHOUT companion symbols, refuses to also load
     *    `nv_companion_android` so two copies of `nativeview-runtime` / `DirectHostRegistry` can
     *    never coexist in the same process.
     * 2. Only when `nv_android_shell` itself is absent (standalone JVM tests), falls back to
     *    `System.loadLibrary("nv_companion_android")`.
     */
    fun ensureLoaded(): Boolean {
        if (loadAttempted) return isNativeLoaded
        synchronized(this) {
            if (loadAttempted) return isNativeLoaded
            loadAttempted = true

            var shellLoaded = false
            try {
                System.loadLibrary(SHELL_LIBRARY_NAME)
                shellLoaded = true
            } catch (_: UnsatisfiedLinkError) {
                shellLoaded = false
            }

            if (shellLoaded) {
                try {
                    nativeIsGuestActive(0L)
                    isNativeLoaded = true
                    loadedLibraryName = SHELL_LIBRARY_NAME
                    loadError = null
                } catch (t: UnsatisfiedLinkError) {
                    isNativeLoaded = false
                    loadedLibraryName = null
                    loadError = UnsatisfiedLinkError(
                        "lib$SHELL_LIBRARY_NAME.so is loaded without Companion JNI symbols; " +
                            "rebuild with -DNV_ENABLE_COMPANION=ON -DNV_RUNTIME_PREBUILT_LIB=.../libnv_companion_android.a " +
                            "(refusing to load lib$NATIVE_LIBRARY_NAME.so alongside it to avoid duplicate nativeview-runtime)",
                    ).apply { initCause(t) }
                }
                return isNativeLoaded
            }

            try {
                System.loadLibrary(NATIVE_LIBRARY_NAME)
                nativeIsGuestActive(0L)
                isNativeLoaded = true
                loadedLibraryName = NATIVE_LIBRARY_NAME
                loadError = null
            } catch (t: UnsatisfiedLinkError) {
                isNativeLoaded = false
                loadedLibraryName = null
                loadError = t
            }
            return isNativeLoaded
        }
    }

    @JvmStatic
    external fun nativeCreate(dataRoot: String, allowLocalDev: Boolean): Long

    @JvmStatic
    external fun nativeDestroy(handle: Long)

    @JvmStatic
    external fun nativeAttachPrimary(handle: Long, runtimeHandle: Long): Int

    @JvmStatic
    external fun nativeAttachDevSheet(handle: Long, runtimeHandle: Long): Int

    @JvmStatic
    external fun nativeOpenUrl(handle: Long, url: String): Int

    @JvmStatic
    external fun nativeGoHome(handle: Long): Int

    @JvmStatic
    external fun nativeReload(handle: Long): Int

    @JvmStatic
    external fun nativeIsGuestActive(handle: Long): Boolean

    @JvmStatic
    external fun nativePoll(handle: Long): Int

    @JvmStatic
    external fun nativeLastError(): String?

    @JvmStatic
    external fun nativeRegisterHttpHost(allowLocalDev: Boolean): Int

    @JvmStatic
    external fun nativeUnregisterHttpHost(): Int

    override fun create(dataRoot: String, allowLocalDev: Boolean): Long {
        if (!ensureLoaded()) return 0L
        return nativeCreate(dataRoot, allowLocalDev)
    }

    override fun destroy(handle: Long) {
        if (handle == 0L || !isNativeLoaded) return
        nativeDestroy(handle)
    }

    override fun attachPrimary(handle: Long, runtimeHandle: Long): Int {
        if (!ensureLoaded()) return NvRuntimeAbi.STATUS_UNSUPPORTED
        return nativeAttachPrimary(handle, runtimeHandle)
    }

    override fun attachDevSheet(handle: Long, runtimeHandle: Long): Int {
        if (!ensureLoaded()) return NvRuntimeAbi.STATUS_UNSUPPORTED
        return nativeAttachDevSheet(handle, runtimeHandle)
    }

    override fun openUrl(handle: Long, url: String): Int {
        if (!ensureLoaded()) return NvRuntimeAbi.STATUS_UNSUPPORTED
        return nativeOpenUrl(handle, url)
    }

    override fun goHome(handle: Long): Int {
        if (!ensureLoaded()) return NvRuntimeAbi.STATUS_UNSUPPORTED
        return nativeGoHome(handle)
    }

    override fun reload(handle: Long): Int {
        if (!ensureLoaded()) return NvRuntimeAbi.STATUS_UNSUPPORTED
        return nativeReload(handle)
    }

    override fun isGuestActive(handle: Long): Boolean {
        if (handle == 0L || !isNativeLoaded) return false
        return nativeIsGuestActive(handle)
    }

    override fun poll(handle: Long): Int {
        if (handle == 0L || !isNativeLoaded) return 0
        return nativePoll(handle)
    }

    override fun lastError(): String {
        if (!isNativeLoaded) return loadError?.message ?: "lib$SHELL_LIBRARY_NAME.so not loaded"
        return nativeLastError() ?: ""
    }

    override fun registerHttpHost(allowLocalDev: Boolean): Int {
        if (!ensureLoaded()) return NvRuntimeAbi.STATUS_UNSUPPORTED
        return nativeRegisterHttpHost(allowLocalDev)
    }

    override fun unregisterHttpHost(): Int {
        if (!isNativeLoaded) return NvRuntimeAbi.STATUS_OK
        return nativeUnregisterHttpHost()
    }
}

/**
 * Owner-thread RAII wrapper around a live `NvCompanionHandle` pointer created by
 * [CompanionBridgeOps.create].
 */
class CompanionSession(
    dataRoot: String,
    allowLocalDev: Boolean = false,
    private val bridge: CompanionBridgeOps = NvCompanionBridge,
) : AutoCloseable {
    var handle: Long = bridge.create(dataRoot, allowLocalDev)
        private set

    val isOpen: Boolean get() = handle != 0L

    fun attachPrimary(runtimeHandle: Long): Int {
        val h = handle
        if (h == 0L || runtimeHandle == 0L) return NvRuntimeAbi.STATUS_INVALID_ARG
        return bridge.attachPrimary(h, runtimeHandle)
    }

    fun attachDevSheet(runtimeHandle: Long): Int {
        val h = handle
        if (h == 0L) return NvRuntimeAbi.STATUS_INVALID_ARG
        return bridge.attachDevSheet(h, runtimeHandle)
    }

    fun detachDevSheet(): Int = attachDevSheet(0L)

    fun openUrl(url: String): Int {
        val h = handle
        if (h == 0L) return NvRuntimeAbi.STATUS_INVALID_ARG
        return bridge.openUrl(h, url)
    }

    fun goHome(): Int {
        val h = handle
        if (h == 0L) return NvRuntimeAbi.STATUS_INVALID_ARG
        return bridge.goHome(h)
    }

    fun reload(): Int {
        val h = handle
        if (h == 0L) return NvRuntimeAbi.STATUS_INVALID_ARG
        return bridge.reload(h)
    }

    fun isGuestActive(): Boolean {
        val h = handle
        return h != 0L && bridge.isGuestActive(h)
    }

    fun poll(): Int {
        val h = handle
        return if (h == 0L) 0 else bridge.poll(h)
    }

    fun lastError(): String = bridge.lastError()

    override fun close() {
        val h = handle
        if (h == 0L) return
        handle = 0L
        bridge.destroy(h)
    }
}
