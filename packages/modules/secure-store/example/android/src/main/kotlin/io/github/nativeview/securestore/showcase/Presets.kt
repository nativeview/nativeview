package io.github.nativeview.securestore.showcase

import java.nio.charset.StandardCharsets

private const val DEFAULT_SHOWCASE_SERVICE: String = "io.github.nativeview.secure-store.showcase"

/**
 * Built-in credential presets exercising UTF-8 tokens and arbitrary binary key payloads
 * (including embedded `0x00` and high bytes).
 */
enum class SecretPreset(
    val label: String,
    val service: String,
    val account: String,
    val utf8Text: String?,
    private val rawBytes: ByteArray,
) {
    API_TOKEN(
        label = "API Token",
        service = DEFAULT_SHOWCASE_SERVICE,
        account = "api-token",
        utf8Text = "nv_live_api_token_2026",
        rawBytes = "nv_live_api_token_2026".toByteArray(StandardCharsets.UTF_8),
    ),
    REFRESH_TOKEN(
        label = "Refresh Token",
        service = DEFAULT_SHOWCASE_SERVICE,
        account = "refresh-token",
        utf8Text = "nv_refresh_token_9f4a2c",
        rawBytes = "nv_refresh_token_9f4a2c".toByteArray(StandardCharsets.UTF_8),
    ),
    BINARY_KEY(
        label = "Binary Key",
        service = DEFAULT_SHOWCASE_SERVICE,
        account = "binary-master-key",
        utf8Text = null,
        rawBytes = byteArrayOf(
            0xDE.toByte(),
            0xAD.toByte(),
            0x00,
            0xEF.toByte(),
            0x01,
            0x7F,
            0x80.toByte(),
            0xFF.toByte(),
        ),
    );

    val isBinary: Boolean
        get() = utf8Text == null

    fun payloadBytes(): ByteArray = rawBytes.copyOf()

    companion object {
        const val DEFAULT_SERVICE: String = DEFAULT_SHOWCASE_SERVICE
    }
}

/**
 * Validation probe cases asserting exact [io.github.nativeview.host.WireCodec.ModStatus.INVALID_ARG].
 */
enum class ValidationProbe(val label: String) {
    EMPTY_SERVICE("Host: Empty Service"),
    EMPTY_ACCOUNT("Host: Empty Account"),
    NUL_SERVICE("Host: NUL Service"),
    NUL_ACCOUNT("Host: NUL Account"),
    CONTROL_CHAR_KEY("UI Bound: Control Char"),
    OVERSIZED_SECRET("UI Bound: >64 KiB Secret"),
}
