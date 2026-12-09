package io.github.nativeview.compose

import android.content.Context
import android.content.res.Configuration
import androidx.activity.ComponentActivity
import io.github.nativeview.appscene.AndroidAppSceneHost
import io.github.nativeview.clipboard.AndroidClipboardHost
import io.github.nativeview.filesystem.ActivityDocumentPickerDelegate
import io.github.nativeview.filesystem.AndroidFilesystemHost
import io.github.nativeview.haptics.AndroidHapticsHost
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.hybrid.AppSceneHostBridge
import io.github.nativeview.hybrid.ClipboardHostBridge
import io.github.nativeview.hybrid.FilesystemHostBridge
import io.github.nativeview.hybrid.GpuSurfaceHostBridge
import io.github.nativeview.hybrid.HapticsHostBridge
import io.github.nativeview.hybrid.SecureStoreHostBridge
import io.github.nativeview.hybrid.SystemEnvHostBridge
import io.github.nativeview.modules.gpu_canvas.AndroidGpuSurfaceHost
import io.github.nativeview.modules.gpu_canvas.GpuSurfaceNative
import io.github.nativeview.securestore.AndroidSecureStoreHost
import io.github.nativeview.systemenv.AndroidSystemEnvHost

/**
 * Thin Compose host lifecycle container wiring the 6 Android Direct-FFI OS module leaves into
 * `libnv_runtime` v8 via their generated JNI bridges. Linking is per Activity
 * (`io.github.nativeview.linking.ActivityLinking`). All OS capability code lives under `packages/modules/<cap>/android/`.
 */
class NvAndroidDirectHosts(
    private val context: Context,
    activity: ComponentActivity? = context as? ComponentActivity,
) : AutoCloseable {
    val appScene = AndroidAppSceneHost(context, activity)
    val clipboard = AndroidClipboardHost(context)
    val filesystem = AndroidFilesystemHost(
        context = context,
        pickerDelegate = activity?.let { ActivityDocumentPickerDelegate(it) },
    )
    val secureStore = AndroidSecureStoreHost(context)
    val systemEnv = AndroidSystemEnvHost(context)
    val haptics = AndroidHapticsHost(context, activity)
    val gpuSurface = AndroidGpuSurfaceHost()

    private val regs = ArrayList<AutoCloseable>(7)

    /** Registers all Direct-FFI OS leaves (and `wire_to_direct` bridges for `nv pair`) against `NvRuntimeApi` v8. */
    fun register(
        regFnPtr: Long = NativeRuntime.registerHostOpsPtr(),
        unregFnPtr: Long = NativeRuntime.unregisterHostOpsPtr(),
        eventSinkFnPtr: Long = NativeRuntime.directEventEmitPtr(),
        wireRegFnPtr: Long = NativeRuntime.registerWireBridgePtr(),
    ) {
        if (regFnPtr == 0L) return
        try {
            regs.add(AppSceneHostBridge.register(regFnPtr, appScene, unregFnPtr, wireRegFnPtr))
            regs.add(ClipboardHostBridge.register(regFnPtr, clipboard, unregFnPtr, wireRegFnPtr))
            regs.add(FilesystemHostBridge.register(regFnPtr, filesystem, unregFnPtr, wireRegFnPtr))
            regs.add(SecureStoreHostBridge.register(regFnPtr, secureStore, unregFnPtr, wireRegFnPtr))
            regs.add(SystemEnvHostBridge.register(regFnPtr, systemEnv, unregFnPtr, wireRegFnPtr))
            regs.add(HapticsHostBridge.register(regFnPtr, haptics, unregFnPtr, wireRegFnPtr))
            // Register `GpuSurface` without the raw generated wire bridge; install the wire-safe
            // bridge so remote `nv pair` clients cannot pass raw pointers into `publish_gpu_frame`.
            regs.add(GpuSurfaceHostBridge.register(regFnPtr, gpuSurface, unregFnPtr, 0L))
            if (wireRegFnPtr != 0L) {
                GpuSurfaceNative.registerWireSafeBridge(wireRegFnPtr)
            }
            if (eventSinkFnPtr != 0L) {
                appScene.attachEventSink(eventSinkFnPtr)
                systemEnv.attachEventSink(eventSinkFnPtr)
                systemEnv.emitCurrentSnapshots()
            }
        } catch (t: Throwable) {
            close()
            throw t
        }
    }

    fun onConfigurationChanged(newConfig: Configuration?, targetToken: Long = 0L) {
        systemEnv.onConfigurationChanged(newConfig, targetToken)
    }

    internal fun bindActivity(activity: ComponentActivity, picker: ActivityDocumentPickerDelegate?) {
        filesystem.attachPicker(picker)
        appScene.attachActivity(activity)
        haptics.attachActivity(activity)
    }

    override fun close() {
        appScene.close()
        systemEnv.detachEventSink()
        filesystem.attachPicker(null)
        haptics.attachPerformer(null)
        haptics.attachActivity(null)
        for (i in regs.lastIndex downTo 0) regs[i].close()
        regs.clear()
    }

    /**
     * Activity-scoped lease onto the process-wide [NvAndroidDirectHosts] singleton so overlapping
     * Android `Activity` recreation (`new.onCreate` before `old.onDestroy`) never collides with
     * `DirectHostRegistry` duplicate registration or deadlocks `unregister_and_wait` against an
     * outgoing Activity's still-open `RuntimeSurface`.
     */
    class ActivityLease internal constructor(
        val hosts: NvAndroidDirectHosts,
        private val activity: ComponentActivity,
    ) : AutoCloseable {
        @Volatile private var closed = false

        fun onConfigurationChanged(newConfig: Configuration?, targetToken: Long = 0L) {
            hosts.onConfigurationChanged(newConfig, targetToken)
        }

        override fun close() {
            if (closed) return
            closed = true
            releaseActivity(activity)
        }
    }

    companion object {
        private val sharedLock = Any()
        private var sharedHosts: NvAndroidDirectHosts? = null
        private val activeActivities = ArrayList<ComponentActivity>()
        private val activityPickers = java.util.IdentityHashMap<ComponentActivity, ActivityDocumentPickerDelegate>()

        /**
         * Acquires (or reuses across overlapping Activity recreation) the process-wide registered
         * [NvAndroidDirectHosts] and binds `activity`'s `ActivityResult` document picker.
         */
        fun acquireForActivity(activity: ComponentActivity): ActivityLease {
            val picker = ActivityDocumentPickerDelegate(activity)
            val hosts: NvAndroidDirectHosts
            val newlyCreated: Boolean
            synchronized(sharedLock) {
                val existing = sharedHosts
                if (existing != null) {
                    hosts = existing
                    newlyCreated = false
                } else {
                    val appCtx = activity.applicationContext ?: activity
                    hosts = NvAndroidDirectHosts(appCtx, activity = null)
                    sharedHosts = hosts
                    newlyCreated = true
                }
                activeActivities.remove(activity)
                activeActivities.add(activity)
                activityPickers[activity] = picker
                hosts.bindActivity(activity, picker)
            }
            if (newlyCreated) {
                try {
                    hosts.register()
                } catch (_: UnsatisfiedLinkError) {
                    // Unit/Robolectric environments without native `libnv_android_shell.so` stay runnable.
                } catch (t: Throwable) {
                    releaseActivity(activity)
                    throw t
                }
            }
            return ActivityLease(hosts, activity)
        }

        internal fun releaseActivity(activity: ComponentActivity) {
            val hostsToClose: NvAndroidDirectHosts?
            synchronized(sharedLock) {
                activeActivities.remove(activity)
                activityPickers.remove(activity)
                val current = sharedHosts ?: return
                val fallback = activeActivities.lastOrNull()
                if (fallback != null) {
                    current.bindActivity(fallback, activityPickers[fallback])
                    hostsToClose = null
                } else {
                    sharedHosts = null
                    hostsToClose = current
                }
            }
            // Unregister strictly outside `sharedLock` after the last Activity closed its surface.
            hostsToClose?.close()
        }

        fun createAndRegister(activity: ComponentActivity): NvAndroidDirectHosts =
            NvAndroidDirectHosts(activity, activity).also {
                try { it.register() } catch (_: UnsatisfiedLinkError) {}
            }
    }
}
