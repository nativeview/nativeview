package io.github.nativeview.webview

import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.NvWebviewPolicy

/**
 * Single-source WebView URL safety and bridge-message bounds for Android, matching
 * `packages/modules/webview/src/policy.rs` and generated [NvWebviewPolicy].
 */
object UrlPolicy {
    /**
     * Validates [raw] against the NV WebView navigation allowlist and returns the trimmed URL,
     * or `null` when rejected.
     *
     * Rules:
     * - Rejects raw UTF-8 byte length exceeding [NvWebviewPolicy.WEBVIEW_MAX_URL_BYTES] before
     *   trimming optional leading ASCII spaces (`' '`, `0x20`).
     * - Trims leading ASCII spaces only (never tabs, newlines, or trailing spaces).
     * - Rejects empty strings, ASCII control bytes (`< 0x20` or `0x7F`), and protocol-relative `//`.
     * - Allows only case-insensitive `https://<authority>`, `http://<authority>` (non-empty,
     *   space-free authority), or exact `about:blank`.
     */
    @JvmStatic
    fun validateUrl(raw: String): String? {
        if (utf8Length(raw) > NvWebviewPolicy.WEBVIEW_MAX_URL_BYTES) return null
        var off = 0
        while (off < raw.length && raw[off] == ' ') off++
        if (off >= raw.length) return null
        val trimmed = if (off == 0) raw else raw.substring(off)
        for (i in 0 until trimmed.length) {
            val c = trimmed[i].code
            if (c < 0x20 || c == 0x7F) return null
        }
        if (trimmed.length >= 2 && trimmed[0] == '/' && trimmed[1] == '/') return null
        if (startsWithIgnoreAsciiCase(trimmed, "https://")) {
            return if (hasValidAuthority(trimmed, 8)) trimmed else null
        }
        if (startsWithIgnoreAsciiCase(trimmed, "http://")) {
            return if (hasValidAuthority(trimmed, 7)) trimmed else null
        }
        return if (equalsIgnoreAsciiCase(trimmed, "about:blank")) trimmed else null
    }

    /** Returns `true` when [raw] passes [validateUrl]. */
    @JvmStatic
    fun isSafeUrl(raw: String): Boolean = validateUrl(raw) != null

    /**
     * Validates [raw] against `nativeview_webview::policy::validate_data_partition`:
     * `1..=WEBVIEW_MAX_DATA_PARTITION_BYTES` ASCII `[A-Za-z0-9._-]`, never `"."` and never
     * containing `".."`.
     */
    @JvmStatic
    fun validateDataPartition(raw: String): String? {
        if (raw.isEmpty() || raw.length > NvWebviewPolicy.WEBVIEW_MAX_DATA_PARTITION_BYTES) return null
        if (raw == ".") return null
        var prevDot = false
        for (i in 0 until raw.length) {
            val c = raw[i].code
            val isAlnum = (c in 'A'.code..'Z'.code) ||
                (c in 'a'.code..'z'.code) ||
                (c in '0'.code..'9'.code)
            if (!(isAlnum || c == '.'.code || c == '_'.code || c == '-'.code)) return null
            if (c == '.'.code) {
                if (prevDot) return null
                prevDot = true
            } else {
                prevDot = false
            }
        }
        return raw
    }

    /** Returns `true` when [raw] passes [validateDataPartition]. */
    @JvmStatic
    fun isValidDataPartition(raw: String): Boolean = validateDataPartition(raw) != null

    /**
     * Validates an outbound script message against [NvWebviewPolicy.WEBVIEW_MAX_MESSAGE_BYTES].
     *
     * @throws DirectException with [WireCodec.ModStatus.INVALID_ARG] when oversized.
     */
    @JvmStatic
    fun validateMessageBody(body: String): String {
        if (utf8Length(body) > NvWebviewPolicy.WEBVIEW_MAX_MESSAGE_BYTES) {
            throw DirectException(
                WireCodec.ModStatus.INVALID_ARG.code,
                "WebView message exceeds ${NvWebviewPolicy.WEBVIEW_MAX_MESSAGE_BYTES} UTF-8 bytes"
            )
        }
        return body
    }

    /**
     * Bounds an inbound page script message to at most [NvWebviewPolicy.WEBVIEW_MAX_MESSAGE_BYTES]
     * UTF-8 bytes without splitting any Unicode code point or surrogate pair.
     */
    @JvmStatic
    fun clampMessageBody(body: String, maxBytes: Int = NvWebviewPolicy.WEBVIEW_MAX_MESSAGE_BYTES): String {
        if (maxBytes <= 0 || body.isEmpty()) return ""
        if (body.length <= maxBytes / 3) return body
        var used = 0
        var i = 0
        while (i < body.length) {
            val cp = Character.codePointAt(body, i)
            val cpBytes = utf8CodePointBytes(cp)
            if (used + cpBytes > maxBytes) break
            used += cpBytes
            i += Character.charCount(cp)
        }
        return if (i == body.length) body else body.substring(0, i)
    }

    /** Encodes [value] as a JS/JSON string literal safe for inline `evaluateJavascript` injection. */
    @JvmStatic
    fun jsonStringLiteral(value: String): String {
        val sb = StringBuilder(value.length + 2)
        sb.append('"')
        for (i in 0 until value.length) {
            when (val c = value[i]) {
                '"' -> sb.append("\\\"")
                '\\' -> sb.append("\\\\")
                '\b' -> sb.append("\\b")
                '\u000C' -> sb.append("\\f")
                '\n' -> sb.append("\\n")
                '\r' -> sb.append("\\r")
                '\t' -> sb.append("\\t")
                '\u2028' -> sb.append("\\u2028")
                '\u2029' -> sb.append("\\u2029")
                else -> {
                    if (c.code < 0x20) {
                        sb.append("\\u")
                        sb.append(HEX[(c.code ushr 12) and 0xF])
                        sb.append(HEX[(c.code ushr 8) and 0xF])
                        sb.append(HEX[(c.code ushr 4) and 0xF])
                        sb.append(HEX[c.code and 0xF])
                    } else {
                        sb.append(c)
                    }
                }
            }
        }
        sb.append('"')
        return sb.toString()
    }

    /**
     * Unwraps the JSON-encoded result returned by `android.webkit.WebView.evaluateJavascript`
     * to match Apple `WKWebView` / Web stringified result semantics.
     */
    @JvmStatic
    fun decodeJsEvalResult(raw: String?): String {
        if (raw == null) return "undefined"
        if (raw.length < 2 || raw[0] != '"' || raw[raw.length - 1] != '"') return raw
        val sb = StringBuilder(raw.length - 2)
        var i = 1
        val end = raw.length - 1
        while (i < end) {
            val c = raw[i++]
            if (c != '\\' || i >= end) {
                sb.append(c)
                continue
            }
            when (val esc = raw[i++]) {
                '"' -> sb.append('"')
                '\\' -> sb.append('\\')
                '/' -> sb.append('/')
                'b' -> sb.append('\b')
                'f' -> sb.append('\u000C')
                'n' -> sb.append('\n')
                'r' -> sb.append('\r')
                't' -> sb.append('\t')
                'u' -> {
                    if (i + 4 <= end) {
                        val hex = raw.substring(i, i + 4).toIntOrNull(16)
                        if (hex != null) {
                            sb.append(hex.toChar())
                            i += 4
                        } else {
                            sb.append("\\u")
                        }
                    } else {
                        sb.append("\\u")
                    }
                }
                else -> sb.append(esc)
            }
        }
        return sb.toString()
    }

    private val HEX = charArrayOf(
        '0', '1', '2', '3', '4', '5', '6', '7',
        '8', '9', 'a', 'b', 'c', 'd', 'e', 'f'
    )

    private fun utf8Length(s: String): Int {
        var bytes = 0
        var i = 0
        while (i < s.length) {
            val cp = Character.codePointAt(s, i)
            bytes += utf8CodePointBytes(cp)
            i += Character.charCount(cp)
        }
        return bytes
    }

    private fun utf8CodePointBytes(cp: Int): Int = when {
        cp <= 0x7F -> 1
        cp <= 0x7FF -> 2
        cp <= 0xFFFF -> 3
        else -> 4
    }

    private fun asciiLower(c: Char): Char = if (c in 'A'..'Z') (c.code + 32).toChar() else c

    private fun startsWithIgnoreAsciiCase(s: String, lowerPrefix: String): Boolean {
        if (s.length <= lowerPrefix.length) return false
        for (i in 0 until lowerPrefix.length) {
            if (asciiLower(s[i]) != lowerPrefix[i]) return false
        }
        return true
    }

    private fun equalsIgnoreAsciiCase(s: String, lowerExact: String): Boolean {
        if (s.length != lowerExact.length) return false
        for (i in 0 until lowerExact.length) {
            if (asciiLower(s[i]) != lowerExact[i]) return false
        }
        return true
    }

    private fun hasValidAuthority(s: String, start: Int): Boolean {
        var len = 0
        var i = start
        while (i < s.length) {
            val c = s[i]
            if (c == '/' || c == '?' || c == '#') break
            if (c == ' ') return false
            len++
            i++
        }
        return len > 0
    }
}
