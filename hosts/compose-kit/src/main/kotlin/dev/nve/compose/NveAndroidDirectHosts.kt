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
import dev.nve.hybrid.SecureStoreHostBridge
import dev.nve.hybrid.SecureStoreHostRegistration
import dev.nve.hybrid.SystemEnvHostBridge
import dev.nve.hybrid.SystemEnvHostRegistration
import dev.nve.linking.LinkingNative
import dev.nve.linking.NativeLinkingHost
import dev.nve.securestore.AndroidSecureStoreHost
import dev.nve.systemenv.AndroidSystemEnvHost

/**
 * Thin Compose host lifecycle container wiring the 6 Android Direct-FFI OS module leaves into
 * `libnve_runtime` v8 via their generated JNI bridges (Linking: the shared Java + C++
 * `NativeLinkingHost` leaf). All OS capability code lives under `packages/modules/<cap>/android/`.
 */
class NveAndroidDirectHosts(
    private val context: Context,
    activity: ComponentActivity? = context as? ComponentActivity,
) : AutoCloseable {
    val clipboard = AndroidClipboardHost(context)
    val filesystem = AndroidFilesystemHost(
        context = context,
        pickerDelegate = activity?.let { ActivityDocumentPickerDelegate(it) },
    )
    val secureStore = AndroidSecureStoreHost(context)
    val systemEnv = AndroidSystemEnvHost(context)
    val haptics = AndroidHapticsHost(context)

    private var clipReg: ClipboardHostRegistration? = null
    private var fsReg: FilesystemHostRegistration? = null
    private var secReg: SecureStoreHostRegistration? = null
    private var linkingAcquired = false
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
            linkingAcquired = NativeLinkingHost.acquire(context) >= 0
            sysReg = SystemEnvHostBridge.register(regFnPtr, systemEnv, unregFnPtr, wireRegFnPtr)
            hapReg = HapticsHostBridge.register(regFnPtr, haptics, unregFnPtr, wireRegFnPtr)
            if (eventSinkFnPtr != 0L) {
                systemEnv.attachEventSink(eventSinkFnPtr)
                systemEnv.emitCurrentSnapshots()
            }
        } catch (t: Throwable) {
            close()
            throw t
        }
    }

    /** Queues an `onNewIntent` deep link (broadcast), then wakes the runtime. */
    fun onNewIntent(intent: Intent?) {
        NativeLinkingHost.deliverIntent(intent)
    }

    fun onConfigurationChanged(newConfig: Configuration?, targetToken: Long = 0L) {
        systemEnv.onConfigurationChanged(newConfig, targetToken)
    }

    override fun close() = close(changingConfigurations = false)

    /**
     * Unregisters every leaf. Across configuration-change recreation the Linking queue survives
     * so deep links not yet drained reach the recreated runtime.
     */
    fun close(changingConfigurations: Boolean) {
        systemEnv.detachEventSink()
        filesystem.attachPicker(null)
        hapReg?.close(); hapReg = null
        sysReg?.close(); sysReg = null
        if (linkingAcquired) {
            LinkingNative.release(changingConfigurations)
            linkingAcquired = false
        }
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

        fun onNewIntent(intent: Intent?) {
            hosts.onNewIntent(intent)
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
         * [NveAndroidDirectHosts], binds `activity`'s `ActivityResult` document picker, and replays
         * `launchIntent`'s deep link into the Activity's fresh runtime
         * ([NativeLinkingHost.deliverLaunchIntent]: idempotent while undrained, skipped for Recents).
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
                    hosts = NveAndroidDirectHosts(appCtx, activity = null)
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
            }
            replayLaunchIntent(launchIntent)
            return ActivityLease(hosts, activity)
        }

        private fun replayLaunchIntent(launchIntent: Intent?) {
            try {
                NativeLinkingHost.deliverLaunchIntent(launchIntent)
            } catch (_: UnsatisfiedLinkError) {
                // Unit/Robolectric environments without native `libnve_android_shell.so` stay runnable.
            }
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
                    hostsToClose = null
                } else {
                    sharedHosts = null
                    hostsToClose = current
                }
            }
            // Unregister strictly outside `sharedLock` after the last Activity closed its surface.
            hostsToClose?.close(changingConfigurations = activity.isChangingConfigurations)
        }

        fun createAndRegister(activity: ComponentActivity, launchIntent: Intent?): NveAndroidDirectHosts {
            val hosts = NveAndroidDirectHosts(activity, activity)
            try {
                hosts.register()
            } catch (_: UnsatisfiedLinkError) {
                // Unit/Robolectric environments without native `libnve_android_shell.so` stay runnable.
            }
            replayLaunchIntent(launchIntent)
            return hosts
        }
    }
}
