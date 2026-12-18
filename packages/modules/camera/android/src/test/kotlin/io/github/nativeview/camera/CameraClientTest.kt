package io.github.nativeview.camera

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CameraCapabilities
import io.github.nativeview.hybrid.CameraClient
import io.github.nativeview.hybrid.CameraDeviceInfo
import io.github.nativeview.hybrid.CameraDirectConstants
import io.github.nativeview.hybrid.CameraLensKind
import io.github.nativeview.hybrid.CameraPosition
import io.github.nativeview.hybrid.CameraSessionConfig
import io.github.nativeview.hybrid.CameraSessionState
import io.github.nativeview.hybrid.CameraSessionStateChangedEvent
import io.github.nativeview.hybrid.CapturedPhoto
import io.github.nativeview.hybrid.PhotoCaptureOptions
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

private fun <T> runSuspendBlocking(block: suspend () -> T): T {
    val latch = CountDownLatch(1)
    var outcome: Result<T>? = null
    block.startCoroutine(object : Continuation<T> {
        override val context = EmptyCoroutineContext
        override fun resumeWith(result: Result<T>) {
            outcome = result
            latch.countDown()
        }
    })
    assertTrue("suspend timed out", latch.await(10, TimeUnit.SECONDS))
    return requireNotNull(outcome).getOrThrow()
}

private class StubCameraTransport : NvTransport {
    val closedSessions = mutableListOf<Int>()
    private val listeners = mutableListOf<NvTransport.EventListener>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != CameraDirectConstants.SERVICE_ID) {
            throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        return when (methodId) {
            CameraDirectConstants.METHOD_CAPABILITIES -> {
                WireCodec.Writer().also {
                    CameraCapabilities(
                        hasCamera = true,
                        supportsPhoto = true,
                        supportsVideoRecording = true,
                        maxConcurrentSessions = 1,
                    ).encodeWire(it)
                }.toByteArray()
            }
            CameraDirectConstants.METHOD_LIST_DEVICES -> {
                WireCodec.Writer().also { w ->
                    w.putU32(1)
                    CameraDeviceInfo(
                        id = "stub-back",
                        name = "Stub Back Wide",
                        position = CameraPosition.Back,
                        lensKind = CameraLensKind.Wide,
                        minZoom = 1f,
                        maxZoom = 8f,
                        neutralZoom = 1f,
                    ).encodeWire(w)
                }.toByteArray()
            }
            CameraDirectConstants.METHOD_CLOSE_SESSION -> {
                val r = WireCodec.Reader(request)
                val sid = r.readU32()
                r.requireEnd()
                closedSessions.add(sid)
                ByteArray(0)
            }
            else -> throw WireCodec.DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        try {
            when (methodId) {
                CameraDirectConstants.METHOD_OPEN_SESSION -> {
                    val r = WireCodec.Reader(request)
                    val cfg = CameraSessionConfig.decodeWire(r)
                    r.requireEnd()
                    if (cfg.deviceId == "missing") {
                        onComplete.onComplete(WireCodec.ModStatus.NOT_FOUND.code, ByteArray(0))
                        return NvTransport.CancelHandle {}
                    }
                    val evBytes = WireCodec.Writer().also {
                        CameraSessionStateChangedEvent(sessionId = 7, state = CameraSessionState.Active).encodeWire(it)
                    }.toByteArray()
                    for (l in listeners) {
                        l.onEvent(CameraDirectConstants.EVENT_SESSION_STATE_CHANGED, 0, evBytes)
                    }
                    val reply = WireCodec.Writer().apply { putU32(7) }.toByteArray()
                    onComplete.onComplete(0, reply)
                }
                CameraDirectConstants.METHOD_TAKE_PHOTO -> {
                    val r = WireCodec.Reader(request)
                    val sid = r.readU32()
                    PhotoCaptureOptions.decodeWire(r)
                    r.requireEnd()
                    if (sid != 7) {
                        onComplete.onComplete(WireCodec.ModStatus.NOT_FOUND.code, ByteArray(0))
                        return NvTransport.CancelHandle {}
                    }
                    val reply = WireCodec.Writer().also {
                        CapturedPhoto(
                            filePath = "/tmp/kotlin_cam.jpg",
                            width = 1920,
                            height = 1080,
                        ).encodeWire(it)
                    }.toByteArray()
                    onComplete.onComplete(0, reply)
                }
                else -> onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
            }
        } catch (e: WireCodec.DirectException) {
            onComplete.onComplete(e.statusCode(), ByteArray(0))
        }
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription {
        listeners.add(listener)
        return NvTransport.EventSubscription { listeners.remove(listener) }
    }
}

class CameraClientTest {
    @Test
    fun cameraClientOverTransportRoundTripsSessionPhotoEventsAndErrors() = runBlocking {
        val tx = StubCameraTransport()
        CameraClient(tx).use { client ->
            val caps = client.capabilities()
            assertTrue(caps.hasCamera)
            assertTrue(caps.supportsPhoto)

            val devices = client.listDevices()
            assertEquals(1, devices.size)
            assertEquals("stub-back", devices[0].id)

            var seenState: CameraSessionState? = null
            val subJob = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                client.sessionStateChanged.collect { ev -> seenState = ev.state }
            }
            try {
                val sid = client.openSession(
                    CameraSessionConfig(
                        deviceId = "stub-back",
                        position = CameraPosition.Back,
                        lensKind = CameraLensKind.Wide,
                        enablePhoto = true,
                        active = true,
                    ),
                )
                assertEquals(7, sid)
                assertEquals(CameraSessionState.Active, seenState)

                val photo = client.takePhoto(sid, PhotoCaptureOptions())
                assertEquals(1920, photo.width)
                assertEquals(1080, photo.height)
                assertEquals("/tmp/kotlin_cam.jpg", photo.filePath)

                val bad = runCatching {
                    client.openSession(CameraSessionConfig(deviceId = "missing"))
                }
                assertTrue(bad.isFailure)
                val err = bad.exceptionOrNull() as DirectException
                assertEquals(WireCodec.ModStatus.NOT_FOUND.code, err.statusCode())

                client.closeSession(sid)
                assertEquals(listOf(7), tx.closedSessions)
            } finally {
                subJob.cancel()
            }
        }
    }
}
