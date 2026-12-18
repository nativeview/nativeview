package io.github.nativeview.showcase

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec

/** Space-separated uppercase hex bytes, `(empty)` for none. */
fun formatHex(bytes: ByteArray): String {
    if (bytes.isEmpty()) return "(empty)"
    return bytes.joinToString(" ") { b -> String.format("%02X", b.toInt() and 0xFF) }
}

/** The [WireCodec.ModStatus] name of [code], `STATUS_<code>` when unknown. */
fun statusName(code: Int): String =
    WireCodec.ModStatus.entries.firstOrNull { it.code == code }?.name ?: "STATUS_$code"

/** `STATUS: detail` for a Direct-FFI failure, else the error's message or class name. */
fun formatDirectError(error: Throwable): String {
    if (error is DirectException) {
        val status = statusName(error.statusCode())
        val detail = error.message?.takeIf { it.isNotBlank() }
        return if (detail != null) "$status: $detail" else status
    }
    return error.message ?: error.javaClass.simpleName
}
