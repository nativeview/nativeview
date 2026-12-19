package io.github.nativeview.clipboard.example

import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.NvClipboardPolicy
import java.io.ByteArrayOutputStream
import java.util.zip.Adler32
import java.util.zip.CRC32

enum class ValidationProbe(val tagKey: String, val label: String) {
    EmbeddedNulText("EmbeddedNulText", "Probe: Embedded NUL"),
    BadPngHeader("BadPngHeader", "Probe: Bad PNG Header"),
    EmptyFileList("EmptyFileList", "Probe: Empty File List"),
    EmptyRichPayload("EmptyRichPayload", "Probe: Empty Rich"),
    NulFilePath("NulFilePath", "Probe: NUL File Path"),
    TooManyFiles("TooManyFiles", "Probe: Over File Cap"),
}

object Payloads {
    fun policySummary(): String {
        val sigLen = NvClipboardPolicy.CLIPBOARD_PNG_SIGNATURE.size
        val maxPngMib = NvClipboardPolicy.CLIPBOARD_MAX_IMAGE_PNG_BYTES / (1024 * 1024)
        val maxFiles = NvClipboardPolicy.CLIPBOARD_MAX_FILE_LIST_COUNT
        return "Policy (NvClipboardPolicy): PNG sig=${sigLen}B | maxPNG=${maxPngMib} MiB (${NvClipboardPolicy.CLIPBOARD_MAX_IMAGE_PNG_BYTES} B) | maxFiles=$maxFiles"
    }

    /**
     * Builds a valid 1x1 RGB PNG starting from the single-source [NvClipboardPolicy.CLIPBOARD_PNG_SIGNATURE].
     */
    fun makeSamplePngBytes(r: Int = 0x25, g: Int = 0x63, b: Int = 0xEB): ByteArray {
        val out = ByteArrayOutputStream()
        for (sigByte in NvClipboardPolicy.CLIPBOARD_PNG_SIGNATURE) {
            out.write(sigByte and 0xFF)
        }
        val ihdr = byteArrayOf(
            0, 0, 0, 1,
            0, 0, 0, 1,
            8, 2, 0, 0, 0,
        )
        writeChunk(out, "IHDR", ihdr)

        val scanline = byteArrayOf(0, r.toByte(), g.toByte(), b.toByte())
        val adler = Adler32().apply { update(scanline) }.value
        val idat = byteArrayOf(
            0x78, 0x01, 0x01, 0x04, 0x00, 0xFB.toByte(), 0xFF.toByte(),
            scanline[0], scanline[1], scanline[2], scanline[3],
            ((adler ushr 24) and 0xFF).toByte(),
            ((adler ushr 16) and 0xFF).toByte(),
            ((adler ushr 8) and 0xFF).toByte(),
            (adler and 0xFF).toByte(),
        )
        writeChunk(out, "IDAT", idat)
        writeChunk(out, "IEND", ByteArray(0))
        return out.toByteArray()
    }

    fun formatDirectError(error: Throwable): String {
        if (error is DirectException) {
            val statusName = WireCodec.ModStatus.entries
                .firstOrNull { it.code == error.statusCode() }
                ?.name
                ?: "STATUS_${error.statusCode()}"
            val detail = error.message?.takeIf { it.isNotBlank() }
            return if (detail != null) "$statusName: $detail" else statusName
        }
        return error.message ?: error.javaClass.simpleName
    }

    private fun writeChunk(out: ByteArrayOutputStream, type: String, data: ByteArray) {
        val typeBytes = type.toByteArray(Charsets.US_ASCII)
        writeIntBe(out, data.size)
        out.write(typeBytes)
        out.write(data)
        val crc = CRC32().apply {
            update(typeBytes)
            update(data)
        }.value
        writeIntBe(out, crc.toInt())
    }

    private fun writeIntBe(out: ByteArrayOutputStream, value: Int) {
        out.write((value ushr 24) and 0xFF)
        out.write((value ushr 16) and 0xFF)
        out.write((value ushr 8) and 0xFF)
        out.write(value and 0xFF)
    }
}
