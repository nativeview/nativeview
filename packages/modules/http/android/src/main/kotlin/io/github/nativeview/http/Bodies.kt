package io.github.nativeview.http

import io.github.nativeview.hybrid.HttpBodySource
import io.github.nativeview.hybrid.HttpMultipartPart
import io.github.nativeview.hybrid.HttpMultipartSource
import okhttp3.Headers
import okhttp3.MediaType
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.MultipartBody
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import okio.Buffer
import okio.BufferedSink
import okio.FileSystem
import okio.ForwardingSink
import okio.Path.Companion.toPath
import okio.Sink
import okio.buffer
import java.io.FileNotFoundException
import java.io.IOException
import java.util.UUID

/** Turns spec body sources into OkHttp bodies that stream files from disk. */
internal object Bodies {
    /** Printable ASCII without quotes: it ends up in a header and between the parts. */
    private val boundaryRule = Regex("[ !#-~]{1,70}")

    /** Returns `null` when there is nothing to send. [channel] backs [HttpBodySource.Stream]. */
    fun prepare(inline: ByteArray, source: HttpBodySource?, channel: UploadChannel? = null): RequestBody? {
        if (inline.isNotEmpty() && source != null) throw invalid("body and body_source are mutually exclusive")
        return when (source) {
            null -> inline.takeIf { it.isNotEmpty() }?.toRequestBody()
            HttpBodySource.Empty -> null
            is HttpBodySource.Bytes -> source.value.takeIf { it.isNotEmpty() }?.toRequestBody()
            is HttpBodySource.File -> FileSlice.open(source.path, source.offset, source.length, null)
            is HttpBodySource.Multipart -> multipart(source.boundary, source.parts)
            HttpBodySource.Stream -> channel ?: throw invalid("a pushed body needs open_stream")
        }
    }

    private fun multipart(boundary: String?, parts: List<HttpMultipartPart>): RequestBody {
        if (parts.isEmpty()) throw invalid("a multipart body needs at least one part")
        if (boundary != null && !boundaryRule.matches(boundary)) throw invalid("invalid multipart boundary")
        val body = MultipartBody.Builder(boundary ?: UUID.randomUUID().toString()).setType(MultipartBody.FORM)
        for (part in parts) {
            if (part.name.isEmpty()) throw invalid("a multipart part needs a name")
            val type = part.contentType?.let { it.toMediaTypeOrNull() ?: throw invalid("invalid part content type '$it'") }
            val disposition = buildString {
                append("form-data; name=\"").append(quoted(part.name)).append('"')
                part.filename?.let { append("; filename=\"").append(quoted(it)).append('"') }
            }
            val headers = Headers.Builder().addUnsafeNonAscii("Content-Disposition", disposition)
            var headerType: MediaType? = null
            for (header in part.headers) {
                RequestRules.validate(header)
                when (header.name.lowercase()) {
                    "content-disposition", "content-length" -> Unit
                    "content-type" -> headerType = header.value.toMediaTypeOrNull()
                    else -> headers.addUnsafeNonAscii(header.name, header.value)
                }
            }
            val payload = when (val source = part.source) {
                is HttpMultipartSource.Bytes -> source.value.toRequestBody(type ?: headerType)
                is HttpMultipartSource.File -> FileSlice.open(source.path, source.offset, source.length, type ?: headerType)
            }
            body.addPart(headers.build(), payload)
        }
        return body.build()
    }

    /** Escapes a quoted parameter the way browsers encode form data. */
    private fun quoted(raw: String) =
        raw.replace("\"", "%22").replace("\r", "%0D").replace("\n", "%0A").replace("\u0000", "")
}

/** Part of a file, read while it is sent. */
private class FileSlice(
    private val path: String,
    private val offset: Long,
    private val length: Long,
    private val type: MediaType?,
) : RequestBody() {
    override fun contentType() = type

    override fun contentLength() = length

    override fun writeTo(sink: BufferedSink) {
        FileSystem.SYSTEM.openReadOnly(path.toPath()).use { handle ->
            handle.source(offset).use { source ->
                val chunk = Buffer()
                var left = length
                while (left > 0) {
                    val count = source.read(chunk, minOf(left, CHUNK_BYTES))
                    if (count < 0) throw IOException("'$path' became shorter while it was sent")
                    sink.write(chunk, count)
                    left -= count
                }
            }
        }
    }

    companion object {
        const val CHUNK_BYTES = 64 * 1024L

        fun open(path: String, offset: Long, length: Long?, type: MediaType?): FileSlice {
            if (path.isEmpty()) throw invalid("a file body needs a path")
            val metadata = FileSystem.SYSTEM.metadataOrNull(path.toPath()) ?: throw FileNotFoundException("no file at '$path'")
            if (!metadata.isRegularFile) throw invalid("'$path' is not a regular file")
            val available = (metadata.size ?: 0L) - offset
            // Offsets and lengths are u64 in the spec, so huge values arrive negative.
            if (offset < 0 || available < 0) throw invalid("offset is beyond the end of '$path'")
            if (length != null && (length < 0 || length > available)) throw invalid("slice is beyond the end of '$path'")
            return FileSlice(path, offset, length ?: available, type)
        }
    }
}

/** Adapts a prepared body to one request: progress, retries, and a caller-chosen `Content-Type`. */
internal class OutgoingBody(
    private val body: RequestBody,
    private val keepCallerType: Boolean,
    /** OkHttp may send the body again after a lost connection. */
    private val repeatable: Boolean,
    private val onSent: ((Long) -> Unit)?,
) : RequestBody() {
    override fun contentType(): MediaType? = if (keepCallerType) null else body.contentType()

    override fun contentLength() = body.contentLength()

    override fun isOneShot() = !repeatable || body.isOneShot()

    override fun writeTo(sink: BufferedSink) {
        val report = onSent ?: return body.writeTo(sink)
        val counting = Counting(sink, report).buffer()
        body.writeTo(counting)
        counting.emit()
    }

    private class Counting(sink: Sink, private val report: (Long) -> Unit) : ForwardingSink(sink) {
        private var sent = 0L

        override fun write(source: Buffer, byteCount: Long) {
            super.write(source, byteCount)
            sent += byteCount
            report(sent)
        }
    }
}
