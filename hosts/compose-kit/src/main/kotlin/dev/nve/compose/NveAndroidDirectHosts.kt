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

    /** Registers all 6 leaves against `NveRuntimeApi` v8 and seeds retained theme/locale snapshots. */
    fun register(
        regFnPtr: Long = NativeRuntime.registerHostOpsPtr(),
        unregFnPtr: Long = NativeRuntime.unregisterHostOpsPtr(),
        eventSinkFnPtr: Long = NativeRuntime.directEventEmitPtr(),
    ) {
        if (regFnPtr == 0L) return
        try {
            clipReg = ClipboardHostBridge.register(regFnPtr, clipboard, unregFnPtr)
            fsReg = FilesystemHostBridge.register(regFnPtr, filesystem, unregFnPtr)
            secReg = SecureStoreHostBridge.register(regFnPtr, secureStore, unregFnPtr)
            lnkReg = LinkingHostBridge.register(regFnPtr, linking, unregFnPtr)
            sysReg = SystemEnvHostBridge.register(regFnPtr, systemEnv, unregFnPtr)
            hapReg = HapticsHostBridge.register(regFnPtr, haptics, unregFnPtr)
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

    companion object {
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
