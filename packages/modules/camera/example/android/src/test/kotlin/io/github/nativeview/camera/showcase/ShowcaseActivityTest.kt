package io.github.nativeview.camera.showcase

import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.view.View
import android.widget.Button
import android.widget.CheckBox
import android.widget.TextView
import androidx.camera.core.Preview
import androidx.camera.view.PreviewView
import androidx.lifecycle.LifecycleOwner
import io.github.nativeview.camera.AndroidCameraHost
import io.github.nativeview.camera.CameraDiscoveryBackend
import io.github.nativeview.camera.CameraFrameCallback
import io.github.nativeview.camera.CameraSessionPipeline
import io.github.nativeview.camera.generated.NvCameraTables
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraCapabilities
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraFormatInfo
import io.github.nativeview.hybrid.CameraInterruptionReason
import io.github.nativeview.hybrid.CameraLensKind
import io.github.nativeview.hybrid.CameraPermissionState
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraSessionState
import io.github.nativeview.hybrid.CameraThermalState
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.CapturedPhoto
import io.github.nativeview.hybrid.NvCameraPolicy
import io.github.nativeview.hybrid.PhotoCaptureOptions
import io.github.nativeview.hybrid.RecordedVideo
import io.github.nativeview.hybrid.RecordingOptions
import io.github.nativeview.hybrid.SnapshotOptions
import io.github.nativeview.mediafit.generated.NvMediaFitValues
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.util.concurrent.Executor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ShowcaseActivityTest {

    private fun findByDesc(activity: ShowcaseActivity, desc: String): View {
        val matches = ArrayList<View>()
        activity.window.decorView.findViewsWithText(matches, desc, View.FIND_VIEWS_WITH_CONTENT_DESCRIPTION)
        assertTrue("Expected view with contentDescription='$desc'", matches.isNotEmpty())
        return matches[0]
    }

    private fun relativeLuminance(color: Int): Double {
        fun channel(c: Int): Double {
            val s = c / 255.0
            return if (s <= 0.03928) s / 12.92 else ((s + 0.055) / 1.055).pow(2.4)
        }
        return 0.2126 * channel(Color.red(color)) +
            0.7152 * channel(Color.green(color)) +
            0.0722 * channel(Color.blue(color))
    }

    private fun contrastRatio(fg: Int, bg: Int): Double {
        val l1 = relativeLuminance(fg)
        val l2 = relativeLuminance(bg)
        return (max(l1, l2) + 0.05) / (min(l1, l2) + 0.05)
    }

    private fun assertReadablePalette(activity: ShowcaseActivity, expectDark: Boolean) {
        assertEquals(expectDark, activity.palette.isDark)

        val root = findByDesc(activity, ShowcaseActivity.TAG_ROOT)
        val rootBg = (root.background as ColorDrawable).color
        assertEquals(activity.palette.rootBg, rootBg)

        val heading = findByDesc(activity, ShowcaseActivity.TAG_HEADING) as TextView
        assertTrue("Heading contrast >= 4.5", contrastRatio(heading.currentTextColor, rootBg) >= 4.5)

        val status = findByDesc(activity, ShowcaseActivity.TAG_STATUS) as TextView
        val cardView = status.parent as View
        val cardBg = (cardView.background as GradientDrawable).color!!.defaultColor
        assertEquals(activity.palette.cardBg, cardBg)
        assertTrue("Status text contrast >= 4.5", contrastRatio(status.currentTextColor, cardBg) >= 4.5)

        val audioCheck = findByDesc(activity, ShowcaseActivity.TAG_AUDIO_CHECK) as CheckBox
        assertTrue("CheckBox contrast >= 4.5", contrastRatio(audioCheck.currentTextColor, cardBg) >= 4.5)

        val btn = findByDesc(activity, "btn:Refresh Hardware") as Button
        val btnBg = (btn.background as GradientDrawable).color!!.defaultColor
        assertTrue("Button text contrast >= 4.5", contrastRatio(btn.currentTextColor, btnBg) >= 4.5)
    }

    @Test
    fun activityLaunchQueriesLiveHostPreviewControlsAndInvalidSessionErrors() {
        val activityController = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = activityController.get()

        // Live AndroidCameraHost capabilities & permission query ran cleanly.
        assertEquals(CameraPermissionState.Denied, activity.controller.permissionState)
        assertEquals(0, activity.controller.sessionId)
        assertEquals(CameraSessionState.Idle, activity.controller.sessionState)

        // Preview Fit / Mirror / Orientation / Sampling controls update single-source CameraPreviewSpec.
        findByDesc(activity, "btn:Fit Contain").performClick()
        assertEquals(NvCameraTables.Values.CameraResizeMode.CONTAIN, activity.controller.previewSpec.fit)
        assertEquals(PreviewView.ScaleType.FIT_CENTER, activity.controller.previewSpec.toPreviewViewScaleType())

        findByDesc(activity, "btn:Fit Fill").performClick()
        assertEquals(NvCameraTables.Values.CameraResizeMode.FILL, activity.controller.previewSpec.fit)

        findByDesc(activity, "btn:Mirror Always").performClick()
        assertEquals(NvCameraTables.Values.CameraMirrorMode.ALWAYS, activity.controller.previewSpec.mirror)

        findByDesc(activity, "btn:Orient Portrait").performClick()
        assertEquals(NvCameraTables.Values.CameraOrientationLock.PORTRAIT, activity.controller.previewSpec.orientationLock)

        findByDesc(activity, "btn:Sample High").performClick()
        assertEquals(NvMediaFitValues.ImageSampling.HIGH, activity.controller.previewSpec.sampling)

        // Without permission / active session, session & optics controls return honest statuses cleanly.
        findByDesc(activity, "btn:Open Session").performClick()
        assertEquals(WireCodec.ModStatus.PERMISSION_DENIED.code, activity.controller.lastStatusCode)
        assertNotNull(activity.controller.lastError)

        findByDesc(activity, "btn:Zoom 2x").performClick()
        assertEquals(WireCodec.ModStatus.NOT_FOUND.code, activity.controller.lastStatusCode)

        findByDesc(activity, "btn:Close Session").performClick()
        assertEquals(WireCodec.ModStatus.NOT_FOUND.code, activity.controller.lastStatusCode)

        // Policy validation probe runner verifies all probes cleanly without disturbing preview settings.
        findByDesc(activity, "btn:Run All ${ValidationProbe.entries.size} Probes").performClick()
        assertNull(activity.controller.lastError)
        assertEquals(NvCameraTables.Values.CameraResizeMode.FILL, activity.controller.previewSpec.fit)
        assertEquals(NvMediaFitValues.ImageSampling.HIGH, activity.controller.previewSpec.sampling)
    }

    @Test
    fun activeSessionOpticsDeviceSwitchAndEventsViaAndroidCameraHost() {
        val fakeDiscovery = object : CameraDiscoveryBackend {
            val back = CameraDeviceInfo(
                id = "0",
                name = "Back Wide (0)",
                position = CameraPosition.Back,
                lensKind = CameraLensKind.Wide,
                hasFlash = true,
                hasTorch = true,
                minZoom = 0.5f,
                maxZoom = 8.0f,
                neutralZoom = 1.0f,
                minExposureBias = -3.0f,
                maxExposureBias = 3.0f,
                minIso = 50f,
                maxIso = 3200f,
                minExposureDurationNs = 100_000L,
                maxExposureDurationNs = 1_000_000_000L,
                supportsManual3a = true,
                supportsWbGains = true,
                supportsRaw = true,
            )
            val front = CameraDeviceInfo(
                id = "1",
                name = "Front Wide (1)",
                position = CameraPosition.Front,
                lensKind = CameraLensKind.Wide,
                minZoom = 1.0f,
                maxZoom = 3.0f,
                neutralZoom = 1.0f,
            )
            override fun capabilities() = CameraCapabilities(
                hasCamera = true,
                supportsPhoto = true,
                supportsVideoRecording = true,
                supportsTorch = true,
                supportsMultiCam = false,
                supportsHdr = true,
                supportsRaw = true,
                maxConcurrentSessions = 2,
            )
            override fun listDevices() = listOf(back, front)
            override fun listFormats(deviceId: String) = listOf(
                CameraFormatInfo(formatId = 1, photoWidth = 4032, photoHeight = 3024, videoWidth = 1920, videoHeight = 1080, minFps = 15f, maxFps = 60f),
            )
        }

        var released = false
        val fakePipeline = object : CameraSessionPipeline {
            override fun bind(
                sessionId: Int,
                config: CameraSessionConfig,
                device: CameraDeviceInfo,
                format: CameraFormatInfo?,
                lifecycleOwner: LifecycleOwner?,
                surfaceProvider: Preview.SurfaceProvider?,
                frameCallback: CameraFrameCallback?,
                onDone: (Int) -> Unit,
            ) = onDone(WireCodec.ModStatus.OK.code)
            override fun setSurfaceProvider(provider: Preview.SurfaceProvider?) {}
            override fun setFrameCallback(callback: CameraFrameCallback?) {}
            override fun setActive(active: Boolean) {}
            override fun setZoom(zoom: Float) {}
            override fun setTorch(mode: CameraTorchMode) {}
            override fun focusPoint(x: Float, y: Float) {}
            override fun setExposureBias(ev: Float) {}
            override fun setManualExposure(iso: Float, durationNs: Long) {}
            override fun setWhiteBalance(mode: CameraWhiteBalanceMode, temperatureK: Float, tint: Float) {}
            override fun set3aLock(lockAf: Boolean, lockAe: Boolean, lockAwb: Boolean) {}
            override fun takePhoto(opts: PhotoCaptureOptions, onDone: (Int, CapturedPhoto?) -> Unit) =
                onDone(WireCodec.ModStatus.OK.code, CapturedPhoto())
            override fun takeSnapshot(opts: SnapshotOptions, onDone: (Int, CapturedPhoto?) -> Unit) =
                onDone(WireCodec.ModStatus.OK.code, CapturedPhoto())
            override fun startRecording(
                opts: RecordingOptions,
                onProgress: (Long, Long) -> Unit,
                onAutoStoppedDiskFull: (RecordedVideo?) -> Unit,
                onRecordingFinalized: () -> Unit,
                onStarted: (Int) -> Unit,
            ) = onStarted(WireCodec.ModStatus.OK.code)
            override fun pauseRecording() {}
            override fun resumeRecording() {}
            override fun stopRecording(onDone: (Int, RecordedVideo?) -> Unit) =
                onDone(WireCodec.ModStatus.OK.code, RecordedVideo())
            override fun release() { released = true }
        }

        val host = AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            discovery = fakeDiscovery,
            pipelineFactory = { _, _, _ -> fakePipeline },
            mainExecutor = Executor { it.run() },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        )

        val ctrl = ShowcaseController(context = RuntimeEnvironment.getApplication(), hostOverride = host)
        assertTrue(ctrl.capabilities.hasCamera)
        assertEquals(CameraPermissionState.Granted, ctrl.permissionState)
        assertEquals(2, ctrl.devices.size)
        assertEquals("0", ctrl.selectedDevice?.id)

        val sid = ctrl.openSession()
        assertNotNull(sid)
        assertEquals(CameraSessionState.Active, ctrl.sessionState)
        assertEquals(1, host.sessionCount())

        // Zoom clamping, EV, torch, focus, WB (clamped to NvCameraPolicy max), and 3A lock.
        assertTrue(ctrl.setZoom(12.0f))
        assertEquals(8.0f, ctrl.zoom, 1e-4f)
        assertTrue(ctrl.setExposureBias(-1.0f))
        assertTrue(ctrl.setTorch(CameraTorchMode.On))
        assertTrue(ctrl.focusCenter())
        assertTrue(ctrl.setWhiteBalance(CameraWhiteBalanceMode.Manual, 15_000f, 0f))
        assertEquals(NvCameraPolicy.CAMERA_MAX_WB_TEMPERATURE_K.toFloat(), ctrl.wbTempK, 1e-4f)
        assertTrue(ctrl.set3aLock(af = true, ae = true, awb = false))
        assertTrue(ctrl.lockAf && ctrl.lockAe && !ctrl.lockAwb)

        // Device switching updates selected device & formats.
        ctrl.switchDevice()
        assertEquals("1", ctrl.selectedDevice?.id)

        // Host thermal + interruption events land in bounded log.
        host.notifyThermalState(CameraThermalState.Fair)
        host.notifyInterruption(sid!!, CameraInterruptionReason.InUseByAnotherClient)
        assertTrue(ctrl.events.any { it.detail.contains("thermal -> Fair") })
        assertTrue(ctrl.events.any { it.detail.contains("InUseByAnotherClient") })

        // Clean dispose tears down surface & closes host cleanly.
        ctrl.dispose()
        assertTrue(ctrl.isDisposed)
        assertTrue(released)
        assertEquals(0, host.sessionCount())
    }

    @Test
    fun lightAndDarkPalettesMaintainReadableContrast() {
        val lightController = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        assertReadablePalette(lightController.get(), expectDark = false)
    }

    @Test
    @Config(sdk = [34], qualifiers = "+night")
    fun darkModePaletteMaintainsReadableContrast() {
        val darkController = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        assertReadablePalette(darkController.get(), expectDark = true)
    }

    @Test
    fun recreationPreservesPreviewSettingsAndOnDestroyCleansUpHost() {
        val activityController = Robolectric.buildActivity(ShowcaseActivity::class.java).setup()
        val activity = activityController.get()

        findByDesc(activity, "btn:Fit Contain").performClick()
        findByDesc(activity, "btn:Mirror Never").performClick()
        findByDesc(activity, "btn:Orient Land L").performClick()
        findByDesc(activity, "btn:Sample Linear").performClick()
        (findByDesc(activity, ShowcaseActivity.TAG_AUDIO_CHECK) as CheckBox).isChecked = true

        val recreated = activityController.recreate()
        val recreatedActivity = recreated.get()
        assertEquals(NvCameraTables.Values.CameraResizeMode.CONTAIN, recreatedActivity.controller.previewSpec.fit)
        assertEquals(NvCameraTables.Values.CameraMirrorMode.NEVER, recreatedActivity.controller.previewSpec.mirror)
        assertEquals(NvCameraTables.Values.CameraOrientationLock.LANDSCAPE_LEFT, recreatedActivity.controller.previewSpec.orientationLock)
        assertEquals(NvMediaFitValues.ImageSampling.LINEAR, recreatedActivity.controller.previewSpec.sampling)
        assertTrue(recreatedActivity.controller.includeAudio)

        recreated.pause().stop().destroy()
        assertTrue(recreatedActivity.controller.isDisposed)
        assertEquals(0, recreatedActivity.controller.host.sessionCount())
    }
}
