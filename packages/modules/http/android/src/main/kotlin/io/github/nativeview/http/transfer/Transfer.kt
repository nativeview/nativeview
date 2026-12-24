package io.github.nativeview.http.transfer

import io.github.nativeview.http.Monitor
import io.github.nativeview.http.NotAdmitted
import io.github.nativeview.http.OrderedEvents
import io.github.nativeview.http.Session
import io.github.nativeview.http.StopCause
import io.github.nativeview.http.StopSignal
import io.github.nativeview.http.Stoppable
import io.github.nativeview.http.hold
import io.github.nativeview.http.holdAwake
import io.github.nativeview.http.unsupported
import io.github.nativeview.hybrid.BackgroundTransferOptions
import io.github.nativeview.hybrid.DownloadRequest
import io.github.nativeview.hybrid.HttpBodySource
import io.github.nativeview.hybrid.HttpNetworkConstraints
import io.github.nativeview.hybrid.HttpSessionConfig
import io.github.nativeview.hybrid.HttpTransactionMetrics
import io.github.nativeview.hybrid.HttpTransferMode
import io.github.nativeview.hybrid.HttpTransferState
import io.github.nativeview.hybrid.NvHttpPolicy
import io.github.nativeview.hybrid.TransferInfo
import io.github.nativeview.hybrid.TransferProgress
import io.github.nativeview.hybrid.TransferStateEvent
import io.github.nativeview.hybrid.UploadRequest
import java.io.File
import java.io.IOException
import java.net.UnknownServiceException
import java.util.concurrent.TimeUnit

/** What a transfer moves. */
internal sealed interface Payload {
    /** [temp] receives the bytes until the download is complete. */
    class Download(val request: DownloadRequest, val temp: File) : Payload

    class Upload(val request: UploadRequest) : Payload
}

/** Everything about a transfer that never changes. */
internal class TransferSpec(
    /** Names the journal entry and the scheduled work; unlike the id it is never reused. */
    val key: String,
    val payload: Payload,
    val session: HttpSessionConfig,
) {
    private val mode = when (payload) {
        is Payload.Download -> payload.request.mode
        is Payload.Upload -> payload.request.mode
    }
    val background: BackgroundTransferOptions? = (mode as? HttpTransferMode.Background)?.value
    val constraints: HttpNetworkConstraints = when (payload) {
        is Payload.Download -> payload.request.constraints
        is Payload.Upload -> payload.request.constraints
    } ?: session.constraints
    val timeoutMs = when (payload) {
        is Payload.Download -> payload.request.timeoutMs
        is Payload.Upload -> payload.request.timeoutMs
    }
    val delivery = (payload as? Payload.Download)?.let { Delivery(it, key) }

    /** Enough to list a transfer that never runs again, without its credentials and bodies. */
    fun settled() = TransferSpec(
        key,
        when (payload) {
            is Payload.Download -> Payload.Download(payload.request.copy(headers = emptyList()), payload.temp)
            is Payload.Upload -> Payload.Upload(payload.request.copy(headers = emptyList(), body = HttpBodySource.Empty))
        },
        Session.standardConfig.copy(backgroundSessionId = session.backgroundSessionId),
    )
}

/** The changing part of a transfer, journaled for background transfers. */
internal data class Progress(
    val info: TransferInfo,
    /** Strong validator of the bytes already in the partial file. */
    val validator: String? = null,
    /** Unix milliseconds at which the total limit ends; `0` before the first run or without a limit. */
    val deadlineAt: Long = 0,
    /** The whole upload was sent, so a missing response does not mean the server missed it. */
    val bodySent: Boolean = false,
    /** Lost connections since the transfer last moved a byte. */
    val failures: Int = 0,
    /** The whole file arrived and was verified; only moving it to its destination may be missing. */
    val received: Boolean = false,
)

/** Where a transfer reports what happens to it. */
internal interface TransferObserver {
    fun onState(event: TransferStateEvent)

    fun onProgress(progress: TransferProgress)

    /** Called with the transfer's lock held, so entries are written in order. */
    fun journal(transfer: Transfer, progress: Progress)

    /** The transfer finished or paused. [scheduled] tells that it did so while it was not running. */
    fun onSettled(transfer: Transfer, scheduled: Boolean)
}

/** One download or upload and its state machine. */
internal class Transfer(val spec: TransferSpec, initial: Progress, private val observer: TransferObserver) : Stoppable {
    private val lock = Monitor()
    private val events = OrderedEvents()
    private val pauses = mutableListOf<(ByteArray?) -> Unit>()

    /** Set while a run is in progress. */
    private var run: StopSignal? = null

    /** Shows the progress of the current run in the system notification. */
    private var onShown: ((TransferInfo) -> Unit)? = null
    private var progress = initial
    private var handedOver = false

    /** Set with the lock held, so a run that is just ending cannot miss it. */
    private var cancelled = false
    private var reportedAt = 0L
    private var reportedBytes = initial.info.bytesTransferred

    val id: String get() = info.transferId
    val info: TransferInfo get() = lock.hold { progress.info }
    val saved: Progress get() = lock.hold { progress }
    val isActive: Boolean get() = info.state !in finished
    val wantsToRun: Boolean get() = info.state !in settled
    val temp: File? get() = (spec.payload as? Payload.Download)?.temp
    val createdAt = System.nanoTime()

    /** Announces an accepted transfer. */
    fun accept() {
        events.open()
    }

    init {
        if (initial.info.state == HttpTransferState.Queued) post(initial.info, null)
    }

    /**
     * Starts a run that [signal] ends, once the previous one has. `WorkManager` may start a worker
     * while the last one's run is still stopping. False when the transfer no longer wants to run or
     * [signal] was raised before.
     */
    fun begin(signal: StopSignal, onShown: ((TransferInfo) -> Unit)?): Boolean = lock.holdAwake(signal) {
        while (run != null && signal.cause == null) lock.await()
        if (signal.cause != null || progress.info.state in settled) return false
        val now = System.currentTimeMillis()
        if (spec.timeoutMs != 0 && progress.deadlineAt == 0L) {
            progress = progress.copy(deadlineAt = now + (spec.timeoutMs.toLong() and 0xFFFF_FFFFL))
        }
        enter(HttpTransferState.Running)
        run = signal
        this.onShown = onShown
        true
    }

    /** Ends a run with its [error], if any. Returns true when the transfer should run again later. */
    fun conclude(signal: StopSignal, error: Throwable?, metrics: HttpTransactionMetrics?): Boolean {
        val waiting: List<(ByteArray?) -> Unit>
        val again: Boolean
        lock.hold {
            run = null
            onShown = null
            lock.wakeAll()
            val reason = if (cancelled) StopCause.Cancelled else signal.cause
            // Stopping surfaces as an I/O error; anything else is a verdict about the transfer itself.
            val interrupted = error is IOException && error !is UnknownServiceException
            val pausing = reason == StopCause.Paused || pauses.isNotEmpty()
            // Waiting for a permitted network is no failure, however long it takes.
            val lost = reason == null && error !is NotAdmitted
            val retries = reason == StopCause.Suspended ||
                (reason == null && spec.background != null && (!lost || progress.failures < MAX_FAILURES))
            again = interrupted && reason != StopCause.Cancelled && !pausing && retries
            when {
                error == null -> enter(HttpTransferState.Completed, metrics = metrics)
                reason == StopCause.Cancelled -> discard(HttpTransferState.Cancelled, metrics = metrics)
                interrupted && pausing -> enter(HttpTransferState.Paused, metrics = metrics)
                again -> {
                    if (lost) progress = progress.copy(failures = progress.failures + 1)
                    enter(HttpTransferState.WaitingForConnectivity)
                }
                else -> discard(HttpTransferState.Failed, error.message ?: error.javaClass.simpleName, metrics)
            }
            waiting = pauses.toList()
            pauses.clear()
        }
        if (!again) observer.onSettled(this, scheduled = false)
        val token = token()
        waiting.forEach { it(token) }
        return again
    }

    /** Cancels the transfer and deletes its partial file, whatever it is doing. */
    override fun stop() {
        val signal = lock.hold {
            cancelled = true
            if (run == null && !handedOver && progress.info.state !in finished) discard(HttpTransferState.Cancelled)
            run
        }
        signal?.stop() ?: observer.onSettled(this, scheduled = true)
    }

    /** Calls [done] with the resume token once the transfer has paused, or with `null` if it ended first. */
    fun pause(done: (ByteArray?) -> Unit) {
        if (spec.payload is Payload.Upload) throw unsupported("uploads cannot be resumed, so they cannot be paused")
        val signal = lock.hold {
            if (run != null) {
                pauses += done
            } else if (progress.info.state !in settled) {
                enter(HttpTransferState.Paused)
            }
            run
        }
        if (signal != null) return signal.raise(StopCause.Paused)
        observer.onSettled(this, scheduled = true)
        done(token())
    }

    /** Gives the partial file of a paused transfer to its successor. False when it is no longer paused. */
    fun handOver(): Boolean = lock.hold {
        val paused = progress.info.state == HttpTransferState.Paused && !handedOver
        if (paused) handedOver = true
        paused
    }

    fun adopt(sessionId: Long) = lock.hold {
        progress = progress.copy(info = progress.info.copy(sessionId = sessionId))
    }

    fun waitsForNetwork() = lock.hold { if (run != null) enter(HttpTransferState.WaitingForConnectivity) }

    fun runs() = lock.hold {
        if (run != null && progress.info.state != HttpTransferState.Running) enter(HttpTransferState.Running)
    }

    /** Records the payload's validator and size, known once the server has answered. */
    fun describe(validator: String?, status: Int, bytes: Long, total: Long?) = lock.hold {
        val info = progress.info.copy(statusCode = status, bytesTransferred = bytes, totalBytes = total)
        progress = progress.copy(info = info, validator = validator)
        journal()
    }

    fun answered(status: Int) = lock.hold { progress = progress.copy(info = progress.info.copy(statusCode = status)) }

    fun sent() = lock.hold {
        progress = progress.copy(bodySent = true)
        journal()
    }

    fun received() = lock.hold {
        progress = progress.copy(received = true)
        journal()
    }

    /** Journals how far the partial file reaches. */
    fun checkpoint() = lock.hold { journal() }

    /** Counts moved bytes, reporting them no more often than the policy allows. */
    fun moved(bytes: Long, total: Long?, force: Boolean = false) {
        val (show, shown) = lock.hold {
            val info = progress.info.copy(bytesTransferred = bytes, totalBytes = total ?: progress.info.totalBytes)
            progress = progress.copy(info = info, failures = 0)
            val now = System.nanoTime()
            val due = reportedAt == 0L ||
                TimeUnit.NANOSECONDS.toMillis(now - reportedAt) >= NvHttpPolicy.PROGRESS_MIN_INTERVAL_MS ||
                bytes - reportedBytes >= NvHttpPolicy.PROGRESS_MIN_BYTES_DELTA
            if (!due && !force) return
            reportedAt = now
            reportedBytes = bytes
            events.post { observer.onProgress(TransferProgress(info.transferId, bytes, info.totalBytes)) }
            onShown to info
        }
        show?.invoke(shown)
    }

    private fun token(): ByteArray? = lock.hold {
        val download = spec.payload as? Payload.Download
        if (download == null || progress.info.state != HttpTransferState.Paused) return null
        ResumeToken(
            url = download.request.url,
            validator = progress.validator,
            bytes = progress.info.bytesTransferred,
            tempPath = download.temp.path,
            destPath = download.request.destPath,
            totalBytes = progress.info.totalBytes,
        ).encode()
    }

    private fun discard(state: HttpTransferState, message: String? = null, metrics: HttpTransactionMetrics? = null) {
        spec.delivery?.discard()
        enter(state, message, metrics)
    }

    /** Requires the lock. */
    private fun enter(state: HttpTransferState, message: String? = null, metrics: HttpTransactionMetrics? = null) {
        val info = progress.info.copy(state = state, errorMessage = message)
        progress = progress.copy(info = info)
        journal()
        post(info, metrics)
    }

    private fun journal() {
        if (spec.background != null) observer.journal(this, progress)
    }

    private fun post(info: TransferInfo, metrics: HttpTransactionMetrics?) {
        val event = TransferStateEvent(info.transferId, info.state, info.statusCode, info.errorMessage, metrics)
        events.post { observer.onState(event) }
    }

    companion object {
        /** Lost connections in a row before a background transfer gives up. */
        private const val MAX_FAILURES = 5
        val finished = setOf(HttpTransferState.Completed, HttpTransferState.Failed, HttpTransferState.Cancelled)

        /** States in which a transfer never runs again. A paused one hands its file to a new transfer. */
        val settled = finished + HttpTransferState.Paused
    }
}
