package io.github.nativeview.gpucanvas.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.CpuFrameDescriptor
import io.github.nativeview.hybrid.GpuFrameDescriptor
import io.github.nativeview.hybrid.GpuSurfaceBackingKind
import io.github.nativeview.hybrid.GpuSurfaceCapabilities
import io.github.nativeview.hybrid.GpuSurfaceClient
import io.github.nativeview.hybrid.GpuSurfaceDirectConstants
import io.github.nativeview.hybrid.GpuSurfacePixelFormat
import io.github.nativeview.hybrid.GpuSurfaceProvider

private class DemoGpuSurfaceProvider : GpuSurfaceProvider {
    val frames = mutableMapOf<Int, CpuFrameDescriptor>()

    override fun capabilities(surfaceToken: Long) = GpuSurfaceCapabilities(
        supported = true,
        supportsCpuFallback = true,
        preferredBacking = GpuSurfaceBackingKind.CpuBuffer,
    )

    override fun publishGpuFrame(surfaceToken: Long, frame: GpuFrameDescriptor) {}

    override fun publishCpuFrame(
        surfaceToken: Long,
        frame: CpuFrameDescriptor,
        pixels: ByteArray,
    ) {
        frames[frame.surfaceId] = frame
    }

    override fun removeSurface(surfaceToken: Long, surfaceId: Int) {
        frames.remove(surfaceId)
    }
}

fun main() {
    val provider = DemoGpuSurfaceProvider()
    NvServiceRegistry.registerProvider(
        GpuSurfaceDirectConstants.SERVICE_ID,
        provider,
    )
    try {
        // #region quickstart
        val gpu = GpuSurfaceClient()

        val caps = gpu.capabilities()
        if (!caps.supported) return

        val frame = CpuFrameDescriptor(
            surfaceId = 1,
            width = 2,
            height = 2,
            strideBytes = 8,
            pixelFormat = GpuSurfacePixelFormat.Rgba8,
            frameSeq = 1L,
        )
        val pixels = ByteArray(16) { 0xFF.toByte() }
        gpu.publishCpuFrame(frame, pixels)
        gpu.removeSurface(1)
        // #endregion quickstart

        check(provider.frames.isEmpty())
        println("Kotlin GpuSurfaceClient example passed: preferred=${caps.preferredBacking}")
    } finally {
        NvServiceRegistry.clear()
    }
}
