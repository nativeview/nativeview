package io.github.nativeview.clipboard

import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NvClipboardPolicy
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction

internal object Codecs {
    const val MAX_IMAGE_PNG_BYTES = NvClipboardPolicy.CLIPBOARD_MAX_IMAGE_PNG_BYTES
    const val MAX_FILE_LIST_COUNT = NvClipboardPolicy.CLIPBOARD_MAX_FILE_LIST_COUNT

    private val PNG_SIGNATURE = ByteArray(NvClipboardPolicy.CLIPBOARD_PNG_SIGNATURE.size) { i ->
        NvClipboardPolicy.CLIPBOARD_PNG_SIGNATURE[i].toByte()
    }

    private fun hexVal(b: Int): Int = when (b) {
        in '0'.code..'9'.code -> b - '0'.code
        in 'a'.code..'f'.code -> b - 'a'.code + 10
        in 'A'.code..'F'.code -> b - 'A'.code + 10
        else -> -1
    }

    fun decodeLocalFileUri(raw: String, errCode: Int): String {
        if (!raw.startsWith("file://", ignoreCase = true)) {
            throw WireCodec.DirectException(errCode, "expected file:// URI")
        }
        var rest = raw.substring(7)
        if (rest.startsWith("localhost/", ignoreCase = true)) {
            rest = rest.substring(9)
        } else if (!rest.startsWith("/")) {
            throw WireCodec.DirectException(errCode, "remote file:// host is not allowed")
        }
        val src = rest.toByteArray(Charsets.UTF_8)
        val out = ByteArrayOutputStream(src.size)
        var i = 0
        while (i < src.size) {
            val b = src[i].toInt() and 0xFF
            if (b == '%'.code) {
                if (i + 2 >= src.size) {
                    throw WireCodec.DirectException(errCode, "truncated percent-escape in file:// URI")
                }
                val hi = hexVal(src[i + 1].toInt() and 0xFF)
                val lo = hexVal(src[i + 2].toInt() and 0xFF)
                if (hi < 0 || lo < 0) {
                    throw WireCodec.DirectException(errCode, "invalid percent-escape in file:// URI")
                }
                val decoded = (hi shl 4) or lo
                if (decoded == 0) {
                    throw WireCodec.DirectException(errCode, "decoded file:// URI contains NUL byte")
                }
                out.write(decoded)
                i += 3
            } else if (b == 0) {
                throw WireCodec.DirectException(errCode, "file:// URI contains NUL byte")
            } else {
                out.write(b)
                i += 1
            }
        }
        val decoder = Charsets.UTF_8.newDecoder()
            .onMalformedInput(CodingErrorAction.REPORT)
            .onUnmappableCharacter(CodingErrorAction.REPORT)
        return try {
            decoder.decode(ByteBuffer.wrap(out.toByteArray())).toString()
        } catch (_: CharacterCodingException) {
            throw WireCodec.DirectException(errCode, "decoded file:// URI is not valid UTF-8")
        }
    }

    fun hasPngSignature(bytes: ByteArray): Boolean {
        if (bytes.size < PNG_SIGNATURE.size || bytes.size > MAX_IMAGE_PNG_BYTES) return false
        for (i in PNG_SIGNATURE.indices) {
            if (bytes[i] != PNG_SIGNATURE[i]) return false
        }
        return true
    }

    fun validatePng(png: ByteArray) {
        if (!hasPngSignature(png)) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "clipboard PNG must start with 8-byte PNG signature and be <= 64 MiB",
            )
        }
    }

    fun validateFiles(paths: List<String>) {
        if (paths.isEmpty() || paths.size > MAX_FILE_LIST_COUNT) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "clipboard file list must contain 1..=$MAX_FILE_LIST_COUNT paths",
            )
        }
        for (p in paths) {
            if (p.isEmpty() || p.indexOf('\u0000') >= 0) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.INVALID_ARG.code,
                    "clipboard file path must be non-empty and contain no NUL bytes",
                )
            }
        }
    }

    fun readBounded(stream: InputStream, maxBytes: Int): ByteArray {
        val out = ByteArrayOutputStream()
        val buf = ByteArray(16 * 1024)
        var total = 0
        while (true) {
            val n = stream.read(buf)
            if (n < 0) break
            total += n
            if (total > maxBytes) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.CODEC.code,
                    "clipboard payload exceeded $maxBytes bytes",
                )
            }
            out.write(buf, 0, n)
        }
        return out.toByteArray()
    }
}
