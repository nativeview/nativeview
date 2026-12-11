package io.github.nativeview.camera

import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.camera.core.Camera
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.UseCase
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.*
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.lang.reflect.Proxy
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class AndroidCameraHostEdgeCasesTest {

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

    private open class FakePipeline : CameraSessionPipeline {
        var activeState: Boolean = true
        override val isActive: Boolean get() = activeState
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
        override fun setActive(active: Boolean) { activeState = active }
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

    private fun createHost(pipeline: CameraSessionPipeline): AndroidCameraHost = AndroidCameraHost(
        context = RuntimeEnvironment.getApplication(),
        discovery = discovery,
        pipelineFactory = { _, _, _ -> pipeline },
        diskSpaceProvider = { 512L * 1024L * 1024L },
        mainExecutor = Executor { it.run() },
        permissionChecker = { PackageManager.PERMISSION_GRANTED },
    )

    @Test
    fun cameraXBindSwallowsOemApplyBoundControlsThrowAndPreservesCommittedBind() {
        val owner = object : LifecycleOwner {
            private val reg = LifecycleRegistry(this).apply { currentState = Lifecycle.State.RESUMED }
            override val lifecycle: Lifecycle get() = reg
        }
        var controlAttempts = 0
        val throwingCam = Proxy.newProxyInstance(
            Camera::class.java.classLoader,
            arrayOf(Camera::class.java),
        ) { _, method, _ ->
            if (method.name == "getCameraControl") {
                controlAttempts++
                throw RuntimeException("OEM cameraControl boom")
            }
            null
        } as Camera

        var failAfterUnbind = false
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
                if (prevUseCases.isNotEmpty()) onBeforeUnbind()
                if (failAfterUnbind) {
                    failAfterUnbind = false
                    throw IllegalStateException("rebind boom")
                }
                val p = Preview.Builder().build()
                return CameraXBoundState(throwingCam, p, null, null, null, listOf(p))
            }

            override fun unbindUseCases(provider: ProcessCameraProvider?, useCases: List<UseCase>) {}
        }

        val pipeline = CameraXSessionPipeline(
            context = RuntimeEnvironment.getApplication(),
            diskSpaceProvider = { 512L * 1024L * 1024L },
            mainExecutor = Executor { it.run() },
            bindBackend = fakeBackend,
        )
        var status = -1
        pipeline.bind(1, CameraSessionConfig(deviceId = "0", active = true), backDevice, null, owner, null, null) { status = it }
        assertEquals(WireCodec.ModStatus.OK.code, status)
        assertEquals(1, controlAttempts)
        assertEquals("0", pipeline.boundDeviceForTest?.id)
        assertEquals("0", pipeline.lastBindSpecDeviceIdForTest)
        assertTrue(pipeline.isActive)
        assertEquals(1, pipeline.boundUseCaseCountForTest)

        // Rollback control-application throw must not mask IO_ERROR or corrupt restored bind.
        failAfterUnbind = true
        pipeline.bind(1, CameraSessionConfig(deviceId = "1", active = true), frontDevice, null, owner, null, null) { status = it }
        assertEquals(WireCodec.ModStatus.IO_ERROR.code, status)
        assertEquals(2, controlAttempts)
        assertEquals("0", pipeline.boundDeviceForTest?.id)
        assertTrue(pipeline.isActive)
        assertEquals(1, pipeline.boundUseCaseCountForTest)
        pipeline.release()
    }

    @Test
    fun openSessionClosedMidBindDeliversCancelledAndNoActiveEvent() {
        var deferredDone: ((Int) -> Unit)? = null
        val pipeline = object : FakePipeline() {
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
                deferredDone = onDone
            }
        }
        val stateEvents = CopyOnWriteArrayList<CameraSessionState>()
        createHost(pipeline).use { host ->
            host.events.observer = object : CameraEventObserver {
                override fun onSessionStateChanged(targetToken: Long, sessionId: Int, state: CameraSessionState) {
                    stateEvents.add(state)
                }
            }
            var openStatus = Int.MIN_VALUE
            var openSid: Int? = -1
            host.openSession(42L, 1L, CameraSessionConfig(deviceId = "0", active = true)) { st, sid ->
                openStatus = st
                openSid = sid
            }
            host.closeSession(42L, 1)
            assertEquals(listOf(CameraSessionState.Closed), stateEvents.toList())

            deferredDone!!.invoke(WireCodec.ModStatus.OK.code)
            assertEquals(WireCodec.ModStatus.CANCELLED.code, openStatus)
            assertNull(openSid)
            assertEquals(listOf(CameraSessionState.Closed), stateEvents.toList())
            assertEquals(0, host.sessionCount())
        }
    }

    @Test
    fun configureSessionDoubleFailureReconcilesHostStateToReadyAndEmitsReady() {
        var simulateDoubleFailure = false
        val pipeline = object : FakePipeline() {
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
                if (simulateDoubleFailure) {
                    activeState = false
                    onDone(WireCodec.ModStatus.IO_ERROR.code)
                } else {
                    activeState = config.active
                    onDone(WireCodec.ModStatus.OK.code)
                }
            }
        }
        val stateEvents = CopyOnWriteArrayList<CameraSessionState>()
        createHost(pipeline).use { host ->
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
            assertEquals(listOf(CameraSessionState.Active), stateEvents.toList())

            simulateDoubleFailure = true
            var reconfStatus = 0
            host.configureSession(42L, 2L, sid, CameraSessionConfig(deviceId = "1", active = true)) { st ->
                reconfStatus = st
            }
            assertEquals(WireCodec.ModStatus.IO_ERROR.code, reconfStatus)
            assertEquals("0", host.deviceOf(sid)?.id)
            assertEquals(listOf(CameraSessionState.Active, CameraSessionState.Ready), stateEvents.toList())

            // Reconciled Ready state must reject takeSnapshot honestly instead of claiming Active.
            var snapStatus = 0
            host.takeSnapshot(42L, 3L, sid, SnapshotOptions(quality = 80)) { st, _ -> snapStatus = st }
            assertEquals(WireCodec.ModStatus.NOT_FOUND.code, snapStatus)
        }
    }

    @Test
    fun failedConfigureDoesNotEmitUncommittedBarcodeScannerOrClobberFrameCallback() {
        var capturedFrameCb: CameraFrameCallback? = null
        var nextStatus = WireCodec.ModStatus.OK.code
        val pipeline = object : FakePipeline() {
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
                capturedFrameCb = frameCallback
                onDone(nextStatus)
            }
        }
        val barcodeEvents = CopyOnWriteArrayList<BarcodeDetected>()
        var decoderCalls = 0
        var userFramesA = 0
        var userFramesB = 0
        AndroidCameraHost(
            context = RuntimeEnvironment.getApplication(),
            discovery = discovery,
            pipelineFactory = { _, _, _ -> pipeline },
            diskSpaceProvider = { 512L * 1024L * 1024L },
            mainExecutor = Executor { it.run() },
            permissionChecker = { PackageManager.PERMISSION_GRANTED },
            barcodeDecoder = CameraBarcodeDecoder { sid, _, _, _, _ ->
                decoderCalls += 1
                listOf(BarcodeDetected(sid, BarcodeFormat.Qr, "uncommitted", 0.1f, 0.1f, 0.2f, 0.2f))
            },
        ).use { host ->
            host.events.observer = object : CameraEventObserver {
                override fun onBarcodeDetected(targetToken: Long, barcode: BarcodeDetected) {
                    barcodeEvents.add(barcode)
                }
            }
            var sid = -1
            host.openSession(42L, 1L, CameraSessionConfig(deviceId = "0", active = true)) { st, id ->
                assertEquals(WireCodec.ModStatus.OK.code, st)
                sid = id!!
            }
            host.setFrameCallback(sid) { _, _ -> userFramesA += 1 }
            nextStatus = WireCodec.ModStatus.IO_ERROR.code
            host.configureSession(
                42L,
                2L,
                sid,
                CameraSessionConfig(
                    deviceId = "0",
                    active = true,
                    barcodeScan = BarcodeScanConfig(enabled = true, formats = listOf(BarcodeFormat.Qr), throttleMs = 1),
                ),
            ) {}
            host.setFrameCallback(sid) { _, _ -> userFramesB += 1 }
            val plane = Proxy.newProxyInstance(
                ImageProxy.PlaneProxy::class.java.classLoader,
                arrayOf(ImageProxy.PlaneProxy::class.java),
            ) { _, method, _ ->
                when (method.name) {
                    "getRowStride" -> 4
                    "getPixelStride" -> 1
                    "getBuffer" -> java.nio.ByteBuffer.allocate(16)
                    else -> null
                }
            } as ImageProxy.PlaneProxy
            val proxy = Proxy.newProxyInstance(
                ImageProxy::class.java.classLoader,
                arrayOf(ImageProxy::class.java),
            ) { _, method, _ ->
                when (method.name) {
                    "getPlanes" -> arrayOf(plane)
                    "getWidth", "getHeight" -> 4
                    else -> null
                }
            } as ImageProxy
            capturedFrameCb?.onFrame(sid, proxy)
            assertEquals(0, decoderCalls)
            assertEquals(0, barcodeEvents.size)
            assertEquals(0, userFramesA)
            assertEquals(1, userFramesB)
        }
    }
}
