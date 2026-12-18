package io.github.nativeview.video

import android.os.Handler
import android.os.Looper
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.VideoClient
import io.github.nativeview.hybrid.VideoDirectConstants
import io.github.nativeview.hybrid.VideoEndedEvent
import io.github.nativeview.hybrid.VideoErrorEvent
import io.github.nativeview.hybrid.VideoPlaybackState
import io.github.nativeview.hybrid.VideoPlayerConfig
import io.github.nativeview.hybrid.VideoProgressEvent
import io.github.nativeview.hybrid.VideoReadyEvent
import io.github.nativeview.hybrid.VideoStateChangedEvent
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger

private class MemoryVideoTransport(
    private val host: AndroidVideoHost,
    private val surfaceToken: Long = 1L,
) : NvTransport {
    private data class Sub(val serviceId: Int, val listener: NvTransport.EventListener)
    private val subs = CopyOnWriteArrayList<Sub>()
    val unsubCount = AtomicInteger(0)
    val activeSubscribers: Int get() = subs.size

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != VideoDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val r = WireCodec.Reader(request)
        val w = WireCodec.Writer()
        when (methodId) {
            VideoDirectConstants.METHOD_CAPABILITIES -> host.capabilities(surfaceToken).encodeWire(w)
            VideoDirectConstants.METHOD_CREATE_SESSION ->
                w.putU32(host.createSession(surfaceToken, VideoPlayerConfig.decodeWire(r)))
            VideoDirectConstants.METHOD_CLOSE_SESSION -> host.closeSession(surfaceToken, r.readU32())
            VideoDirectConstants.METHOD_SET_SOURCE -> host.setSource(surfaceToken, r.readU32(), r.readStr())
            VideoDirectConstants.METHOD_PLAY -> host.play(surfaceToken, r.readU32())
            VideoDirectConstants.METHOD_PAUSE -> host.pause(surfaceToken, r.readU32())
            VideoDirectConstants.METHOD_SEEK_MS -> host.seekMs(surfaceToken, r.readU32(), r.readU64())
            VideoDirectConstants.METHOD_SET_VOLUME -> host.setVolume(surfaceToken, r.readU32(), r.readF32())
            VideoDirectConstants.METHOD_SET_MUTED -> host.setMuted(surfaceToken, r.readU32(), r.readBool())
            VideoDirectConstants.METHOD_SET_LOOPING -> host.setLooping(surfaceToken, r.readU32(), r.readBool())
            VideoDirectConstants.METHOD_SET_PLAYBACK_RATE -> host.setPlaybackRate(surfaceToken, r.readU32(), r.readF32())
            VideoDirectConstants.METHOD_SET_ALLOW_BACKGROUND_AUDIO ->
                host.setAllowBackgroundAudio(surfaceToken, r.readU32(), r.readBool())
            VideoDirectConstants.METHOD_SET_PROGRESS_INTERVAL_MS ->
                host.setProgressIntervalMs(surfaceToken, r.readU32(), r.readU32())
            VideoDirectConstants.METHOD_PLAYBACK_STATE -> host.playbackState(surfaceToken, r.readU32()).encodeWire(w)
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
        onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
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
            if (s.serviceId == VideoDirectConstants.SERVICE_ID) {
                s.listener.onEvent(eventId, 0, payload)
            }
        }
    }

    fun emitProgress(sid: Int, pos: Long, dur: Long, buf: Long) {
        val w = WireCodec.Writer()
        VideoProgressEvent(sid, pos, dur, buf).encodeWire(w)
        emitRaw(VideoDirectConstants.EVENT_PROGRESS, w.toByteArray())
    }

    fun emitState(sid: Int, state: VideoPlaybackState) {
        val w = WireCodec.Writer()
        VideoStateChangedEvent(sid, state).encodeWire(w)
        emitRaw(VideoDirectConstants.EVENT_STATE_CHANGED, w.toByteArray())
    }

    fun emitReady(sid: Int, dur: Long, width: Int, height: Int) {
        val w = WireCodec.Writer()
        VideoReadyEvent(sid, dur, width, height).encodeWire(w)
        emitRaw(VideoDirectConstants.EVENT_READY, w.toByteArray())
    }

    fun emitEnded(sid: Int) {
        val w = WireCodec.Writer()
        VideoEndedEvent(sid).encodeWire(w)
        emitRaw(VideoDirectConstants.EVENT_ENDED, w.toByteArray())
    }

    fun emitError(sid: Int, code: Int, message: String) {
        val w = WireCodec.Writer()
        VideoErrorEvent(sid, code, message).encodeWire(w)
        emitRaw(VideoDirectConstants.EVENT_ERROR, w.toByteArray())
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class VideoClientTest {
    private fun makeHost(): AndroidVideoHost = AndroidVideoHost(
        context = RuntimeEnvironment.getApplication(),
        mediaFactory = { FakeMediaBackend() },
        eventSink = RecordingEventSink(),
        progressHandler = Handler(Looper.getMainLooper()),
    )

    @Test
    fun inProcessAndroidHostAndDefaultRegistryWork() {
        val host = makeHost()
        NvServiceRegistry.registerProvider(VideoDirectConstants.SERVICE_ID, host)
        try {
            val client = VideoClient()
            assertTrue(client.capabilities().supported)
            val sid = client.createSession(VideoPlayerConfig(sourceUri = "", volume = 0.8f, playbackRate = 1.0f))
            client.setMuted(sid, true)
            client.setLooping(sid, true)
            client.setPlaybackRate(sid, 1.5f)
            val snap = client.playbackState(sid)
            assertTrue(snap.muted)
            assertTrue(snap.looping)
            assertEquals(1.5f, snap.playbackRate, 0.01f)
            try {
                client.setPlaybackRate(sid, 0.0f)
                fail("expected invalid rate error")
            } catch (e: DirectException) {
                assertEquals(WireCodec.ModStatus.INVALID_ARG.code, e.statusCode())
            }
            client.closeSession(sid)
        } finally {
            NvServiceRegistry.unregisterProvider(VideoDirectConstants.SERVICE_ID)
            host.close()
        }
    }

    @Test
    fun wireTransportAndEventFlowsCoverAllEventsFanOutBufferingAndUnsubscribe() = runBlocking {
        val host = makeHost()
        val tx = MemoryVideoTransport(host)
        val client = VideoClient(tx)
        try {
            val sid = client.createSession(VideoPlayerConfig(sourceUri = "", volume = 1.0f, playbackRate = 1.0f))
            val progA = mutableListOf<Long>()
            val progB = mutableListOf<Long>()
            val states = mutableListOf<VideoPlaybackState>()
            val readyDur = mutableListOf<Long>()
            val endedSids = mutableListOf<Int>()
            val errCodes = mutableListOf<Int>()

            val jobA = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                client.progress.collect { progA.add(it.positionMs) }
            }
            val jobB = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                client.progress.collect { progB.add(it.positionMs) }
            }
            val jobSt = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                client.stateChanged.collect { states.add(it.state) }
            }
            val jobRd = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                client.ready.collect { readyDur.add(it.durationMs) }
            }
            val jobEn = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                client.ended.collect { endedSids.add(it.sessionId) }
            }
            val jobEr = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                client.error.collect { errCodes.add(it.code) }
            }

            assertEquals(6, tx.activeSubscribers)
            tx.emitRaw(VideoDirectConstants.EVENT_PROGRESS, byteArrayOf(0x7F))
            tx.emitReady(sid, 60_000L, 1920, 1080)
            tx.emitState(sid, VideoPlaybackState.Playing)
            tx.emitProgress(sid, 1000L, 60_000L, 10_000L)
            tx.emitEnded(sid)
            tx.emitError(sid, WireCodec.ModStatus.IO_ERROR.code, "decode")

            jobA.cancel(); jobA.join()
            tx.emitProgress(sid, 2000L, 60_000L, 20_000L)

            assertEquals(listOf(1000L), progA)
            assertEquals(listOf(1000L, 2000L), progB)
            assertEquals(listOf(VideoPlaybackState.Playing), states)
            assertEquals(listOf(60_000L), readyDur)
            assertEquals(listOf(sid), endedSids)
            assertEquals(listOf(WireCodec.ModStatus.IO_ERROR.code), errCodes)

            jobB.cancel(); jobSt.cancel(); jobRd.cancel(); jobEn.cancel(); jobEr.cancel()
            jobB.join(); jobSt.join(); jobRd.join(); jobEn.join(); jobEr.join()
            assertEquals(0, tx.activeSubscribers)

            // Bounded DROP_OLDEST buffering under burst
            val buffered = mutableListOf<Long>()
            val gate = CompletableDeferred<Unit>()
            val bufJob = launch(Dispatchers.Unconfined, start = CoroutineStart.UNDISPATCHED) {
                client.progress
                    .buffer(capacity = 2, onBufferOverflow = BufferOverflow.DROP_OLDEST)
                    .take(3)
                    .collect { ev ->
                        buffered.add(ev.positionMs)
                        if (buffered.size == 1) gate.await()
                    }
            }
            tx.emitProgress(sid, 100L, 60_000L, 1000L)
            for (p in listOf(200L, 300L, 400L, 500L)) tx.emitProgress(sid, p, 60_000L, 1000L)
            gate.complete(Unit)
            bufJob.join()
            assertEquals(listOf(100L, 400L, 500L), buffered)
            assertEquals(0, tx.activeSubscribers)
            client.closeSession(sid)
        } finally {
            host.close()
        }
    }
}
