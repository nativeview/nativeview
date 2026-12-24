package io.github.nativeview.http.transfer

import io.github.nativeview.host.WireCodec
import io.github.nativeview.http.failure

/** What `resume_transfer` needs to continue a paused download, also in a later process. */
internal class ResumeToken(
    val url: String,
    /** A strong `ETag` or `Last-Modified` date; without one the download starts over. */
    val validator: String?,
    val bytes: Long,
    val tempPath: String,
    val destPath: String,
    val totalBytes: Long?,
) {
    fun encode(): ByteArray {
        val w = WireCodec.Writer()
        w.putU32(FORMAT)
        w.putStr(url)
        w.putStr(validator.orEmpty())
        w.putU64(bytes)
        w.putStr(tempPath)
        w.putStr(destPath)
        w.putI64(totalBytes ?: -1)
        return w.toByteArray()
    }

    companion object {
        /** `NVR1`: tells tokens of this engine from those of others. */
        private const val FORMAT = 0x3152_564E

        fun decode(token: ByteArray): ResumeToken {
            val r = WireCodec.Reader(token)
            if (r.remaining() < 4 || r.readU32() != FORMAT) throw malformed()
            val decoded = ResumeToken(
                url = r.readStr(),
                validator = r.readStr().ifEmpty { null },
                bytes = r.readU64(),
                tempPath = r.readStr(),
                destPath = r.readStr(),
                totalBytes = r.readI64().takeIf { it >= 0 },
            )
            r.requireEnd()
            if (decoded.url.isEmpty() || decoded.tempPath.isEmpty() || decoded.destPath.isEmpty() || decoded.bytes < 0) throw malformed()
            return decoded
        }

        private fun malformed() = failure(WireCodec.ModStatus.CODEC, "not a resume token of this engine")
    }
}
