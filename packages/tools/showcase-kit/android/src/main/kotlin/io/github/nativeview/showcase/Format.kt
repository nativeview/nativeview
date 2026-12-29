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

/** Formatted Direct-FFI failure fields produced by [recordDirectError] for Android showcase models. */
data class DirectErrorSummary(
    val statusCode: Int,
    val statusName: String,
    val detail: String,
    val statusLine: String,
    val logLine: String,
)

/**
 * Formats a [DirectException] for [action] (optionally prefixed with [scope], e.g. a driver mode),
 * calling [WireCodec.ModStatus.fromCode] once and omitting `: null` when [DirectException.message]
 * is absent or blank. Appends the error line to [log] when provided.
 */
fun recordDirectError(
    action: String,
    error: DirectException,
    log: BoundedLog<ResultLogEntry>? = null,
    scope: String? = null,
): DirectErrorSummary {
    val code = error.statusCode()
    val name = WireCodec.ModStatus.fromCode(code).name
    val label = "$name ($code)"
    val msg = error.message?.takeIf { it.isNotBlank() }
    val detail = if (msg != null) "$label: $msg" else label
    val statusLine = "$action failed: $name"
    val prefix = if (!scope.isNullOrBlank()) "ERR [$scope] " else "ERR "
    val logLine = "$prefix$action -> $label"
    log?.record(logLine, isError = true)
    return DirectErrorSummary(code, name, detail, statusLine, logLine)
}
