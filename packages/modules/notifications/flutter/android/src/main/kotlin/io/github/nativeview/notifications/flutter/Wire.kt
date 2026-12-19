package io.github.nativeview.notifications.flutter

import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException

/** `NV_<status>` error code shared with `nvMapPlatformException` on the Dart side. */
internal fun nvErrorCode(status: Int): String = "NV_$status"

internal fun directError(status: WireCodec.ModStatus, message: String) =
    DirectException(status.code, message)

/** Encodes one generated spec value with its `encodeWire`. */
internal inline fun encodeWire(encode: (WireCodec.Writer) -> Unit): ByteArray =
    WireCodec.Writer().also(encode).toByteArray()

/**
 * Decodes one MethodChannel argument with its generated `decodeWire`, requiring every byte to be
 * consumed. Non-bytes arguments, malformed payloads, and unknown enum discriminants fail with
 * `CODEC`.
 */
internal fun <T> decodeWire(raw: Any?, what: String, decode: (WireCodec.Reader) -> T): T {
    val bytes = raw as? ByteArray ?: throw directError(WireCodec.ModStatus.CODEC, "$what expects wire bytes")
    return try {
        val reader = WireCodec.Reader(bytes)
        decode(reader).also { reader.requireEnd() }
    } catch (e: IllegalArgumentException) {
        throw directError(WireCodec.ModStatus.CODEC, "$what: ${e.message}")
    }
}

/** Requires a `String` MethodChannel argument (value validation happens in the host). */
internal fun stringArg(raw: Any?, what: String): String =
    raw as? String ?: throw directError(WireCodec.ModStatus.INVALID_ARG, "$what expects a string")

/**
 * Parses the optional `u32` badge count. Only exact integers are accepted (no booleans or
 * floating-point values); counts above `Int.MAX_VALUE` saturate to the largest Android badge.
 */
internal fun badgeArg(raw: Any?): Int? {
    val value = when (raw) {
        null -> return null
        is Int -> raw.toLong()
        is Long -> raw
        else -> throw directError(WireCodec.ModStatus.INVALID_ARG, "badge count must be an integer or null")
    }
    if (value < 0 || value > U32_MAX) {
        throw directError(WireCodec.ModStatus.INVALID_ARG, "badge count must be in 0..=$U32_MAX")
    }
    return value.coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
}

private const val U32_MAX = 0xFFFF_FFFFL
