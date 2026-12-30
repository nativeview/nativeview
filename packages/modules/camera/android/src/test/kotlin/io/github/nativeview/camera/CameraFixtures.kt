package io.github.nativeview.camera

import android.content.Context
import android.content.pm.PackageManager
import androidx.camera.core.Preview
import androidx.camera.view.PreviewView
import androidx.lifecycle.LifecycleOwner
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraCapabilities
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraFormatInfo
import io.github.nativeview.hybrid.CameraLensKind
import io.github.nativeview.hybrid.CameraPixelFormatKind
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraStabilizationMode
import io.github.nativeview.hybrid.CameraTorchMode
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.CapturedPhoto
import io.github.nativeview.hybrid.PhotoCaptureFormat
import io.github.nativeview.hybrid.PhotoCaptureOptions
import io.github.nativeview.hybrid.RecordedVideo
import io.github.nativeview.hybrid.RecordingOptions
import io.github.nativeview.hybrid.SnapshotOptions
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.Executor
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.atomic.AtomicLong
import org.robolectric.RuntimeEnvironment

internal object CameraFixtures {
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
            else -> throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "unknown device")
        }
    }

    class FakePipeline : CameraSessionPipeline {
        val zoomHistory = CopyOnWriteArrayList<Float>()
        var onZoom: (Float) -> Unit = {}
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
        override fun setZoom(zoom: Float) {
            zoomHistory.add(zoom)
            onZoom(zoom)
        }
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

    fun createHost(
        freeBytes: AtomicLong = AtomicLong(512L * 1024L * 1024L),
        granted: Boolean = true,
        pipelinesOut: MutableList<FakePipeline> = ArrayList(),
        rampScheduler: ScheduledExecutorService? = null,
    ): AndroidCameraHost {
        val ctx: Context = RuntimeEnvironment.getApplication()
        val inlineExec = Executor { it.run() }
        return AndroidCameraHost(
            context = ctx,
            discovery = FakeDiscovery(),
            pipelineFactory = { _, _, _ -> FakePipeline().also { pipelinesOut.add(it) } },
            diskSpaceProvider = { freeBytes.get() },
            mainExecutor = inlineExec,
            rampScheduler = rampScheduler,
            permissionChecker = { if (granted) PackageManager.PERMISSION_GRANTED else PackageManager.PERMISSION_DENIED },
            rampTickMs = 5L,
        )
    }
}
