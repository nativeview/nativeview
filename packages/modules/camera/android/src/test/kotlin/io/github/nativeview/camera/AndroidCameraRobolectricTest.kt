package io.github.nativeview.camera

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.camera.core.Preview
import androidx.exifinterface.media.ExifInterface
import androidx.lifecycle.LifecycleOwner
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraCapabilities
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraDimensions
import io.github.nativeview.hybrid.CameraErrorCode
import io.github.nativeview.hybrid.CameraFlashMode
import io.github.nativeview.hybrid.CameraFormatInfo
import io.github.nativeview.hybrid.CameraInterruptionReason
import io.github.nativeview.hybrid.CameraLensKind
import io.github.nativeview.hybrid.CameraPermissionState
import io.github.nativeview.hybrid.CameraPixelFormatKind
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraSessionState
import io.github.nativeview.hybrid.CameraStabilizationMode
import io.github.nativeview.hybrid.CameraThermalState
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.CapturedPhoto
import io.github.nativeview.hybrid.NvCameraPolicy
import io.github.nativeview.hybrid.PhotoCaptureFormat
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
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import android.graphics.Bitmap
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.Rect
import android.media.Image
import androidx.camera.core.ImageInfo
import androidx.camera.core.ImageProxy
import androidx.camera.core.impl.TagBundle
import androidx.camera.core.impl.utils.ExifData
import androidx.camera.view.PreviewView
import java.nio.ByteBuffer
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Robolectric 4.14.1 integration tests for [AndroidCameraHost] covering:
 * - Swappable `CameraActivityDelegate` permissions & superseding cancellation
 * - Full L4 controls (`setZoom`, exponential `rampZoom`/`cancelZoomRamp`, `setTorch`, `focusPoint`,
 *   `setExposureBias`, `setManualExposure`, `setWhiteBalance`, `set3aLock`)
 * - `StatFs` / [CameraDiskSpaceProvider] preflight & active-recording low-disk auto-stop (`DiskFull = 1001`)
 * - `ExifInterface` extraction and orientation-preserving EXIF stripping
 * - `surface_scoped = true` cleanup via `onSurfaceTeardown`
 * - `NvCameraPreviewView` binding and unbinding
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class AndroidCameraRobolectricTest {

    private class FakeDiscovery : CameraDiscoveryBackend {
        val backDevice = CameraDeviceInfo(
            id = "0",
            name = "Back Wide (0)",
            position = CameraPosition.Back,
            lensKind = CameraLensKind.DualWide,
            hasFlash = true,
            hasTorch = true,
            isMultiCam = true,
            minZoom = 0.5f,
            maxZoom = 10.0f,
            neutralZoom = 1.0f,
            minExposureBias = -4.0f,
            maxExposureBias = 4.0f,
            sensorOrientationDeg = 90,
            minIso = 50.0f,
            maxIso = 3200.0f,
            minExposureDurationNs = 100_000L,
            maxExposureDurationNs = 1_000_000_000L,
            supportsManual3a = true,
            supportsWbGains = true,
            supportsRaw = true,
            virtualSwitchOverZoomFactors = listOf(2.0f, 5.0f),
        )
        val frontDevice = CameraDeviceInfo(
            id = "1",
            name = "Front Wide (1)",
            position = CameraPosition.Front,
            lensKind = CameraLensKind.Wide,
            hasFlash = false,
            hasTorch = false,
            isMultiCam = false,
            minZoom = 1.0f,
            maxZoom = 3.0f,
            neutralZoom = 1.0f,
            minExposureBias = -2.0f,
            maxExposureBias = 2.0f,
            sensorOrientationDeg = 270,
            minIso = 50.0f,
            maxIso = 1600.0f,
            minExposureDurationNs = 100_000L,
            maxExposureDurationNs = 500_000_000L,
            supportsManual3a = false,
            supportsWbGains = false,
            supportsRaw = false,
            virtualSwitchOverZoomFactors = emptyList(),
        )
        override fun capabilities() = CameraCapabilities(
            hasCamera = true,
            supportsPhoto = true,
            supportsVideoRecording = true,
            supportsTorch = true,
            supportsMultiCam = true,
            supportsHdr = true,
            supportsRaw = true,
            maxConcurrentSessions = 2,
        )
        override fun listDevices() = listOf(backDevice, frontDevice)
        override fun listFormats(deviceId: String) = when (deviceId) {
            "0" -> listOf(
                CameraFormatInfo(
                    formatId = 1,
                    photoWidth = 4032,
                    photoHeight = 3024,
                    videoWidth = 3840,
                    videoHeight = 2160,
                    minFps = 24f,
                    maxFps = 60f,
                    supportsVideoHdr = true,
                    supportsPhotoHdr = true,
                    supportsLowLightBoost = true,
                    pixelFormat = CameraPixelFormatKind.P010,
                    supportedStabilization = listOf(CameraStabilizationMode.Off, CameraStabilizationMode.Standard),
                ),
            )
            "1" -> listOf(
                CameraFormatInfo(
                    formatId = 2,
                    photoWidth = 1920,
                    photoHeight = 1080,
                    videoWidth = 1920,
                    videoHeight = 1080,
                    minFps = 15f,
                    maxFps = 30f,
                    supportsVideoHdr = false,
                    supportsPhotoHdr = false,
                    supportsLowLightBoost = false,
                    pixelFormat = CameraPixelFormatKind.Yuv420_888,
                    supportedStabilization = listOf(CameraStabilizationMode.Off),
                ),
            )
            else -> throw WireCodec.DirectException(WireCodec.ModStatus.NOT_FOUND.code, "unknown device")
        }
    }

    private class FakePipeline : CameraSessionPipeline {
        val zoomHistory = CopyOnWriteArrayList<Float>()
        var lastTorch: CameraTorchMode = CameraTorchMode.Off
        var lastFocus: Pair<Float, Float>? = null
        var lastEv: Float = 0f
        var lastManualExp: Pair<Float, Long>? = null
        var lastWb: Triple<CameraWhiteBalanceMode, Float, Float>? = null
        var last3aLock: Triple<Boolean, Boolean, Boolean>? = null
        var released = false
        var paused = false
        var surfaceProviderCount = 0
        var lastPreviewView: PreviewView? = null
        var frameCallbackUpdates = 0
        private var onProgressCb: ((Long, Long) -> Unit)? = null
        private var onAutoStopCb: ((RecordedVideo?) -> Unit)? = null
        private var onFinalizedCb: (() -> Unit)? = null
        private var recordingPath: String = ""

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
            if (surfaceProvider != null) surfaceProviderCount++
            onDone(WireCodec.ModStatus.OK.code)
        }

        override fun setSurfaceProvider(provider: Preview.SurfaceProvider?) {
            if (provider != null) surfaceProviderCount++ else surfaceProviderCount--
        }

        override fun setPreviewView(view: PreviewView?) {
            lastPreviewView = view
        }

        override fun setFrameCallback(callback: CameraFrameCallback?) {
            frameCallbackUpdates++
        }

        override fun setActive(active: Boolean) {}
        override fun setZoom(zoom: Float) { zoomHistory.add(zoom) }
        override fun setTorch(mode: CameraTorchMode) { lastTorch = mode }
        override fun focusPoint(x: Float, y: Float) { lastFocus = x to y }
        override fun setExposureBias(ev: Float) { lastEv = ev }
        override fun setManualExposure(iso: Float, durationNs: Long) { lastManualExp = iso to durationNs }
        override fun setWhiteBalance(mode: CameraWhiteBalanceMode, temperatureK: Float, tint: Float) {
            lastWb = Triple(mode, temperatureK, tint)
        }
        override fun set3aLock(lockAf: Boolean, lockAe: Boolean, lockAwb: Boolean) {
            last3aLock = Triple(lockAf, lockAe, lockAwb)
        }
        override fun takePhoto(opts: PhotoCaptureOptions, onDone: (Int, CapturedPhoto?) -> Unit) {
            if (opts.format != PhotoCaptureFormat.Jpeg) {
                onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
                return
            }
            onDone(
                WireCodec.ModStatus.OK.code,
                CapturedPhoto(
                    filePath = opts.outputPath ?: "/tmp/fake.jpg",
                    width = 1920,
                    height = 1080,
                    orientationDeg = 90,
                    isMirrored = false,
                    timestampNs = 1234L,
                    rawFilePath = null,
                    iso = if (opts.preserveExif) 400f else 0f,
                    exposureDurationNs = if (opts.preserveExif) 10_000_000L else 0L,
                    apertureFNumber = if (opts.preserveExif) 1.8f else 0f,
                    focalLengthMm = if (opts.preserveExif) 26f else 0f,
                ),
            )
        }

        override fun takeSnapshot(opts: SnapshotOptions, onDone: (Int, CapturedPhoto?) -> Unit) {
            if (opts.format != PhotoCaptureFormat.Jpeg) {
                onDone(WireCodec.ModStatus.UNSUPPORTED.code, null)
                return
            }
            onDone(
                WireCodec.ModStatus.OK.code,
                CapturedPhoto(
                    filePath = opts.outputPath ?: "/tmp/fake_snapshot.jpg",
                    width = 1920,
                    height = 1080,
                    orientationDeg = 0,
                    isMirrored = false,
                    timestampNs = 1235L,
                    rawFilePath = null,
                    iso = 0f,
                    exposureDurationNs = 0L,
                    apertureFNumber = 0f,
                    focalLengthMm = 0f,
                ),
            )
        }

        override fun startRecording(
            opts: RecordingOptions,
            onProgress: (durationMs: Long, bytesWritten: Long) -> Unit,
            onAutoStoppedDiskFull: (RecordedVideo?) -> Unit,
            onRecordingFinalized: () -> Unit,
            onStarted: (Int) -> Unit,
        ) {
            recordingPath = opts.outputPath
            onProgressCb = onProgress
            onAutoStopCb = onAutoStoppedDiskFull
            onFinalizedCb = onRecordingFinalized
            onStarted(WireCodec.ModStatus.OK.code)
        }

        fun simulateAutonomousFinalize() {
            onFinalizedCb?.invoke()
        }

        fun simulateRuntimeDiskFull() {
            onProgressCb?.invoke(500L, 4096L)
            onAutoStopCb?.invoke(
                RecordedVideo(
                    filePath = recordingPath,
                    durationMs = 500L,
                    bytesWritten = 4096L,
                    width = 1920,
                    height = 1080,
                    hasAudio = false,
                ),
            )
        }

        override fun pauseRecording() { paused = true }
        override fun resumeRecording() { paused = false }
        override fun stopRecording(onDone: (Int, RecordedVideo?) -> Unit) {
            onDone(
                WireCodec.ModStatus.OK.code,
                RecordedVideo(
                    filePath = recordingPath,
                    durationMs = 1000L,
                    bytesWritten = 65_536L,
                    width = 1920,
                    height = 1080,
                    hasAudio = false,
                ),
            )
        }

        override fun release() { released = true }
    }

    private fun createHost(
        freeBytes: AtomicLong = AtomicLong(512L * 1024L * 1024L),
        granted: Boolean = true,
        pipelinesOut: MutableList<FakePipeline> = ArrayList(),
    ): AndroidCameraHost {
        val ctx: Context = RuntimeEnvironment.getApplication()
        val inlineExec = Executor { it.run() }
        return AndroidCameraHost(
            context = ctx,
            discovery = FakeDiscovery(),
            pipelineFactory = { _, _, _ -> FakePipeline().also { pipelinesOut.add(it) } },
            diskSpaceProvider = { freeBytes.get() },
            mainExecutor = inlineExec,
            rampScheduler = Executors.newSingleThreadScheduledExecutor(),
            permissionChecker = { if (granted) PackageManager.PERMISSION_GRANTED else PackageManager.PERMISSION_DENIED },
            rampTickMs = 5L,
        )
    }

    @Test
    fun allL4ControlsClampingAndUnsupportedPaths() {
        val pipes = ArrayList<FakePipeline>()
        createHost(pipelinesOut = pipes).use { host ->
            var sid = -1
            host.openSession(101L, 1L, CameraSessionConfig(deviceId = "0", zoom = 1.0f, active = true)) { st, id ->
                assertEquals(WireCodec.ModStatus.OK.code, st)
                sid = id!!
            }
            assertTrue(sid > 0)
            val pipe = pipes.single()

            // Zoom clamping + manual exposure + white balance + 3A lock + torch + focus + EV
            host.setZoom(101L, sid, 99.0f)
            assertEquals(10.0f, pipe.zoomHistory.last(), 1e-4f)
            host.setTorch(101L, sid, CameraTorchMode.On)
            assertEquals(CameraTorchMode.On, pipe.lastTorch)
            host.focusPoint(101L, sid, 0.25f, 0.75f)
            assertEquals(0.25f to 0.75f, pipe.lastFocus)
            host.setExposureBias(101L, sid, 12.0f)
            assertEquals(4.0f, pipe.lastEv, 1e-4f)

            host.setManualExposure(101L, sid, 99999f, 5_000_000_000L)
            assertEquals(3200f to 1_000_000_000L, pipe.lastManualExp)

            host.setWhiteBalance(101L, sid, CameraWhiteBalanceMode.Manual, 15000f, 300f)
            assertEquals(
                Triple(CameraWhiteBalanceMode.Manual, NvCameraPolicy.CAMERA_MAX_WB_TEMPERATURE_K.toFloat(), NvCameraPolicy.CAMERA_MAX_WB_TINT_ABS.toFloat()),
                pipe.lastWb,
            )
            host.set3aLock(101L, sid, lockAf = true, lockAe = true, lockAwb = false)
            assertEquals(Triple(true, true, false), pipe.last3aLock)

            // Front device lacks manual 3A / WB / torch -> honest UNSUPPORTED
            var frontSid = -1
            host.openSession(101L, 2L, CameraSessionConfig(deviceId = "1", active = true)) { st, id ->
                assertEquals(WireCodec.ModStatus.OK.code, st)
                frontSid = id!!
            }
            val ex3a = runCatching { host.setManualExposure(101L, frontSid, 200f, 1_000_000L) }.exceptionOrNull()
            assertTrue(ex3a is WireCodec.DirectException && ex3a.statusCode() == WireCodec.ModStatus.UNSUPPORTED.code)
            val exWb = runCatching { host.setWhiteBalance(101L, frontSid, CameraWhiteBalanceMode.Manual, 5000f, 0f) }.exceptionOrNull()
            assertTrue(exWb is WireCodec.DirectException && exWb.statusCode() == WireCodec.ModStatus.UNSUPPORTED.code)
            val exTorch = runCatching { host.setTorch(101L, frontSid, CameraTorchMode.On) }.exceptionOrNull()
            assertTrue(exTorch is WireCodec.DirectException && exTorch.statusCode() == WireCodec.ModStatus.UNSUPPORTED.code)

            // quality = 101 rejected with INVALID_ARG; zero maxPhotoDimensions in configureSession rejected too.
            var badPhotoSt = 0
            host.takePhoto(101L, 10L, frontSid, PhotoCaptureOptions(quality = 101)) { st, _ -> badPhotoSt = st }
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, badPhotoSt)

            var badReconfSt = 0
            host.configureSession(
                101L,
                11L,
                frontSid,
                CameraSessionConfig(deviceId = "1", maxPhotoDimensions = CameraDimensions(0, 1080)),
            ) { st -> badReconfSt = st }
            assertEquals(WireCodec.ModStatus.INVALID_ARG.code, badReconfSt)

            // Discovery filters sub-VGA thumbnails and caps still tiers <= 12 preserving min/max.
            val discovery = Camera2DiscoveryBackend(RuntimeEnvironment.getApplication())
            val rawSizes = listOf(
                android.util.Size(176, 144),
                android.util.Size(320, 240),
                android.util.Size(640, 480),
                android.util.Size(800, 600),
                android.util.Size(1024, 768),
                android.util.Size(1280, 720),
                android.util.Size(1280, 960),
                android.util.Size(1600, 1200),
                android.util.Size(1920, 1080),
                android.util.Size(2048, 1536),
                android.util.Size(2560, 1440),
                android.util.Size(3024, 2268),
                android.util.Size(3264, 2448),
                android.util.Size(3840, 2160),
                android.util.Size(4032, 3024),
            )
            val tiers = discovery.buildDiscretePhotoDimensions(rawSizes, android.util.Size(4032, 3024))
            assertTrue(tiers.size <= 12)
            assertTrue(tiers.all { it.width.toLong() * it.height.toLong() >= 640L * 480L })
            assertEquals(CameraDimensions(640, 480), tiers.first())
            assertEquals(CameraDimensions(4032, 3024), tiers.last())
        }
    }

    @Test
    fun exponentialZoomRampAndCancel() {
        val pipes = ArrayList<FakePipeline>()
        createHost(pipelinesOut = pipes).use { host ->
            var sid = -1
            host.openSession(1L, 1L, CameraSessionConfig(deviceId = "0", zoom = 1.0f, active = true)) { _, id ->
                sid = id!!
            }
            host.rampZoom(1L, sid, 4.0f, 40.0f)
            val deadline = System.currentTimeMillis() + 1000L
            while ((host.currentZoomOf(sid) ?: 0f) < 3.99f && System.currentTimeMillis() < deadline) {
                Thread.sleep(5)
            }
            assertEquals(4.0f, host.currentZoomOf(sid)!!, 0.05f)
            assertTrue("expected multiple monotonic ramp steps", pipes.single().zoomHistory.size >= 2)
            for (i in 1 until pipes.single().zoomHistory.size) {
                assertTrue(pipes.single().zoomHistory[i] >= pipes.single().zoomHistory[i - 1])
            }

            // Ramp back slowly and cancel mid-flight
            host.rampZoom(1L, sid, 1.0f, 0.5f)
            Thread.sleep(20)
            host.cancelZoomRamp(1L, sid)
            val pausedZoom = host.currentZoomOf(sid)!!
            Thread.sleep(30)
            assertEquals(pausedZoom, host.currentZoomOf(sid)!!, 0.05f)
        }
    }

    @Test
    fun diskFullPreflightAndRuntimeAutoStopEmitErrorCode1001() {
        val freeBytes = AtomicLong(NvCameraPolicy.CAMERA_MIN_START_DISK_BYTES - 1L)
        val pipes = ArrayList<FakePipeline>()
        val errors = CopyOnWriteArrayList<Pair<Int, Int>>()
        createHost(freeBytes = freeBytes, pipelinesOut = pipes).use { host ->
            host.events.observer = object : CameraEventObserver {
                override fun onError(targetToken: Long, sessionId: Int, code: Int, message: String) {
                    errors.add(sessionId to code)
                }
            }
            var sid = -1
            host.openSession(9L, 1L, CameraSessionConfig(deviceId = "0", enableVideo = true, active = true)) { _, id ->
                sid = id!!
            }
            var startStatus = 0
            host.startRecording(9L, 2L, sid, RecordingOptions(outputPath = "/tmp/rec_fail.mp4")) { st ->
                startStatus = st
            }
            assertEquals(WireCodec.ModStatus.IO_ERROR.code, startStatus)
            assertEquals(1, errors.size)
            assertEquals(CameraErrorCode.DiskFull.rawValue, errors[0].second)

            // Now give plenty of free space -> start succeeds, pause/resume work, then simulate runtime low-disk auto-stop
            freeBytes.set(NvCameraPolicy.CAMERA_MIN_START_DISK_BYTES * 4)
            host.startRecording(9L, 3L, sid, RecordingOptions(outputPath = "/tmp/rec_ok.mp4")) { st ->
                startStatus = st
            }
            assertEquals(WireCodec.ModStatus.OK.code, startStatus)
            host.pauseRecording(9L, sid)
            assertTrue(pipes.single().paused)
            host.resumeRecording(9L, sid)
            assertFalse(pipes.single().paused)

            pipes.single().simulateRuntimeDiskFull()
            assertEquals(2, errors.size)
            assertEquals(1001, errors[1].second)
        }
    }

    @Test
    fun exifExtractionAndOrientationPreservingStrip() {
        val ctx = RuntimeEnvironment.getApplication()
        val jpg = File(ctx.cacheDir, "exif_strip_test.jpg")
        val bmp = Bitmap.createBitmap(16, 12, Bitmap.Config.ARGB_8888)
        ByteArrayOutputStream().use { bos ->
            bmp.compress(Bitmap.CompressFormat.JPEG, 90, bos)
            jpg.writeBytes(bos.toByteArray())
        }
        bmp.recycle()

        val exif = ExifInterface(jpg.absolutePath)
        exif.setAttribute(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_ROTATE_90.toString())
        exif.setAttribute(ExifInterface.TAG_MAKE, "TestMake")
        exif.setAttribute(ExifInterface.TAG_MODEL, "TestModel")
        exif.setAttribute(ExifInterface.TAG_PHOTOGRAPHIC_SENSITIVITY, "800")
        exif.setAttribute(ExifInterface.TAG_EXPOSURE_TIME, "0.01")
        exif.setAttribute(ExifInterface.TAG_F_NUMBER, "1.8")
        exif.setAttribute(ExifInterface.TAG_FOCAL_LENGTH, "26/1")
        exif.saveAttributes()

        val meta = CameraPolicySupport.extractPhotoExif(jpg)
        assertEquals(90, meta.orientationDeg)
        assertFalse(meta.isMirrored)
        assertEquals(800f, meta.iso, 0.1f)
        assertEquals(10_000_000L, meta.exposureDurationNs)
        assertEquals(1.8f, meta.apertureFNumber, 0.05f)
        assertEquals(26f, meta.focalLengthMm, 0.05f)

        assertTrue(CameraPolicySupport.stripExifPreservingOrientation(jpg))
        val stripped = ExifInterface(jpg.absolutePath)
        assertEquals(
            ExifInterface.ORIENTATION_ROTATE_90,
            stripped.getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_UNDEFINED),
        )
        assertNull(stripped.getAttribute(ExifInterface.TAG_MAKE))
        assertNull(stripped.getAttribute(ExifInterface.TAG_MODEL))
        assertNull(stripped.getAttribute(ExifInterface.TAG_PHOTOGRAPHIC_SENSITIVITY))
        jpg.delete()
    }

    @Test
    fun surfaceScopedTeardownClosesOnlyOwnedSessionsAndSwappableDelegateCancels() {
        val pipes = ArrayList<FakePipeline>()
        val closedEvents = CopyOnWriteArrayList<Pair<Long, Int>>()
        createHost(granted = false, pipelinesOut = pipes).use { host ->
            // Swappable delegate test: requestPermission with delegate1, swap to delegate2 -> cancels first request
            var firstStatus = 0
            val delegate1 = object : CameraActivityDelegate {
                override val lifecycleOwner: LifecycleOwner? = null
                override fun requestPermissions(permissions: Array<String>, onResult: (Map<String, Boolean>) -> Unit) {
                    // Hold pending until swapped.
                }
            }
            val delegate2 = object : CameraActivityDelegate {
                override val lifecycleOwner: LifecycleOwner? = null
                override fun requestPermissions(permissions: Array<String>, onResult: (Map<String, Boolean>) -> Unit) {
                    onResult(mapOf(Manifest.permission.CAMERA to true))
                }
            }
            host.attachActivityDelegate(delegate1)
            host.requestPermission(1L, 10L, false) { st, _ -> firstStatus = st }
            host.attachActivityDelegate(delegate2)
            assertEquals(WireCodec.ModStatus.CANCELLED.code, firstStatus)

            var secondState: CameraPermissionState? = null
            host.requestPermission(1L, 11L, false) { st, perm ->
                assertEquals(WireCodec.ModStatus.OK.code, st)
                secondState = perm
            }
            assertEquals(CameraPermissionState.Granted, secondState)
        }

        // Surface-scoped teardown isolates surface 42 from surface 99
        pipes.clear()
        createHost(granted = true, pipelinesOut = pipes).use { host ->
            host.events.observer = object : CameraEventObserver {
                override fun onSessionStateChanged(targetToken: Long, sessionId: Int, state: CameraSessionState) {
                    if (state == CameraSessionState.Closed) closedEvents.add(targetToken to sessionId)
                }
            }
            var s1 = -1
            var s2 = -1
            host.openSession(42L, 1L, CameraSessionConfig(deviceId = "0", active = true)) { _, id -> s1 = id!! }
            host.openSession(99L, 2L, CameraSessionConfig(deviceId = "1", active = true)) { _, id -> s2 = id!! }
            assertEquals(2, host.sessionCount())

            // Bind and unbind preview view
            val preview = NvCameraPreviewView(RuntimeEnvironment.getApplication())
            preview.bind(host, CameraPreviewSpec(sessionId = s1))
            assertEquals(1, pipes[0].surfaceProviderCount)
            preview.unbind()
            assertEquals(0, pipes[0].surfaceProviderCount)

            // Thermal + interruption events
            var lastThermal: CameraThermalState? = null
            var lastInterruption: CameraInterruptionReason? = null
            host.events.observer = object : CameraEventObserver {
                override fun onSessionStateChanged(targetToken: Long, sessionId: Int, state: CameraSessionState) {
                    if (state == CameraSessionState.Closed) closedEvents.add(targetToken to sessionId)
                }
                override fun onThermalStateChanged(state: CameraThermalState) { lastThermal = state }
                override fun onInterrupted(targetToken: Long, sessionId: Int, reason: CameraInterruptionReason) {
                    lastInterruption = reason
                }
            }
            host.notifyThermalState(CameraThermalState.Serious)
            host.notifyInterruption(s1, CameraInterruptionReason.InUseByAnotherClient)
            assertEquals(CameraThermalState.Serious, lastThermal)
            assertEquals(CameraInterruptionReason.InUseByAnotherClient, lastInterruption)

            host.onSurfaceTeardown(42L)
            assertTrue(pipes[0].released)
            assertFalse(pipes[1].released)
            assertEquals(1, host.sessionCount())
            assertEquals(listOf(42L to s1), closedEvents.toList())
            assertNotNull(host.currentZoomOf(s2))
            assertNull(host.currentZoomOf(s1))
        }
    }

    @Test
    fun crossSurfaceIsolationStatFsBareFileEventSinkRampToctouAndSchedulerOwnership() {
        // 1. StatFsDiskSpaceProvider handles bare & nested non-existent relative filenames AND existing dirs.
        assertNotNull(StatFsDiskSpaceProvider.resolveExistingDir(File("clip.mp4")))
        val nestedResolved = StatFsDiskSpaceProvider.resolveExistingDir(File("nonexistent_a/nonexistent_b/clip.mp4"))
        assertNotNull(nestedResolved)
        assertTrue(nestedResolved!!.exists() && nestedResolved.isDirectory)
        val dirBytes = StatFsDiskSpaceProvider.availableBytes(RuntimeEnvironment.getApplication().cacheDir)
        assertNotNull(dirBytes)
        assertTrue(dirBytes!! >= 0L)

        // 2. CameraEventDispatcher atomic snapshot holder.
        val disp = CameraEventDispatcher()
        assertNull(disp.currentSink())
        disp.attachSink(1234L, 5678L)
        assertEquals(CameraEventDispatcher.SinkSnapshot(1234L, 5678L), disp.currentSink())
        disp.detachSink()
        assertNull(disp.currentSink())

        // 3. Cross-surface ownership isolation + pending permission cancel on teardown + live setFrameCallback +
        //    autonomous recording finalize + setZoom vs rampZoom TOCTOU + caller-injected scheduler preservation.
        val customScheduler = Executors.newSingleThreadScheduledExecutor()
        val pipes = ArrayList<FakePipeline>()
        try {
            val ctx = RuntimeEnvironment.getApplication()
            val host = AndroidCameraHost(
                context = ctx,
                discovery = FakeDiscovery(),
                pipelineFactory = { _, _, _ -> FakePipeline().also { pipes.add(it) } },
                diskSpaceProvider = { NvCameraPolicy.CAMERA_MIN_START_DISK_BYTES * 8 },
                mainExecutor = Executor { it.run() },
                rampScheduler = customScheduler,
                permissionChecker = { PackageManager.PERMISSION_GRANTED },
                rampTickMs = 5L,
            )
            host.use { h ->
                var sid = -1
                h.openSession(42L, 1L, CameraSessionConfig(deviceId = "0", zoom = 1.0f, active = true)) { _, id ->
                    sid = id!!
                }
                // Foreign surface 99L MUST receive NOT_FOUND across controls and recording.
                val foreignZoom = runCatching { h.setZoom(99L, sid, 2.0f) }.exceptionOrNull()
                assertTrue(foreignZoom is WireCodec.DirectException && foreignZoom.statusCode() == WireCodec.ModStatus.NOT_FOUND.code)
                val foreignClose = runCatching { h.closeSession(99L, sid) }.exceptionOrNull()
                assertTrue(foreignClose is WireCodec.DirectException && foreignClose.statusCode() == WireCodec.ModStatus.NOT_FOUND.code)
                var foreignRecStatus = 0
                h.startRecording(99L, 2L, sid, RecordingOptions(outputPath = "/tmp/foreign.mp4")) { st ->
                    foreignRecStatus = st
                }
                assertEquals(WireCodec.ModStatus.NOT_FOUND.code, foreignRecStatus)

                // Live setFrameCallback forwards to active pipeline after openSession.
                h.setFrameCallback(sid, CameraFrameCallback { _, _ -> })
                assertEquals(1, pipes.single().frameCallbackUpdates)

                // Autonomous finalize clears recordingActive so next startRecording is not wedged.
                var recSt = -1
                h.startRecording(42L, 3L, sid, RecordingOptions(outputPath = "/tmp/auto_fin1.mp4")) { recSt = it }
                assertEquals(WireCodec.ModStatus.OK.code, recSt)
                pipes.single().simulateAutonomousFinalize()
                recSt = -1
                h.startRecording(42L, 4L, sid, RecordingOptions(outputPath = "/tmp/auto_fin2.mp4")) { recSt = it }
                assertEquals(WireCodec.ModStatus.OK.code, recSt)

                // setZoom cancels active ramp via generation token.
                h.rampZoom(42L, sid, 8.0f, 1.0f)
                h.setZoom(42L, sid, 2.5f)
                Thread.sleep(25)
                assertEquals(2.5f, h.currentZoomOf(sid)!!, 1e-4f)
            }
            // Caller-injected rampScheduler MUST NOT be shut down by host.close().
            assertFalse(customScheduler.isShutdown)
        } finally {
            customScheduler.shutdownNow()
        }
    }

    private fun makeFakeYuvProxy(
        w: Int,
        h: Int,
        yRowStride: Int,
        uvRowStride: Int,
        uvPixelStride: Int,
        rotationDeg: Int,
        tsNs: Long,
    ): Pair<ImageProxy, Array<ByteBuffer>> {
        val yBuf = ByteBuffer.allocate(yRowStride * h)
        for (r in 0 until h) {
            for (c in 0 until w) {
                yBuf.put(r * yRowStride + c, ((r * 17 + c * 7) and 0xFF).toByte())
            }
        }
        val ch = h / 2
        val cw = w / 2
        val uBuf = ByteBuffer.allocate(uvRowStride * ch + uvPixelStride)
        val vBuf = ByteBuffer.allocate(uvRowStride * ch + uvPixelStride)
        for (r in 0 until ch) {
            for (c in 0 until cw) {
                uBuf.put(r * uvRowStride + c * uvPixelStride, 110.toByte())
                vBuf.put(r * uvRowStride + c * uvPixelStride, 145.toByte())
            }
        }
        yBuf.position(0)
        uBuf.position(0)
        vBuf.position(0)

        fun plane(buf: ByteBuffer, row: Int, pix: Int): ImageProxy.PlaneProxy = object : ImageProxy.PlaneProxy {
            override fun getRowStride(): Int = row
            override fun getPixelStride(): Int = pix
            override fun getBuffer(): ByteBuffer = buf
        }

        val planes = arrayOf(
            plane(yBuf, yRowStride, 1),
            plane(uBuf, uvRowStride, uvPixelStride),
            plane(vBuf, uvRowStride, uvPixelStride),
        )
        val info = object : ImageInfo {
            override fun getTagBundle(): TagBundle = TagBundle.emptyBundle()
            override fun getTimestamp(): Long = tsNs
            override fun getRotationDegrees(): Int = rotationDeg
            override fun getSensorToBufferTransformMatrix(): Matrix = Matrix()
            override fun populateExifData(exifBuilder: ExifData.Builder) {}
        }
        val proxy = object : ImageProxy {
            override fun close() {}
            override fun getCropRect(): Rect = Rect(0, 0, w, h)
            override fun setCropRect(rect: Rect?) {}
            override fun getFormat(): Int = ImageFormat.YUV_420_888
            override fun getHeight(): Int = h
            override fun getWidth(): Int = w
            override fun getPlanes(): Array<ImageProxy.PlaneProxy> = planes
            override fun getImageInfo(): ImageInfo = info
            @androidx.camera.core.ExperimentalGetImage override fun getImage(): Image? = null
        }
        return proxy to arrayOf(yBuf, uBuf, vBuf)
    }

    @Test
    fun hostTakeSnapshotAndCameraXSnapshotHelperPathsExifStrideAndReleaseRace() {
        val ctx = RuntimeEnvironment.getApplication()
        val pipes = ArrayList<FakePipeline>()

        // 1. Host takeSnapshot: early-bound PreviewView forwarding, active OK, RAW UNSUPPORTED,
        //    foreign surface NOT_FOUND, paused session NOT_FOUND.
        createHost(granted = true, pipelinesOut = pipes).use { host ->
            val earlyView = PreviewView(ctx)
            host.setPreviewSurfaceProvider(1, earlyView.surfaceProvider, earlyView)
            var sid = -1
            host.openSession(42L, 1L, CameraSessionConfig(deviceId = "0", active = true)) { _, id -> sid = id!! }
            assertEquals(1, sid)
            assertTrue(pipes.single().lastPreviewView === earlyView)

            var snapSt = -1
            var snapPhoto: CapturedPhoto? = null
            host.takeSnapshot(42L, 10L, sid, SnapshotOptions(quality = 0, outputPath = "/tmp/a.jpg", format = PhotoCaptureFormat.Jpeg)) { st, p ->
                snapSt = st
                snapPhoto = p
            }
            assertEquals(WireCodec.ModStatus.OK.code, snapSt)
            assertNotNull(snapPhoto)
            assertEquals("/tmp/a.jpg", snapPhoto!!.filePath)
            assertEquals(0f, snapPhoto!!.iso, 0f)

            var rawSt = -1
            host.takeSnapshot(42L, 11L, sid, SnapshotOptions(quality = 85, outputPath = null, format = PhotoCaptureFormat.RawDng)) { st, _ ->
                rawSt = st
            }
            assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, rawSt)

            var foreignSt = -1
            host.takeSnapshot(99L, 12L, sid, SnapshotOptions(quality = 85, outputPath = null, format = PhotoCaptureFormat.Jpeg)) { st, _ ->
                foreignSt = st
            }
            assertEquals(WireCodec.ModStatus.NOT_FOUND.code, foreignSt)

            host.setActive(42L, sid, false)
            var pausedSt = -1
            host.takeSnapshot(42L, 13L, sid, SnapshotOptions(quality = 85, outputPath = null, format = PhotoCaptureFormat.Jpeg)) { st, _ ->
                pausedSt = st
            }
            assertEquals(WireCodec.ModStatus.NOT_FOUND.code, pausedSt)
        }

        // 2. CameraXSnapshotHelper: copyYuv420ToNv21 preserves plane buffer position(), writes valid
        //    JPEG with EXIF orientation, skips YUV copy when PreviewView bound, recycles bitmap,
        //    and handles shutdown ioExecutor release race cleanly with CANCELLED.
        val ioExec = Executors.newSingleThreadExecutor()
        val released = AtomicBoolean(false)
        val helper = CameraXSnapshotHelper(ctx, Executor { it.run() }, ioExec, released) { _, w, h, q, file ->
            val b = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
            try {
                file.outputStream().use { fos -> b.compress(Bitmap.CompressFormat.JPEG, q, fos) }
            } finally {
                b.recycle()
            }
        }
        val tmpDir = File(ctx.cacheDir, "snap-helper-test-${System.nanoTime()}").apply { mkdirs() }
        try {
            // Empty cache -> NOT_FOUND.
            val emptyLatch = CountDownLatch(1)
            var emptySt = -99
            helper.takeSnapshot(SnapshotOptions(quality = 85, outputPath = null, format = PhotoCaptureFormat.Jpeg), isFront = false) { st, _ ->
                emptySt = st
                emptyLatch.countDown()
            }
            assertTrue(emptyLatch.await(3, TimeUnit.SECONDS))
            assertEquals(WireCodec.ModStatus.NOT_FOUND.code, emptySt)

            // Padded YUV_420_888 stride (yRowStride = 12 for w = 8, uvPixelStride = 2) MUST NOT mutate position().
            val (proxy, bufs) = makeFakeYuvProxy(w = 8, h = 8, yRowStride = 12, uvRowStride = 10, uvPixelStride = 2, rotationDeg = 90, tsNs = 777L)
            val nv21 = ByteArray(8 * 8 + (8 * 8) / 2)
            CameraXSnapshotHelper.copyYuv420ToNv21(proxy, 8, 8, nv21)
            assertEquals(0, bufs[0].position())
            assertEquals(0, bufs[1].position())
            assertEquals(0, bufs[2].position())
            assertEquals(((1 * 17 + 2 * 7) and 0xFF).toByte(), nv21[1 * 8 + 2])
            assertEquals(145.toByte(), nv21[64])
            assertEquals(110.toByte(), nv21[65])

            // updateFromImageProxy + writeCachedYuvSnapshot writes EXIF orientation tag (rot=90, front=true -> TRANSPOSE=5).
            helper.updateFromImageProxy(proxy)
            val yuvOut = File(tmpDir, "nested/yuv_snap.jpg")
            val yuvLatch = CountDownLatch(1)
            var yuvSt = -99
            var yuvPhoto: CapturedPhoto? = null
            helper.takeSnapshot(SnapshotOptions(quality = 0, outputPath = yuvOut.absolutePath, format = PhotoCaptureFormat.Jpeg), isFront = true) { st, p ->
                yuvSt = st
                yuvPhoto = p
                yuvLatch.countDown()
            }
            assertTrue(yuvLatch.await(3, TimeUnit.SECONDS))
            assertEquals(WireCodec.ModStatus.OK.code, yuvSt)
            assertNotNull(yuvPhoto)
            assertEquals(90, yuvPhoto!!.orientationDeg)
            assertTrue(yuvPhoto!!.isMirrored)
            assertTrue(yuvOut.exists() && yuvOut.length() > 16L)
            val exif = ExifInterface(yuvOut.absolutePath)
            assertEquals(ExifInterface.ORIENTATION_TRANSPOSE, exif.getAttributeInt(ExifInterface.TAG_ORIENTATION, -1))

            // When PreviewView is bound, updateFromImageProxy skips per-frame NV21 copy.
            helper.clearCachedFrame()
            val pv = PreviewView(ctx)
            helper.setPreviewView(pv)
            helper.updateFromImageProxy(proxy)
            var skippedSt = -99
            val skipLatch = CountDownLatch(1)
            helper.writeCachedYuvSnapshot(File(tmpDir, "skip.jpg"), 85, false) { st, _ ->
                skippedSt = st
                skipLatch.countDown()
            }
            assertTrue(skipLatch.await(3, TimeUnit.SECONDS))
            assertEquals(WireCodec.ModStatus.NOT_FOUND.code, skippedSt)

            // writeBitmapSnapshot compresses JPEG and recycles bitmap.
            val bmp = Bitmap.createBitmap(16, 12, Bitmap.Config.ARGB_8888)
            val bmpOut = File(tmpDir, "bmp_snap.jpg")
            var bmpSt = -99
            var bmpPhoto: CapturedPhoto? = null
            helper.writeBitmapSnapshot(bmp, bmpOut, 85, false) { st, p ->
                bmpSt = st
                bmpPhoto = p
            }
            assertEquals(WireCodec.ModStatus.OK.code, bmpSt)
            assertTrue(bmp.isRecycled)
            assertTrue(bmpOut.exists() && bmpOut.length() > 16L)
            assertEquals(16, bmpPhoto!!.width)
            assertEquals(12, bmpPhoto!!.height)

            // Release race: shut down ioExecutor without setting released=true -> must invoke onDone(CANCELLED) without throwing.
            helper.setPreviewView(null)
            ioExec.shutdownNow()
            var raceSt = -99
            helper.takeSnapshot(SnapshotOptions(quality = 85, outputPath = null, format = PhotoCaptureFormat.Jpeg), isFront = false) { st, _ ->
                raceSt = st
            }
            assertEquals(WireCodec.ModStatus.CANCELLED.code, raceSt)
        } finally {
            ioExec.shutdownNow()
            tmpDir.deleteRecursively()
        }
    }
}
