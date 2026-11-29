package dev.nve.compose

import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import androidx.activity.ComponentActivity
import dev.nve.clipboard.AndroidClipboardHost
import dev.nve.filesystem.ActivityDocumentPickerDelegate
import dev.nve.filesystem.AndroidFilesystemHost
import dev.nve.haptics.AndroidHapticsHost
import dev.nve.host.NativeRuntime
import dev.nve.hybrid.ClipboardHostBridge
import dev.nve.hybrid.ClipboardHostRegistration
import dev.nve.hybrid.FilesystemHostBridge
import dev.nve.hybrid.FilesystemHostRegistration
import dev.nve.hybrid.HapticsHostBridge
import dev.nve.hybrid.HapticsHostRegistration
import dev.nve.hybrid.LinkingHostBridge
import dev.nve.hybrid.LinkingHostRegistration
import dev.nve.hybrid.SecureStoreHostBridge
import dev.nve.hybrid.SecureStoreHostRegistration
import dev.nve.hybrid.SystemEnvHostBridge
import dev.nve.hybrid.SystemEnvHostRegistration
import dev.nve.linking.AndroidLinkingHost
import dev.nve.securestore.AndroidSecureStoreHost
import dev.nve.systemenv.AndroidSystemEnvHost

/**
 * Thin Compose host lifecycle container wiring the 6 Android Direct-FFI OS module leaves into
 * `libnve_runtime` v8 via their generated JNI bridges. All OS capability code lives under
 * `packages/modules/<cap>/android/src/main/kotlin/`.
 */
class NveAndroidDirectHosts(
    context: Context,
    activity: ComponentActivity? = context as? ComponentActivity,
    initialIntent: Intent? = activity?.intent,
) : AutoCloseable {
    val clipboard = AndroidClipboardHost(context)
    val filesystem = AndroidFilesystemHost(
        context = context,
        pickerDelegate = activity?.let { ActivityDocumentPickerDelegate(it) },
    )
    val secureStore = AndroidSecureStoreHost(context)
    val linking = AndroidLinkingHost(context, initialIntent = initialIntent)
    val systemEnv = AndroidSystemEnvHost(context)
    val haptics = AndroidHapticsHost(context)

    private var clipReg: ClipboardHostRegistration? = null
    private var fsReg: FilesystemHostRegistration? = null
    private var secReg: SecureStoreHostRegistration? = null
    private var lnkReg: LinkingHostRegistration? = null
    private var sysReg: SystemEnvHostRegistration? = null
    private var hapReg: HapticsHostRegistration? = null

    /** Registers all 6 leaves (and `wire_to_direct` bridges for `nve pair`) against `NveRuntimeApi` v8. */
    fun register(
        regFnPtr: Long = NativeRuntime.registerHostOpsPtr(),
        unregFnPtr: Long = NativeRuntime.unregisterHostOpsPtr(),
        eventSinkFnPtr: Long = NativeRuntime.directEventEmitPtr(),
        wireRegFnPtr: Long = NativeRuntime.registerWireBridgePtr(),
    ) {
        if (regFnPtr == 0L) return
        try {
            clipReg = ClipboardHostBridge.register(regFnPtr, clipboard, unregFnPtr, wireRegFnPtr)
            fsReg = FilesystemHostBridge.register(regFnPtr, filesystem, unregFnPtr, wireRegFnPtr)
            secReg = SecureStoreHostBridge.register(regFnPtr, secureStore, unregFnPtr, wireRegFnPtr)
            lnkReg = LinkingHostBridge.register(regFnPtr, linking, unregFnPtr, wireRegFnPtr)
            sysReg = SystemEnvHostBridge.register(regFnPtr, systemEnv, unregFnPtr, wireRegFnPtr)
            hapReg = HapticsHostBridge.register(regFnPtr, haptics, unregFnPtr, wireRegFnPtr)
            if (eventSinkFnPtr != 0L) {
                linking.attachEventSink(eventSinkFnPtr)
                systemEnv.attachEventSink(eventSinkFnPtr)
                systemEnv.emitCurrentSnapshots()
            }
        } catch (t: Throwable) {
            close()
            throw t
        }
    }

    fun onNewIntent(intent: Intent?, targetToken: Long = 0L) {
        linking.onNewIntent(intent, targetToken)
    }

    fun onConfigurationChanged(newConfig: Configuration?, targetToken: Long = 0L) {
        systemEnv.onConfigurationChanged(newConfig, targetToken)
    }

    override fun close() {
        systemEnv.detachEventSink()
        linking.detachEventSink()
        filesystem.attachPicker(null)
        hapReg?.close(); hapReg = null
        sysReg?.close(); sysReg = null
        lnkReg?.close(); lnkReg = null
        secReg?.close(); secReg = null
        fsReg?.close(); fsReg = null
        clipReg?.close(); clipReg = null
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

        fun onNewIntent(intent: Intent?, targetToken: Long = 0L) {
            hosts.onNewIntent(intent, targetToken)
        }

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
         *
         * Pass `launchIntent = null` on Activity recreation (`savedInstanceState` consumed) or
         * Recents relaunches (`FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY`) so cold-start deep links are
         * never replayed, while genuine second-Activity launches forward via `onNewIntent`.
         */
        fun acquireForActivity(activity: ComponentActivity, launchIntent: Intent?): ActivityLease {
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
                    hosts = NveAndroidDirectHosts(appCtx, activity = null, initialIntent = launchIntent)
                    sharedHosts = hosts
                    newlyCreated = true
                }
                activeActivities.remove(activity)
                activeActivities.add(activity)
                activityPickers[activity] = picker
                hosts.filesystem.attachPicker(picker)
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
            } else if (launchIntent != null) {
                hosts.onNewIntent(launchIntent)
            }
            return ActivityLease(hosts, activity)
        }

        private fun releaseActivity(activity: ComponentActivity) {
            val hostsToClose: NveAndroidDirectHosts?
            synchronized(sharedLock) {
                activeActivities.remove(activity)
                activityPickers.remove(activity)
                val current = sharedHosts ?: return
                val fallback = activeActivities.lastOrNull()
                if (fallback != null) {
                    current.filesystem.attachPicker(activityPickers[fallback])
                    hostsToClose = null
                } else {
                    sharedHosts = null
                    hostsToClose = current
                }
            }
            // Unregister strictly outside `sharedLock` after the last Activity closed its surface.
            hostsToClose?.close()
        }

        fun createAndRegister(activity: ComponentActivity, initialIntent: Intent?): NveAndroidDirectHosts {
            val hosts = NveAndroidDirectHosts(activity, activity, initialIntent)
            try {
                hosts.register()
            } catch (_: UnsatisfiedLinkError) {
                // Unit/Robolectric environments without native `libnve_android_shell.so` stay runnable.
            }
            return hosts
        }
    }
}
