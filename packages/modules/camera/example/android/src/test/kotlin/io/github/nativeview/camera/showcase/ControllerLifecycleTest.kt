package io.github.nativeview.camera.showcase

import android.content.pm.PackageManager
import androidx.camera.core.Preview
import androidx.lifecycle.LifecycleOwner
import io.github.nativeview.camera.AndroidCameraHost
import io.github.nativeview.camera.CameraDiscoveryBackend
import io.github.nativeview.camera.CameraFrameCallback
import io.github.nativeview.camera.CameraSessionPipeline
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraCapabilities
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraFormatInfo
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.CapturedPhoto
import io.github.nativeview.hybrid.PhotoCaptureOptions
import io.github.nativeview.hybrid.RecordedVideo
import io.github.nativeview.hybrid.RecordingOptions
import io.github.nativeview.hybrid.SnapshotOptions
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.util.concurrent.Executor

internal open class StubCameraPipeline : CameraSessionPipeline {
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
    override fun release() {}
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ControllerLifecycleTest {

    @Test
    fun deviceListChangedDuringInFlightRefreshTriggersFollowUpPass() {
        val deviceList = mutableListOf(
            CameraDeviceInfo(id = "0", name = "Back (0)", position = CameraPosition.Back, neutralZoom = 1.0f),
        )
        var listCalls = 0
        var injectOnCall = false
        lateinit var host: AndroidCameraHost
        val hotPlugDiscovery = object : CameraDiscoveryBackend {
            override fun capabilities() = CameraCapabilities(hasCamera = deviceList.isNotEmpty(), maxConcurrentSessions = 1)
            override fun listDevices(): List<CameraDeviceInfo> {
                listCalls++
                val snapshot = deviceList.toList()
                if (injectOnCall) {
                    injectOnCall = false
                    deviceList.add(
                        CameraDeviceInfo(id = "1", name = "External (1)", position = CameraPosition.External, neutralZoom = 1.0f),
                    )
                    // Fires while `refreshHardware()` is actively in flight.
                    host.events.emitDeviceListChanged()
                }
                return snapshot
            }
            override fun listFormats(deviceId: String) = listOf(
                CameraFormatInfo(formatId = deviceId.toIntOrNull() ?: 1, videoWidth = 1920, videoHeight = 1080),
            )
        }
        host = AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            discovery = hotPlugDiscovery,
            mainExecutor = Executor { it.run() },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        )
        val ctrl = ShowcaseController(context = RuntimeEnvironment.getApplication(), hostOverride = host)
        assertEquals(listOf("0"), ctrl.devices.map { it.id })
        val callsAfterInit = listCalls

        // Trigger a refresh during which a hot-plug arrives; `refreshPending` must drive a second pass.
        injectOnCall = true
        ctrl.refreshHardware()
        assertEquals(callsAfterInit + 2, listCalls)
        assertEquals(listOf("0", "1"), ctrl.devices.map { it.id })
        ctrl.dispose()
    }

    @Test
    fun switchDeviceGuardsOverlapPreservesStateOnFailureAndDismissesStaleCompletions() {
        val back = CameraDeviceInfo(id = "0", name = "Back (0)", position = CameraPosition.Back, minZoom = 1f, maxZoom = 6f, neutralZoom = 1f)
        val front = CameraDeviceInfo(id = "1", name = "Front (1)", position = CameraPosition.Front, minZoom = 1f, maxZoom = 3f, neutralZoom = 1f)
        val fmtBack = listOf(CameraFormatInfo(formatId = 10, videoWidth = 3840, videoHeight = 2160))
        val fmtFront = listOf(CameraFormatInfo(formatId = 20, videoWidth = 1920, videoHeight = 1080))
        val twoDevDiscovery = object : CameraDiscoveryBackend {
            override fun capabilities() = CameraCapabilities(hasCamera = true, maxConcurrentSessions = 2)
            override fun listDevices() = listOf(back, front)
            override fun listFormats(deviceId: String) = if (deviceId == "0") fmtBack else fmtFront
        }

        var bindCalls = 0
        var deferBind = false
        var deferredDone: ((Int) -> Unit)? = null
        val pipeline = object : StubCameraPipeline() {
            override fun bind(
                sessionId: Int,
                config: CameraSessionConfig,
                device: CameraDeviceInfo,
                format: CameraFormatInfo?,
                lifecycleOwner: LifecycleOwner?,
                surfaceProvider: Preview.SurfaceProvider?,
                frameCallback: CameraFrameCallback?,
                onDone: (Int) -> Unit,
            ) {
                bindCalls++
                if (deferBind) {
                    deferredDone = onDone
                } else {
                    onDone(WireCodec.ModStatus.OK.code)
                }
            }
        }
        val host = AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            discovery = twoDevDiscovery,
            pipelineFactory = { _, _, _ -> pipeline },
            mainExecutor = Executor { it.run() },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        )
        val ctrl = ShowcaseController(context = RuntimeEnvironment.getApplication(), hostOverride = host)
        ctrl.openSession()
        assertEquals("0", ctrl.selectedDevice?.id)
        assertEquals(fmtBack, ctrl.formats)
        assertTrue(ctrl.setZoom(2.5f))
        assertEquals(2.5f, ctrl.zoom, 1e-4f)

        // 1. Rapid double-tap while switch is in flight must not dispatch duplicate configureSession.
        deferBind = true
        val bindsBeforeSwitch = bindCalls
        ctrl.switchDevice()
        assertTrue(ctrl.isSwitchingDevice)
        ctrl.switchDevice()
        assertEquals(bindsBeforeSwitch + 1, bindCalls)

        // 2. configureSession failure must preserve selectedDevice, formats, and zoom, and clear switching guard.
        deferredDone!!.invoke(WireCodec.ModStatus.IO_ERROR.code)
        assertFalse(ctrl.isSwitchingDevice)
        assertEquals("0", ctrl.selectedDevice?.id)
        assertEquals(fmtBack, ctrl.formats)
        assertEquals(2.5f, ctrl.zoom, 1e-4f)
        assertEquals(WireCodec.ModStatus.IO_ERROR.code, ctrl.lastStatusCode)
        assertNotNull(ctrl.lastError)

        // 3. Stale completion after session close must be dismissed without mutating state.
        ctrl.switchDevice()
        assertTrue(ctrl.isSwitchingDevice)
        val staleSwitchDone = deferredDone!!
        assertTrue(ctrl.closeSession())
        assertFalse(ctrl.isSwitchingDevice)
        assertEquals(WireCodec.ModStatus.OK.code, ctrl.lastStatusCode)
        assertNull(ctrl.lastError)

        staleSwitchDone.invoke(WireCodec.ModStatus.OK.code)
        assertEquals("0", ctrl.selectedDevice?.id)
        assertEquals(fmtBack, ctrl.formats)
        assertEquals(2.5f, ctrl.zoom, 1e-4f)

        // 4. Retry switch on a fresh session succeeds cleanly once previous failure/close cleared state.
        deferBind = false
        ctrl.openSession()
        ctrl.switchDevice()
        assertFalse(ctrl.isSwitchingDevice)
        assertEquals("1", ctrl.selectedDevice?.id)
        assertEquals(fmtFront, ctrl.formats)
        assertEquals(1.0f, ctrl.zoom, 1e-4f)
        assertNull(ctrl.lastError)

        ctrl.dispose()
    }
}
