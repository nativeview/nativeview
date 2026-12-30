package io.github.nativeview.camera

import android.content.pm.PackageManager
import android.graphics.ImageFormat
import android.graphics.Rect
import android.hardware.camera2.CameraCharacteristics as CC
import android.hardware.camera2.CameraManager
import android.os.Build
import android.os.Looper
import android.util.Range
import android.util.Rational
import android.util.Size
import androidx.camera.camera2.Camera2Config
import androidx.camera.core.CameraSelector
import androidx.camera.core.CameraXConfig
import androidx.camera.core.TorchState
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraSessionState
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.RecordingOptions
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlin.random.Random
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowCameraCharacteristics
import org.robolectric.shadows.StreamConfigurationMapBuilder

/** Real CameraX bindings and controls. Only the Camera2 devices are shadowed. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE], qualifiers = "w1080dp-h1920dp-mdpi")
class CameraXLifecycleTest {
    private val app = RuntimeEnvironment.getApplication()
    private val owner = object : CameraActivityDelegate, LifecycleOwner {
        override val lifecycleOwner: LifecycleOwner get() = this
        override val lifecycle = LifecycleRegistry(this)
        override fun requestPermissions(permissions: Array<String>, onResult: (Map<String, Boolean>) -> Unit) {}
    }
    private lateinit var provider: ProcessCameraProvider
    private lateinit var host: AndroidCameraHost
    private lateinit var pipeline: CameraXSessionPipeline
    private val info get() = provider.getCameraInfo(CameraSelector.DEFAULT_BACK_CAMERA)
    private val caller = Executors.newSingleThreadExecutor()
    @Volatile private var state: CameraSessionState? = null
    private var sid = -1

    private fun addCamera(id: String, facing: Int) {
        val sizes = StreamConfigurationMapBuilder.newBuilder()
        for (size in listOf(Size(4032, 3024), Size(1920, 1080), Size(1280, 720), Size(640, 480), Size(320, 240))) {
            sizes.addOutputSize(size).addOutputSize(ImageFormat.YUV_420_888, size)
        }
        val camera = ShadowCameraCharacteristics.newCameraCharacteristics()
        shadowOf(camera).apply {
            set(CC.LENS_FACING, facing)
            set(CC.SENSOR_ORIENTATION, 90)
            set(CC.INFO_SUPPORTED_HARDWARE_LEVEL, CC.INFO_SUPPORTED_HARDWARE_LEVEL_FULL)
            set(CC.REQUEST_AVAILABLE_CAPABILITIES, intArrayOf(CC.REQUEST_AVAILABLE_CAPABILITIES_BACKWARD_COMPATIBLE))
            set(CC.SENSOR_INFO_ACTIVE_ARRAY_SIZE, Rect(0, 0, 4032, 3024))
            set(CC.SCALER_STREAM_CONFIGURATION_MAP, sizes.build())
            set(CC.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM, 10f)
            set(CC.CONTROL_ZOOM_RATIO_RANGE, Range(1f, 10f))
            set(CC.FLASH_INFO_AVAILABLE, facing == CC.LENS_FACING_BACK)
            set(CC.CONTROL_AE_COMPENSATION_RANGE, Range(-4, 4))
            set(CC.CONTROL_AE_COMPENSATION_STEP, Rational(1, 1))
            set(CC.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES, arrayOf(Range(15, 30), Range(30, 30)))
        }
        shadowOf(app.getSystemService(CameraManager::class.java)).addCamera(id, camera)
    }

    @Before
    fun setup() {
        addCamera("0", CC.LENS_FACING_BACK)
        addCamera("1", CC.LENS_FACING_FRONT)
        // Keep Camera2 control work deterministic while retaining the host's real main queue.
        ProcessCameraProvider.configureInstance(
            CameraXConfig.Builder.fromConfig(Camera2Config.defaultConfig()).setCameraExecutor { it.run() }.build(),
        )
        provider = ProcessCameraProvider.getInstance(app).get(10, TimeUnit.SECONDS)
        host = AndroidCameraHost(
            app, owner, CameraFixtures.FakeDiscovery(),
            pipelineFactory = { context, disk, executor -> CameraXSessionPipeline(context, disk, executor).also { pipeline = it } },
            diskSpaceProvider = { 512L * 1024L * 1024L },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        )
        host.events.observer = object : CameraEventObserver {
            override fun onSessionStateChanged(targetToken: Long, sessionId: Int, state: CameraSessionState) {
                this@CameraXLifecycleTest.state = state
            }
        }
    }

    @After
    fun close() {
        caller.shutdownNow()
        if (::host.isInitialized) host.close()
        if (::provider.isInitialized) {
            val shutdown = provider.shutdownAsync()
            drain()
            shutdown.get(10, TimeUnit.SECONDS)
        }
    }

    private fun drain() = shadowOf(Looper.getMainLooper()).idle()

    private fun moveTo(next: Lifecycle.State) {
        owner.lifecycle.currentState = next
        drain()
    }

    private fun config(active: Boolean, zoom: Float = 1f) =
        CameraSessionConfig(deviceId = "0", active = active, zoom = zoom, enablePhoto = false, enableVideo = false)

    private fun open(initial: Lifecycle.State = Lifecycle.State.STARTED, zoom: Float = 1f) {
        moveTo(initial)
        var result: Int? = null
        host.openSession(1L, 1L, config(true, zoom)) { status, id ->
            result = status
            sid = id ?: -1
        }
        drain()
        assertEquals(WireCodec.ModStatus.OK.code, result)
        assertTrue(pipeline.boundUseCaseCountForTest > 0)
    }

    private fun assertZoom(ratio: Float) {
        assertEquals("host", ratio, host.currentZoomOf(sid))
        assertEquals("CameraX", ratio, info.zoomState.value?.zoomRatio)
    }

    private fun foreground() {
        moveTo(Lifecycle.State.CREATED)
        assertEquals(1f, info.zoomState.value?.zoomRatio)
        moveTo(Lifecycle.State.STARTED)
    }

    @Test
    fun foregroundRestoresLiveZoomWithoutAnotherHostCall() {
        open()
        host.setZoom(1L, sid, 3f)
        assertZoom(3f)
        foreground()
        assertZoom(3f)
    }

    @Test
    fun resumeAndSameTargetRampAfterForegroundKeepLiveZoom() {
        open()
        host.setZoom(1L, sid, 3f)
        foreground()
        host.setActive(1L, sid, true)
        host.rampZoom(1L, sid, 3f, 1f)
        drain()
        assertZoom(3f)
    }

    @Test
    fun openingInOnCreateAppliesZoomOnFirstStart() {
        open(Lifecycle.State.CREATED, zoom = 2f)
        moveTo(Lifecycle.State.STARTED)
        assertZoom(2f)
    }

    private fun setLiveControls() {
        requestLiveControls()
        drain()
        assertLiveControls()
    }

    private fun requestLiveControls() {
        host.setTorch(1L, sid, CameraTorchMode.On)
        host.setExposureBias(1L, sid, 2f)
        host.setZoom(1L, sid, 3f)
    }

    private fun assertLiveControls() {
        assertEquals(
            "torch, exposure compensation",
            TorchState.ON to 2,
            info.torchState.value to info.exposureState.exposureCompensationIndex,
        )
        assertZoom(3f)
    }

    @Test
    fun foregroundRestoresTorchAndExposure() {
        open()
        setLiveControls()
        foreground()
        assertLiveControls()
    }

    @Test
    fun pauseResumeRestoresTorchAndExposure() {
        open()
        setLiveControls()
        host.setActive(1L, sid, false)
        drain()
        host.setActive(1L, sid, true)
        drain()
        assertLiveControls()
    }

    @Test
    fun inactiveControlsAreReplayedOnlyAfterTheSessionAndLifecycleResume() {
        open()
        host.setActive(1L, sid, false)
        requestLiveControls()
        foreground()
        assertSession(false)
        assertEquals(1f, info.zoomState.value?.zoomRatio)
        host.setActive(1L, sid, true)
        drain()
        assertLiveControls()
        moveTo(Lifecycle.State.CREATED)
        host.setZoom(1L, sid, 2f)
        host.setExposureBias(1L, sid, -1f)
        host.setTorch(1L, sid, CameraTorchMode.Off)
        moveTo(Lifecycle.State.STARTED)
        assertZoom(2f)
        assertEquals(-1, info.exposureState.exposureCompensationIndex)
        assertEquals(TorchState.OFF, info.torchState.value)
    }

    @Test
    fun failedReconfigurationRestoresLiveControlsOnTheOriginalCamera() {
        open()
        setLiveControls()
        // The shadow device has no JPEG output. CameraX rejects the new use case
        // combination after the old preview and analysis have been unbound.
        var status: Int? = null
        host.configureSession(1L, 3L, sid, config(true).copy(enablePhoto = true)) { status = it }
        drain()
        assertEquals(WireCodec.ModStatus.IO_ERROR.code, status)
        assertSession(true)
        assertLiveControls()
    }

    private fun record(bitrate: Int) {
        var result: Int? = null
        host.startRecording(1L, 2L, sid, RecordingOptions(outputPath = "record.mp4", videoBitrateBps = bitrate)) {
            result = it
        }
        drain()
        // The bitrate rebind exercises real camera controls without requiring a video encoder.
        assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, result)
    }

    @Test
    fun bitrateRebindRestoresTorchAndExposure() {
        open()
        setLiveControls()
        record(2_000_000)
        assertLiveControls()
    }

    private fun matches(active: Boolean) =
        state == (if (active) CameraSessionState.Active else CameraSessionState.Ready) &&
            pipeline.isActive == active && (pipeline.boundUseCaseCountForTest > 0) == active

    private fun assertSession(active: Boolean) {
        assertTrue(
            "expected active=$active, state=$state, pipeline=${pipeline.isActive}, cases=${pipeline.boundUseCaseCountForTest}",
            matches(active),
        )
    }

    @Test
    fun recordingNeverWakesPausedCamera() {
        open()
        host.setActive(1L, sid, false)
        for (bitrate in listOf(0, 2_000_000)) {
            record(bitrate)
            assertSession(false)
        }
    }

    // One JNI caller issues both operations while the main looper is paused.
    private fun queued(configured: Boolean?, active: Boolean) {
        var status: Int? = null
        caller.submit {
            if (configured != null) {
                host.configureSession(1L, 2L, sid, config(configured)) { status = it }
            } else {
                host.setActive(1L, sid, true)
            }
            host.setActive(1L, sid, active)
        }.get(10, TimeUnit.SECONDS)
        drain()
        if (configured != null) assertEquals(WireCodec.ModStatus.OK.code, status)
    }

    @Test
    fun configurePausedThenResumeEndsActive() {
        open()
        queued(false, true)
        assertSession(true)
    }

    @Test
    fun configureActiveThenPauseEndsUnbound() {
        open()
        queued(true, false)
        assertSession(false)
    }

    @Test
    fun queuedResumeThenPauseEndsUnbound() {
        open()
        host.setActive(1L, sid, false)
        queued(null, false)
        assertSession(false)
    }

    @Test
    fun randomizedConfigureAndActivationAgreeWithCamera() {
        open()
        val random = Random(1202)
        var mismatches = 0
        repeat(400) {
            val configured = random.nextBoolean()
            val active = random.nextBoolean()
            queued(configured, active)
            if (!matches(active)) mismatches++
        }
        assertEquals("divergences in 400 rounds", 0, mismatches)
    }
}
