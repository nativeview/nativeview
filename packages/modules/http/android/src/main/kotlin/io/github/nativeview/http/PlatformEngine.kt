package io.github.nativeview.http

import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import androidx.annotation.VisibleForTesting
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.http.transfer.Background
import io.github.nativeview.http.transfer.Journal
import io.github.nativeview.http.transfer.Transfers
import io.github.nativeview.hybrid.AuthChallengeDecision
import io.github.nativeview.hybrid.DownloadRequest
import io.github.nativeview.hybrid.HttpCapabilities
import io.github.nativeview.hybrid.HttpCookie
import io.github.nativeview.hybrid.HttpRequest
import io.github.nativeview.hybrid.HttpResponse
import io.github.nativeview.hybrid.HttpSchemePolicy
import io.github.nativeview.hybrid.HttpSessionConfig
import io.github.nativeview.hybrid.HybridHttpSpec
import io.github.nativeview.hybrid.NvHttpPolicy
import io.github.nativeview.hybrid.ResumeTransferRequest
import io.github.nativeview.hybrid.TransferInfo
import io.github.nativeview.hybrid.UploadRequest
import java.io.File
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ExecutionException

/**
 * The Android `HttpEngine.Platform` engine: OkHttp for requests, streams, and transfers, and
 * `WorkManager` for transfers that continue without the app.
 *
 * Pass it to the generated client: `HttpClient(PlatformEngine.get(context))`. There is one engine
 * per process, because background transfers have to find their state again. The blocking methods
 * must not be called on the main thread; the client's suspending ones may.
 */
class PlatformEngine internal constructor(
    context: Context,
    journal: File = File(context.noBackupFilesDir, "nativeview-http/transfers"),
    private val events: EngineEvents = EngineEvents(),
) : HybridHttpSpec, NvTransport by EngineTransport(events) {
    private val context = context.applicationContext ?: context
    private val sessions = LinkedHashMap<Long, Session>()
    private var nextSessionId = 1L
    private val challenges = Challenges(events::isObserved, events::challenge)
    private val requests = Requests(challenges)
    private val streams = Streams(challenges, events)
    private val standard = Session(0, Session.standardConfig, this.context)
    internal val transfers = Transfers(this.context, challenges, events, Journal(journal), Background(this.context), ::find)

    init {
        sessions[0] = standard
        transfers.restore()
        events.engine = this
    }

    override fun capabilities() = HttpCapabilities(
        http2 = true,
        http3 = false,
        streamingResponse = true,
        streamingRequest = true,
        multipartFileStream = true,
        backgroundDownload = true,
        backgroundUpload = true,
        pauseResume = true,
        certPinning = true,
        mtlsOsKeystore = true,
        systemProxy = true,
        authChallenges = true,
        httpCache = true,
        cookieJar = true,
        webviewCookieSync = context.packageManager.hasSystemFeature(PackageManager.FEATURE_WEBVIEW),
        transactionMetrics = true,
        keepaliveBeacon = true,
        hardenedSsrf = false,
    )

    override fun createSession(config: HttpSessionConfig): Long {
        Session.validate(config)
        val id = synchronized(sessions) { nextSessionId++ }
        val session = Session(id, config, context)
        synchronized(sessions) {
            val background = config.backgroundSessionId
            if (background != null && sessions.values.any { it.config.backgroundSessionId == background }) {
                session.close()
                throw invalid("background session '$background' is already open")
            }
            sessions[id] = session
        }
        transfers.claim(session)
        return id
    }

    override fun closeSession(sessionId: Long) {
        if (sessionId == 0L) throw invalid("the default session cannot be closed")
        val session = synchronized(sessions) { sessions.remove(sessionId) } ?: throw Session.notFound(sessionId)
        session.close()
    }

    override fun send(req: HttpRequest) = sendWithSession(req.sessionId, req)

    override fun sendWithSession(sessionId: Long, req: HttpRequest): HttpResponse = await { done ->
        send(sessionId, req) { status, response -> done(status, response) }
    } ?: throw failure(ModStatus.INTERNAL_ERROR, "no response")

    internal fun send(sessionId: Long, req: HttpRequest, done: (Int, HttpResponse?) -> Unit) =
        requests.send(session(sessionId), req, done)

    override fun openStream(sessionId: Long, req: HttpRequest, initialReadCredits: Int) =
        streams.open(session(sessionId), req, initialReadCredits)

    override fun grantReadCredits(streamId: Long, additionalBytes: Int) = streams.grant(streamId, additionalBytes)

    override fun writeStreamChunk(streamId: Long, data: ByteArray, eof: Boolean) {
        await<Unit> { done -> writeStreamChunk(streamId, data, eof) { done(it, null) } }
    }

    internal fun writeStreamChunk(streamId: Long, data: ByteArray, eof: Boolean, done: (Int) -> Unit) =
        streams.write(streamId, data, eof, done)

    override fun cancelStream(streamId: Long) = streams.cancel(streamId)

    override fun sendBeacon(sessionId: Long, req: HttpRequest) = requests.beacon(session(sessionId), req)

    override fun startDownload(sessionId: Long, req: DownloadRequest) = transfers.download(session(sessionId), req)

    override fun startUpload(sessionId: Long, req: UploadRequest) = transfers.upload(session(sessionId), req)

    override fun pauseTransfer(transferId: String): ByteArray? = await { done ->
        transfers.pause(transferId) { done(ModStatus.OK.code, it) }
    }

    override fun resumeTransfer(sessionId: Long, req: ResumeTransferRequest) = transfers.resume(session(sessionId), req)

    override fun cancelTransfer(transferId: String) = transfers.cancel(transferId)

    override fun listTransfers(sessionId: Long): List<TransferInfo> = transfers.list(session(sessionId))

    override fun ackBackgroundSession(backgroundSessionId: String) = transfers.acknowledge(backgroundSessionId)

    override fun clearCache(sessionId: Long) {
        session(sessionId).cache?.clear()
    }

    override fun getCookies(sessionId: Long, url: String): List<HttpCookie> {
        val session = session(sessionId)
        return session.cookies?.matching(RequestRules.url(url, ANY_SCHEME)).orEmpty()
    }

    override fun setCookie(sessionId: Long, url: String, cookie: HttpCookie) {
        val cookies = session(sessionId).cookies ?: throw unsupported("cookies are disabled in this session")
        cookies.set(RequestRules.url(url, ANY_SCHEME), cookie)
    }

    override fun clearCookies(sessionId: Long) {
        session(sessionId).cookies?.clear()
    }

    override fun respondAuthChallenge(challengeId: Long, decision: AuthChallengeDecision) = challenges.respond(challengeId, decision)

    private fun find(id: Long): Session? = synchronized(sessions) { sessions[id] }

    private fun session(id: Long) = find(id) ?: throw Session.notFound(id)

    /** Blocks until [start] reports a status, rethrowing failures like every other method. */
    private fun <T> await(start: (done: (Int, T?) -> Unit) -> Unit): T? {
        val result = CompletableFuture<T?>()
        start { status, value ->
            if (status == ModStatus.OK.code) result.complete(value)
            else result.completeExceptionally(failure(ModStatus.fromCode(status), "the HTTP operation failed"))
        }
        try {
            return result.get()
        } catch (e: ExecutionException) {
            throw e.cause ?: e
        }
    }

    companion object {
        /** A sensible first read window for `openStream`, in bytes. */
        const val DEFAULT_STREAM_READ_CREDITS: Int = NvHttpPolicy.DEFAULT_STREAM_READ_CREDITS

        private val ANY_SCHEME = HttpSchemePolicy.HttpAndHttps

        // Only ever holds the application context.
        @SuppressLint("StaticFieldLeak")
        @Volatile
        private var shared: PlatformEngine? = null

        /** The engine of this process. */
        fun get(context: Context): PlatformEngine = shared ?: synchronized(this) {
            shared ?: PlatformEngine(context).also { shared = it }
        }

        /** Stands in for a process restart, after which [get] builds the engine from disk again. */
        @VisibleForTesting
        internal fun replace(engine: PlatformEngine?) {
            shared = engine
        }
    }
}
