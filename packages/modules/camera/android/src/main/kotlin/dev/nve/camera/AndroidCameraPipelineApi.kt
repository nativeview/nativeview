package dev.nve.camera

import android.content.Context
import androidx.camera.core.Preview
import androidx.camera.view.PreviewView
import androidx.lifecycle.LifecycleOwner
import dev.nve.hybrid.CameraDeviceInfo
import dev.nve.hybrid.CameraFormatInfo
import dev.nve.hybrid.CameraSessionConfig
import dev.nve.hybrid.CameraTorchMode
import dev.nve.hybrid.CameraWhiteBalanceMode
import dev.nve.hybrid.CapturedPhoto
import dev.nve.hybrid.PhotoCaptureOptions
import dev.nve.hybrid.RecordedVideo
import dev.nve.hybrid.RecordingOptions
import dev.nve.hybrid.SnapshotOptions
import java.util.concurrent.Executor

/**
 * Hardware capture pipeline abstraction owned by one active camera session.
 *
 * Production uses [CameraXSessionPipeline] (CameraX 1.5.3 + Camera2Interop). Unit tests can inject
 * a lightweight fake factory to test every L4 control, ramp, disk-full guard, and lifecycle path.
 */
interface CameraSessionPipeline {
    fun bind(
        sessionId: Int,
        config: CameraSessionConfig,
        device: CameraDeviceInfo,
        format: CameraFormatInfo?,
        lifecycleOwner: LifecycleOwner?,
        surfaceProvider: Preview.SurfaceProvider?,
        frameCallback: CameraFrameCallback?,
        onDone: (Int) -> Unit,
    )

    fun setSurfaceProvider(provider: Preview.SurfaceProvider?)
    fun setPreviewView(view: PreviewView?) {}
    fun setFrameCallback(callback: CameraFrameCallback?) {}
    fun setActive(active: Boolean)
    fun setZoom(zoom: Float)
    fun setTorch(mode: CameraTorchMode)
    fun focusPoint(x: Float, y: Float)
    fun setExposureBias(ev: Float)
    fun setManualExposure(iso: Float, durationNs: Long)
    fun setWhiteBalance(mode: CameraWhiteBalanceMode, temperatureK: Float, tint: Float)
    fun set3aLock(lockAf: Boolean, lockAe: Boolean, lockAwb: Boolean)
    fun takePhoto(opts: PhotoCaptureOptions, onDone: (Int, CapturedPhoto?) -> Unit)
    fun takeSnapshot(opts: SnapshotOptions, onDone: (Int, CapturedPhoto?) -> Unit)
    fun startRecording(
        opts: RecordingOptions,
        onProgress: (durationMs: Long, bytesWritten: Long) -> Unit,
        onAutoStoppedDiskFull: (RecordedVideo?) -> Unit,
        onRecordingFinalized: () -> Unit,
        onStarted: (Int) -> Unit,
    )

    fun pauseRecording()
    fun resumeRecording()
    fun stopRecording(onDone: (Int, RecordedVideo?) -> Unit)
    fun release()
}

fun interface CameraSessionPipelineFactory {
    fun create(
        context: Context,
        diskSpaceProvider: CameraDiskSpaceProvider,
        mainExecutor: Executor,
    ): CameraSessionPipeline
}
