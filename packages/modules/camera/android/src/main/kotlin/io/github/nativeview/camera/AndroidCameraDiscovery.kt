package io.github.nativeview.camera

import android.content.Context
import android.graphics.ImageFormat
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CameraMetadata
import android.hardware.camera2.params.DynamicRangeProfiles
import android.media.MediaRecorder
import android.os.Build
import android.util.Range
import android.util.Size
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.CameraCapabilities
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraDimensions
import io.github.nativeview.hybrid.CameraFormatInfo
import io.github.nativeview.hybrid.CameraLensKind
import io.github.nativeview.hybrid.CameraPixelFormatKind
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraStabilizationMode
import kotlin.math.max
import kotlin.math.min

/** Injectable hardware discovery seam (default [Camera2DiscoveryBackend] over `CameraManager`). */
interface CameraDiscoveryBackend {
    fun capabilities(): CameraCapabilities
    fun listDevices(): List<CameraDeviceInfo>
    fun listFormats(deviceId: String): List<CameraFormatInfo>
    fun maxConcurrentSessions(devices: List<CameraDeviceInfo>): Int = capabilities().maxConcurrentSessions
}

/**
 * Real Android Camera2 / CameraX discovery querying [CameraManager] for physical and logical
 * multi-cam devices, ISO/exposure bounds, manual 3A/WB/RAW flags, virtual switch-over zoom
 * factors, 10-bit HLG dynamic range profiles, and high-speed FPS formats.
 */
class Camera2DiscoveryBackend(context: Context) : CameraDiscoveryBackend {
    private val appContext: Context = context.applicationContext ?: context
    private val cameraManager: CameraManager? =
        appContext.getSystemService(Context.CAMERA_SERVICE) as? CameraManager

    override fun capabilities(): CameraCapabilities {
        val devices = listDevices()
        if (devices.isEmpty()) {
            return CameraCapabilities(
                hasCamera = false,
                supportsPhoto = false,
                supportsVideoRecording = false,
                supportsTorch = false,
                supportsMultiCam = false,
                supportsHdr = false,
                supportsRaw = false,
                maxConcurrentSessions = 0,
            )
        }
        val concurrentMax = queryMaxConcurrentSessions(devices.size)
        val supportsHdr = devices.any { dev ->
            runCatching { listFormats(dev.id).any { it.supportsVideoHdr } }.getOrDefault(false)
        }
        return CameraCapabilities(
            hasCamera = true,
            supportsPhoto = true,
            supportsVideoRecording = true,
            supportsTorch = devices.any { it.hasTorch },
            supportsMultiCam = concurrentMax > 1 || devices.any { it.isMultiCam },
            supportsHdr = supportsHdr,
            supportsRaw = devices.any { it.supportsRaw },
            maxConcurrentSessions = concurrentMax.coerceIn(1, 255),
        )
    }

    override fun maxConcurrentSessions(devices: List<CameraDeviceInfo>): Int =
        queryMaxConcurrentSessions(devices.size).coerceIn(1, 255)

    override fun listDevices(): List<CameraDeviceInfo> {
        val manager = cameraManager ?: return emptyList()
        val ids = try {
            manager.cameraIdList
        } catch (_: Throwable) {
            return emptyList()
        }
        val out = ArrayList<CameraDeviceInfo>(ids.size)
        for (id in ids) {
            val chars = try {
                manager.getCameraCharacteristics(id)
            } catch (_: Throwable) {
                continue
            }
            out.add(buildDeviceInfo(manager, id, chars))
        }
        return out
    }

    override fun listFormats(deviceId: String): List<CameraFormatInfo> {
        val manager = cameraManager
            ?: throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "camera manager unavailable")
        val chars = try {
            manager.getCameraCharacteristics(deviceId)
        } catch (_: Throwable) {
            throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "camera device $deviceId not found")
        }
        val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
            ?: return emptyList()
        val photoSizes = map.getOutputSizes(ImageFormat.JPEG)?.toList().orEmpty()
        val videoSizes = (
            map.getOutputSizes(MediaRecorder::class.java)?.toList()
                ?: map.getOutputSizes(ImageFormat.PRIVATE)?.toList()
                ?: map.getOutputSizes(ImageFormat.YUV_420_888)?.toList()
            ).orEmpty()
        val maxPhoto = photoSizes.maxByOrNull { it.width.toLong() * it.height.toLong() } ?: Size(1920, 1080)
        val supportedPhotoDims = buildDiscretePhotoDimensions(photoSizes, maxPhoto)

        val fpsRanges = chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)?.toList().orEmpty()
        val baseMinFps = fpsRanges.minOfOrNull { it.lower }?.toFloat() ?: 15f
        val baseMaxFps = fpsRanges.maxOfOrNull { it.upper }?.toFloat() ?: 30f
        val hdr10Supported = supportsHlg10Bit(chars)
        val stabilizationModes = extractStabilizationModes(chars)
        val lowLight = hasLowLightBoost(chars)

        val out = ArrayList<CameraFormatInfo>()
        var nextId = 1
        val seenKeys = HashSet<String>()
        val sortedVideo = videoSizes.sortedByDescending { it.width.toLong() * it.height.toLong() }
        for (sz in sortedVideo) {
            val key = "${sz.width}x${sz.height}:${baseMaxFps.toInt()}:$hdr10Supported"
            if (!seenKeys.add(key)) continue
            out.add(
                CameraFormatInfo(
                    formatId = nextId++,
                    photoWidth = maxPhoto.width,
                    photoHeight = maxPhoto.height,
                    videoWidth = sz.width,
                    videoHeight = sz.height,
                    minFps = min(baseMinFps, baseMaxFps),
                    maxFps = max(baseMinFps, baseMaxFps),
                    supportsVideoHdr = hdr10Supported,
                    supportsPhotoHdr = hdr10Supported,
                    supportsLowLightBoost = lowLight,
                    pixelFormat = if (hdr10Supported) CameraPixelFormatKind.P010 else CameraPixelFormatKind.Yuv420_888,
                    supportedStabilization = stabilizationModes,
                    supportedPhotoDimensions = supportedPhotoDims,
                ),
            )
            if (out.size >= 24) break
        }

        // High-speed 60/120/240fps formats when advertised by Camera2 StreamConfigurationMap.
        val hsSizes = runCatching { map.highSpeedVideoSizes?.toList().orEmpty() }.getOrDefault(emptyList())
        for (sz in hsSizes) {
            val ranges = runCatching { map.getHighSpeedVideoFpsRangesFor(sz)?.toList().orEmpty() }.getOrDefault(emptyList())
            val maxHsFps = ranges.maxOfOrNull { it.upper }?.toFloat() ?: continue
            val minHsFps = ranges.minOfOrNull { it.lower }?.toFloat() ?: maxHsFps
            val key = "${sz.width}x${sz.height}:${maxHsFps.toInt()}:hs"
            if (!seenKeys.add(key)) continue
            out.add(
                CameraFormatInfo(
                    formatId = nextId++,
                    photoWidth = maxPhoto.width,
                    photoHeight = maxPhoto.height,
                    videoWidth = sz.width,
                    videoHeight = sz.height,
                    minFps = min(minHsFps, maxHsFps),
                    maxFps = max(minHsFps, maxHsFps),
                    supportsVideoHdr = false,
                    supportsPhotoHdr = false,
                    supportsLowLightBoost = false,
                    pixelFormat = CameraPixelFormatKind.Yuv420_888,
                    supportedStabilization = stabilizationModes,
                    supportedPhotoDimensions = supportedPhotoDims,
                ),
            )
        }
        return out
    }

    internal fun buildDiscretePhotoDimensions(photoSizes: List<Size>, fallback: Size): List<CameraDimensions> {
        val seen = LinkedHashSet<Long>()
        val all = ArrayList<CameraDimensions>()
        val sorted = photoSizes
            .filter { it.width > 0 && it.height > 0 }
            .sortedWith(compareBy<Size>({ it.width.toLong() * it.height.toLong() }, { it.width }, { it.height }))
        for (sz in sorted) {
            val key = (sz.width.toLong() shl 32) or (sz.height.toLong() and 0xFFFF_FFFFL)
            if (seen.add(key)) {
                all.add(CameraDimensions(width = sz.width, height = sz.height))
            }
        }
        val filtered = all.filter { it.width.toLong() * it.height.toLong() >= 640L * 480L }.ifEmpty { all }
        val capped = if (filtered.size <= 12) {
            filtered
        } else {
            val step = (filtered.size - 1).toDouble() / 11.0
            (0 until 12).map { i -> filtered[(i * step).toInt().coerceIn(0, filtered.lastIndex)] }.distinct()
        }
        if (capped.isNotEmpty()) return capped
        if (fallback.width > 0 && fallback.height > 0) {
            return listOf(CameraDimensions(width = fallback.width, height = fallback.height))
        }
        return emptyList()
    }

    private fun queryMaxConcurrentSessions(deviceCount: Int): Int {
        if (deviceCount <= 0) return 0
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val sets = runCatching { cameraManager?.concurrentCameraIds }.getOrNull()
            val maxSet = sets?.maxOfOrNull { it.size } ?: 1
            if (maxSet > 1) return maxSet
        }
        return 1
    }

    private fun buildDeviceInfo(
        manager: CameraManager,
        id: String,
        chars: CameraCharacteristics,
    ): CameraDeviceInfo {
        val facing = chars.get(CameraCharacteristics.LENS_FACING)
        val position = when (facing) {
            CameraCharacteristics.LENS_FACING_BACK -> CameraPosition.Back
            CameraCharacteristics.LENS_FACING_FRONT -> CameraPosition.Front
            CameraCharacteristics.LENS_FACING_EXTERNAL -> CameraPosition.External
            else -> CameraPosition.Unknown
        }
        val caps = chars.get(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES)?.toSet().orEmpty()
        val isLogicalMultiCam = Build.VERSION.SDK_INT >= Build.VERSION_CODES.P &&
            caps.contains(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_LOGICAL_MULTI_CAMERA)
        val physicalIds = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P && isLogicalMultiCam) {
            runCatching { chars.physicalCameraIds.toList() }.getOrDefault(emptyList())
        } else {
            emptyList()
        }
        val lensKind = inferLensKind(position, isLogicalMultiCam, physicalIds.size, chars)
        val hasFlash = chars.get(CameraCharacteristics.FLASH_INFO_AVAILABLE) == true

        val (minZoom, maxZoom) = extractZoomBounds(chars)
        val (minEv, maxEv) = extractExposureBiasBounds(chars)
        val sensorOrientation = chars.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 0

        val isoRange: Range<Int>? = chars.get(CameraCharacteristics.SENSOR_INFO_SENSITIVITY_RANGE)
        val expRange: Range<Long>? = chars.get(CameraCharacteristics.SENSOR_INFO_EXPOSURE_TIME_RANGE)
        val supportsManual3a = caps.contains(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_MANUAL_SENSOR)
        val hwLevel = chars.get(CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL)
        val supportsWbGains = caps.contains(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_MANUAL_POST_PROCESSING) ||
            (hwLevel != null && hwLevel != CameraCharacteristics.INFO_SUPPORTED_HARDWARE_LEVEL_LEGACY)
        val supportsRaw = caps.contains(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES_RAW)
        val switchOvers = computeSwitchOverZooms(manager, physicalIds, minZoom, maxZoom)

        return CameraDeviceInfo(
            id = id,
            name = "${position.name} ${lensKind.name} ($id)",
            position = position,
            lensKind = lensKind,
            hasFlash = hasFlash,
            hasTorch = hasFlash,
            isMultiCam = isLogicalMultiCam,
            minZoom = minZoom,
            maxZoom = maxZoom,
            neutralZoom = 1.0f.coerceIn(minZoom, maxZoom),
            minExposureBias = minEv,
            maxExposureBias = maxEv,
            sensorOrientationDeg = sensorOrientation,
            minIso = isoRange?.lower?.toFloat() ?: 0f,
            maxIso = isoRange?.upper?.toFloat() ?: 0f,
            minExposureDurationNs = expRange?.lower ?: 0L,
            maxExposureDurationNs = expRange?.upper ?: 0L,
            supportsManual3a = supportsManual3a,
            supportsWbGains = supportsWbGains,
            supportsRaw = supportsRaw,
            virtualSwitchOverZoomFactors = switchOvers,
        )
    }

    private fun extractZoomBounds(chars: CameraCharacteristics): Pair<Float, Float> {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val range = chars.get(CameraCharacteristics.CONTROL_ZOOM_RATIO_RANGE)
            if (range != null && range.lower > 0f && range.upper >= range.lower) {
                return range.lower to range.upper
            }
        }
        val maxDigital = chars.get(CameraCharacteristics.SCALER_AVAILABLE_MAX_DIGITAL_ZOOM)
            ?.takeIf { it.isFinite() && it >= 1f } ?: 1f
        return 1f to maxDigital
    }

    private fun extractExposureBiasBounds(chars: CameraCharacteristics): Pair<Float, Float> {
        val range = chars.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_RANGE) ?: return 0f to 0f
        val step = chars.get(CameraCharacteristics.CONTROL_AE_COMPENSATION_STEP)?.toFloat()
            ?.takeIf { it.isFinite() && it > 0f } ?: return 0f to 0f
        return (range.lower * step) to (range.upper * step)
    }

    private fun inferLensKind(
        position: CameraPosition,
        isMultiCam: Boolean,
        physicalCount: Int,
        chars: CameraCharacteristics,
    ): CameraLensKind {
        if (position == CameraPosition.External) return CameraLensKind.External
        if (isMultiCam) {
            return when {
                physicalCount >= 3 -> CameraLensKind.Triple
                physicalCount == 2 -> CameraLensKind.DualWide
                else -> CameraLensKind.Dual
            }
        }
        val focal = chars.get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)?.firstOrNull()
        return when {
            focal == null -> CameraLensKind.Wide
            focal < 2.6f -> CameraLensKind.UltraWide
            focal > 6.5f -> CameraLensKind.Telephoto
            else -> CameraLensKind.Wide
        }
    }

    private fun computeSwitchOverZooms(
        manager: CameraManager,
        physicalIds: List<String>,
        minZoom: Float,
        maxZoom: Float,
    ): List<Float> {
        if (physicalIds.size < 2) return emptyList()
        val focals = physicalIds.mapNotNull { pid ->
            runCatching {
                manager.getCameraCharacteristics(pid)
                    .get(CameraCharacteristics.LENS_INFO_AVAILABLE_FOCAL_LENGTHS)
                    ?.firstOrNull()
            }.getOrNull()
        }.filter { it.isFinite() && it > 0f }.sorted()
        if (focals.size < 2) return emptyList()
        val base = focals.first()
        return focals.drop(1)
            .map { (it / base).coerceIn(minZoom, maxZoom) }
            .filter { it > minZoom + 0.05f }
            .distinct()
    }

    private fun supportsHlg10Bit(chars: CameraCharacteristics): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return false
        val profiles = chars.get(CameraCharacteristics.REQUEST_AVAILABLE_DYNAMIC_RANGE_PROFILES) ?: return false
        return profiles.supportedProfiles.contains(DynamicRangeProfiles.HLG10)
    }

    private fun hasLowLightBoost(chars: CameraCharacteristics): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.VANILLA_ICE_CREAM) return false
        val aeModes = chars.get(CameraCharacteristics.CONTROL_AE_AVAILABLE_MODES) ?: return false
        return aeModes.contains(CameraMetadata.CONTROL_AE_MODE_ON_LOW_LIGHT_BOOST_BRIGHTNESS_PRIORITY)
    }

    private fun extractStabilizationModes(chars: CameraCharacteristics): List<CameraStabilizationMode> {
        val modes = ArrayList<CameraStabilizationMode>(3)
        modes.add(CameraStabilizationMode.Off)
        val videoStab = chars.get(CameraCharacteristics.CONTROL_AVAILABLE_VIDEO_STABILIZATION_MODES)
        val ois = chars.get(CameraCharacteristics.LENS_INFO_AVAILABLE_OPTICAL_STABILIZATION)
        val hasStandard = videoStab?.contains(CameraMetadata.CONTROL_VIDEO_STABILIZATION_MODE_ON) == true ||
            ois?.contains(CameraMetadata.LENS_OPTICAL_STABILIZATION_MODE_ON) == true
        if (hasStandard) modes.add(CameraStabilizationMode.Standard)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            videoStab?.contains(CameraMetadata.CONTROL_VIDEO_STABILIZATION_MODE_PREVIEW_STABILIZATION) == true
        ) {
            modes.add(CameraStabilizationMode.Cinematic)
        }
        return modes
    }
}
