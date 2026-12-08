package io.github.nativeview.storage

import android.util.Base64
import io.github.nativeview.host.WireCodec

/**
 * Canonical validation and deterministic, order- and prefix-preserving key/value encoding matching
 * `packages/modules/storage/src/lib.rs` and `packages/modules/storage/web/src/codec.rs`.
 */
object StorageCodec {
    const val MAX_NAMESPACE_LEN: Int = 128
    const val MAX_KEY_LEN: Int = 64 * 1024
    const val MAX_VALUE_LEN: Int = 16 * 1024 * 1024
    const val MAX_BATCH_OPS: Int = 65_536

    const val DEFAULT_KEY_PREFIX: String = "nv:kv:v1:"
    const val VALUE_ENVELOPE_PREFIX: String = "v1:"

    private val HEX_DIGITS = "0123456789abcdef".toCharArray()

    fun isValidPrefsName(prefsName: String): Boolean {
        if (prefsName.isEmpty() || prefsName == "." || prefsName.contains("..")) return false
        for (ch in prefsName) {
            if (ch == '/' || ch == '\\' || ch == '\u0000') return false
        }
        return true
    }

    fun validatePrefsName(prefsName: String) {
        if (!isValidPrefsName(prefsName)) {
            throw invalidArg("SharedPreferences name must be non-empty and must not contain '/', '\\\\', '..', or NUL")
        }
    }

    fun validateNamespace(namespace: String) {
        if (namespace.isEmpty() || namespace.length > MAX_NAMESPACE_LEN) {
            throw invalidArg("storage namespace length must be 1..=$MAX_NAMESPACE_LEN")
        }
        if (namespace == "." || namespace == ".." || namespace.contains("..") || namespace.endsWith('.')) {
            throw invalidArg("storage namespace must not contain path traversal segments or trailing '.'")
        }
        for (ch in namespace) {
            val code = ch.code
            val isUpper = code in 65..90
            val isLower = code in 97..122
            val isDigit = code in 48..57
            val isPunct = ch == '-' || ch == '_' || ch == '.'
            if (!(isUpper || isLower || isDigit || isPunct)) {
                throw invalidArg("storage namespace must contain only ASCII [A-Za-z0-9._-]")
            }
        }
        val stem = namespace.substringBefore('.')
        if (isWindowsReservedName(stem)) {
            throw invalidArg("storage namespace '$namespace' uses a Windows reserved device name")
        }
    }

    fun validateKey(key: ByteArray) {
        if (key.isEmpty()) {
            throw invalidArg("storage key must not be empty")
        }
        if (key.size > MAX_KEY_LEN) {
            throw invalidArg("storage key exceeds maximum length of $MAX_KEY_LEN bytes")
        }
    }

    fun validatePrefix(prefix: ByteArray) {
        if (prefix.size > MAX_KEY_LEN) {
            throw invalidArg("storage prefix exceeds maximum length of $MAX_KEY_LEN bytes")
        }
    }

    fun validateValue(value: ByteArray) {
        if (value.size > MAX_VALUE_LEN) {
            throw invalidArg("storage value exceeds maximum length of $MAX_VALUE_LEN bytes")
        }
    }

    fun validateBatch(ops: List<StorageWriteOp>) {
        if (ops.size > MAX_BATCH_OPS) {
            throw invalidArg("storage batch length ${ops.size} exceeds limit $MAX_BATCH_OPS")
        }
        for (op in ops) {
            when (op) {
                is StorageWriteOp.Put -> {
                    validateKey(op.key)
                    validateValue(op.value)
                }
                is StorageWriteOp.Delete -> validateKey(op.key)
            }
        }
    }

    fun encodeNamespacePrefix(namespace: String, prefix: String = DEFAULT_KEY_PREFIX): String {
        validateNamespace(namespace)
        return "$prefix$namespace:"
    }

    fun encodeKey(namespace: String, key: ByteArray, prefix: String = DEFAULT_KEY_PREFIX): String {
        validateNamespace(namespace)
        validateKey(key)
        return "$prefix$namespace:${encodeHex(key)}"
    }

    fun encodeScanPrefix(namespace: String, keyPrefix: ByteArray, prefix: String = DEFAULT_KEY_PREFIX): String {
        validateNamespace(namespace)
        validatePrefix(keyPrefix)
        return "$prefix$namespace:${encodeHex(keyPrefix)}"
    }

    fun decodeKey(namespace: String, fullKey: String, prefix: String = DEFAULT_KEY_PREFIX): ByteArray? {
        val scope = "$prefix$namespace:"
        if (!fullKey.startsWith(scope)) return null
        val hex = fullKey.substring(scope.length)
        return decodeHex(hex)
    }

    fun encodeValue(value: ByteArray): String {
        validateValue(value)
        if (value.isEmpty()) return VALUE_ENVELOPE_PREFIX
        return VALUE_ENVELOPE_PREFIX + Base64.encodeToString(value, Base64.NO_WRAP)
    }

    fun decodeValue(raw: String): ByteArray {
        if (!raw.startsWith(VALUE_ENVELOPE_PREFIX)) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.CODEC.code,
                "storage value missing '$VALUE_ENVELOPE_PREFIX' envelope prefix",
            )
        }
        val b64 = raw.substring(VALUE_ENVELOPE_PREFIX.length)
        if (b64.isEmpty()) return ByteArray(0)
        validateStrictRfc4648Base64(b64)
        val decoded = try {
            Base64.decode(b64, Base64.NO_WRAP)
        } catch (e: IllegalArgumentException) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.CODEC.code,
                "invalid base64 storage payload: ${e.message}",
            )
        }
        if (decoded.size > MAX_VALUE_LEN) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.CODEC.code,
                "decoded storage value exceeds MAX_VALUE_LEN ($MAX_VALUE_LEN)",
            )
        }
        return decoded
    }

    private fun validateStrictRfc4648Base64(b64: String) {
        val len = b64.length
        if (len % 4 != 0) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.CODEC.code,
                "base64 payload length ($len) must be a multiple of 4",
            )
        }
        val padCount = when {
            b64[len - 1] != '=' -> 0
            b64[len - 2] == '=' -> 2
            else -> 1
        }
        val dataEnd = len - padCount
        var lastSextet = 0
        for (i in 0 until dataEnd) {
            val sextet = decodeBase64Sextet(b64[i])
            if (sextet < 0) {
                throw WireCodec.DirectException(
                    WireCodec.ModStatus.CODEC.code,
                    "invalid RFC 4648 base64 character at index $i",
                )
            }
            lastSextet = sextet
        }
        if ((padCount == 2 && (lastSextet and 0x0F) != 0) || (padCount == 1 && (lastSextet and 0x03) != 0)) {
            throw WireCodec.DirectException(
                WireCodec.ModStatus.CODEC.code,
                "non-canonical RFC 4648 base64 trailing pad bits",
            )
        }
    }

    private fun decodeBase64Sextet(ch: Char): Int = when (ch) {
        in 'A'..'Z' -> ch.code - 'A'.code
        in 'a'..'z' -> ch.code - 'a'.code + 26
        in '0'..'9' -> ch.code - '0'.code + 52
        '+' -> 62
        '/' -> 63
        else -> -1
    }

    fun encodeHex(bytes: ByteArray): String {
        val out = CharArray(bytes.size * 2)
        for (i in bytes.indices) {
            val v = bytes[i].toInt() and 0xFF
            out[i * 2] = HEX_DIGITS[v ushr 4]
            out[i * 2 + 1] = HEX_DIGITS[v and 0x0F]
        }
        return String(out)
    }

    fun decodeHex(hex: String): ByteArray? {
        if (hex.isEmpty() || (hex.length and 1) != 0 || hex.length / 2 > MAX_KEY_LEN) return null
        val out = ByteArray(hex.length / 2)
        var i = 0
        while (i < hex.length) {
            val hi = decodeNibble(hex[i]) ?: return null
            val lo = decodeNibble(hex[i + 1]) ?: return null
            out[i / 2] = ((hi shl 4) or lo).toByte()
            i += 2
        }
        return out
    }

    private fun decodeNibble(ch: Char): Int? = when (ch) {
        in '0'..'9' -> ch.code - '0'.code
        in 'a'..'f' -> ch.code - 'a'.code + 10
        else -> null
    }

    private fun isWindowsReservedName(stem: String): Boolean {
        return when (stem.uppercase()) {
            "CON", "PRN", "AUX", "NUL",
            "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
            "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
            -> true
            else -> false
        }
    }

    private fun invalidArg(message: String): WireCodec.DirectException =
        WireCodec.DirectException(WireCodec.ModStatus.INVALID_ARG.code, message)
}
