package io.github.nativeview.camera

import android.content.pm.PackageManager
import android.os.Build
import androidx.camera.core.Preview
import androidx.lifecycle.LifecycleOwner
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraCapabilities
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraFormatInfo
import io.github.nativeview.hybrid.CameraLensKind
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraSessionState
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.CapturedPhoto
import io.github.nativeview.hybrid.PhotoCaptureOptions
import io.github.nativeview.hybrid.RecordedVideo
import io.github.nativeview.hybrid.RecordingOptions
import io.github.nativeview.hybrid.SnapshotOptions
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class AndroidCameraHostConfigureRollbackTest {

    private val backDevice = CameraDeviceInfo(
        id = "0",
        name = "Back Wide (0)",
        position = CameraPosition.Back,
        lensKind = CameraLensKind.Wide,
        hasTorch = true,
        minZoom = 1.0f,
        maxZoom = 8.0f,
        neutralZoom = 1.0f,
    )

    private val frontDevice = CameraDeviceInfo(
        id = "1",
        name = "Front Wide (1)",
        position = CameraPosition.Front,
        lensKind = CameraLensKind.Wide,
        hasTorch = false,
        minZoom = 1.0f,
        maxZoom = 3.0f,
        neutralZoom = 1.0f,
    )

    private val discovery = object : CameraDiscoveryBackend {
        override fun capabilities() = CameraCapabilities(
            hasCamera = true,
            supportsPhoto = true,
            supportsVideoRecording = true,
            supportsTorch = true,
            maxConcurrentSessions = 1,
        )
        override fun listDevices() = listOf(backDevice, frontDevice)
        override fun listFormats(deviceId: String) = listOf(
            CameraFormatInfo(formatId = if (deviceId == "0") 1 else 2, videoWidth = 1920, videoHeight = 1080),
        )
    }

    private open class ControllablePipeline : CameraSessionPipeline {
        var nextBindStatus: Int = WireCodec.ModStatus.OK.code
        var lastTorch: CameraTorchMode = CameraTorchMode.Off

        override fun bind(
            sessionId: Int,
            config: CameraSessionConfig,
            device: CameraDeviceInfo,
            format: CameraFormatInfo?,
            lifecycleOwner: LifecycleOwner?,
            surfaceProvider: Preview.SurfaceProvider?,
            frameCallback: CameraFrameCallback?,
            onDone: (Int) -> Unit,
        ) = onDone(nextBindStatus)

        override fun setSurfaceProvider(provider: Preview.SurfaceProvider?) {}
        override fun setFrameCallback(callback: CameraFrameCallback?) {}
        override fun setActive(active: Boolean) {}
        override fun setZoom(zoom: Float) {}
        override fun setTorch(mode: CameraTorchMode) { lastTorch = mode }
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

    private fun assertHostLockNotHeld(host: AndroidCameraHost) {
        val acquired = CountDownLatch(1)
        val t = Thread {
            host.sessionCount()
            acquired.countDown()
        }
        t.start()
        assertTrue("onDone must not run while holding AndroidCameraHost.lock", acquired.await(2, TimeUnit.SECONDS))
        t.join(2000)
    }

    @Test
    fun configureSessionFailurePreservesSessionStateAndSuccessCommits() {
        val pipeline = ControllablePipeline()
        val stateEvents = CopyOnWriteArrayList<CameraSessionState>()
        AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            discovery = discovery,
            pipelineFactory = { _, _, _ -> pipeline },
            diskSpaceProvider = { 512L * 1024L * 1024L },
            mainExecutor = Executor { it.run() },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        ).use { host ->
            host.events.observer = object : CameraEventObserver {
                override fun onSessionStateChanged(targetToken: Long, sessionId: Int, state: CameraSessionState) {
                    stateEvents.add(state)
                }
            }

            var sid = -1
            host.openSession(42L, 1L, CameraSessionConfig(deviceId = "0", zoom = 2.5f, active = true)) { st, id ->
                assertEquals(WireCodec.ModStatus.OK.code, st)
                sid = id!!
            }
            assertEquals("0", host.deviceOf(sid)?.id)
            assertEquals(2.5f, host.currentZoomOf(sid)!!, 1e-4f)
            assertEquals(listOf(CameraSessionState.Active), stateEvents.toList())

            // Bind failure in configureSession must NOT mutate device, zoom, state, or emit state event.
            pipeline.nextBindStatus = WireCodec.ModStatus.IO_ERROR.code
            var failStatus = 0
            host.configureSession(
                42L,
                2L,
                sid,
                CameraSessionConfig(deviceId = "1", zoom = 1.0f, active = false),
            ) { st -> failStatus = st }
            assertEquals(WireCodec.ModStatus.IO_ERROR.code, failStatus)
            assertEquals("0", host.deviceOf(sid)?.id)
            assertEquals(2.5f, host.currentZoomOf(sid)!!, 1e-4f)
            assertEquals(listOf(CameraSessionState.Active), stateEvents.toList())

            // Original back-camera torch capability and active state remain intact after failed reconfigure.
            host.setTorch(42L, sid, CameraTorchMode.On)
            assertEquals(CameraTorchMode.On, pipeline.lastTorch)
            var snapStatus = -1
            host.takeSnapshot(42L, 3L, sid, SnapshotOptions(quality = 80)) { st, _ -> snapStatus = st }
            assertEquals(WireCodec.ModStatus.OK.code, snapStatus)

            // Subsequent successful bind commits the new device, zoom, and Ready state cleanly.
            pipeline.nextBindStatus = WireCodec.ModStatus.OK.code
            var okStatus = -1
            host.configureSession(
                42L,
                4L,
                sid,
                CameraSessionConfig(deviceId = "1", zoom = 1.5f, active = false),
            ) { st -> okStatus = st }
            assertEquals(WireCodec.ModStatus.OK.code, okStatus)
            assertEquals("1", host.deviceOf(sid)?.id)
            assertEquals(1.5f, host.currentZoomOf(sid)!!, 1e-4f)
            assertEquals(listOf(CameraSessionState.Active, CameraSessionState.Ready), stateEvents.toList())
        }
    }

    @Test
    fun errorPathCallbacksRunOutsideHostLock() {
        val host = AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            discovery = discovery,
            pipelineFactory = { _, _, _ -> ControllablePipeline() },
            diskSpaceProvider = { 512L * 1024L * 1024L },
            mainExecutor = Executor { it.run() },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        )
        var sid = -1
        host.openSession(42L, 1L, CameraSessionConfig(deviceId = "0", active = true)) { st, id ->
            assertEquals(WireCodec.ModStatus.OK.code, st)
            sid = id!!
        }

        // 1. openSession maxConcurrentSessions exceeded -> INVALID_ARG outside lock.
        var maxSessStatus = 0
        host.openSession(42L, 2L, CameraSessionConfig(deviceId = "1", active = true)) { st, _ ->
            assertHostLockNotHeld(host)
            maxSessStatus = st
        }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, maxSessStatus)

        // 2. configureSession unknown session -> NOT_FOUND outside lock.
        var confNotFound = 0
        host.configureSession(42L, 3L, 999, CameraSessionConfig(deviceId = "1")) { st ->
            assertHostLockNotHeld(host)
            confNotFound = st
        }
        assertEquals(WireCodec.ModStatus.NOT_FOUND.code, confNotFound)

        // 3. startRecording unknown session -> NOT_FOUND outside lock.
        var startNotFound = 0
        host.startRecording(42L, 4L, 999, RecordingOptions(outputPath = "/tmp/a.mp4")) { st ->
            assertHostLockNotHeld(host)
            startNotFound = st
        }
        assertEquals(WireCodec.ModStatus.NOT_FOUND.code, startNotFound)

        // 4. stopRecording when idle -> INVALID_ARG outside lock; unknown session -> NOT_FOUND outside lock.
        var stopIdle = 0
        host.stopRecording(42L, 5L, sid) { st, _ ->
            assertHostLockNotHeld(host)
            stopIdle = st
        }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, stopIdle)

        var stopNotFound = 0
        host.stopRecording(42L, 6L, 999) { st, _ ->
            assertHostLockNotHeld(host)
            stopNotFound = st
        }
        assertEquals(WireCodec.ModStatus.NOT_FOUND.code, stopNotFound)

        // 5. While recording is active, duplicate startRecording & configureSession return INVALID_ARG outside lock.
        var startOk = -1
        host.startRecording(42L, 7L, sid, RecordingOptions(outputPath = "/tmp/b.mp4")) { startOk = it }
        assertEquals(WireCodec.ModStatus.OK.code, startOk)

        var dupStart = 0
        host.startRecording(42L, 8L, sid, RecordingOptions(outputPath = "/tmp/c.mp4")) { st ->
            assertHostLockNotHeld(host)
            dupStart = st
        }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, dupStart)

        var confWhileRec = 0
        host.configureSession(42L, 9L, sid, CameraSessionConfig(deviceId = "1")) { st ->
            assertHostLockNotHeld(host)
            confWhileRec = st
        }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, confWhileRec)

        // 6. openSession on closed host -> NULL_HANDLE outside lock.
        host.close()
        var closedOpen = 0
        host.openSession(42L, 10L, CameraSessionConfig(deviceId = "0")) { st, _ ->
            assertHostLockNotHeld(host)
            closedOpen = st
        }
        assertEquals(WireCodec.ModStatus.NULL_HANDLE.code, closedOpen)
    }
}
