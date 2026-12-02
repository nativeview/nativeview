package dev.nve.compose

import android.content.Context
import android.content.res.Configuration
import androidx.activity.ComponentActivity
import dev.nve.appscene.AndroidAppSceneHost
import dev.nve.clipboard.AndroidClipboardHost
import dev.nve.filesystem.ActivityDocumentPickerDelegate
import dev.nve.filesystem.AndroidFilesystemHost
import dev.nve.haptics.AndroidHapticsHost
import dev.nve.host.NativeRuntime
import dev.nve.hybrid.AppSceneHostBridge
import dev.nve.hybrid.ClipboardHostBridge
import dev.nve.hybrid.FilesystemHostBridge
import dev.nve.hybrid.HapticsHostBridge
import dev.nve.hybrid.SecureStoreHostBridge
import dev.nve.hybrid.SystemEnvHostBridge
import dev.nve.securestore.AndroidSecureStoreHost
import dev.nve.systemenv.AndroidSystemEnvHost

/**
 * Thin Compose host lifecycle container wiring the 6 Android Direct-FFI OS module leaves into
 * `libnve_runtime` v8 via their generated JNI bridges. Linking is per Activity
 * (`dev.nve.linking.ActivityLinking`). All OS capability code lives under `packages/modules/<cap>/android/`.
 */
class NveAndroidDirectHosts(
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
    val haptics = AndroidHapticsHost(context)

    private val regs = ArrayList<AutoCloseable>(6)

    /** Registers all Direct-FFI OS leaves (and `wire_to_direct` bridges for `nve pair`) against `NveRuntimeApi` v8. */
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

    override fun close() {
        appScene.detachEventSink()
        appScene.attachActivity(null)
        systemEnv.detachEventSink()
        filesystem.attachPicker(null)
        for (i in regs.lastIndex downTo 0) regs[i].close()
        regs.clear()
    }

    /**
     * Activity-scoped lease onto the process-wide [NveAndroidDirectHosts] singleton so overlapping
     * Android `Activity` recreation (`new.onCreate` before `old.onDestroy`) never collides with
     * `DirectHostRegistry` duplicate registration or deadlocks `unregister_and_wait` against an
     * outgoing Activity's still-open `RuntimeSurface`.
     */
    class ActivityLease internal constructor(
        val hosts: NveAndroidDirectHosts,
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
        private var sharedHosts: NveAndroidDirectHosts? = null
        private val activeActivities = ArrayList<ComponentActivity>()
        private val activityPickers = java.util.IdentityHashMap<ComponentActivity, ActivityDocumentPickerDelegate>()

        /**
         * Acquires (or reuses across overlapping Activity recreation) the process-wide registered
         * [NveAndroidDirectHosts] and binds `activity`'s `ActivityResult` document picker.
         */
        fun acquireForActivity(activity: ComponentActivity): ActivityLease {
            val picker = ActivityDocumentPickerDelegate(activity)
            val hosts: NveAndroidDirectHosts
            val newlyCreated: Boolean
            synchronized(sharedLock) {
                val existing = sharedHosts
                if (existing != null) {
                    hosts = existing
                    newlyCreated = false
                } else {
                    val appCtx = activity.applicationContext ?: activity
                    hosts = NveAndroidDirectHosts(appCtx, activity = null)
                    sharedHosts = hosts
                    newlyCreated = true
                }
                activeActivities.remove(activity)
                activeActivities.add(activity)
                activityPickers[activity] = picker
                hosts.filesystem.attachPicker(picker)
                hosts.appScene.attachActivity(activity)
            }
            if (newlyCreated) {
                try {
                    hosts.register()
                } catch (_: UnsatisfiedLinkError) {
                    // Unit/Robolectric environments without native `libnve_android_shell.so` stay runnable.
                } catch (t: Throwable) {
                    releaseActivity(activity)
                    throw t
                }
            }
            return ActivityLease(hosts, activity)
        }

        internal fun releaseActivity(activity: ComponentActivity) {
            val hostsToClose: NveAndroidDirectHosts?
            synchronized(sharedLock) {
                activeActivities.remove(activity)
                activityPickers.remove(activity)
                val current = sharedHosts ?: return
                val fallback = activeActivities.lastOrNull()
                if (fallback != null) {
                    current.filesystem.attachPicker(activityPickers[fallback])
                    current.appScene.attachActivity(fallback)
                    hostsToClose = null
                } else {
                    sharedHosts = null
                    hostsToClose = current
                }
            }
            // Unregister strictly outside `sharedLock` after the last Activity closed its surface.
            hostsToClose?.close()
        }

        fun createAndRegister(activity: ComponentActivity): NveAndroidDirectHosts {
            val hosts = NveAndroidDirectHosts(activity, activity)
            try {
                hosts.register()
            } catch (_: UnsatisfiedLinkError) {
                // Unit/Robolectric environments without native `libnve_android_shell.so` stay runnable.
            }
            return hosts
        }
    }
}
