package io.github.nativeview.modules.gpu_canvas

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CpuFrameDescriptor
import io.github.nativeview.hybrid.GpuFrameDescriptor
import io.github.nativeview.hybrid.GpuSurfaceBackingKind
import io.github.nativeview.hybrid.GpuSurfaceClient
import io.github.nativeview.hybrid.GpuSurfaceDirectConstants
import io.github.nativeview.hybrid.GpuSurfacePixelFormat
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class GpuSurfaceClientTest {
    @After
    fun tearDown() {
        NvServiceRegistry.clear()
    }

    @Test
    fun inProcessAndroidHostAndDefaultRegistryWork() {
        NvServiceRegistry.clear()

        // Unconfigured client fails cleanly.
        val emptyClient = GpuSurfaceClient()
        assertThrows(DirectException::class.java) { emptyClient.capabilities() }

        val store = GpuSurfaceFrameStore()
        val host = AndroidGpuSurfaceHost(store)
        NvServiceRegistry.registerProvider(
            GpuSurfaceDirectConstants.SERVICE_ID,
            host,
        )

        val client = GpuSurfaceClient()
        val caps = client.capabilities()
        assertTrue(caps.supported)
        assertTrue(caps.supportsCpuFallback)

        val frame = CpuFrameDescriptor(
            surfaceId = 7,
            width = 2,
            height = 2,
            strideBytes = 8,
            pixelFormat = GpuSurfacePixelFormat.Rgba8,
            frameSeq = 1L,
        )
        val pixels = ByteArray(16) { 0x42.toByte() }
        client.publishCpuFrame(frame, pixels)
        val stored = store.latest(7)
        assertNotNull(stored)
        assertEquals(1L, stored!!.frameSeq)

        // Unsupported GPU backing kind maps cleanly to DirectException(UNSUPPORTED).
        val unsupported = assertThrows(WireCodec.DirectException::class.java) {
            client.publishGpuFrame(
                GpuFrameDescriptor(
                    surfaceId = 7,
                    width = 16,
                    height = 16,
                    strideBytes = 64,
                    backingKind = GpuSurfaceBackingKind.Iosurface,
                    pixelFormat = GpuSurfacePixelFormat.Bgra8,
                    frameSeq = 2L,
                )
            )
        }
        assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, unsupported.statusCode())

        client.removeSurface(7)
        assertNull(store.latest(7))
    }

    @Test
    fun wireTransportRoundTripAndValidationErrors() {
        val store = GpuSurfaceFrameStore()
        val host = AndroidGpuSurfaceHost(store)
        val transport = object : NvTransport {
            override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
                require(serviceId == GpuSurfaceDirectConstants.SERVICE_ID)
                return when (methodId) {
                    GpuSurfaceDirectConstants.METHOD_CAPABILITIES -> {
                        val w = WireCodec.Writer()
                        host.capabilities(0L).encodeWire(w)
                        w.toByteArray()
                    }
                    GpuSurfaceDirectConstants.METHOD_PUBLISH_GPU_FRAME -> {
                        val r = WireCodec.Reader(request)
                        val frame = GpuFrameDescriptor.decodeWire(r)
                        r.requireEnd()
                        host.publishGpuFrame(0L, frame)
                        ByteArray(0)
                    }
                    GpuSurfaceDirectConstants.METHOD_PUBLISH_CPU_FRAME -> {
                        val r = WireCodec.Reader(request)
                        val frame = CpuFrameDescriptor.decodeWire(r)
                        val pixels = r.readBytes()
                        r.requireEnd()
                        host.publishCpuFrame(0L, frame, pixels)
                        ByteArray(0)
                    }
                    GpuSurfaceDirectConstants.METHOD_REMOVE_SURFACE -> {
                        val r = WireCodec.Reader(request)
                        val sid = r.readU32()
                        r.requireEnd()
                        host.removeSurface(0L, sid)
                        ByteArray(0)
                    }
                    else -> throw WireCodec.DirectException(
                        WireCodec.ModStatus.UNSUPPORTED.code,
                        "unknown method",
                    )
                }
            }

            override fun invokeAsync(
                serviceId: Int,
                methodId: Int,
                request: ByteArray,
                onComplete: NvTransport.Completion,
            ): NvTransport.CancelHandle {
                onComplete.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, null)
                return NvTransport.CancelHandle {}
            }

            override fun subscribeEvents(
                serviceId: Int,
                listener: NvTransport.EventListener,
            ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
        }

        val client = GpuSurfaceClient(transport)
        val caps = client.capabilities()
        assertTrue(caps.supported)

        val frame = CpuFrameDescriptor(
            surfaceId = 9,
            width = 2,
            height = 2,
            strideBytes = 8,
            pixelFormat = GpuSurfacePixelFormat.Bgra8,
            frameSeq = 11L,
        )
        client.publishCpuFrame(frame, ByteArray(16) { 0x7F.toByte() })
        assertEquals(11L, store.latest(9)?.frameSeq)

        val badRemove = assertThrows(WireCodec.DirectException::class.java) {
            client.removeSurface(0)
        }
        assertEquals(WireCodec.ModStatus.INVALID_ARG.code, badRemove.statusCode())

        client.removeSurface(9)
        assertNull(store.latest(9))
    }
}
