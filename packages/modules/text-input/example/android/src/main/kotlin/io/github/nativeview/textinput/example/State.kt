package io.github.nativeview.textinput.example

import io.github.nativeview.modules.textinput.NvTextInputHints
import io.github.nativeview.modules.textinput.NvTextInputSpans
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.AutofillHint
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.InputKind
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.InputMode
import java.nio.charset.StandardCharsets

/** Stage backdrop and input surface colors matching `packages/modules/text-input/example/src/app.rs`. */
val STAGE_BACKDROP_RGBA: Int = NvTextInputSpans.packRgba(11, 17, 32, 255)
val INPUT_SURFACE_RGBA: Int = NvTextInputSpans.packRgba(15, 23, 42, 255)
val INPUT_BORDER_RGBA: Int = NvTextInputSpans.packRgba(56, 189, 248, 255)
val INPUT_TEXT_RGBA: Int = NvTextInputSpans.packRgba(248, 250, 252, 255)

/**
 * 5 canonical field presets matching `packages/modules/text-input/example/src/state.rs`.
 */
enum class FieldPreset(
    val label: String,
    val initialValue: String,
    val placeholder: String,
    val inputKind: Int,
    val inputMode: Int,
    val autofill: Int?,
    val secure: Boolean,
    val multiline: Boolean,
    val readOnly: Boolean,
    val enableSpans: Boolean,
) {
    PlainText(
        label = "Plain Text",
        initialValue = "Ada Lovelace",
        placeholder = "Enter full name",
        inputKind = InputKind.TEXT,
        inputMode = InputMode.TEXT,
        autofill = AutofillHint.NAME,
        secure = false,
        multiline = false,
        readOnly = false,
        enableSpans = false,
    ),
    Email(
        label = "Email",
        initialValue = "ada@nativeview.dev",
        placeholder = "name@example.com",
        inputKind = InputKind.EMAIL,
        inputMode = InputMode.EMAIL,
        autofill = AutofillHint.EMAIL,
        secure = false,
        multiline = false,
        readOnly = false,
        enableSpans = false,
    ),
    Password(
        label = "Password",
        initialValue = "hunter2-secret",
        placeholder = "Enter passphrase",
        inputKind = InputKind.PASSWORD,
        inputMode = InputMode.TEXT,
        autofill = AutofillHint.CURRENT_PASSWORD,
        secure = true,
        // Deliberately true to prove cross-backend rule: secure/password suppresses multiline and spans.
        multiline = true,
        readOnly = false,
        enableSpans = false,
    ),
    Multiline(
        label = "Multiline",
        initialValue = "Line 1: NativeView Engine\nLine 2: Zero-VDOM NodeStore\nLine 3: Skia + Web parity",
        placeholder = "Write multiline notes…",
        inputKind = InputKind.TEXT,
        inputMode = InputMode.TEXT,
        autofill = null,
        secure = false,
        multiline = true,
        readOnly = false,
        enableSpans = false,
    ),
    StyledSpans(
        label = "Styled Spans",
        initialValue = "deploy nv.text_input @urgent old_api",
        placeholder = "Type keywords like deploy, nv.text_input, @urgent, old_api",
        inputKind = InputKind.TEXT,
        inputMode = InputMode.TEXT,
        autofill = null,
        secure = false,
        multiline = false,
        readOnly = false,
        enableSpans = true,
    ),
}

/** Complete interactive state of the standalone Android `text-input` showcase. */
data class ShowcaseState(
    val preset: FieldPreset = FieldPreset.PlainText,
    val value: String = FieldPreset.PlainText.initialValue,
    val placeholder: String = FieldPreset.PlainText.placeholder,
    val inputKind: Int = FieldPreset.PlainText.inputKind,
    val inputMode: Int = FieldPreset.PlainText.inputMode,
    val autofill: Int? = FieldPreset.PlainText.autofill,
    val secure: Boolean = FieldPreset.PlainText.secure,
    val multiline: Boolean = FieldPreset.PlainText.multiline,
    val readOnly: Boolean = FieldPreset.PlainText.readOnly,
    val enableSpans: Boolean = FieldPreset.PlainText.enableSpans,
    val valueGen: Int = 1,
    val changeCount: Int = 0,
    val submitCount: Int = 0,
    val lastSubmitted: String = "",
    val lastEvent: String = "Ready",
) {
    val isEffectiveSecure: Boolean
        get() = NvTextInputHints.isSecure(secure, inputKind)

    val isEffectiveMultiline: Boolean
        get() = NvTextInputHints.effectiveMultiline(multiline, secure, inputKind)

    val effectiveModeLabel: String
        get() = when {
            isEffectiveSecure -> "password (single-line)"
            isEffectiveMultiline -> "multiline"
            else -> "single-line"
        }

    val valuePreview: String
        get() = when {
            value.isEmpty() -> "(empty)"
            isEffectiveSecure -> "•".repeat(value.codePointCount(0, value.length))
            else -> value.replace("\n", " ↵ ")
        }

    fun selectPreset(next: FieldPreset): ShowcaseState = copy(
        preset = next,
        value = next.initialValue,
        placeholder = next.placeholder,
        inputKind = next.inputKind,
        inputMode = next.inputMode,
        autofill = next.autofill,
        secure = next.secure,
        multiline = next.multiline,
        readOnly = next.readOnly,
        enableSpans = next.enableSpans,
        valueGen = nextValueGen(),
        lastEvent = "Preset: ${next.label}",
    )

    fun toggleSecure(): ShowcaseState {
        val nextSecure = !secure
        val nextKind = when {
            nextSecure -> InputKind.PASSWORD
            inputKind == InputKind.PASSWORD -> InputKind.TEXT
            else -> inputKind
        }
        return copy(
            secure = nextSecure,
            inputKind = nextKind,
            lastEvent = if (nextSecure) "Secure: On" else "Secure: Off",
        )
    }

    fun toggleMultiline(): ShowcaseState {
        val next = !multiline
        return copy(
            multiline = next,
            lastEvent = if (next) "Multiline: On" else "Multiline: Off",
        )
    }

    fun toggleReadOnly(): ShowcaseState {
        val next = !readOnly
        return copy(
            readOnly = next,
            lastEvent = if (next) "ReadOnly: On" else "ReadOnly: Off",
        )
    }

    fun toggleSpans(): ShowcaseState {
        val next = !enableSpans
        return copy(
            enableSpans = next,
            lastEvent = if (next) "Spans: On" else "Spans: Off",
        )
    }

    fun resetToPreset(): ShowcaseState {
        val gen = nextValueGen()
        return copy(
            value = preset.initialValue,
            valueGen = gen,
            lastEvent = "Reset (gen=$gen)",
        )
    }

    fun clearValue(): ShowcaseState {
        val gen = nextValueGen()
        return copy(
            value = "",
            valueGen = gen,
            lastEvent = "Cleared (gen=$gen)",
        )
    }

    fun onUserChange(nextValue: String): ShowcaseState {
        val nextCount = changeCount + 1
        return copy(
            value = nextValue,
            changeCount = nextCount,
            lastEvent = "Change #$nextCount",
        )
    }

    fun onUserSubmit(submittedValue: String): ShowcaseState {
        val nextCount = submitCount + 1
        return copy(
            value = submittedValue,
            submitCount = nextCount,
            lastSubmitted = submittedValue,
            lastEvent = "Submit #$nextCount",
        )
    }

    private fun nextValueGen(): Int {
        val next = valueGen + 1
        return if (next <= 0) 1 else next
    }
}

private fun utf8ByteOffset(text: String, charIndex: Int): Int =
    text.substring(0, charIndex).toByteArray(StandardCharsets.UTF_8).size

private fun findUtf8Range(text: String, token: String): Pair<Int, Int>? {
    val idx = text.indexOf(token)
    if (idx < 0) return null
    val startByte = utf8ByteOffset(text, idx)
    val tokenBytes = token.toByteArray(StandardCharsets.UTF_8).size
    return startByte to (startByte + tokenBytes)
}

/**
 * Computes deterministic non-overlapping [NvTextInputSpans.Span] ranges matching
 * `packages/modules/text-input/example/src/state.rs::build_showcase_spans`.
 */
fun buildShowcaseSpans(text: String): List<NvTextInputSpans.Span> {
    val spans = ArrayList<NvTextInputSpans.Span>(4)

    findUtf8Range(text, "deploy")?.let { (start, end) ->
        spans.add(
            NvTextInputSpans.Span(
                start,
                end,
                NvTextInputSpans.packRgba(56, 189, 248, 255),
                0,
                700,
                0,
            ),
        )
    }
    findUtf8Range(text, "nv.text_input")?.let { (start, end) ->
        spans.add(
            NvTextInputSpans.Span(
                start,
                end,
                NvTextInputSpans.packRgba(250, 204, 21, 255),
                NvTextInputSpans.packRgba(51, 65, 85, 220),
                0,
                NvTextInputSpans.FLAG_MONOSPACE,
            ),
        )
    }
    findUtf8Range(text, "@urgent")?.let { (start, end) ->
        spans.add(
            NvTextInputSpans.Span(
                start,
                end,
                NvTextInputSpans.packRgba(244, 63, 94, 255),
                0,
                0,
                NvTextInputSpans.FLAG_ITALIC or NvTextInputSpans.FLAG_UNDERLINE,
            ),
        )
    }
    findUtf8Range(text, "old_api")?.let { (start, end) ->
        spans.add(
            NvTextInputSpans.Span(
                start,
                end,
                NvTextInputSpans.packRgba(148, 163, 184, 255),
                0,
                0,
                NvTextInputSpans.FLAG_STRIKETHROUGH,
            ),
        )
    }

    if (spans.isEmpty() && text.isNotEmpty()) {
        val wsIdx = text.indexOfFirst { it.isWhitespace() }
        val endChar = if (wsIdx >= 0) wsIdx else text.length
        if (endChar > 0) {
            val endByte = utf8ByteOffset(text, endChar)
            spans.add(
                NvTextInputSpans.Span(
                    0,
                    endByte,
                    NvTextInputSpans.packRgba(56, 189, 248, 255),
                    NvTextInputSpans.packRgba(30, 58, 138, 180),
                    700,
                    NvTextInputSpans.FLAG_UNDERLINE,
                ),
            )
        }
    }

    return spans
}
