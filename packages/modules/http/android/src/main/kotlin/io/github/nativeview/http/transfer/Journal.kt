package io.github.nativeview.http.transfer

import android.util.AtomicFile
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.http.replace
import io.github.nativeview.hybrid.DownloadRequest
import io.github.nativeview.hybrid.HttpDirectConstants
import io.github.nativeview.hybrid.HttpSessionConfig
import io.github.nativeview.hybrid.TransferInfo
import io.github.nativeview.hybrid.UploadRequest
import java.io.File
import java.io.IOException

/**
 * Background transfers on disk, so they outlive the process.
 *
 * Each has two files in app-private storage: its request and its progress. Requests may hold
 * credentials, which is why the directory is excluded from backups and why nothing but what
 * [TransferSpec.settled] keeps is left of them once the transfer will not run again.
 */
internal class Journal(private val directory: File) {
    fun create(spec: TransferSpec, progress: Progress) {
        try {
            request(spec.key).replace(encode(spec))
            update(spec, progress)
        } catch (e: IOException) {
            delete(spec.key)
            throw e
        }
    }

    private fun encode(spec: TransferSpec): ByteArray {
        val w = WireCodec.Writer()
        w.putU64(HttpDirectConstants.SCHEMA_HASH)
        when (val payload = spec.payload) {
            is Payload.Download -> {
                w.putU8(DOWNLOAD)
                payload.request.encodeWire(w)
                w.putStr(payload.temp.path)
            }
            is Payload.Upload -> {
                w.putU8(UPLOAD)
                payload.request.encodeWire(w)
            }
        }
        spec.session.encodeWire(w)
        return w.toByteArray()
    }

    fun update(spec: TransferSpec, progress: Progress) {
        val w = WireCodec.Writer()
        progress.info.encodeWire(w)
        w.putStr(progress.validator.orEmpty())
        w.putI64(progress.deadlineAt)
        w.putBool(progress.bodySent)
        w.putU32(progress.failures)
        w.putBool(progress.received)
        progress(spec.key).replace(w.toByteArray())
        if (progress.info.state in Transfer.settled) request(spec.key).replace(encode(spec.settled()))
    }

    fun delete(key: String) {
        request(key).delete()
        progress(key).delete()
    }

    /** Every readable entry. Entries of a version with another schema are dropped. */
    fun load(): List<Pair<TransferSpec, Progress>> {
        val files = directory.listFiles().orEmpty().sortedBy { it.lastModified() }
        val entries = files.filter { it.name.endsWith(REQUEST) }.mapNotNull { file ->
            try {
                read(file.name.removeSuffix(REQUEST))
            } catch (_: DirectException) {
                null
            } catch (_: IOException) {
                null
            }
        }
        // Damaged entries, and what a process left that died while it wrote or deleted one.
        val intact = entries.flatMapTo(HashSet()) { (spec, _) -> listOf(request(spec.key), progress(spec.key)).map { it.baseFile } }
        files.filterNot { it in intact }.forEach { it.delete() }
        return entries
    }

    private fun read(key: String): Pair<TransferSpec, Progress> {
        val content = request(key).readFully()
        val spec = decode(key, content)
        val progress = readProgress(key)
        if (progress.info.state in Transfer.settled) {
            // The process may have died before it removed the credentials.
            val settled = encode(spec.settled())
            if (!settled.contentEquals(content)) request(key).replace(settled)
        }
        return spec to progress
    }

    private fun decode(key: String, content: ByteArray): TransferSpec {
        val r = WireCodec.Reader(content)
        if (r.readU64() != HttpDirectConstants.SCHEMA_HASH) throw IOException("written for another schema")
        val payload = when (r.readU8()) {
            DOWNLOAD -> Payload.Download(DownloadRequest.decodeWire(r), File(r.readStr()))
            else -> Payload.Upload(UploadRequest.decodeWire(r))
        }
        return TransferSpec(key, payload, HttpSessionConfig.decodeWire(r)).also { r.requireEnd() }
    }

    private fun readProgress(key: String): Progress {
        val r = WireCodec.Reader(progress(key).readFully())
        return Progress(TransferInfo.decodeWire(r), r.readStr().ifEmpty { null }, r.readI64(), r.readBool(), r.readU32(), r.readBool())
            .also { r.requireEnd() }
    }

    private fun request(key: String) = AtomicFile(File(directory, key + REQUEST))

    private fun progress(key: String) = AtomicFile(File(directory, "$key.progress"))

    private companion object {
        const val DOWNLOAD = 0
        const val UPLOAD = 1
        const val REQUEST = ".request"
    }
}
