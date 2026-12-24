package io.github.nativeview.http.transfer

import android.content.Context
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.http.Bodies
import io.github.nativeview.http.Challenges
import io.github.nativeview.http.Exchange
import io.github.nativeview.http.Monitor
import io.github.nativeview.http.Outgoing
import io.github.nativeview.http.RequestRules
import io.github.nativeview.http.RequestRules.has
import io.github.nativeview.http.Session
import io.github.nativeview.http.StopCause
import io.github.nativeview.http.StopSignal
import io.github.nativeview.http.Stopped
import io.github.nativeview.http.TimeLimits
import io.github.nativeview.http.Workers
import io.github.nativeview.http.failure
import io.github.nativeview.http.hold
import io.github.nativeview.http.invalid
import io.github.nativeview.http.unsupported
import io.github.nativeview.hybrid.DownloadRequest
import io.github.nativeview.hybrid.HttpBodySource
import io.github.nativeview.hybrid.HttpClientIdentity
import io.github.nativeview.hybrid.HttpConflictPolicy
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpMethod
import io.github.nativeview.hybrid.HttpMultipartSource
import io.github.nativeview.hybrid.HttpRedirectPolicy
import io.github.nativeview.hybrid.HttpTransactionMetrics
import io.github.nativeview.hybrid.HttpTransferMode
import io.github.nativeview.hybrid.HttpTransferState
import io.github.nativeview.hybrid.ResumeTransferRequest
import io.github.nativeview.hybrid.TransferInfo
import io.github.nativeview.hybrid.TransferProgress
import io.github.nativeview.hybrid.TransferStateEvent
import io.github.nativeview.hybrid.UploadRequest
import java.io.File
import java.io.IOException
import java.util.UUID

/** Receives transfer events in order, on a pool thread, with no lock held. */
internal interface TransferEvents {
    fun state(event: TransferStateEvent)

    fun progress(progress: TransferProgress)
}

/** Every transfer of the process, including background transfers earlier processes left behind. */
internal class Transfers(
    private val context: Context,
    private val challenges: Challenges,
    private val events: TransferEvents,
    private val journal: Journal,
    private val background: Background,
    private val session: (Long) -> Session?,
) : TransferObserver {
    private val lock = Monitor()
    private val byId = LinkedHashMap<String, Transfer>()

    /** Brings back journaled transfers and makes sure unfinished ones are scheduled. */
    fun restore() {
        for ((spec, saved) in journal.load()) {
            val progress = if (saved.received) deliver(spec, saved) else saved
            // Unless it had settled, the process died while the transfer ran.
            val state = progress.info.state.takeIf { it in Transfer.settled } ?: HttpTransferState.Queued
            // Session numbers start over in each process; the background id names the owner instead.
            val transfer = Transfer(spec, progress.copy(info = progress.info.copy(state = state, sessionId = UNCLAIMED)), this)
            lock.hold { byId[transfer.id] = transfer }
            transfer.accept()
            if (transfer.wantsToRun) background.schedule(spec)
        }
    }

    /** Ends a move that the last process may have died in. */
    private fun deliver(spec: TransferSpec, saved: Progress): Progress {
        val delivery = spec.delivery
        if (delivery == null || saved.info.state in Transfer.settled) return saved
        val info = try {
            if (!delivery.recover(saved.info.bytesTransferred)) return saved.copy(received = false)
            saved.info.copy(state = HttpTransferState.Completed)
        } catch (e: DirectException) {
            delivery.discard()
            saved.info.copy(state = HttpTransferState.Failed, errorMessage = e.message)
        }
        return saved.copy(info = info).also { write(spec, it) }
    }

    /** Gives a session the transfers an earlier one with the same background id started. */
    fun claim(owner: Session) {
        val id = owner.config.backgroundSessionId ?: return
        for (transfer in all().filter { it.spec.session.backgroundSessionId == id }) {
            transfer.adopt(owner.id)
            if (transfer.isActive) owner.enter(transfer)
        }
    }

    fun download(owner: Session, req: DownloadRequest): String {
        checkTarget(owner, req.url, req.headers, req.expectedSha256, req.destPath, req.conflictPolicy)
        if (req.headers.has("Range") || req.headers.has("If-Range")) throw invalid("downloads set Range and If-Range themselves")
        val id = req.transferId?.takeIf { it.isNotBlank() } ?: "dl-${UUID.randomUUID()}"
        val key = UUID.randomUUID().toString()
        val request = req.copy(transferId = id)
        val spec = TransferSpec(key, Payload.Download(request, File("${req.destPath}.nvpart.$key")), owner.config)
        start(owner, spec, Progress(info(id, owner, req.url, isUpload = false, destPath = req.destPath)), null)
        return id
    }

    fun resume(owner: Session, req: ResumeTransferRequest): String {
        val token = ResumeToken.decode(req.resumeToken)
        val dest = req.destPath ?: token.destPath
        checkTarget(owner, token.url, req.headers, req.expectedSha256, dest, req.conflictPolicy)
        val id = req.transferId?.takeIf { it.isNotBlank() } ?: "dl-${UUID.randomUUID()}"
        val temp = File(token.tempPath)
        val request = DownloadRequest(
            transferId = id,
            url = token.url,
            method = HttpMethod.Get,
            headers = req.headers.filterNot { it.name.equals("Range", true) || it.name.equals("If-Range", true) },
            destPath = dest,
            conflictPolicy = req.conflictPolicy,
            expectedSha256 = req.expectedSha256,
            mode = req.mode,
            constraints = req.constraints,
            timeoutMs = req.timeoutMs,
        )
        val spec = TransferSpec(UUID.randomUUID().toString(), Payload.Download(request, temp), owner.config)
        val bytes = if (token.validator == null) 0 else minOf(token.bytes, temp.length())
        val info = info(id, owner, token.url, isUpload = false, destPath = dest)
            .copy(bytesTransferred = bytes, totalBytes = token.totalBytes)
        start(owner, spec, Progress(info, token.validator), temp)
        return id
    }

    fun upload(owner: Session, req: UploadRequest): String {
        checkTarget(owner, req.url, req.headers, null, null, null)
        if (req.body == HttpBodySource.Stream) throw invalid("a transfer cannot send a pushed body")
        val body = Bodies.prepare(ByteArray(0), req.body)
        if (req.mode is HttpTransferMode.Background && inlineBytes(req.body) > MAX_JOURNALED_BYTES) {
            throw unsupported("a background upload of this size has to come from a file")
        }
        val id = req.transferId?.takeIf { it.isNotBlank() } ?: "ul-${UUID.randomUUID()}"
        val spec = TransferSpec(UUID.randomUUID().toString(), Payload.Upload(req.copy(transferId = id)), owner.config)
        val info = info(id, owner, req.url, isUpload = true, destPath = null).copy(totalBytes = body?.contentLength() ?: 0)
        start(owner, spec, Progress(info), null)
        return id
    }

    private fun checkTarget(
        owner: Session,
        url: String,
        headers: List<HttpHeader>,
        sha256: ByteArray?,
        dest: String?,
        conflict: HttpConflictPolicy?,
    ) {
        RequestRules.url(url, owner.config.schemePolicy)
        headers.forEach(RequestRules::validate)
        if (sha256 != null && sha256.size != 32) throw invalid("expected_sha256 is not a SHA-256 digest")
        if (dest != null && dest.isBlank()) throw invalid("dest_path is empty")
        if (dest != null && File(dest).isDirectory) throw invalid("dest_path is a directory")
        if (dest != null && conflict == HttpConflictPolicy.FailIfExists && File(dest).exists()) {
            throw invalid("the destination file already exists")
        }
    }

    private fun inlineBytes(body: HttpBodySource): Long = when (body) {
        is HttpBodySource.Bytes -> body.value.size.toLong()
        is HttpBodySource.Multipart -> body.parts.sumOf { ((it.source as? HttpMultipartSource.Bytes)?.value?.size ?: 0).toLong() }
        else -> 0
    }

    private fun info(id: String, owner: Session, url: String, isUpload: Boolean, destPath: String?) = TransferInfo(
        transferId = id,
        sessionId = owner.id,
        url = url,
        isUpload = isUpload,
        state = HttpTransferState.Queued,
        destPath = destPath,
    )

    /**
     * Registers and launches a transfer. [resumed] is the partial file it continues: a paused
     * transfer that owns it hands it over as the last step, so a rejected resume leaves it alone.
     */
    private fun start(owner: Session, spec: TransferSpec, progress: Progress, resumed: File?) {
        val inBackground = spec.background != null
        if (inBackground) {
            if (owner.config.backgroundSessionId == null) throw unsupported("background transfers need a session with a background_session_id")
            // The worker may run in another process, which only has what the journal holds.
            val identity = owner.config.tls.clientIdentity
            if (identity != null && identity !is HttpClientIdentity.OsKeystoreAlias) {
                throw unsupported("background transfers take their client identity from AndroidKeyStore")
            }
            background.prepare()
        }
        val transfer = Transfer(spec, progress, this)
        lock.hold {
            val sameFile = resumed?.let { file -> byId.values.firstOrNull { it.isActive && it.temp?.absoluteFile == file.absoluteFile } }
            if (sameFile != null && sameFile.info.state != HttpTransferState.Paused) throw invalid("the partial file is in use")
            val sameId = byId[transfer.id]
            if (sameId != null && sameId !== sameFile && sameId.isActive) throw invalid("transfer '${transfer.id}' is still active")
            if (byId.size >= MAX_TRACKED) prune()
            if (byId.size >= MAX_TRACKED) throw failure(ModStatus.IO_ERROR, "too many transfers")
            owner.enter(transfer)
            try {
                if (inBackground) journal.create(spec, progress)
                if (sameFile != null && !sameFile.handOver()) throw invalid("the paused transfer was cancelled")
            } catch (e: Exception) {
                owner.leave(transfer)
                if (inBackground) journal.delete(spec.key)
                throw e
            }
            listOfNotNull(sameFile, sameId).forEach(::forget)
            byId[transfer.id] = transfer
        }
        transfer.accept()
        if (inBackground) background.schedule(spec) else Workers.unbounded.execute { run(transfer) }
    }

    /** Runs a transfer until it stops or [signal] is raised. Returns true when it should run again later. */
    fun run(transfer: Transfer, signal: StopSignal = StopSignal(), onShown: ((TransferInfo) -> Unit)? = null): Boolean {
        if (!transfer.begin(signal, onShown)) return transfer.wantsToRun
        var exchange: Exchange? = null
        var borrowed: Session? = null
        val error = runCatching {
            // A restored transfer nobody has claimed yet runs with the settings it was started with.
            val owner = session(transfer.info.sessionId)
                ?: Session(transfer.info.sessionId, transfer.spec.session, context).also { borrowed = it }
            val limits = TimeLimits.transfer(remaining(transfer.saved))
            when (val payload = transfer.spec.payload) {
                is Payload.Download -> {
                    val download = Download(transfer, payload, signal)
                    checkNotNull(transfer.spec.delivery).checkDestination()
                    if (download.isComplete) {
                        download.verify()
                    } else {
                        val headers = payload.request.headers.filterNot { it.name.equals("Accept-Encoding", true) } + download.headers()
                        val hops = (owner.config.redirectPolicy as? HttpRedirectPolicy.Follow)?.maxHops?.toLong()
                        exchange = exchange(owner, transfer, signal, limits, payload.request.url, payload.request.method, headers, null, hops)
                        exchange!!.run(download::receive)
                    }
                    download.finish()
                }
                is Payload.Upload -> {
                    if (transfer.saved.bodySent && !RequestRules.isIdempotent(payload.request.method.name)) {
                        throw failure(ModStatus.IO_ERROR, "the connection was lost after the upload was sent; the server may have it")
                    }
                    val body = Bodies.prepare(ByteArray(0), payload.request.body)
                    val length = body?.contentLength() ?: 0
                    exchange = exchange(
                        owner, transfer, signal, limits, payload.request.url, payload.request.method, payload.request.headers, body, null,
                    ) { sent ->
                        transfer.moved(sent, length)
                        if (sent == length) transfer.sent()
                    }
                    exchange!!.run { response ->
                        transfer.answered(response.code)
                        if (!response.isSuccessful) throw failure(ModStatus.IO_ERROR, "HTTP ${response.code}")
                        signal.seal()
                    }
                    transfer.moved(length, length, force = true)
                }
            }
        }.exceptionOrNull()
        exchange?.abandon()
        borrowed?.close()
        val metrics: HttpTransactionMetrics? = exchange?.metrics(transfer.info.takeUnless { it.isUpload }?.bytesTransferred ?: 0)
        return transfer.conclude(signal, error, metrics)
    }

    private fun exchange(
        owner: Session,
        transfer: Transfer,
        signal: StopSignal,
        limits: TimeLimits,
        url: String,
        method: HttpMethod,
        headers: List<HttpHeader>,
        body: okhttp3.RequestBody?,
        redirectHops: Long?,
        onSent: ((Long) -> Unit)? = null,
    ) = Exchange(
        owner,
        challenges,
        Outgoing(
            url = RequestRules.url(url, owner.config.schemePolicy),
            method = RequestRules.method(method, null),
            headers = RequestRules.headers(headers, owner.config),
            body = body,
            redirectHops = redirectHops,
            limits = limits,
            gate = owner.gate(transfer.spec.constraints).also { if (transfer.spec.background != null) it.requireNetwork() },
            onSent = onSent,
            onWaiting = transfer::waitsForNetwork,
            onAdmitted = transfer::runs,
        ),
        signal,
    )

    private fun remaining(saved: Progress): Long {
        if (saved.deadlineAt == 0L) return 0
        val left = saved.deadlineAt - System.currentTimeMillis()
        if (left <= 0) throw failure(ModStatus.IO_ERROR, checkNotNull(Stopped(StopCause.TimedOut).message))
        return left
    }

    fun pause(id: String, done: (ByteArray?) -> Unit) = find(id).pause(done)

    fun cancel(id: String) = find(id).stop()

    fun list(owner: Session): List<TransferInfo> = all().map { it.info }.filter { it.sessionId == owner.id }

    /** Forgets the finished transfers of a background session once the app has stored their outcome. */
    fun acknowledge(backgroundId: String) {
        if (backgroundId.isBlank()) throw invalid("background_session_id is blank")
        lock.hold {
            byId.values.filter { it.spec.session.backgroundSessionId == backgroundId && !it.isActive }.forEach(::forget)
        }
    }

    fun byKey(key: String): Transfer? = all().firstOrNull { it.spec.key == key }

    private fun find(id: String) = lock.hold { byId[id] } ?: throw failure(ModStatus.NOT_FOUND, "no transfer '$id'")

    private fun all() = lock.hold { byId.values.toList() }

    private fun prune() {
        byId.values.filter { !it.isActive }.sortedBy { it.createdAt }.take(byId.size - MAX_TRACKED + 1).forEach(::forget)
    }

    /** Requires the lock. */
    private fun forget(transfer: Transfer) {
        if (byId[transfer.id] === transfer) byId.remove(transfer.id)
        session(transfer.info.sessionId)?.leave(transfer)
        if (transfer.spec.background != null) journal.delete(transfer.spec.key)
    }

    override fun onState(event: TransferStateEvent) = events.state(event)

    override fun onProgress(progress: TransferProgress) = events.progress(progress)

    override fun journal(transfer: Transfer, progress: Progress) = write(transfer.spec, progress)

    private fun write(spec: TransferSpec, progress: Progress) {
        try {
            journal.update(spec, progress)
        } catch (_: IOException) {
            // A full disk must not end the transfer; it only resumes from an older position.
        }
    }

    override fun onSettled(transfer: Transfer, scheduled: Boolean) {
        // A paused transfer stays with its session, which deletes the partial file when it closes.
        if (!transfer.isActive) session(transfer.info.sessionId)?.leave(transfer)
        if (scheduled && transfer.spec.background != null) background.cancel(transfer.spec)
    }

    private companion object {
        /** Owner of restored transfers whose background session has not been created again yet. */
        const val UNCLAIMED = -1L
        const val MAX_TRACKED = 256
        const val MAX_JOURNALED_BYTES = 1024 * 1024L
    }
}
