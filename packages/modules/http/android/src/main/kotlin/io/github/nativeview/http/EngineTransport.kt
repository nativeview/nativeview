package io.github.nativeview.http

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvLocalEventHub
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.http.transfer.TransferEvents
import io.github.nativeview.hybrid.AuthChallenge
import io.github.nativeview.hybrid.AuthChallengeDecision
import io.github.nativeview.hybrid.DownloadRequest
import io.github.nativeview.hybrid.HttpAuthChallengeEvent
import io.github.nativeview.hybrid.HttpCookie
import io.github.nativeview.hybrid.HttpDirectConstants
import io.github.nativeview.hybrid.HttpRequest
import io.github.nativeview.hybrid.HttpResponseHead
import io.github.nativeview.hybrid.HttpResponseHeadEvent
import io.github.nativeview.hybrid.HttpSessionConfig
import io.github.nativeview.hybrid.HttpStreamChunkEvent
import io.github.nativeview.hybrid.HttpStreamClosedEvent
import io.github.nativeview.hybrid.HttpTransactionMetrics
import io.github.nativeview.hybrid.HttpTransferProgressEvent
import io.github.nativeview.hybrid.HttpTransferStateEvent
import io.github.nativeview.hybrid.ResumeTransferRequest
import io.github.nativeview.hybrid.TransferProgress
import io.github.nativeview.hybrid.TransferStateEvent
import io.github.nativeview.hybrid.UploadRequest
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

/** Publishes engine events to the generated client's flows. */
internal class EngineEvents : StreamEvents, TransferEvents {
    val hub = NvLocalEventHub()
    val subscribers = AtomicInteger()

    /** Set once the engine is complete, which is before anyone can reach it. */
    lateinit var engine: PlatformEngine

    fun isObserved() = subscribers.get() > 0

    override fun head(streamId: Long, head: HttpResponseHead) =
        emit(HttpDirectConstants.EVENT_RESPONSE_HEAD) { HttpResponseHeadEvent(streamId, head).encodeWire(it) }

    override fun chunk(streamId: Long, bytes: ByteArray, eof: Boolean) =
        emit(HttpDirectConstants.EVENT_STREAM_CHUNK, bytes.size) { HttpStreamChunkEvent(streamId, bytes, eof).encodeWire(it) }

    override fun closed(streamId: Long, status: Int, metrics: HttpTransactionMetrics?) =
        emit(HttpDirectConstants.EVENT_STREAM_CLOSED) { HttpStreamClosedEvent(streamId, status, metrics).encodeWire(it) }

    override fun state(event: TransferStateEvent) =
        emit(HttpDirectConstants.EVENT_TRANSFER_STATE) { HttpTransferStateEvent(event).encodeWire(it) }

    override fun progress(progress: TransferProgress) =
        emit(HttpDirectConstants.EVENT_TRANSFER_PROGRESS) { HttpTransferProgressEvent(progress).encodeWire(it) }

    fun challenge(challenge: AuthChallenge) =
        emit(HttpDirectConstants.EVENT_AUTH_CHALLENGE) { HttpAuthChallengeEvent(challenge).encodeWire(it) }

    private inline fun emit(eventId: Int, payload: Int = 0, encode: (WireCodec.Writer) -> Unit) {
        if (!isObserved()) return
        val w = WireCodec.Writer(payload + 64)
        encode(w)
        hub.emit(HttpDirectConstants.SERVICE_ID, eventId, 0, w.toByteArray())
    }
}

/** Lets the generated client call the engine in process. */
internal class EngineTransport(private val events: EngineEvents) : NvTransport {
    private val engine get() = events.engine

    override fun verifySchema(serviceId: Int, schemaHash: Long, serviceName: String) {
        if (serviceId != HttpDirectConstants.SERVICE_ID || schemaHash != HttpDirectConstants.SCHEMA_HASH) {
            throw failure(ModStatus.SCHEMA_MISMATCH, "PlatformEngine implements another version of $serviceName")
        }
    }

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        checkService(serviceId)
        return reported {
            when (methodId) {
                HttpDirectConstants.METHOD_START_DOWNLOAD ->
                    decode(request) { engine.startDownload(it.readU64(), DownloadRequest.decodeWire(it)) }.toByteArray()
                HttpDirectConstants.METHOD_START_UPLOAD ->
                    decode(request) { engine.startUpload(it.readU64(), UploadRequest.decodeWire(it)) }.toByteArray()
                HttpDirectConstants.METHOD_RESUME_TRANSFER ->
                    decode(request) { engine.resumeTransfer(it.readU64(), ResumeTransferRequest.decodeWire(it)) }.toByteArray()
                HttpDirectConstants.METHOD_CANCEL_TRANSFER -> nothing { engine.cancelTransfer(WireCodec.decodeRawStr(request)) }
                HttpDirectConstants.METHOD_ACK_BACKGROUND_SESSION ->
                    nothing { engine.ackBackgroundSession(WireCodec.decodeRawStr(request)) }
                else -> encode { w -> decode(request) { invoke(methodId, it, w) } }
            }
        }
    }

    private fun invoke(methodId: Int, r: WireCodec.Reader, w: WireCodec.Writer) {
        when (methodId) {
            HttpDirectConstants.METHOD_CAPABILITIES -> engine.capabilities().encodeWire(w)
            HttpDirectConstants.METHOD_CREATE_SESSION -> w.putU64(engine.createSession(HttpSessionConfig.decodeWire(r)))
            HttpDirectConstants.METHOD_CLOSE_SESSION -> engine.closeSession(r.readU64())
            HttpDirectConstants.METHOD_OPEN_STREAM ->
                w.putU64(engine.openStream(r.readU64(), HttpRequest.decodeWire(r), r.readU32()))
            HttpDirectConstants.METHOD_GRANT_READ_CREDITS -> engine.grantReadCredits(r.readU64(), r.readU32())
            HttpDirectConstants.METHOD_CANCEL_STREAM -> engine.cancelStream(r.readU64())
            HttpDirectConstants.METHOD_SEND_BEACON -> w.putBool(engine.sendBeacon(r.readU64(), HttpRequest.decodeWire(r)))
            HttpDirectConstants.METHOD_LIST_TRANSFERS -> {
                val transfers = engine.listTransfers(r.readU64())
                w.putU32(transfers.size)
                transfers.forEach { it.encodeWire(w) }
            }
            HttpDirectConstants.METHOD_CLEAR_CACHE -> engine.clearCache(r.readU64())
            HttpDirectConstants.METHOD_GET_COOKIES -> {
                val cookies = engine.getCookies(r.readU64(), r.readStr())
                w.putU32(cookies.size)
                cookies.forEach { it.encodeWire(w) }
            }
            HttpDirectConstants.METHOD_SET_COOKIE -> engine.setCookie(r.readU64(), r.readStr(), HttpCookie.decodeWire(r))
            HttpDirectConstants.METHOD_CLEAR_COOKIES -> engine.clearCookies(r.readU64())
            HttpDirectConstants.METHOD_RESPOND_AUTH_CHALLENGE ->
                engine.respondAuthChallenge(r.readU64(), AuthChallengeDecision.decodeWire(r))
            else -> throw unsupported("method $methodId is asynchronous or unknown")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        try {
            checkService(serviceId)
            when (methodId) {
                HttpDirectConstants.METHOD_SEND ->
                    return send(decode(request) { HttpRequest.decodeWire(it) }, null, onComplete)
                HttpDirectConstants.METHOD_SEND_WITH_SESSION -> {
                    val (session, req) = decode(request) { it.readU64() to HttpRequest.decodeWire(it) }
                    return send(req, session, onComplete)
                }
                HttpDirectConstants.METHOD_WRITE_STREAM_CHUNK -> {
                    val chunk = decode(request) { HttpStreamChunkEvent.decodeWire(it) }
                    engine.writeStreamChunk(chunk.streamId, chunk.chunk, chunk.eof) { onComplete.onComplete(it, null) }
                }
                HttpDirectConstants.METHOD_PAUSE_TRANSFER ->
                    engine.transfers.pause(WireCodec.decodeRawStr(request)) {
                        onComplete.onComplete(ModStatus.OK.code, WireCodec.encodeOptRawBytes(it))
                    }
                else -> onComplete.onComplete(ModStatus.OK.code, invokeSync(serviceId, methodId, request))
            }
        } catch (e: Exception) {
            onComplete.onComplete(statusOf(e), null)
        }
        return NvTransport.CancelHandle {}
    }

    private fun send(req: HttpRequest, session: Long?, onComplete: NvTransport.Completion): NvTransport.CancelHandle {
        val signal = engine.send(session ?: req.sessionId, req) { status, response ->
            onComplete.onComplete(status, response?.let { encode(it.body.size + 1024) { w -> it.encodeWire(w) } })
        }
        return NvTransport.CancelHandle(signal::stop)
    }

    override fun subscribeEvents(serviceId: Int, listener: NvTransport.EventListener): NvTransport.EventSubscription {
        checkService(serviceId)
        val subscription = events.hub.subscribeEvents(serviceId, listener)
        events.subscribers.incrementAndGet()
        val open = AtomicBoolean(true)
        return NvTransport.EventSubscription {
            if (open.compareAndSet(true, false)) {
                events.subscribers.decrementAndGet()
                subscription.close()
            }
        }
    }

    private fun checkService(serviceId: Int) {
        if (serviceId != HttpDirectConstants.SERVICE_ID) throw unsupported("PlatformEngine only serves Http")
    }

    /** The transport contract reports every failure as a [DirectException]. */
    private inline fun reported(call: () -> ByteArray): ByteArray = try {
        call()
    } catch (e: DirectException) {
        throw e
    } catch (e: Exception) {
        throw DirectException(statusOf(e), e.message)
    }

    private inline fun nothing(call: () -> Unit): ByteArray {
        call()
        return WireCodec.EMPTY_BYTES
    }

    /** Arguments are read in the order the generated client wrote them. */
    private inline fun <T> decode(request: ByteArray, read: (WireCodec.Reader) -> T): T = read(WireCodec.Reader(request))

    private inline fun encode(capacity: Int = 64, write: (WireCodec.Writer) -> Unit): ByteArray =
        WireCodec.Writer(capacity).also(write).toByteArray()
}
