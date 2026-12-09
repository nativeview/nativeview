package io.github.nativeview.modules.gpu_canvas

import android.os.Build
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CpuFrameDescriptor
import io.github.nativeview.hybrid.GpuFrameDescriptor
import io.github.nativeview.hybrid.GpuSurfaceBackingKind
import io.github.nativeview.hybrid.GpuSurfaceCapabilities
import io.github.nativeview.hybrid.HybridGpuSurfaceHost

/**
 * Android Direct-FFI [HybridGpuSurfaceHost] implementation backed by [GpuSurfaceFrameStore].
 *
 * Acquires retained `AHardwareBuffer` / `HardwareBuffer` handles synchronously on Android API 29+,
 * enforces cross-surface ownership isolation, and falls back cleanly to CPU RGBA8/BGRA8 uploads on
 * older API levels or unsupported backings.
 */
class AndroidGpuSurfaceHost(
    val frameStore: GpuSurfaceFrameStore = GpuSurfaceFrameStore.shared(),
) : HybridGpuSurfaceHost {
    override fun capabilities(surfaceToken: Long): GpuSurfaceCapabilities {
        val supportsAhb =
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && GpuSurfaceNative.supportsHardwareBuffer()
        return GpuSurfaceCapabilities(
            supported = true,
            supportsIosurface = false,
            supportsD3d11SharedHandle = false,
            supportsDmabuf = false,
            supportsAhardwareBuffer = supportsAhb,
            supportsCpuFallback = true,
            preferredBacking = if (supportsAhb) {
                GpuSurfaceBackingKind.AndroidHardwareBuffer
            } else {
                GpuSurfaceBackingKind.CpuBuffer
            },
            reserved0 = 0,
        )
    }

    override fun publishGpuFrame(surfaceToken: Long, frame: GpuFrameDescriptor) {
        if (frame.backingKind != GpuSurfaceBackingKind.AndroidHardwareBuffer) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code,
                "unsupported GPU backing kind on Android: ${frame.backingKind}",
            )
        }
        when (
            frameStore.publishHardwareBufferWithStatus(
                surfaceToken,
                frame.surfaceId,
                frame.width,
                frame.height,
                frame.frameSeq,
                frame.rawHandle,
            )
        ) {
            GpuSurfaceFrameStore.PublishStatus.OK -> Unit
            GpuSurfaceFrameStore.PublishStatus.PERMISSION_DENIED -> throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "surface ${frame.surfaceId} is owned by another surface",
            )
            GpuSurfaceFrameStore.PublishStatus.INVALID_ARG -> throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "invalid HardwareBuffer descriptor for surface ${frame.surfaceId}",
            )
            GpuSurfaceFrameStore.PublishStatus.UNSUPPORTED -> throw WireCodec.DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code,
                "HardwareBuffer import unavailable for surface ${frame.surfaceId}",
            )
        }
    }

    override fun publishCpuFrame(surfaceToken: Long, frame: CpuFrameDescriptor, pixels: ByteArray) {
        when (
            frameStore.publishCpuFrameWithStatus(
                surfaceToken,
                frame.surfaceId,
                frame.width,
                frame.height,
                frame.strideBytes,
                frame.pixelFormat.rawValue,
                frame.frameSeq,
                pixels,
            )
        ) {
            GpuSurfaceFrameStore.PublishStatus.OK -> Unit
            GpuSurfaceFrameStore.PublishStatus.PERMISSION_DENIED -> throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "surface ${frame.surfaceId} is owned by another surface",
            )
            GpuSurfaceFrameStore.PublishStatus.UNSUPPORTED -> throw WireCodec.DirectException(
                WireCodec.ModStatus.UNSUPPORTED.code,
                "CPU frame upload unsupported for surface ${frame.surfaceId}",
            )
            GpuSurfaceFrameStore.PublishStatus.INVALID_ARG -> throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "invalid CPU frame payload for surface ${frame.surfaceId}",
            )
        }
    }

    override fun removeSurface(surfaceToken: Long, surfaceId: Int) {
        if (surfaceId == 0) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "surfaceId must be non-zero",
            )
        }
        when (frameStore.removeSurfaceWithStatus(surfaceToken, surfaceId)) {
            GpuSurfaceFrameStore.PublishStatus.OK -> Unit
            GpuSurfaceFrameStore.PublishStatus.PERMISSION_DENIED -> throw WireCodec.DirectException(
                WireCodec.ModStatus.PERMISSION_DENIED.code,
                "surface $surfaceId is owned by another surface",
            )
            else -> throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "invalid surfaceId $surfaceId",
            )
        }
    }

    override fun onSurfaceTeardown(surfaceToken: Long) {
        frameStore.onSurfaceTeardown(surfaceToken)
    }
}
