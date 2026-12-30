package io.github.nativeview.camera

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import androidx.camera.video.FileOutputOptions
import androidx.camera.video.Recorder
import androidx.camera.video.Recording
import androidx.camera.video.VideoCapture
import androidx.camera.video.VideoRecordEvent
import androidx.core.content.ContextCompat
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.RecordedVideo
import io.github.nativeview.hybrid.RecordingOptions
import java.io.File
import java.util.concurrent.Executor
import java.util.concurrent.atomic.AtomicBoolean

/** Owns a CameraX recording from preparation through finalization or release. */
internal class CameraXRecording(
    private val appContext: Context,
    private val diskSpaceProvider: CameraDiskSpaceProvider,
    private val ioExecutor: Executor,
    private val stateLock: Any,
    private val released: AtomicBoolean,
) {
    @Volatile private var activeRecording: Recording? = null
    private var pendingStopCallback: ((Int, RecordedVideo?) -> Unit)? = null
    var width = 1920
    var height = 1080
    val isRecording get() = activeRecording != null

    @SuppressLint("MissingPermission")
    fun start(
        vc: VideoCapture<Recorder>,
        opts: RecordingOptions,
        onProgress: (Long, Long) -> Unit,
        onAutoStoppedDiskFull: (RecordedVideo?) -> Unit,
        onRecordingFinalized: () -> Unit,
        notifyStarted: (Int) -> Unit,
    ) {
        try {
            val outFile = File(opts.outputPath)
            outFile.parentFile?.mkdirs()
            val fileOptionsBuilder = FileOutputOptions.Builder(outFile)
            if (opts.maxFileSizeBytes > 0L) fileOptionsBuilder.setFileSizeLimit(opts.maxFileSizeBytes)
            if (opts.maxDurationMs > 0L) fileOptionsBuilder.setDurationLimitMillis(opts.maxDurationMs)
            var pending = vc.output.prepareRecording(appContext, fileOptionsBuilder.build())
            val hasAudioPerm = ContextCompat.checkSelfPermission(appContext, Manifest.permission.RECORD_AUDIO) ==
                PackageManager.PERMISSION_GRANTED
            if (opts.enableAudio && hasAudioPerm) pending = pending.withAudioEnabled()
            val diskFullTriggered = AtomicBoolean(false)
            val finalized = AtomicBoolean(false)
            val rec = pending.start(ioExecutor) { event ->
                when (event) {
                    is VideoRecordEvent.Start -> notifyStarted(WireCodec.ModStatus.OK.code)
                    is VideoRecordEvent.Status -> {
                        onProgress(
                            event.recordingStats.recordedDurationNanos / 1_000_000L,
                            event.recordingStats.numBytesRecorded,
                        )
                        val free = diskSpaceProvider.availableBytes(outFile.parentFile ?: File("."))
                        if (free != null && free < CameraPolicySupport.minStopDiskBytes &&
                            diskFullTriggered.compareAndSet(false, true)
                        ) {
                            activeRecording?.stop()
                        }
                    }
                    is VideoRecordEvent.Finalize -> {
                        val stopCb: ((Int, RecordedVideo?) -> Unit)?
                        val video: RecordedVideo
                        synchronized(stateLock) {
                            finalized.set(true)
                            activeRecording = null
                            stopCb = pendingStopCallback
                            pendingStopCallback = null
                            val stats = event.recordingStats
                            video = RecordedVideo(
                                filePath = outFile.absolutePath,
                                durationMs = stats.recordedDurationNanos / 1_000_000L,
                                bytesWritten = stats.numBytesRecorded,
                                width = width,
                                height = height,
                                hasAudio = opts.enableAudio && hasAudioPerm,
                            )
                        }
                        val fatal = event.hasError() &&
                            event.error != VideoRecordEvent.Finalize.ERROR_FILE_SIZE_LIMIT_REACHED &&
                            event.error != VideoRecordEvent.Finalize.ERROR_DURATION_LIMIT_REACHED
                        notifyStarted(if (fatal) WireCodec.ModStatus.IO_ERROR.code else WireCodec.ModStatus.OK.code)
                        when {
                            diskFullTriggered.get() -> {
                                onAutoStoppedDiskFull(video)
                                stopCb?.invoke(WireCodec.ModStatus.OK.code, video)
                            }
                            stopCb != null -> stopCb.invoke(
                                if (fatal) WireCodec.ModStatus.IO_ERROR.code else WireCodec.ModStatus.OK.code,
                                if (fatal) null else video,
                            )
                            else -> onRecordingFinalized()
                        }
                    }
                }
            }
            synchronized(stateLock) {
                if (!finalized.get() && !released.get()) activeRecording = rec else runCatching { rec.stop() }
            }
        } catch (_: Throwable) {
            notifyStarted(WireCodec.ModStatus.IO_ERROR.code)
        }
    }

    fun pause() { activeRecording?.pause() }
    fun resume() { activeRecording?.resume() }

    fun stop(onDone: (Int, RecordedVideo?) -> Unit) {
        val rec = synchronized(stateLock) {
            val cur = activeRecording ?: return onDone(WireCodec.ModStatus.INVALID_ARG.code, null)
            pendingStopCallback = onDone
            cur
        }
        rec.stop()
    }

    fun release() {
        val rec: Recording?
        val stopCb: ((Int, RecordedVideo?) -> Unit)?
        synchronized(stateLock) {
            rec = activeRecording
            activeRecording = null
            stopCb = pendingStopCallback
            pendingStopCallback = null
        }
        runCatching { rec?.stop() }
        stopCb?.invoke(WireCodec.ModStatus.IO_ERROR.code, null)
    }
}
