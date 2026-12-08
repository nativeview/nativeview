package io.github.nativeview.camera

import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.core.UseCase
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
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
import org.junit.Assert.assertFalse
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
        var activeState: Boolean = true
        override val isActive: Boolean get() = activeState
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

    @Test
    fun configureSessionClosedMidBindDeliversCancelledAndNoStateEvent() {
        var deferBind = false
        var deferredDone: ((Int) -> Unit)? = null
        val pipeline = object : ControllablePipeline() {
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
                if (deferBind) {
                    deferredDone = onDone
                } else {
                    onDone(WireCodec.ModStatus.OK.code)
                }
            }
        }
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
            host.openSession(42L, 1L, CameraSessionConfig(deviceId = "0", active = true)) { st, id ->
                assertEquals(WireCodec.ModStatus.OK.code, st)
                sid = id!!
            }

            deferBind = true
            var configureStatus = Int.MIN_VALUE
            host.configureSession(42L, 2L, sid, CameraSessionConfig(deviceId = "1", active = true)) { st ->
                configureStatus = st
            }
            host.closeSession(42L, sid)
            assertEquals(listOf(CameraSessionState.Active, CameraSessionState.Closed), stateEvents.toList())

            // Mid-bind completion for an already-closed session must deliver CANCELLED (not OK).
            deferredDone!!.invoke(WireCodec.ModStatus.OK.code)
            assertEquals(WireCodec.ModStatus.CANCELLED.code, configureStatus)
            assertEquals(listOf(CameraSessionState.Active, CameraSessionState.Closed), stateEvents.toList())
        }
    }

    @Test
    fun openSessionSyncThrowCleansUpSessionAndReleasesPipeline() {
        var releases = 0
        var throwOnBind = false
        var throwOnPreview = false
        val pipeline = object : ControllablePipeline() {
            override fun setPreviewView(view: PreviewView?) {
                if (throwOnPreview) throw IllegalStateException("preview boom")
            }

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
                if (throwOnBind) throw IllegalStateException("bind boom")
                onDone(WireCodec.ModStatus.OK.code)
            }

            override fun release() {
                releases++
            }
        }
        AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            discovery = discovery,
            pipelineFactory = { _, _, _ -> pipeline },
            diskSpaceProvider = { 512L * 1024L * 1024L },
            mainExecutor = Executor { it.run() },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        ).use { host ->
            throwOnBind = true
            val ex1 = runCatching {
                host.openSession(42L, 1L, CameraSessionConfig(deviceId = "0", active = true)) { _, _ -> }
            }.exceptionOrNull()
            assertTrue(ex1 is IllegalStateException)
            assertEquals(0, host.sessionCount())
            assertEquals(1, releases)

            throwOnBind = false
            throwOnPreview = true
            val previewView = PreviewView(RuntimeEnvironment.getApplication())
            host.setPreviewSurfaceProvider(2, previewView.surfaceProvider, previewView)
            val ex2 = runCatching {
                host.openSession(42L, 2L, CameraSessionConfig(deviceId = "0", active = true)) { _, _ -> }
            }.exceptionOrNull()
            assertTrue(ex2 is IllegalStateException)
            assertEquals(0, host.sessionCount())
            assertEquals(2, releases)
        }
    }

    @Test
    fun cameraXSessionPipelineBindDefersCommitAndRollsBackOnFailure() {
        val owner = object : LifecycleOwner {
            private val reg = LifecycleRegistry(this).apply { currentState = Lifecycle.State.RESUMED }
            override val lifecycle: Lifecycle get() = reg
        }
        val fmt0 = CameraFormatInfo(formatId = 1, videoWidth = 3840, videoHeight = 2160)
        val fmt1 = CameraFormatInfo(formatId = 2, videoWidth = 1280, videoHeight = 720)

        var failProvider = false
        var failBeforeUnbind = false
        var failAfterUnbind = false
        var failRestore = false
        val bindHistory = ArrayList<String>()

        val fakeBackend = object : CameraXBindBackend {
            override fun requestProvider(
                appContext: Context,
                executor: Executor,
                onReady: (ProcessCameraProvider?) -> Unit,
                onError: (Throwable) -> Unit,
            ) {
                if (failProvider) onError(RuntimeException("provider unavailable")) else onReady(null)
            }

            override fun bindUseCases(
                provider: ProcessCameraProvider?,
                appContext: Context,
                mainExecutor: Executor,
                spec: CameraXBindSpec,
                surfaceProvider: Preview.SurfaceProvider?,
                frameCallback: CameraFrameCallback?,
                hasPreviewView: Boolean,
                jpegQuality: Int,
                bitrateBps: Int,
                prevUseCases: List<UseCase>,
                attachAnalyzer: (ImageAnalysis, Int, CameraFrameCallback?) -> Unit,
                onBeforeUnbind: () -> Unit,
            ): CameraXBoundState {
                bindHistory.add(spec.device.id)
                if (failBeforeUnbind) throw IllegalStateException("build use-case failed")
                if (prevUseCases.isNotEmpty()) onBeforeUnbind()
                if (failAfterUnbind) {
                    failAfterUnbind = false
                    throw IllegalStateException("rebind failed after unbind")
                }
                if (failRestore) {
                    throw IllegalStateException("restore failed")
                }
                val stubPreview = Preview.Builder().build()
                return CameraXBoundState(
                    camera = null,
                    preview = stubPreview,
                    imageCapture = null,
                    videoCapture = null,
                    imageAnalysis = null,
                    boundUseCases = listOf(stubPreview),
                )
            }

            override fun unbindUseCases(provider: ProcessCameraProvider?, useCases: List<UseCase>) {}
        }

        val pipeline = CameraXSessionPipeline(
            context = RuntimeEnvironment.getApplication(),
            diskSpaceProvider = { 512L * 1024L * 1024L },
            mainExecutor = Executor { it.run() },
            bindBackend = fakeBackend,
        )

        // 1. Initial active bind on device "0" (3840x2160) commits cleanly.
        var st = -1
        pipeline.bind(1, CameraSessionConfig(deviceId = "0", active = true), backDevice, fmt0, owner, null, null) { st = it }
        assertEquals(WireCodec.ModStatus.OK.code, st)
        assertEquals("0", pipeline.boundDeviceForTest?.id)
        assertEquals("0", pipeline.lastBindSpecDeviceIdForTest)
        assertTrue(pipeline.isSessionActiveForTest)
        assertEquals(3840 to 2160, pipeline.recordingDimsForTest)
        assertEquals(1, pipeline.boundUseCaseCountForTest)

        // 2. Provider failure on reconfigure to "1" (inactive) leaves prior state untouched.
        failProvider = true
        pipeline.bind(1, CameraSessionConfig(deviceId = "1", active = false), frontDevice, fmt1, owner, null, null) { st = it }
        assertEquals(WireCodec.ModStatus.IO_ERROR.code, st)
        assertEquals("0", pipeline.boundDeviceForTest?.id)
        assertEquals("0", pipeline.lastBindSpecDeviceIdForTest)
        assertTrue(pipeline.isSessionActiveForTest)
        assertEquals(3840 to 2160, pipeline.recordingDimsForTest)
        failProvider = false

        // 3. Failure before unbind leaves prior state untouched.
        failBeforeUnbind = true
        pipeline.bind(1, CameraSessionConfig(deviceId = "1", active = true), frontDevice, fmt1, owner, null, null) { st = it }
        assertEquals(WireCodec.ModStatus.IO_ERROR.code, st)
        assertEquals("0", pipeline.boundDeviceForTest?.id)
        assertTrue(pipeline.isSessionActiveForTest)
        assertEquals(3840 to 2160, pipeline.recordingDimsForTest)
        assertEquals(1, pipeline.boundUseCaseCountForTest)
        failBeforeUnbind = false

        // 4. Failure after unbind restores prior active device "0" cleanly.
        bindHistory.clear()
        failAfterUnbind = true
        pipeline.bind(1, CameraSessionConfig(deviceId = "1", active = true), frontDevice, fmt1, owner, null, null) { st = it }
        assertEquals(WireCodec.ModStatus.IO_ERROR.code, st)
        assertEquals(listOf("1", "0"), bindHistory)
        assertEquals("0", pipeline.boundDeviceForTest?.id)
        assertTrue(pipeline.isSessionActiveForTest)
        assertEquals(3840 to 2160, pipeline.recordingDimsForTest)
        assertEquals(1, pipeline.boundUseCaseCountForTest)

        // 5. Failure after unbind when restoration ALSO fails leaves pipeline state honest (inactive, 0 use cases).
        bindHistory.clear()
        failAfterUnbind = true
        failRestore = true
        pipeline.bind(1, CameraSessionConfig(deviceId = "1", active = true), frontDevice, fmt1, owner, null, null) { st = it }
        assertEquals(WireCodec.ModStatus.IO_ERROR.code, st)
        assertEquals(listOf("1", "0"), bindHistory)
        assertEquals("0", pipeline.boundDeviceForTest?.id)
        assertFalse(pipeline.isSessionActiveForTest)
        assertEquals(0, pipeline.boundUseCaseCountForTest)

        pipeline.release()
    }

    @Test
    fun cameraXBindOnDoneThrowPropagatesOnceAndPreservesLiveSession() {
        val owner = object : LifecycleOwner {
            private val reg = LifecycleRegistry(this).apply { currentState = Lifecycle.State.RESUMED }
            override val lifecycle: Lifecycle get() = reg
        }
        val fakeBackend = object : CameraXBindBackend {
            override fun requestProvider(
                appContext: Context,
                executor: Executor,
                onReady: (ProcessCameraProvider?) -> Unit,
                onError: (Throwable) -> Unit,
            ) = onReady(null)

            override fun bindUseCases(
                provider: ProcessCameraProvider?,
                appContext: Context,
                mainExecutor: Executor,
                spec: CameraXBindSpec,
                surfaceProvider: Preview.SurfaceProvider?,
                frameCallback: CameraFrameCallback?,
                hasPreviewView: Boolean,
                jpegQuality: Int,
                bitrateBps: Int,
                prevUseCases: List<UseCase>,
                attachAnalyzer: (ImageAnalysis, Int, CameraFrameCallback?) -> Unit,
                onBeforeUnbind: () -> Unit,
            ): CameraXBoundState {
                val p = Preview.Builder().build()
                return CameraXBoundState(null, p, null, null, null, listOf(p))
            }

            override fun unbindUseCases(provider: ProcessCameraProvider?, useCases: List<UseCase>) {}
        }
        val pipeline = CameraXSessionPipeline(
            context = RuntimeEnvironment.getApplication(),
            diskSpaceProvider = { 512L * 1024L * 1024L },
            mainExecutor = Executor { it.run() },
            bindBackend = fakeBackend,
        )
        val delegate = object : CameraActivityDelegate {
            override val lifecycleOwner: LifecycleOwner = owner
            override fun requestPermissions(permissions: Array<String>, onResult: (Map<String, Boolean>) -> Unit) {}
        }
        AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            activityDelegate = delegate,
            discovery = discovery,
            pipelineFactory = { _, _, _ -> pipeline },
            diskSpaceProvider = { 512L * 1024L * 1024L },
            mainExecutor = Executor { it.run() },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
        ).use { host ->
            var onDoneCalls = 0
            val ex = runCatching {
                host.openSession(42L, 1L, CameraSessionConfig(deviceId = "0", active = true)) { st, sid ->
                    onDoneCalls++
                    assertEquals(WireCodec.ModStatus.OK.code, st)
                    assertEquals(1, sid)
                    throw IllegalStateException("downstream onDone boom")
                }
            }.exceptionOrNull()
            assertTrue(ex is IllegalStateException)
            assertEquals(1, onDoneCalls)
            assertEquals(1, host.sessionCount())
            assertTrue(pipeline.isActive)
        }
    }
}
