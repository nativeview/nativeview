package io.github.nativeview.compose

import android.content.Context
import android.content.res.Configuration
import androidx.activity.ComponentActivity
import androidx.annotation.MainThread
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import io.github.nativeview.appscene.AndroidAppSceneHost
import io.github.nativeview.clipboard.AndroidClipboardHost
import io.github.nativeview.filesystem.ActivityDocumentPickerDelegate
import io.github.nativeview.filesystem.AndroidFilesystemHost
import io.github.nativeview.haptics.AndroidHapticsHost
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.AppSceneDirectConstants
import io.github.nativeview.hybrid.AppSceneHostBridge
import io.github.nativeview.hybrid.ClipboardDirectConstants
import io.github.nativeview.hybrid.ClipboardHostBridge
import io.github.nativeview.hybrid.FilesystemDirectConstants
import io.github.nativeview.hybrid.FilesystemHostBridge
import io.github.nativeview.hybrid.GpuSurfaceDirectConstants
import io.github.nativeview.hybrid.GpuSurfaceHostBridge
import io.github.nativeview.hybrid.HapticsDirectConstants
import io.github.nativeview.hybrid.HapticsHostBridge
import io.github.nativeview.hybrid.SecureStoreDirectConstants
import io.github.nativeview.hybrid.SecureStoreHostBridge
import io.github.nativeview.hybrid.ShareDirectConstants
import io.github.nativeview.hybrid.ShareHostBridge
import io.github.nativeview.hybrid.SystemEnvDirectConstants
import io.github.nativeview.hybrid.SystemEnvHostBridge
import io.github.nativeview.hybrid.VideoDirectConstants
import io.github.nativeview.hybrid.VideoHostBridge
import io.github.nativeview.modules.gpu_canvas.AndroidGpuSurfaceHost
import io.github.nativeview.modules.gpu_canvas.GpuSurfaceNative
import io.github.nativeview.securestore.AndroidSecureStoreHost
import io.github.nativeview.share.AndroidShareHost
import io.github.nativeview.systemenv.AndroidSystemEnvHost
import io.github.nativeview.video.AndroidVideoHost

/** Registered Android services shared by all live Compose surfaces in the process. */
class NvAndroidDirectHosts private constructor(context: Context) : AutoCloseable {
    val appScene = AndroidAppSceneHost(context)
    val clipboard = AndroidClipboardHost(context)
    val filesystem = AndroidFilesystemHost(context)
    val secureStore = AndroidSecureStoreHost(context)
    val share = AndroidShareHost(NvShareFileProvider.host(context))
    val systemEnv = AndroidSystemEnvHost(context)
    val video = AndroidVideoHost(context)
    val haptics = AndroidHapticsHost(context)
    val gpuSurface = AndroidGpuSurfaceHost()

    /** Each surface gets its own table slots while sharing the registered session store. */
    fun composeRegistry() = NvStandardAndroidComponents.composeRegistry(video)

    private val regs = mutableListOf<AutoCloseable>()

    private fun register() {
        registerDefaultProviders()
        try {
            NativeRuntimeHost.loadLibrary()
        } catch (_: UnsatisfiedLinkError) {
            // Robolectric can exercise the OS leaves without the JNI library. Once loaded,
            // a missing bridge or a registration failure must propagate to the caller.
            return
        }
        try {
            val regFnPtr = NativeRuntime.registerHostOpsPtr()
            val unregFnPtr = NativeRuntime.unregisterHostOpsPtr()
            val eventSinkFnPtr = NativeRuntime.directEventEmitPtr()
            val wireRegFnPtr = NativeRuntime.registerWireBridgePtr()
            check(regFnPtr != 0L && unregFnPtr != 0L) { "Android runtime cannot register Direct hosts" }
            regs.add(AppSceneHostBridge.register(regFnPtr, appScene, unregFnPtr, wireRegFnPtr))
            regs.add(ClipboardHostBridge.register(regFnPtr, clipboard, unregFnPtr, wireRegFnPtr))
            regs.add(FilesystemHostBridge.register(regFnPtr, filesystem, unregFnPtr, wireRegFnPtr))
            regs.add(SecureStoreHostBridge.register(regFnPtr, secureStore, unregFnPtr, wireRegFnPtr))
            regs.add(ShareHostBridge.register(regFnPtr, share, unregFnPtr, wireRegFnPtr))
            regs.add(VideoHostBridge.register(regFnPtr, video, unregFnPtr, wireRegFnPtr))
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
                video.attachEventSink(eventSinkFnPtr)
                systemEnv.attachEventSink(eventSinkFnPtr)
                systemEnv.emitCurrentSnapshots()
            }
        } catch (t: Throwable) {
            close()
            throw t
        }
    }

    private fun registerDefaultProviders() {
        NvServiceRegistry.registerProvider(AppSceneDirectConstants.SERVICE_ID, appScene)
        NvServiceRegistry.registerProvider(ClipboardDirectConstants.SERVICE_ID, clipboard)
        NvServiceRegistry.registerProvider(FilesystemDirectConstants.SERVICE_ID, filesystem)
        NvServiceRegistry.registerProvider(SecureStoreDirectConstants.SERVICE_ID, secureStore)
        NvServiceRegistry.registerProvider(ShareDirectConstants.SERVICE_ID, share)
        NvServiceRegistry.registerProvider(SystemEnvDirectConstants.SERVICE_ID, systemEnv)
        NvServiceRegistry.registerProvider(VideoDirectConstants.SERVICE_ID, video)
        NvServiceRegistry.registerProvider(HapticsDirectConstants.SERVICE_ID, haptics)
        NvServiceRegistry.registerProvider(GpuSurfaceDirectConstants.SERVICE_ID, gpuSurface)
    }

    override fun close() {
        for (sid in intArrayOf(
            AppSceneDirectConstants.SERVICE_ID,
            ClipboardDirectConstants.SERVICE_ID,
            FilesystemDirectConstants.SERVICE_ID,
            SecureStoreDirectConstants.SERVICE_ID,
            ShareDirectConstants.SERVICE_ID,
            SystemEnvDirectConstants.SERVICE_ID,
            VideoDirectConstants.SERVICE_ID,
            HapticsDirectConstants.SERVICE_ID,
            GpuSurfaceDirectConstants.SERVICE_ID,
        )) {
            NvServiceRegistry.unregisterProvider(sid)
        }
        appScene.close()
        systemEnv.detachEventSink()
        filesystem.attachPicker(null)
        haptics.attachPerformer(null)
        haptics.attachActivity(null)
        share.attachActivity(null)
        share.dispose()
        video.close()
        for (reg in regs.asReversed()) reg.close()
        regs.clear()
    }

    /**
     * Activity callbacks and Activity Result launchers are main-thread confined. Keep one lease
     * per Activity, ordered by most recent creation/resume. Closing the outgoing Activity must
     * leave every other surface's registrations and video sessions alive.
     */
    @MainThread
    class ActivityLease internal constructor(
        val hosts: NvAndroidDirectHosts,
        internal val activity: ComponentActivity,
        private val picker: ActivityDocumentPickerDelegate,
    ) : AutoCloseable, DefaultLifecycleObserver {
        internal fun bind() {
            hosts.filesystem.attachPicker(picker)
            hosts.appScene.attachActivity(activity)
            hosts.haptics.attachActivity(activity)
            hosts.share.attachActivity(activity)
        }

        override fun onResume(owner: LifecycleOwner) {
            if (leases.lastOrNull() !== this && leases.remove(this)) {
                leases.add(this)
                bind()
            }
        }

        fun onConfigurationChanged(newConfig: Configuration?, targetToken: Long = 0L) {
            hosts.systemEnv.onConfigurationChanged(newConfig, targetToken)
        }

        /** Call after the Activity's runtime surfaces close, so unregister never waits on them. */
        override fun close() {
            val active = leases.lastOrNull() === this
            if (!leases.remove(this)) return
            activity.lifecycle.removeObserver(this)
            if (active) leases.lastOrNull()?.bind() ?: hosts.close()
        }
    }

    companion object {
        private val leases = mutableListOf<ActivityLease>()

        /** Acquire during onCreate, before the Activity Result registry reaches STARTED. */
        @MainThread
        fun acquireForActivity(activity: ComponentActivity): ActivityLease {
            leases.find { it.activity === activity }?.let { return it }
            val picker = ActivityDocumentPickerDelegate(activity)
            val hosts = leases.lastOrNull()?.hosts
                ?: NvAndroidDirectHosts(activity.applicationContext).also { it.register() }
            return ActivityLease(hosts, activity, picker).also {
                leases.add(it)
                it.bind()
                activity.lifecycle.addObserver(it)
            }
        }
    }
}
