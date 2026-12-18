package io.github.nativeview.mediapicker

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.test.core.app.ApplicationProvider
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.EmbeddedCloseReason
import io.github.nativeview.hybrid.EmbeddedPickerOptions
import io.github.nativeview.hybrid.MediaCameraFacing
import io.github.nativeview.hybrid.MediaCaptureMode
import io.github.nativeview.hybrid.MediaFilter
import io.github.nativeview.hybrid.MediaKind
import io.github.nativeview.hybrid.MediaPickerCapabilities
import io.github.nativeview.hybrid.MediaPickerClient
import io.github.nativeview.hybrid.MediaPickerDirectConstants
import io.github.nativeview.hybrid.MediaPickerEmbeddedClosedEvent
import io.github.nativeview.hybrid.MediaPickerErrorEvent
import io.github.nativeview.hybrid.MediaPickerOptions
import io.github.nativeview.hybrid.MediaPickerSelectionChangedEvent
import io.github.nativeview.hybrid.PickedMedia
import io.github.nativeview.hybrid.SystemCaptureOptions
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger

private fun samplePicked(id: String): PickedMedia = PickedMedia(
    assetId = id,
    uriOrPath = "content://media/$id",
    mimeType = "image/jpeg",
    kind = MediaKind.Image,
    width = 1200,
    height = 900,
    durationMs = 0L,
    fileSizeBytes = 10240L,
    thumbnailUri = null,
)

private class MemoryMediaPickerTransport : NvTransport {
    private data class Sub(val serviceId: Int, val listener: NvTransport.EventListener)
    private val subs = CopyOnWriteArrayList<Sub>()
    val unsubCount = AtomicInteger(0)
    private var nextId = 10
    val activeSubscribers: Int get() = subs.size

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != MediaPickerDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val w = WireCodec.Writer()
        when (methodId) {
            MediaPickerDirectConstants.METHOD_CAPABILITIES -> MediaPickerCapabilities(
                supportsPhotoPicker = true,
                supportsEmbeddedPicker = true,
                supportsSystemCamera = true,
                supportsVideo = true,
                supportsMultiSelect = true,
                supportsOrderedSelection = true,
            ).encodeWire(w)
            MediaPickerDirectConstants.METHOD_OPEN_EMBEDDED -> w.putU32(nextId++)
            MediaPickerDirectConstants.METHOD_UPDATE_EMBEDDED,
            MediaPickerDirectConstants.METHOD_DESELECT_ITEMS,
            MediaPickerDirectConstants.METHOD_CLOSE_EMBEDDED -> {
                val r = WireCodec.Reader(request)
                if (r.readU32() == 0) throw DirectException(WireCodec.ModStatus.NOT_FOUND.code, "missing")
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
        }
        return w.toByteArray()
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        val w = WireCodec.Writer()
        when (methodId) {
            MediaPickerDirectConstants.METHOD_PICK_MEDIA -> {
                w.putU32(1)
                samplePicked("kt-wire-1").encodeWire(w)
                onComplete.onComplete(0, w.toByteArray())
            }
            MediaPickerDirectConstants.METHOD_CAPTURE_MEDIA -> {
                w.putBool(true)
                samplePicked("kt-cap-1").encodeWire(w)
                onComplete.onComplete(0, w.toByteArray())
            }
            else -> onComplete.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, null)
        }
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(serviceId: Int, listener: NvTransport.EventListener): NvTransport.EventSubscription {
        val entry = Sub(serviceId, listener)
        subs.add(entry)
        return NvTransport.EventSubscription {
            if (subs.remove(entry)) unsubCount.incrementAndGet()
        }
    }

    fun emitRaw(eventId: Int, payload: ByteArray) {
        for (s in subs) {
            if (s.serviceId == MediaPickerDirectConstants.SERVICE_ID) {
                s.listener.onEvent(eventId, 0, payload)
            }
        }
    }

    fun emitSelection(pickerId: Int, items: List<PickedMedia>) {
        val w = WireCodec.Writer()
        MediaPickerSelectionChangedEvent(pickerId, items).encodeWire(w)
        emitRaw(MediaPickerDirectConstants.EVENT_SELECTION_CHANGED, w.toByteArray())
    }

    fun emitClosed(pickerId: Int, reason: EmbeddedCloseReason) {
        val w = WireCodec.Writer()
        MediaPickerEmbeddedClosedEvent(pickerId, reason).encodeWire(w)
        emitRaw(MediaPickerDirectConstants.EVENT_EMBEDDED_CLOSED, w.toByteArray())
    }

    fun emitError(pickerId: Int, code: Int, message: String) {
        val w = WireCodec.Writer()
        MediaPickerErrorEvent(pickerId, code, message).encodeWire(w)
        emitRaw(MediaPickerDirectConstants.EVENT_ERROR, w.toByteArray())
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.TIRAMISU])
class MediaPickerClientTest {
    @Test
    fun inProcessAndroidHostAndDefaultRegistryWork() = runBlocking {
        val ctx: Context = ApplicationProvider.getApplicationContext()
        val host = AndroidMediaPickerHost(
            context = ctx,
            launchForResult = { _, cb ->
                val result = Intent().apply { data = Uri.parse("content://media/external/images/media/42") }
                cb(Activity.RESULT_OK, result)
            },
            createCaptureOutputUri = { Uri.parse("content://media/external/images/media/99") },
        )

        NvServiceRegistry.registerProvider(MediaPickerDirectConstants.SERVICE_ID, host)
        try {
            val client = MediaPickerClient()
            val caps = client.capabilities()
            assertTrue(caps.supportsPhotoPicker)
            assertTrue(caps.supportsSystemCamera)

            val picked = client.pickMedia(MediaPickerOptions(filter = MediaFilter.Images, maxSelection = 3))
            assertEquals(1, picked.size)

            val captured = client.captureMedia(SystemCaptureOptions(mode = MediaCaptureMode.Photo, facing = MediaCameraFacing.Back))
            assertTrue(captured != null)

            // Embedded picker unavailable when registry is null -> DirectException(UNSUPPORTED)
            try {
                client.openEmbedded(EmbeddedPickerOptions(filter = MediaFilter.Images, maxSelection = 2))
                fail("expected DirectException")
            } catch (e: DirectException) {
                assertEquals(WireCodec.ModStatus.UNSUPPORTED.code, e.statusCode())
            }
        } finally {
            NvServiceRegistry.unregisterProvider(MediaPickerDirectConstants.SERVICE_ID)
        }

        // Cancelled pick returns empty list; cancelled capture returns null
        val cancelHost = AndroidMediaPickerHost(
            context = ctx,
            launchForResult = { _, cb -> cb(Activity.RESULT_CANCELED, null) },
            createCaptureOutputUri = { Uri.parse("content://media/external/images/media/100") },
        )
        val cancelClient = MediaPickerClient(cancelHost)
        assertTrue(cancelClient.pickMedia(MediaPickerOptions(filter = MediaFilter.Images, maxSelection = 1)).isEmpty())
        assertNull(cancelClient.captureMedia(SystemCaptureOptions(mode = MediaCaptureMode.Photo)))
    }

    @Test
    fun wireTransportAndEventFlowsCoverFanOutUnsubscribeBufferingAndMalformed() = runBlocking {
        val tx = MemoryMediaPickerTransport()
        val client = MediaPickerClient(tx)

        assertTrue(client.capabilities().supportsPhotoPicker)
        assertEquals("kt-wire-1", client.pickMedia(MediaPickerOptions(filter = MediaFilter.Images, maxSelection = 2)).first().assetId)
        assertEquals("kt-cap-1", client.captureMedia(SystemCaptureOptions(mode = MediaCaptureMode.Photo))?.assetId)
        val pid = client.openEmbedded(EmbeddedPickerOptions(filter = MediaFilter.Images, maxSelection = 3))
        client.updateEmbedded(pid, EmbeddedPickerOptions(filter = MediaFilter.ImagesAndVideos, maxSelection = 5))
        client.deselectItems(pid, listOf("kt-wire-1"))

        val seenA = mutableListOf<Int>()
        val seenB = mutableListOf<Int>()
        val closed = mutableListOf<EmbeddedCloseReason>()
        val errors = mutableListOf<Int>()

        val jobA = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
            client.selectionChanged.collect { seenA.add(it.items.size) }
        }
        val jobB = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
            client.selectionChanged.collect { seenB.add(it.items.size) }
        }
        val jobClose = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
            client.embeddedClosed.collect { closed.add(it.reason) }
        }
        val jobErr = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
            client.error.collect { errors.add(it.code) }
        }

        assertEquals(4, tx.activeSubscribers)
        tx.emitRaw(MediaPickerDirectConstants.EVENT_SELECTION_CHANGED, byteArrayOf(0x7F, 0x01))
        tx.emitSelection(pid, listOf(samplePicked("a")))
        tx.emitClosed(pid, EmbeddedCloseReason.UserDismissed)
        tx.emitError(pid, WireCodec.ModStatus.IO_ERROR.code, "io error")

        jobA.cancel()
        jobA.join()
        tx.emitSelection(pid, listOf(samplePicked("a"), samplePicked("b")))

        assertEquals(listOf(1), seenA)
        assertEquals(listOf(1, 2), seenB)
        assertEquals(listOf(EmbeddedCloseReason.UserDismissed), closed)
        assertEquals(listOf(WireCodec.ModStatus.IO_ERROR.code), errors)

        jobB.cancel(); jobClose.cancel(); jobErr.cancel()
        jobB.join(); jobClose.join(); jobErr.join()
        assertEquals(0, tx.activeSubscribers)

        // Bounded DROP_OLDEST buffering under burst
        val buffered = mutableListOf<Int>()
        val gate = CompletableDeferred<Unit>()
        val bufJob = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
            client.selectionChanged
                .buffer(capacity = 2, onBufferOverflow = BufferOverflow.DROP_OLDEST)
                .take(3)
                .collect { ev ->
                    buffered.add(ev.pickerId)
                    if (buffered.size == 1) gate.await()
                }
        }
        tx.emitSelection(1, emptyList())
        for (i in 2..5) tx.emitSelection(i, emptyList())
        gate.complete(Unit)
        bufJob.join()
        assertEquals(listOf(1, 4, 5), buffered)
        assertEquals(0, tx.activeSubscribers)
    }
}
