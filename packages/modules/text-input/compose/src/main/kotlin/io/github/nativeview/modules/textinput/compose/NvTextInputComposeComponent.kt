package io.github.nativeview.modules.textinput.compose

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalAutofillManager
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.VisualTransformation
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.compose.toCompose
import io.github.nativeview.host.Key64
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.Utf8
import io.github.nativeview.modules.textinput.NvControlledText
import io.github.nativeview.modules.textinput.NvTextInputHints
import io.github.nativeview.modules.textinput.NvTextInputSpans
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.InputMode

/** Compose-immutable snapshot of an `nv.text_input` node captured during `NvSceneCapture`. */
@Immutable
data class NvTextInputSnapshot(
    val value: String,
    val placeholder: String = "",
    val secure: Boolean = false,
    val multiline: Boolean = false,
    val readOnly: Boolean = false,
    val inputKind: Int = 0,
    val inputMode: Int = InputMode.TEXT,
    val autofill: Int? = null,
    val maxLength: Int = 0,
    val valueGen: Int = 0,
    val listeners: Int = 0,
    val spansResId: Int = 0,
    val spans: NvTextInputSpans? = null,
) : NvComponentSnapshot {
    override val resourceId: Int get() = spansResId
}

/** Pure IME-safe edit reconciliation outcome. */
data class TextFieldEditOutcome(
    val nextValue: TextFieldValue,
    val committedText: String?,
)

private fun hasActiveComposition(composition: TextRange?): Boolean =
    composition != null && !composition.collapsed

/**
 * Pure IME-safe `TextFieldValue` reconciler: preserves active non-collapsed IME composition
 * (`composition != null && !composition.collapsed`) without clamping `maxLength` or emitting
 * `change`, then repairs lone surrogates and clamps Unicode grapheme clusters
 * ([NvTextInputHints.clampGraphemes]) once composition commits.
 */
fun reconcileTextFieldValue(
    previousCommittedText: String,
    incoming: TextFieldValue,
    maxLength: Int,
): TextFieldEditOutcome {
    if (hasActiveComposition(incoming.composition)) {
        return TextFieldEditOutcome(nextValue = incoming, committedText = null)
    }
    val clamped = NvTextInputHints.clampGraphemes(Utf8.wellFormed(incoming.text), maxLength)
    val sel = TextRange(
        incoming.selection.start.coerceIn(0, clamped.length),
        incoming.selection.end.coerceIn(0, clamped.length),
    )
    val next = TextFieldValue(text = clamped, selection = sel, composition = null)
    return TextFieldEditOutcome(
        nextValue = next,
        committedText = if (clamped != previousCommittedText) clamped else null,
    )
}

/**
 * Pluggable Jetpack Compose [NvComposeNativeViewComponent] for `nv.text_input`: controlled
 * `BasicTextField` with synchronous verdict / paired echo suppression ([NvControlledText]),
 * `SceneFact::ValueGeneration` resets, Compose 1.8 autofill hints, grapheme-safe `maxLength`,
 * IME composition events, and generic `sendTableEventText` dispatch.
 */
@Stable
class NvTextInputComposeComponent : NvComposeNativeViewComponent {
    override val tableKey: Key64 = TextInput.KEY

    override val watchesTypography: Boolean = true

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NvResourceLookup,
        prev: NvComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NvComponentSnapshot? {
        val row = scene.rowOf(table, nodeIndex)
        if (row < 0) return null
        val secure = table.bool(row, TextInput.SECURE)
        val inputKind = table.u32(row, TextInput.INPUT_KIND)
        val masked = NvTextInputHints.isSecure(secure, inputKind)
        val rawSpansId = if (masked) 0 else table.u32(row, TextInput.SPANS)
        val prevSnap = prev as? NvTextInputSnapshot
        val spans = when {
            masked || rawSpansId == 0 -> null
            prevSnap != null && prevSnap.spansResId == rawSpansId && reusable(rawSpansId) -> prevSnap.spans
            else -> decodeSpansResource(resources, rawSpansId)
        }
        return NvTextInputSnapshot(
            value = scene.text(table, row, TextInput.VALUE),
            placeholder = scene.text(table, row, TextInput.PLACEHOLDER),
            secure = secure,
            multiline = table.bool(row, TextInput.MULTILINE),
            readOnly = table.bool(row, TextInput.READ_ONLY),
            inputKind = inputKind,
            inputMode = table.u32(row, TextInput.INPUT_MODE),
            autofill = if (table.isPresent(row, TextInput.AUTOFILL)) table.u32(row, TextInput.AUTOFILL) else null,
            maxLength = table.u32(row, TextInput.MAX_LENGTH),
            valueGen = table.u32(row, TextInput.VALUE_GEN),
            listeners = table.events(row, TextInput.EVENTS_WORD),
            spansResId = rawSpansId,
            spans = spans,
        )
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        children: @Composable () -> Unit,
    ) {
        Box(modifier)
    }

    @Composable
    override fun Content(
        node: NvNode,
        snapshot: NvComponentSnapshot,
        modifier: Modifier,
        controller: NvSurfaceController,
        visible: Boolean,
        children: @Composable () -> Unit,
    ) {
        val input = snapshot as? NvTextInputSnapshot ?: return
        val enabled = visible && !node.semantics.disabled
        var fieldValue by remember(node.id) { mutableStateOf(TextFieldValue(input.value, TextRange(input.value.length))) }
        val controlled = remember(node.id) {
            NvControlledText().apply { appPublished(input.value, input.value, input.valueGen) }
        }
        var wasComposing by remember(node.id) { mutableStateOf(false) }
        var lastComposingText by remember(node.id) { mutableStateOf("") }

        fun applyHostText(value: String, selection: TextRange = fieldValue.selection) {
            val sel = TextRange(
                selection.start.coerceIn(0, value.length),
                selection.end.coerceIn(0, value.length),
            )
            fieldValue = TextFieldValue(value, sel)
        }

        LaunchedEffect(node.id, input.value, input.valueGen) {
            if (hasActiveComposition(fieldValue.composition)) {
                controlled.deferAppValue(input.value, input.valueGen)
            } else if (controlled.appPublished(input.value, fieldValue.text, input.valueGen)) {
                applyHostText(controlled.appValue())
            }
        }

        // `onFocusChanged` reports the initial (unfocused) state on attach: only transitions are events.
        var focused by remember(node.id) { mutableStateOf(false) }
        val style = node.textStyle.toCompose(LocalDensity.current)
        val autofillManager = LocalAutofillManager.current

        fun emitCompositionIfSubscribed(eventId: Int, bit: Int, text: String) {
            if ((input.listeners and bit) != 0) {
                controller.sendTableEventText(TextInput.KEY, eventId, node.id, Utf8.wellFormed(text))
            }
        }

        fun applyIncoming(incoming: TextFieldValue): String {
            val comp = incoming.composition
            if (hasActiveComposition(comp)) {
                val start = comp!!.min.coerceIn(0, incoming.text.length)
                val end = comp.max.coerceIn(start, incoming.text.length)
                val slice = incoming.text.substring(start, end)
                if (!wasComposing) {
                    wasComposing = true
                    lastComposingText = slice
                    emitCompositionIfSubscribed(TextInput.Event.COMPOSITION_START, TextInput.Listeners.COMPOSITION_START, slice)
                } else if (slice != lastComposingText) {
                    lastComposingText = slice
                    emitCompositionIfSubscribed(TextInput.Event.COMPOSITION_UPDATE, TextInput.Listeners.COMPOSITION_UPDATE, slice)
                }
            } else if (wasComposing) {
                wasComposing = false
                val ended = lastComposingText
                lastComposingText = ""
                emitCompositionIfSubscribed(TextInput.Event.COMPOSITION_END, TextInput.Listeners.COMPOSITION_END, ended)
            }

            val outcome = reconcileTextFieldValue(controlled.dispatched(), incoming, input.maxLength)
            val typed = outcome.committedText
            if (typed == null) {
                if (!hasActiveComposition(outcome.nextValue.composition) && controlled.replayPendingPublish(outcome.nextValue.text)) {
                    applyHostText(controlled.appValue(), outcome.nextValue.selection)
                    return controlled.appValue()
                }
                fieldValue = outcome.nextValue
                return outcome.nextValue.text
            }
            if (!controlled.userEdited(typed)) {
                fieldValue = outcome.nextValue
                return controlled.dispatched()
            }
            return if (controller.dispatchIsSynchronous) {
                controller.sendTableEventText(TextInput.KEY, TextInput.Event.CHANGE, node.id, typed)
                val verdictSnap = controller.scene[node.id]?.component as? NvTextInputSnapshot
                val verdict = verdictSnap?.value ?: typed
                val verdictGen = verdictSnap?.valueGen ?: controlled.lastValueGen()
                if (controlled.appAnswered(verdict, verdictGen)) {
                    applyHostText(verdict, outcome.nextValue.selection)
                } else {
                    fieldValue = outcome.nextValue
                }
                verdict
            } else {
                fieldValue = outcome.nextValue
                controller.sendTableEventText(TextInput.KEY, TextInput.Event.CHANGE, node.id, typed)
                typed
            }
        }

        val submitAction: () -> Unit = {
            val finalText = applyIncoming(fieldValue.copy(composition = null))
            autofillManager?.commit()
            controller.sendTableEventText(TextInput.KEY, TextInput.Event.SUBMIT, node.id, finalText)
        }
        val currentSubmit by rememberUpdatedState(submitAction)
        val keyboardActions = remember(node.id) {
            KeyboardActions(
                onDone = { currentSubmit() },
                onSearch = { currentSubmit() },
            )
        }

        val masked = NvTextInputHints.isSecure(input.secure, input.inputKind)
        val visualTransformation = remember(masked, input.spans) {
            when {
                masked -> PASSWORD_TRANSFORMATION
                input.spans == null || input.spans.isEmpty -> VisualTransformation.None
                else -> SpansVisualTransformation(input.spans)
            }
        }
        BasicTextField(
            value = fieldValue,
            onValueChange = { incoming -> applyIncoming(incoming) },
            enabled = enabled,
            modifier = with(NvTextInputComposeHints) { modifier.applyAutofillSemantics(input.autofill) }
                .onFocusChanged {
                    if (it.isFocused != focused) {
                        focused = it.isFocused
                        if (!it.isFocused && hasActiveComposition(fieldValue.composition)) {
                            applyIncoming(fieldValue.copy(composition = null))
                        }
                        controller.focusChanged(node.id, it.isFocused)
                    }
                },
            readOnly = input.readOnly,
            singleLine = !NvTextInputHints.effectiveMultiline(input.multiline, input.secure, input.inputKind),
            textStyle = style,
            visualTransformation = visualTransformation,
            keyboardOptions = NvTextInputComposeHints.keyboardOptions(input),
            keyboardActions = keyboardActions,
            decorationBox = { field ->
                if (fieldValue.text.isEmpty() && input.placeholder.isNotEmpty()) {
                    BasicText(input.placeholder, style = style.copy(color = style.color.copy(alpha = 0.5f)))
                }
                field()
            },
        )
    }

    private companion object {
        val PASSWORD_TRANSFORMATION = PasswordVisualTransformation()

        fun decodeSpansResource(resources: NvResourceLookup, resId: Int): NvTextInputSpans? {
            if (resId == 0) return null
            val res = resources.resource(resId) ?: return null
            if (res.kind != TextInput.SPANS_RESOURCE_KIND) return null
            return NvTextInputSpans.decode(res.bytes)
        }
    }
}
