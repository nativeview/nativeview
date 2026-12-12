package io.github.nativeview.companion

import android.content.Intent
import android.content.res.Configuration
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import io.github.nativeview.camera.ActivityCameraDelegate
import io.github.nativeview.camera.AndroidCameraHost
import io.github.nativeview.camera.CameraBarcodeDecoder
import io.github.nativeview.camera.NativeBarcodeDecoder
import io.github.nativeview.compose.NvAndroidDirectHosts
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvStandardAndroidComponents
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.hybrid.CameraHostBridge
import io.github.nativeview.hybrid.MediaPickerHostBridge
import io.github.nativeview.hybrid.NotificationsHostBridge
import io.github.nativeview.hybrid.VideoHostBridge
import io.github.nativeview.hybrid.WebViewHostBridge
import io.github.nativeview.linking.ActivityLinking
import io.github.nativeview.mediapicker.AndroidMediaPickerHost
import io.github.nativeview.notifications.AndroidNotificationsHost
import io.github.nativeview.share.ShareNative
import io.github.nativeview.splash.ActivitySplash
import io.github.nativeview.video.AndroidVideoHost
import io.github.nativeview.webauth.ActivityWebAuth
import io.github.nativeview.webview.AndroidWebViewHost
import io.github.nativeview.webview.NativeWebViewEventSink
import java.io.File

/**
 * Activity-scoped module container wiring every Native View Companion capability into the single
 * unified runtime (`libnv_android_shell.so` linked with `libnv_companion_android.a`) and Jetpack
 * Compose registry:
 *
 * - Base pack (`NvAndroidDirectHosts`): `app-scene`, `clipboard`, `filesystem`, `secure-store`,
 *   `system-env`, `haptics`, `gpu-canvas`, `linking`, `splash`.
 * - Companion modules: `video`, `webview`, `camera` (CameraX `PreviewView` + Y-plane `rqrr` QR
 *   scan), `media-picker`, `notifications`, `share`, `web-auth`, and Rust `http` (`0x0023`).
 *
 * Call [close] strictly AFTER closing every `NvSurfaceController` attached to the runtime so all
 * `HostOpsKeepAlive` leases reach 0 before `unregister_and_wait`.
 */
class CompanionModules(
    private val activity: ComponentActivity,
    savedInstanceState: Bundle?,
    initialIntent: Intent?,
    private val allowLocalDev: Boolean = false,
    private val companionBridge: CompanionBridgeOps = NvCompanionBridge,
    barcodeDecoder: CameraBarcodeDecoder = NativeBarcodeDecoder,
) : AutoCloseable {
    val standardHosts: NvAndroidDirectHosts.ActivityLease = NvAndroidDirectHosts.acquireForActivity(activity)
    val splash: ActivitySplash = ActivitySplash.onCreate(activity, savedInstanceState)
    val linking: ActivityLinking = ActivityLinking.onCreate(
        activity,
        savedInstanceState,
        if (DeepLinkRouter.extractUri(initialIntent, allowLocalDev) == null &&
            !DeepLinkRouter.isWebAuthCallback(initialIntent?.data)
        ) {
            initialIntent
        } else {
            null
        },
    )

    val videoHost: AndroidVideoHost = AndroidVideoHost(activity)
    val webViewHost: AndroidWebViewHost = AndroidWebViewHost(activity)
    val cameraHost: AndroidCameraHost = AndroidCameraHost(
        context = activity,
        activityDelegate = ActivityCameraDelegate(activity),
        barcodeDecoder = barcodeDecoder,
    )
    val notificationsHost: AndroidNotificationsHost = AndroidNotificationsHost(
        context = activity,
        activity = activity,
    )

    private var pendingMediaPickerCallback: ((Int, Intent?) -> Unit)? = null
    private val mediaPickerLauncher: ActivityResultLauncher<Intent> =
        activity.registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
            val cb = pendingMediaPickerCallback
            pendingMediaPickerCallback = null
            cb?.invoke(result.resultCode, result.data)
        }

    val mediaPickerHost: AndroidMediaPickerHost = AndroidMediaPickerHost(
        context = activity,
        launchForResult = { intent, onResult ->
            pendingMediaPickerCallback = onResult
            mediaPickerLauncher.launch(intent)
        },
        createCaptureOutputUri = { mode -> createTempCaptureUri(mode) },
    )

    val webAuth: ActivityWebAuth = ActivityWebAuth.onCreate(
        activity,
        if (savedInstanceState == null && DeepLinkRouter.isWebAuthCallback(initialIntent?.data)) {
            initialIntent
        } else {
            null
        },
    )
    private var shareRegistration: AutoCloseable? = null
    private var httpRegistered: Boolean = false
    private val extraRegs = ArrayList<AutoCloseable>(6)
    private var closed: Boolean = false

    init {
        if (!DeepLinkRouter.isWebAuthCallback(initialIntent?.data)) {
            notificationsHost.handleLaunchIntent(initialIntent)
        }
        registerCompanionDirectHosts()
    }

    /** Full Compose component registry including standard pack + `video`, `webview`, and `camera`. */
    fun composeRegistry(): NvComposeComponentRegistry =
        NvStandardAndroidComponents.composeRegistry()
            .register(VideoComposeComponent(videoHost))
            .register(WebViewComposeComponent(webViewHost))
            .register(CameraPreviewComposeComponent(cameraHost))

    fun surfaceId(): Int = linking.surfaceId()

    fun onNewIntent(intent: Intent) {
        if (DeepLinkRouter.isWebAuthCallback(intent.data)) {
            webAuth.deliverCallbackUri(intent.data)
            return
        }
        notificationsHost.handleLaunchIntent(intent)
        if (DeepLinkRouter.extractUri(intent, allowLocalDev) == null) {
            linking.onNewIntent(intent)
        }
    }

    fun onResume() {
        webAuth.onResume()
    }

    fun onPause() {
        webAuth.onPause()
    }

    fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ): Boolean = notificationsHost.onRequestPermissionsResult(requestCode, permissions, grantResults)

    fun onSaveInstanceState(outState: Bundle) {
        linking.onSaveInstanceState(outState)
    }

    fun onConfigurationChanged(newConfig: Configuration) {
        standardHosts.onConfigurationChanged(newConfig)
    }

    private fun registerCompanionDirectHosts() {
        val regFnPtr = try {
            NativeRuntime.registerHostOpsPtr()
        } catch (_: UnsatisfiedLinkError) {
            0L
        }
        val unregFnPtr = if (regFnPtr != 0L) NativeRuntime.unregisterHostOpsPtr() else 0L
        val eventSinkFnPtr = if (regFnPtr != 0L) NativeRuntime.directEventEmitPtr() else 0L
        val wireRegFnPtr = if (regFnPtr != 0L) NativeRuntime.registerWireBridgePtr() else 0L

        if (regFnPtr != 0L) {
            try {
                extraRegs.add(VideoHostBridge.register(regFnPtr, videoHost, unregFnPtr, wireRegFnPtr))
                extraRegs.add(WebViewHostBridge.register(regFnPtr, webViewHost, unregFnPtr, wireRegFnPtr))
                extraRegs.add(CameraHostBridge.register(regFnPtr, cameraHost, unregFnPtr, wireRegFnPtr))
                extraRegs.add(MediaPickerHostBridge.register(regFnPtr, mediaPickerHost, unregFnPtr, wireRegFnPtr))
                extraRegs.add(NotificationsHostBridge.register(regFnPtr, notificationsHost, unregFnPtr, wireRegFnPtr))
                if (eventSinkFnPtr != 0L) {
                    videoHost.attachEventSink(eventSinkFnPtr)
                    webViewHost.setEventSink(NativeWebViewEventSink(eventSinkFnPtr, 0L))
                    cameraHost.attachEventSink(eventSinkFnPtr)
                    notificationsHost.attachEventSink(eventSinkFnPtr)
                }
            } catch (_: UnsatisfiedLinkError) {
                // Unit/Robolectric environments without native `.so` keep Kotlin wiring testable.
            }
        }
        shareRegistration = runCatching { ShareNative.registerForActivity(activity) }.getOrNull()
        httpRegistered = companionBridge.registerHttpHost(allowLocalDev) == 0
    }

    internal fun createTempCaptureUri(mode: Int): Uri? {
        val dir = File(activity.cacheDir, "nv_companion_capture")
        if (!dir.exists() && !dir.mkdirs()) return null
        val ext = if (mode == 1) "mp4" else "jpg"
        val file = File(dir, "capture_${System.currentTimeMillis()}.$ext")
        return runCatching {
            androidx.core.content.FileProvider.getUriForFile(
                activity,
                "${activity.packageName}.fileprovider",
                file,
            )
        }.getOrNull()
    }

    override fun close() {
        if (closed) return
        closed = true
        pendingMediaPickerCallback = null
        cameraHost.attachActivityDelegate(null)
        notificationsHost.attachActivity(null)
        notificationsHost.detachEventSink()
        webViewHost.setEventSink(null)
        videoHost.detachEventSink()
        for (i in extraRegs.lastIndex downTo 0) {
            runCatching { extraRegs[i].close() }
        }
        extraRegs.clear()
        runCatching { shareRegistration?.close() }
        shareRegistration = null
        if (httpRegistered) {
            httpRegistered = false
            runCatching { companionBridge.unregisterHttpHost() }
        }
        runCatching { cameraHost.close() }
        runCatching { webViewHost.close() }
        runCatching { videoHost.close() }
        runCatching { notificationsHost.dispose() }
        runCatching { webAuth.onDestroy() }
        runCatching { splash.onDestroy() }
        runCatching { linking.onDestroy(activity.isChangingConfigurations) }
        runCatching { standardHosts.close() }
    }
}
