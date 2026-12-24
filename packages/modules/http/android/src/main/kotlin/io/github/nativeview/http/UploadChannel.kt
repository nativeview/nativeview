package io.github.nativeview.http

import io.github.nativeview.host.WireCodec.ModStatus
import okhttp3.MediaType
import okhttp3.RequestBody
import okio.BufferedSink

/**
 * Request body fed by `write_stream_chunk`.
 *
 * Chunks are sent in the order they were written. A write completes once its chunk fits the buffer,
 * so a producer that awaits each write never outruns the network.
 */
internal class UploadChannel(private val signal: StopSignal) : RequestBody() {
    private class Write(val data: ByteArray, val eof: Boolean, val done: (Int) -> Unit)

    private val lock = Monitor()
    private val accepted = ArrayDeque<ByteArray>()
    private val waiting = ArrayDeque<Write>()
    private var bufferedBytes = 0L
    private var ended = false
    private var closed = false

    override fun contentType(): MediaType? = null

    override fun isOneShot() = true

    /** Calls [done] exactly once with an `NvModStatus` code, never while holding the lock. */
    fun write(data: ByteArray, eof: Boolean, done: (Int) -> Unit) {
        val status = lock.hold {
            when {
                closed -> ModStatus.CANCELLED
                ended -> ModStatus.INVALID_ARG
                waiting.isEmpty() && (data.isEmpty() || bufferedBytes < BUFFER_BYTES) -> {
                    ended = eof
                    accept(data)
                    ModStatus.OK
                }
                waiting.size >= MAX_WAITING_WRITES -> ModStatus.IO_ERROR
                else -> {
                    ended = eof
                    waiting.addLast(Write(data, eof, done))
                    null
                }
            }
        }
        status?.let { done(it.code) }
    }

    override fun writeTo(sink: BufferedSink) {
        while (true) {
            sink.write(next() ?: return)
            sink.flush()
        }
    }

    /** Refuses further writes and fails those still waiting. */
    fun close() {
        val dropped = lock.hold {
            closed = true
            accepted.clear()
            lock.wakeAll()
            waiting.toList().also { waiting.clear() }
        }
        dropped.forEach { it.done(ModStatus.CANCELLED.code) }
    }

    private fun next(): ByteArray? {
        val promoted = ArrayList<Write>()
        val chunk = lock.hold {
            while (accepted.isEmpty() && !ended && !closed) lock.await()
            if (closed) throw Stopped(signal.cause ?: StopCause.Cancelled)
            val head = accepted.removeFirstOrNull()
            bufferedBytes -= head?.size ?: 0
            while (waiting.isNotEmpty() && (waiting.first().data.isEmpty() || bufferedBytes < BUFFER_BYTES)) {
                val write = waiting.removeFirst()
                accept(write.data)
                promoted += write
            }
            head
        }
        promoted.forEach { it.done(ModStatus.OK.code) }
        return chunk
    }

    private fun accept(data: ByteArray) {
        if (data.isNotEmpty()) {
            accepted.addLast(data)
            bufferedBytes += data.size
        }
        lock.wakeAll()
    }

    private companion object {
        const val BUFFER_BYTES = 256 * 1024L
        const val MAX_WAITING_WRITES = 1024
    }
}
