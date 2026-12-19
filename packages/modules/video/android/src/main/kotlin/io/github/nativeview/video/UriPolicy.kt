package io.github.nativeview.video

import io.github.nativeview.host.BinCodecException
import io.github.nativeview.host.Utf8
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.NvVideoPolicy

/**
 * Single-source media URI, volume, and playback-rate validation policy mirroring
 * `packages/modules/video/src/policy.rs` and consuming generated [NvVideoPolicy] constants.
 */
object UriPolicy {
    val maxUriBytes: Int
        get() = NvVideoPolicy.VIDEO_MAX_URI_BYTES

    val minPlaybackRate: Float
        get() = NvVideoPolicy.VIDEO_MIN_PLAYBACK_RATE_TEN_THOUSANDTHS / 10_000.0f

    val maxPlaybackRate: Float
        get() = NvVideoPolicy.VIDEO_MAX_PLAYBACK_RATE_TEN_THOUSANDTHS / 10_000.0f

    /**
     * Validates a native media URI (`https://<authority>`, `http://<authority>`, `file://<path>`),
     * returning the trimmed URI slice on success or throwing [DirectException] with
     * [WireCodec.ModStatus.INVALID_ARG] on failure.
     */
    fun validateMediaUri(uri: String): String {
        if (uri.isEmpty()) invalidArg("media URI must not be empty")
        // Every UTF-16 code unit encodes to >= 1 UTF-8 byte, so `length > maxUriBytes` rejects O(1).
        if (uri.length > maxUriBytes) {
            invalidArg("media URI exceeds maximum length of $maxUriBytes bytes")
        }
        val rawUtf8Len = try {
            Utf8.encodedLength(uri)
        } catch (_: BinCodecException) {
            invalidArg("media URI contains invalid UTF-8")
        }
        if (rawUtf8Len > maxUriBytes) {
            invalidArg("media URI exceeds maximum length of $maxUriBytes bytes")
        }

        // Strip leading ASCII space (0x20) only; tabs/newlines remain rejected.
        var start = 0
        while (start < uri.length && uri[start] == ' ') {
            start++
        }
        if (start >= uri.length) invalidArg("media URI must not be blank")
        val trimmed = if (start == 0) uri else uri.substring(start)

        for (i in 0 until trimmed.length) {
            val code = trimmed[i].code
            if (code <= 0x20 || code == 0x7F) {
                invalidArg("media URI contains forbidden control or space character")
            }
        }

        if (hasAsciiPrefixWithTail(trimmed, "https://")) {
            if (!hasValidAuthority(trimmed, 8)) {
                invalidArg("https:// media URI requires a non-empty authority")
            }
            return trimmed
        }
        if (hasAsciiPrefixWithTail(trimmed, "http://")) {
            if (!hasValidAuthority(trimmed, 7)) {
                invalidArg("http:// media URI requires a non-empty authority")
            }
            return trimmed
        }
        if (hasAsciiPrefixWithTail(trimmed, "file://")) {
            return trimmed
        }
        invalidArg("media URI scheme is not allowed on native Android")
    }

    fun isSafeMediaUri(uri: String): Boolean =
        try {
            validateMediaUri(uri)
            true
        } catch (_: DirectException) {
            false
        }

    /** Validates and clamps linear audio output volume (`0.0f..1.0f`), rejecting NaN/Infinity. */
    fun validateVolume(volume: Float): Float {
        if (!volume.isFinite()) {
            invalidArg("volume must be finite")
        }
        return volume.coerceIn(0.0f, 1.0f)
    }

    /** Validates and clamps finite playback speed (`> 0f`) to `[minPlaybackRate, maxPlaybackRate]`. */
    fun validatePlaybackRate(rate: Float): Float {
        if (!rate.isFinite() || rate <= 0.0f) {
            invalidArg("playback rate must be finite and > 0")
        }
        return rate.coerceIn(minPlaybackRate, maxPlaybackRate)
    }

    private fun hasAsciiPrefixWithTail(s: String, lowerPrefix: String): Boolean {
        val prefixLen = lowerPrefix.length
        if (s.length <= prefixLen) return false
        for (i in 0 until prefixLen) {
            val c = s[i]
            val lower = if (c in 'A'..'Z') (c.code + ('a' - 'A')).toChar() else c
            if (lower != lowerPrefix[i]) return false
        }
        return true
    }

    private fun hasValidAuthority(s: String, offset: Int): Boolean {
        if (offset >= s.length) return false
        val first = s[offset]
        return first != '/' && first != '?' && first != '#'
    }

    private fun invalidArg(message: String): Nothing =
        throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, message)
}
