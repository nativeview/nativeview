package io.github.nativeview.http.transfer

import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.http.Exchange
import io.github.nativeview.http.StopSignal
import io.github.nativeview.http.failure
import io.github.nativeview.http.httpDate
import io.github.nativeview.http.value
import io.github.nativeview.hybrid.HttpConflictPolicy
import io.github.nativeview.hybrid.HttpHeader
import okhttp3.Response
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.RandomAccessFile
import java.security.MessageDigest
import java.util.concurrent.TimeUnit

/** One run of a download: continues its partial file and moves it into place once it is complete. */
internal class Download(private val transfer: Transfer, private val payload: Payload.Download, private val signal: StopSignal) {
    private val request = payload.request
    private val dest = File(request.destPath)
    private val validator = transfer.saved.validator

    /** Bytes that need not be requested again. Without a validator nothing proves they still match. */
    private val offset = if (validator == null) 0L else minOf(transfer.info.bytesTransferred, payload.temp.length())

    fun headers(): List<HttpHeader> = buildList {
        add(HttpHeader("Accept-Encoding", "identity"))
        if (offset > 0) {
            add(HttpHeader("Range", "bytes=$offset-"))
            add(HttpHeader("If-Range", checkNotNull(validator)))
        }
    }

    fun checkDestination() {
        if (request.conflictPolicy == HttpConflictPolicy.FailIfExists && dest.exists()) throw verdict(DEST_EXISTS)
    }

    fun receive(response: Response) {
        transfer.answered(response.code)
        val headers = Exchange.headers(response)
        val length = checkNotNull(response.body).contentLength().takeIf { it >= 0 }
        val start: Long
        val total: Long?
        when (response.code) {
            206 -> {
                val range = ContentRange.parse(headers.value("Content-Range")) ?: throw verdict("HTTP 206 without a valid Content-Range")
                total = check(range, headers)
                start = offset
            }
            in 200..299 -> {
                // The server sends the whole file, so the partial one is of no use.
                start = 0
                total = length
            }
            416 -> throw verdict("HTTP 416 Range Not Satisfiable")
            else -> throw verdict("HTTP ${response.code}")
        }
        transfer.describe(strongValidator(headers) ?: validator.takeIf { start > 0 }, response.code, start, total)
        write(response, start, total)
    }

    /** Returns the file's size when the range runs from the partial file's end to the very last byte. */
    private fun check(range: ContentRange, headers: List<HttpHeader>): Long {
        if (range.start != offset) throw verdict("HTTP 206 starts at byte ${range.start} instead of $offset")
        val known = transfer.info.totalBytes.takeIf { offset > 0 }
        val total = range.total ?: known ?: throw verdict("HTTP 206 does not tell the size of the file")
        if (known != null && total != known) throw verdict("the file has $total bytes now instead of $known")
        if (range.end != total - 1) throw verdict("HTTP 206 ends at byte ${range.end} of $total")
        val etag = headers.value("ETag")
        if (offset > 0 && validator?.startsWith('"') == true && etag != null && etag != validator) {
            throw verdict("HTTP 206 belongs to another version of the file")
        }
        return total
    }

    private fun write(response: Response, start: Long, total: Long?) {
        val digest = request.expectedSha256?.let { MessageDigest.getInstance("SHA-256") }
        val source = checkNotNull(response.body).byteStream()
        val buffer = ByteArray(CHUNK_BYTES)
        var written = start
        onDisk { payload.temp.absoluteFile.parentFile?.mkdirs() }
        onDisk { RandomAccessFile(payload.temp, "rw") }.use { file ->
            onDisk { file.setLength(start) }
            if (digest != null) hashPrefix(file, start, buffer, digest)
            onDisk { file.seek(start) }
            transfer.moved(written, total, force = true)
            var savedAt = System.nanoTime()
            var savedBytes = written
            while (true) {
                val count = source.read(buffer)
                signal.check()
                if (count < 0) break
                onDisk { file.write(buffer, 0, count) }
                digest?.update(buffer, 0, count)
                written += count
                transfer.moved(written, total)
                val aged = System.nanoTime() - savedAt >= CHECKPOINT_NANOS || written - savedBytes >= CHECKPOINT_BYTES
                if (aged && transfer.spec.background != null) {
                    onDisk { file.fd.sync() }
                    transfer.checkpoint()
                    savedAt = System.nanoTime()
                    savedBytes = written
                }
            }
            onDisk { file.fd.sync() }
        }
        if (total != null && written != total) throw IOException("the connection ended at byte $written of $total")
        if (digest != null && !digest.digest().contentEquals(request.expectedSha256)) throw verdict("the SHA-256 digest does not match")
        transfer.moved(written, written, force = true)
    }

    private fun hashPrefix(file: RandomAccessFile, length: Long, buffer: ByteArray, digest: MessageDigest) {
        var left = length
        onDisk { file.seek(0) }
        while (left > 0) {
            signal.check()
            val count = onDisk { file.read(buffer, 0, minOf(left, buffer.size.toLong()).toInt()) }
            if (count < 0) throw verdict("the partial file became shorter")
            digest.update(buffer, 0, count)
            left -= count
        }
    }

    /** Moves the finished file into place. A stop that arrives from here on is too late. */
    fun finish() {
        val temp = beside()
        signal.seal()
        try {
            move(temp)
        } catch (e: Exception) {
            temp.delete()
            throw e
        }
    }

    private fun move(temp: File) {
        // Renaming a file over an empty directory replaces it on some systems.
        if (dest.isDirectory) throw verdict("the destination is a directory")
        if (request.conflictPolicy == HttpConflictPolicy.FailIfExists) {
            // Creating the file claims the name atomically. A hard link would too, but Android
            // forbids those to apps, and exFAT storage has none.
            if (!onDisk { dest.createNewFile() }) throw verdict(DEST_EXISTS)
            if (!temp.renameTo(dest)) {
                dest.delete()
                throw verdict(NOT_MOVED)
            }
        } else if (!temp.renameTo(dest)) {
            throw verdict(NOT_MOVED)
        }
    }

    /** The complete file in the destination's directory, because a rename cannot cross file systems. */
    private fun beside(): File {
        val directory = dest.absoluteFile.parentFile
        if (payload.temp.absoluteFile.parentFile == directory) return payload.temp
        val copy = File("${dest.path}.nvpart.${transfer.spec.key}")
        try {
            onDisk {
                directory?.mkdirs()
                payload.temp.inputStream().use { input ->
                    FileOutputStream(copy).use { output ->
                        val buffer = ByteArray(CHUNK_BYTES)
                        while (true) {
                            val count = input.read(buffer)
                            if (count < 0) break
                            if (signal.cause != null) break
                            output.write(buffer, 0, count)
                        }
                        output.fd.sync()
                    }
                }
            }
            signal.check()
        } catch (e: Exception) {
            copy.delete()
            throw e
        }
        payload.temp.delete()
        return copy
    }

    /** A strong validator as RFC 9110 defines it; weak ones never match `If-Range`. */
    private fun strongValidator(headers: List<HttpHeader>): String? {
        headers.value("ETag")?.trim()?.takeIf { it.startsWith('"') }?.let { return it }
        val modified = headers.value("Last-Modified") ?: return null
        val changed = httpDate(modified) ?: return null
        val sent = headers.value("Date")?.let(::httpDate) ?: return null
        return modified.takeIf { sent - changed >= 1000 }
    }

    private companion object {
        const val DEST_EXISTS = "the destination file already exists"
        const val NOT_MOVED = "the finished file could not be moved to its destination"
        const val CHUNK_BYTES = 64 * 1024
        const val CHECKPOINT_BYTES = 8L * 1024 * 1024
        val CHECKPOINT_NANOS = TimeUnit.SECONDS.toNanos(2)

        /** Ends the transfer; connection errors stay [IOException]s, which a background transfer retries. */
        fun verdict(message: String) = failure(ModStatus.IO_ERROR, message)

        inline fun <T> onDisk(action: () -> T): T = try {
            action()
        } catch (e: IOException) {
            throw verdict("the file could not be written: ${e.message}")
        }
    }
}

/** `Content-Range: bytes <start>-<end>/<total or *>`. */
internal class ContentRange private constructor(val start: Long, val end: Long, val total: Long?) {
    companion object {
        private val pattern = Regex("""\s*bytes\s+(\d{1,18})-(\d{1,18})/(\d{1,18}|\*)\s*""", RegexOption.IGNORE_CASE)

        fun parse(value: String?): ContentRange? {
            val (start, end, total) = pattern.matchEntire(value ?: return null)?.destructured ?: return null
            val range = ContentRange(start.toLong(), end.toLong(), total.toLongOrNull())
            return range.takeIf { it.start <= it.end && (it.total == null || it.end < it.total) }
        }
    }
}
