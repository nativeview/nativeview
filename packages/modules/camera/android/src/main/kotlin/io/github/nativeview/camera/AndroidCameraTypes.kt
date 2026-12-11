package io.github.nativeview.camera

import android.graphics.BitmapFactory
import android.hardware.camera2.params.RggbChannelVector
import android.os.StatFs
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.ImageProxy
import androidx.exifinterface.media.ExifInterface
import androidx.lifecycle.LifecycleOwner
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.BarcodeDetected
import io.github.nativeview.hybrid.CameraConstraint
import io.github.nativeview.hybrid.CameraConstraintKind
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraDimensions
import io.github.nativeview.hybrid.CameraFormatInfo
import io.github.nativeview.hybrid.CameraHostBridge
import io.github.nativeview.hybrid.CameraInterruptionReason
import io.github.nativeview.hybrid.CameraLensKind
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraSessionState
import io.github.nativeview.hybrid.CameraStabilizationMode
import io.github.nativeview.hybrid.CameraThermalState
import io.github.nativeview.hybrid.CameraWhiteBalanceMode
import io.github.nativeview.hybrid.NvCameraPolicy
import java.io.File
import kotlin.math.abs
import kotlin.math.ln
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow

/**
 * Swappable Activity / Lifecycle / Permission delegate for [AndroidCameraHost].
 *
 * Mirrors `DocumentPickerDelegate` (`AndroidFilesystemHost`) so a process-wide camera host never
 * permanently captures a single `ComponentActivity` across Android configuration changes.
 */
interface CameraActivityDelegate {
    val lifecycleOwner: LifecycleOwner?
    fun requestPermissions(permissions: Array<String>, onResult: (Map<String, Boolean>) -> Unit)
    fun clearCallbacks() {}
}

/**
 * Default [CameraActivityDelegate] bound during `ComponentActivity.onCreate` (before `STARTED`).
 */
class ActivityCameraDelegate(private val activity: ComponentActivity) : CameraActivityDelegate {
    @Volatile
    private var pendingCallback: ((Map<String, Boolean>) -> Unit)? = null

    private val launcher: ActivityResultLauncher<Array<String>> =
        activity.registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { results ->
            val cb = pendingCallback
            pendingCallback = null
            cb?.invoke(results)
        }

    override val lifecycleOwner: LifecycleOwner get() = activity

    override fun requestPermissions(permissions: Array<String>, onResult: (Map<String, Boolean>) -> Unit) {
        pendingCallback = onResult
        launcher.launch(permissions)
    }

    override fun clearCallbacks() {
        pendingCallback = null
    }
}

/**
 * Injectable free-disk-space provider (default [StatFsDiskSpaceProvider]).
 *
 * Returns `null` when the filesystem query fails (distinct from `0L` free bytes).
 */
fun interface CameraDiskSpaceProvider {
    fun availableBytes(directory: File): Long?
}

object StatFsDiskSpaceProvider : CameraDiskSpaceProvider {
    override fun availableBytes(directory: File): Long? {
        val target = resolveExistingDir(directory) ?: return null
        return try {
            StatFs(target.absolutePath).availableBytes
        } catch (_: Throwable) {
            null
        }
    }

    internal fun resolveExistingDir(dir: File): File? {
        val abs = dir.absoluteFile
        var cur: File? = if (abs.isDirectory) abs else abs.parentFile
        while (cur != null && !cur.exists()) {
            cur = cur.parentFile
        }
        return cur
    }
}

/** Backpressure-bounded live frame callback (`ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST`). */
fun interface CameraFrameCallback {
    fun onFrame(sessionId: Int, image: ImageProxy)
}

/** Kotlin-side event observer mirrored alongside Direct-FFI `CameraHostBridge.emit*`. */
interface CameraEventObserver {
    fun onDeviceListChanged() {}
    fun onSessionStateChanged(targetToken: Long, sessionId: Int, state: CameraSessionState) {}
    fun onInterrupted(targetToken: Long, sessionId: Int, reason: CameraInterruptionReason) {}
    fun onThermalStateChanged(state: CameraThermalState) {}
    fun onRecordingProgress(targetToken: Long, sessionId: Int, durationMs: Long, bytesWritten: Long) {}
    fun onError(targetToken: Long, sessionId: Int, code: Int, message: String) {}
    fun onBarcodeDetected(targetToken: Long, barcode: BarcodeDetected) {}
}

/** Fan-out event dispatcher targeting both Direct-FFI (`CameraHostBridge`) and Kotlin observers. */
class CameraEventDispatcher {
    data class SinkSnapshot(val fnPtr: Long, val ctxPtr: Long)

    @Volatile
    private var sink: SinkSnapshot? = null

    @Volatile
    var observer: CameraEventObserver? = null

    fun currentSink(): SinkSnapshot? = sink

    fun attachSink(fnPtr: Long, ctxPtr: Long = 0L) {
        sink = if (fnPtr != 0L) SinkSnapshot(fnPtr, ctxPtr) else null
    }

    fun detachSink() {
        sink = null
    }

    fun emitDeviceListChanged() {
        observer?.onDeviceListChanged()
        val s = sink ?: return
        CameraHostBridge.emitDeviceListChanged(s.fnPtr, s.ctxPtr, 0L)
    }

    fun emitSessionStateChanged(targetToken: Long, sessionId: Int, state: CameraSessionState) {
        observer?.onSessionStateChanged(targetToken, sessionId, state)
        val s = sink ?: return
        CameraHostBridge.emitSessionStateChanged(s.fnPtr, s.ctxPtr, targetToken, sessionId, state)
    }

    fun emitInterrupted(targetToken: Long, sessionId: Int, reason: CameraInterruptionReason) {
        observer?.onInterrupted(targetToken, sessionId, reason)
        val s = sink ?: return
        CameraHostBridge.emitInterrupted(s.fnPtr, s.ctxPtr, targetToken, sessionId, reason)
    }

    fun emitThermalStateChanged(state: CameraThermalState) {
        observer?.onThermalStateChanged(state)
        val s = sink ?: return
        CameraHostBridge.emitThermalStateChanged(s.fnPtr, s.ctxPtr, 0L, state)
    }

    fun emitRecordingProgress(targetToken: Long, sessionId: Int, durationMs: Long, bytesWritten: Long) {
        observer?.onRecordingProgress(targetToken, sessionId, durationMs, bytesWritten)
        val s = sink ?: return
        CameraHostBridge.emitRecordingProgress(s.fnPtr, s.ctxPtr, targetToken, sessionId, durationMs, bytesWritten)
    }

    fun emitError(targetToken: Long, sessionId: Int, code: Int, message: String) {
        observer?.onError(targetToken, sessionId, code, message)
        val s = sink ?: return
        CameraHostBridge.emitError(s.fnPtr, s.ctxPtr, targetToken, sessionId, code, message)
    }

    fun emitBarcodeDetected(targetToken: Long, barcode: BarcodeDetected) {
        observer?.onBarcodeDetected(targetToken, barcode)
        val s = sink ?: return
        CameraHostBridge.emitBarcodeDetected(s.fnPtr, s.ctxPtr, targetToken, barcode)
    }
}

data class PhotoExifMetadata(
    val width: Int = 0,
    val height: Int = 0,
    val orientationDeg: Int = 0,
    val isMirrored: Boolean = false,
    val iso: Float = 0f,
    val exposureDurationNs: Long = 0L,
    val apertureFNumber: Float = 0f,
    val focalLengthMm: Float = 0f,
)

data class ClampedManualExposure(val iso: Float, val durationNs: Long)
data class ClampedWhiteBalance(val mode: CameraWhiteBalanceMode, val temperatureK: Float, val tint: Float)
data class ClampedZoomRamp(val zoom: Float, val rate: Float)

/**
 * Pure Kotlin mirror of single-source `CAMERA_POLICY` (`NvCameraPolicy`), validation/clamping,
 * exponential zoom-ramp stepping, white-balance Kelvin/tint -> RGGB gains, format negotiation, and
 * orientation-preserving `ExifInterface` extraction/stripping.
 */
object CameraPolicySupport {
    const val DEFAULT_JPEG_QUALITY: Int = 92
    val minStartDiskBytes: Long get() = NvCameraPolicy.CAMERA_MIN_START_DISK_BYTES
    val minStopDiskBytes: Long get() = NvCameraPolicy.CAMERA_MIN_STOP_DISK_BYTES
    val minZoomRampRate: Float get() = NvCameraPolicy.CAMERA_MIN_ZOOM_RAMP_RATE_TENTHS / 10.0f
    val maxZoomRampRate: Float get() = NvCameraPolicy.CAMERA_MAX_ZOOM_RAMP_RATE_TENTHS / 10.0f
    val minWbTemperatureK: Float get() = NvCameraPolicy.CAMERA_MIN_WB_TEMPERATURE_K.toFloat()
    val maxWbTemperatureK: Float get() = NvCameraPolicy.CAMERA_MAX_WB_TEMPERATURE_K.toFloat()
    val maxWbTintAbs: Float get() = NvCameraPolicy.CAMERA_MAX_WB_TINT_ABS.toFloat()
    val defaultSnapshotQuality: Int get() = NvCameraPolicy.CAMERA_DEFAULT_SNAPSHOT_QUALITY

    fun normalizeSnapshotQuality(quality: Int): Int =
        if (quality <= 0) defaultSnapshotQuality else quality.coerceAtMost(100)

    private val exifStripTags = arrayOf(
        ExifInterface.TAG_GPS_LATITUDE,
        ExifInterface.TAG_GPS_LATITUDE_REF,
        ExifInterface.TAG_GPS_LONGITUDE,
        ExifInterface.TAG_GPS_LONGITUDE_REF,
        ExifInterface.TAG_GPS_ALTITUDE,
        ExifInterface.TAG_GPS_ALTITUDE_REF,
        ExifInterface.TAG_GPS_TIMESTAMP,
        ExifInterface.TAG_GPS_DATESTAMP,
        ExifInterface.TAG_GPS_PROCESSING_METHOD,
        ExifInterface.TAG_GPS_SPEED,
        ExifInterface.TAG_GPS_SPEED_REF,
        ExifInterface.TAG_GPS_TRACK,
        ExifInterface.TAG_GPS_TRACK_REF,
        ExifInterface.TAG_GPS_IMG_DIRECTION,
        ExifInterface.TAG_GPS_IMG_DIRECTION_REF,
        ExifInterface.TAG_GPS_DEST_BEARING,
        ExifInterface.TAG_GPS_DEST_BEARING_REF,
        ExifInterface.TAG_GPS_DEST_DISTANCE,
        ExifInterface.TAG_GPS_DEST_DISTANCE_REF,
        ExifInterface.TAG_GPS_AREA_INFORMATION,
        ExifInterface.TAG_GPS_MAP_DATUM,
        ExifInterface.TAG_OFFSET_TIME,
        ExifInterface.TAG_OFFSET_TIME_ORIGINAL,
        ExifInterface.TAG_OFFSET_TIME_DIGITIZED,
        ExifInterface.TAG_MAKER_NOTE,
        ExifInterface.TAG_XMP,
        ExifInterface.TAG_MAKE,
        ExifInterface.TAG_MODEL,
        ExifInterface.TAG_SOFTWARE,
        ExifInterface.TAG_DATETIME,
        ExifInterface.TAG_DATETIME_ORIGINAL,
        ExifInterface.TAG_DATETIME_DIGITIZED,
        ExifInterface.TAG_SUBSEC_TIME,
        ExifInterface.TAG_SUBSEC_TIME_ORIGINAL,
        ExifInterface.TAG_SUBSEC_TIME_DIGITIZED,
        ExifInterface.TAG_USER_COMMENT,
        ExifInterface.TAG_IMAGE_DESCRIPTION,
        ExifInterface.TAG_ARTIST,
        ExifInterface.TAG_COPYRIGHT,
        ExifInterface.TAG_PHOTOGRAPHIC_SENSITIVITY,
        ExifInterface.TAG_EXPOSURE_TIME,
        ExifInterface.TAG_F_NUMBER,
        ExifInterface.TAG_FOCAL_LENGTH,
        ExifInterface.TAG_LENS_MAKE,
        ExifInterface.TAG_LENS_MODEL,
        ExifInterface.TAG_CAMERA_OWNER_NAME,
        ExifInterface.TAG_BODY_SERIAL_NUMBER,
    )

    fun clampZoom(requested: Float, device: CameraDeviceInfo): Float {
        val minZ = if (device.minZoom.isFinite() && device.minZoom > 0f) device.minZoom else 1f
        val maxZ = if (device.maxZoom.isFinite() && device.maxZoom >= minZ) device.maxZoom else minZ
        val neutral = if (device.neutralZoom.isFinite() && device.neutralZoom > 0f) {
            device.neutralZoom.coerceIn(minZ, maxZ)
        } else {
            1f.coerceIn(minZ, maxZ)
        }
        return if (!requested.isFinite() || requested <= 0f) neutral else requested.coerceIn(minZ, maxZ)
    }

    fun clampExposureBias(requested: Float, device: CameraDeviceInfo): Float {
        val minEv = if (device.minExposureBias.isFinite()) device.minExposureBias else 0f
        val maxEv = if (device.maxExposureBias.isFinite() && device.maxExposureBias >= minEv) {
            device.maxExposureBias
        } else {
            minEv
        }
        return if (!requested.isFinite()) 0f.coerceIn(minEv, maxEv) else requested.coerceIn(minEv, maxEv)
    }

    fun validateAndClampManualExposure(
        iso: Float,
        durationNs: Long,
        device: CameraDeviceInfo,
    ): ClampedManualExposure {
        if (!iso.isFinite() || iso <= 0f || durationNs <= 0L) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "manual exposure iso and duration_ns must be finite and > 0",
            )
        }
        if (!device.supportsManual3a) {
            throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "manual 3A unsupported")
        }
        val minIso = if (device.minIso.isFinite() && device.minIso > 0f) device.minIso else 1f
        val maxIso = if (device.maxIso.isFinite() && device.maxIso >= minIso) device.maxIso else minIso
        val minDur = max(1L, device.minExposureDurationNs)
        val maxDur = max(minDur, device.maxExposureDurationNs)
        return ClampedManualExposure(
            iso = iso.coerceIn(minIso, maxIso),
            durationNs = durationNs.coerceIn(minDur, maxDur),
        )
    }

    fun validateAndClampWhiteBalance(
        mode: CameraWhiteBalanceMode,
        temperatureK: Float,
        tint: Float,
        device: CameraDeviceInfo,
    ): ClampedWhiteBalance {
        if (!temperatureK.isFinite() || !tint.isFinite()) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "white balance temperature_k and tint must be finite",
            )
        }
        if (mode == CameraWhiteBalanceMode.Manual) {
            if (temperatureK <= 0f) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "manual white balance temperature_k must be > 0",
                )
            }
            if (!device.supportsWbGains) {
                throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "manual WB gains unsupported")
            }
        }
        return ClampedWhiteBalance(
            mode = mode,
            temperatureK = temperatureK.coerceIn(minWbTemperatureK, maxWbTemperatureK),
            tint = tint.coerceIn(-maxWbTintAbs, maxWbTintAbs),
        )
    }

    fun validateAndClampZoomRamp(zoom: Float, rate: Float, device: CameraDeviceInfo): ClampedZoomRamp {
        if (!zoom.isFinite() || zoom <= 0f || !rate.isFinite() || rate <= 0f) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "zoom ramp target and rate must be finite and > 0",
            )
        }
        return ClampedZoomRamp(
            zoom = clampZoom(zoom, device),
            rate = rate.coerceIn(minZoomRampRate, maxZoomRampRate),
        )
    }

    /**
     * Advances `currentZoom` toward `targetZoom` exponentially at `ratePow2PerSec` powers of two
     * per second over `dtSec`. Returns `targetZoom` once reached.
     */
    fun computeExponentialZoomStep(
        currentZoom: Float,
        targetZoom: Float,
        ratePow2PerSec: Float,
        dtSec: Double,
    ): Float {
        if (!currentZoom.isFinite() || currentZoom <= 0f || !targetZoom.isFinite() || targetZoom <= 0f) {
            return targetZoom
        }
        if (abs(targetZoom - currentZoom) <= 1e-4f || dtSec <= 0.0) {
            return targetZoom
        }
        val factor = 2.0.pow(ratePow2PerSec.toDouble() * dtSec)
        return if (targetZoom > currentZoom) {
            min(targetZoom.toDouble(), currentZoom.toDouble() * factor).toFloat()
        } else {
            max(targetZoom.toDouble(), currentZoom.toDouble() / factor).toFloat()
        }
    }

    /**
     * Converts white-balance Kelvin `[2000, 10000]` and green/magenta tint `[-150, +150]` into
     * Camera2 `RggbChannelVector` gains (normalized around D55 neutral).
     */
    fun kelvinTintToRggbGains(temperatureK: Float, tint: Float): RggbChannelVector {
        val temp = temperatureK.coerceIn(minWbTemperatureK, maxWbTemperatureK).toDouble() / 100.0
        val rLinear = if (temp <= 66.0) {
            1.0
        } else {
            ((329.698727446 * (temp - 60.0).pow(-0.1332047592)) / 255.0).coerceIn(0.25, 1.0)
        }
        val gLinear = if (temp <= 66.0) {
            ((99.4708025861 * ln(temp) - 161.1195681661) / 255.0).coerceIn(0.25, 1.0)
        } else {
            ((288.1221695283 * (temp - 60.0).pow(-0.0755148492)) / 255.0).coerceIn(0.25, 1.0)
        }
        val bLinear = when {
            temp >= 66.0 -> 1.0
            temp <= 19.0 -> 0.25
            else -> ((138.5177312231 * ln(temp - 10.0) - 305.0447927307) / 255.0).coerceIn(0.25, 1.0)
        }
        val tintScale = (1.0 - (tint.coerceIn(-maxWbTintAbs, maxWbTintAbs) / 300.0)).coerceIn(0.5, 1.5)
        // Invert illuminant chromaticity to compute compensating RGB gains; normalize green to ~1.0.
        val rGain = (gLinear / rLinear).toFloat().coerceIn(0.5f, 4.0f)
        val gGain = tintScale.toFloat().coerceIn(0.5f, 2.0f)
        val bGain = (gLinear / bLinear).toFloat().coerceIn(0.5f, 4.0f)
        return RggbChannelVector(rGain, gGain, gGain, bGain)
    }

    fun selectDevice(
        devices: List<CameraDeviceInfo>,
        desiredDeviceId: String,
        desiredPosition: CameraPosition,
        desiredLens: CameraLensKind,
    ): CameraDeviceInfo? {
        if (devices.isEmpty()) return null
        if (desiredDeviceId.isNotEmpty()) {
            devices.firstOrNull { it.id == desiredDeviceId }?.let { return it }
        }
        devices.firstOrNull { it.position == desiredPosition && it.lensKind == desiredLens }?.let { return it }
        var best: CameraDeviceInfo? = null
        var bestRank = -1
        for (dev in devices) {
            if (dev.position != desiredPosition) continue
            val rank = when {
                dev.isMultiCam -> 2
                dev.lensKind == CameraLensKind.Wide -> 1
                else -> 0
            }
            if (rank > bestRank) {
                best = dev
                bestRank = rank
            }
        }
        return best ?: devices.first()
    }

    fun negotiateFormat(
        formats: List<CameraFormatInfo>,
        explicitFormatId: Int?,
        constraints: List<CameraConstraint>,
    ): CameraFormatInfo? {
        if (formats.isEmpty()) return null
        if (explicitFormatId != null) {
            return formats.firstOrNull { it.formatId == explicitFormatId }
                ?: throw WireCodec.DirectException(WireCodec.ModStatus.NOT_FOUND.code, "format $explicitFormatId not found")
        }
        if (constraints.isEmpty()) {
            return formats.maxWithOrNull(
                compareBy<CameraFormatInfo> { it.videoWidth.toLong() * it.videoHeight.toLong() }
                    .thenBy { it.maxFps },
            )
        }
        return formats.maxWithOrNull { a, b ->
            for (c in constraints) {
                val cmp = compareFormatsForConstraint(a, b, c)
                if (cmp != 0) return@maxWithOrNull cmp
            }
            (a.videoWidth.toLong() * a.videoHeight.toLong()).compareTo(b.videoWidth.toLong() * b.videoHeight.toLong())
        }
    }

    fun validateSessionConfig(config: CameraSessionConfig) {
        val dim = config.maxPhotoDimensions
        if (dim != null && (dim.width <= 0 || dim.height <= 0)) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "max_photo_dimensions width and height must be > 0",
            )
        }
    }

    fun resolveMaxPhotoDimensions(
        format: CameraFormatInfo?,
        requested: CameraDimensions?,
        constraints: List<CameraConstraint>,
    ): Pair<Int, Int>? {
        val validDims = format?.supportedPhotoDimensions?.filter { it.width > 0 && it.height > 0 }.orEmpty()
        if (requested != null) {
            if (requested.width <= 0 || requested.height <= 0) return null
            if (validDims.isNotEmpty()) {
                val fit = validDims
                    .filter { it.width <= requested.width && it.height <= requested.height }
                    .maxWithOrNull(compareBy<CameraDimensions>({ it.width.toLong() * it.height.toLong() }, { it.width }, { it.height }))
                val chosen = fit ?: validDims.minWithOrNull(
                    compareBy<CameraDimensions>({ it.width.toLong() * it.height.toLong() }, { it.width }, { it.height }),
                )
                if (chosen != null) return chosen.width to chosen.height
            }
            if (format != null) {
                val fw = format.photoWidth.takeIf { it > 0 } ?: format.videoWidth.takeIf { it > 0 }
                val fh = format.photoHeight.takeIf { it > 0 } ?: format.videoHeight.takeIf { it > 0 }
                if (fw != null && fh != null) return fw to fh
            }
            return requested.width to requested.height
        }
        val photoConstraint = constraints.firstOrNull {
            it.kind == CameraConstraintKind.PhotoResolution && it.targetWidth > 0 && it.targetHeight > 0
        }
        if (photoConstraint != null && validDims.isNotEmpty()) {
            val best = validDims.maxWithOrNull { a, b ->
                compareResolution(a.width, a.height, b.width, b.height, photoConstraint.targetWidth, photoConstraint.targetHeight)
            }
            if (best != null) return best.width to best.height
        }
        if (format != null) {
            val w = format.photoWidth.takeIf { it > 0 } ?: format.videoWidth.takeIf { it > 0 }
            val h = format.photoHeight.takeIf { it > 0 } ?: format.videoHeight.takeIf { it > 0 }
            if (w != null && h != null) return w to h
        }
        return null
    }

    private fun bestPhotoDimForTarget(fmt: CameraFormatInfo, tw: Int, th: Int): Pair<Int, Int> {
        var bw = fmt.photoWidth
        var bh = fmt.photoHeight
        for (d in fmt.supportedPhotoDimensions) {
            if (d.width <= 0 || d.height <= 0) continue
            if (compareResolution(d.width, d.height, bw, bh, tw, th) > 0) {
                bw = d.width
                bh = d.height
            }
        }
        return bw to bh
    }

    private fun compareFormatsForConstraint(
        a: CameraFormatInfo,
        b: CameraFormatInfo,
        c: CameraConstraint,
    ): Int = when (c.kind) {
        CameraConstraintKind.PhotoResolution -> {
            val (aw, ah) = bestPhotoDimForTarget(a, c.targetWidth, c.targetHeight)
            val (bw, bh) = bestPhotoDimForTarget(b, c.targetWidth, c.targetHeight)
            compareResolution(aw, ah, bw, bh, c.targetWidth, c.targetHeight)
        }
        CameraConstraintKind.VideoResolution ->
            compareResolution(a.videoWidth, a.videoHeight, b.videoWidth, b.videoHeight, c.targetWidth, c.targetHeight)
        CameraConstraintKind.Fps -> {
            val aHit = a.minFps <= c.targetFps && c.targetFps <= a.maxFps
            val bHit = b.minFps <= c.targetFps && c.targetFps <= b.maxFps
            aHit.compareTo(bHit).let { if (it != 0) it else abs(b.maxFps - c.targetFps).compareTo(abs(a.maxFps - c.targetFps)) }
        }
        CameraConstraintKind.VideoHdr -> (a.supportsVideoHdr == c.targetBool).compareTo(b.supportsVideoHdr == c.targetBool)
        CameraConstraintKind.PhotoHdr -> (a.supportsPhotoHdr == c.targetBool).compareTo(b.supportsPhotoHdr == c.targetBool)
        CameraConstraintKind.LowLightBoost ->
            (a.supportsLowLightBoost == c.targetBool).compareTo(b.supportsLowLightBoost == c.targetBool)
        CameraConstraintKind.Stabilization -> {
            val aOk = c.stabilization == CameraStabilizationMode.Off ||
                c.stabilization == CameraStabilizationMode.Auto ||
                a.supportedStabilization.contains(c.stabilization)
            val bOk = c.stabilization == CameraStabilizationMode.Off ||
                c.stabilization == CameraStabilizationMode.Auto ||
                b.supportedStabilization.contains(c.stabilization)
            aOk.compareTo(bOk)
        }
    }

    private fun compareResolution(aw: Int, ah: Int, bw: Int, bh: Int, tw: Int, th: Int): Int {
        if (tw <= 0 || th <= 0) return 0
        val aExact = aw == tw && ah == th
        val bExact = bw == tw && bh == th
        if (aExact != bExact) return aExact.compareTo(bExact)
        val targetArea = tw.toLong() * th.toLong()
        val aDist = abs(aw.toLong() * ah.toLong() - targetArea) + abs(aw - tw) + abs(ah - th)
        val bDist = abs(bw.toLong() * bh.toLong() - targetArea) + abs(bw - tw) + abs(bh - th)
        return bDist.compareTo(aDist)
    }

    fun extractPhotoExif(file: File): PhotoExifMetadata {
        return try {
            val exif = ExifInterface(file.absolutePath)
            val orientation = exif.getAttributeInt(
                ExifInterface.TAG_ORIENTATION,
                ExifInterface.ORIENTATION_NORMAL,
            )
            val (deg, mirrored) = decodeExifOrientation(orientation)
            var width = exif.getAttributeInt(ExifInterface.TAG_IMAGE_WIDTH, 0)
            var height = exif.getAttributeInt(ExifInterface.TAG_IMAGE_LENGTH, 0)
            if (width <= 0 || height <= 0) {
                val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeFile(file.absolutePath, bounds)
                if (bounds.outWidth > 0 && bounds.outHeight > 0) {
                    width = bounds.outWidth
                    height = bounds.outHeight
                }
            }
            val iso = exif.getAttributeInt(ExifInterface.TAG_PHOTOGRAPHIC_SENSITIVITY, 0).toFloat()
            val exposureSec = exif.getAttributeDouble(ExifInterface.TAG_EXPOSURE_TIME, 0.0)
            val exposureNs = if (exposureSec > 0.0 && exposureSec.isFinite()) {
                (exposureSec * 1_000_000_000.0).toLong()
            } else {
                0L
            }
            val aperture = exif.getAttributeDouble(ExifInterface.TAG_F_NUMBER, 0.0).toFloat()
            val focal = exif.getAttributeDouble(ExifInterface.TAG_FOCAL_LENGTH, 0.0).toFloat()
            PhotoExifMetadata(
                width = width,
                height = height,
                orientationDeg = deg,
                isMirrored = mirrored,
                iso = iso,
                exposureDurationNs = exposureNs,
                apertureFNumber = aperture,
                focalLengthMm = focal,
            )
        } catch (_: Throwable) {
            PhotoExifMetadata()
        }
    }

    /**
     * Strips privacy and camera EXIF metadata from [file] while preserving `TAG_ORIENTATION`.
     */
    fun stripExifPreservingOrientation(file: File): Boolean {
        return try {
            val exif = ExifInterface(file.absolutePath)
            val orientation = exif.getAttribute(ExifInterface.TAG_ORIENTATION)
            for (tag in exifStripTags) {
                exif.setAttribute(tag, null)
            }
            if (!orientation.isNullOrEmpty()) {
                exif.setAttribute(ExifInterface.TAG_ORIENTATION, orientation)
            }
            exif.saveAttributes()
            true
        } catch (_: Throwable) {
            false
        }
    }

    internal fun decodeExifOrientation(orientation: Int): Pair<Int, Boolean> = when (orientation) {
        ExifInterface.ORIENTATION_ROTATE_90 -> 90 to false
        ExifInterface.ORIENTATION_ROTATE_180 -> 180 to false
        ExifInterface.ORIENTATION_ROTATE_270 -> 270 to false
        ExifInterface.ORIENTATION_FLIP_HORIZONTAL -> 0 to true
        ExifInterface.ORIENTATION_FLIP_VERTICAL -> 180 to true
        ExifInterface.ORIENTATION_TRANSPOSE -> 90 to true
        ExifInterface.ORIENTATION_TRANSVERSE -> 270 to true
        else -> 0 to false
    }
}
