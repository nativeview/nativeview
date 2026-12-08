package io.github.nativeview.storage.showcase

import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import java.nio.charset.StandardCharsets

/** Validation probe scenarios verifying exact `ModStatus.INVALID_ARG` rejection. */
enum class ValidationProbe(val label: String) {
    EMPTY_NAMESPACE("Empty Namespace"),
    TRAVERSAL_NAMESPACE("Traversal (..)"),
    RESERVED_NAMESPACE("Reserved (CON)"),
    EMPTY_KEY("Empty Key"),
    OVERSIZED_KEY("Oversize Key"),
}

/** Presets and binary counter helpers matching `packages/modules/storage/example/src/state.rs`. */
object ShowcasePresets {
    const val DEFAULT_NAMESPACE: String = "showcase_kv"
    const val SECONDARY_NAMESPACE: String = "isolated_ns"

    const val KEY_THEME_PREF: String = "theme_pref"
    const val KEY_DRAFT_NOTE: String = "draft_note"
    const val KEY_COUNTER_BYTES: String = "counter_bytes"

    val THEME_PREF_CYCLE: List<String> = listOf(
        "dark-ocean",
        "light-sand",
        "high-contrast",
    )

    val DRAFT_NOTE_CYCLE: List<String> = listOf(
        "WAL checkpoint #1",
        "Offline draft #2 — café 🚀",
        "Release checklist #3",
    )

    val BINARY_SAMPLE: ByteArray = byteArrayOf(
        0x00, 0x01, 0x7F, 0x80.toByte(), 0xFE.toByte(), 0xFF.toByte(), 0x2A,
    )

    fun nextCycleValue(current: String?, cycle: List<String>): String {
        val idx = if (current == null) -1 else cycle.indexOf(current)
        return if (idx < 0) cycle[0] else cycle[(idx + 1) % cycle.size]
    }

    fun encodeCounterBytes(count: UInt): ByteArray =
        ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(count.toInt()).array()

    fun decodeCounterBytes(raw: ByteArray): UInt? {
        if (raw.size != 4) return null
        return ByteBuffer.wrap(raw).order(ByteOrder.LITTLE_ENDIAN).int.toUInt()
    }

    fun formatHex(bytes: ByteArray): String {
        if (bytes.isEmpty()) return "(empty)"
        return bytes.joinToString(" ") { b -> String.format("%02X", b.toInt() and 0xFF) }
    }

    fun formatDisplayValue(bytes: ByteArray, key: String? = null): String {
        if (bytes.isEmpty()) return "(empty, 0 B)"
        if (key == KEY_COUNTER_BYTES) {
            val count = decodeCounterBytes(bytes)
            if (count != null) {
                return "$count [${formatHex(bytes)}]"
            }
        }
        if (bytes.none { it == 0.toByte() }) {
            try {
                val decoder = StandardCharsets.UTF_8.newDecoder()
                    .onMalformedInput(CodingErrorAction.REPORT)
                    .onUnmappableCharacter(CodingErrorAction.REPORT)
                return decoder.decode(ByteBuffer.wrap(bytes)).toString()
            } catch (_: CharacterCodingException) {
                // Fall through to hex representation.
            }
        }
        return "hex: ${formatHex(bytes)}"
    }
}
