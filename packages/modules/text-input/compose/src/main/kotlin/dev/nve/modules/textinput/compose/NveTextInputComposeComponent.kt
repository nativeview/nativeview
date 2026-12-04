package dev.nve.modules.textinput.compose

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalAutofillManager
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.VisualTransformation
import dev.nve.compose.NveComponentSnapshot
import dev.nve.compose.NveComposeNativeViewComponent
import dev.nve.compose.NveNode
import dev.nve.compose.NveResourceLookup
import dev.nve.compose.NveSurfaceController
import dev.nve.compose.toCompose
import dev.nve.host.Key64
import dev.nve.host.SceneReader
import dev.nve.host.TableReader
import dev.nve.host.Utf8
import dev.nve.modules.textinput.NveTextInputHints
import dev.nve.modules.textinput.generated.NveTextInputTables.TextInput
import dev.nve.modules.textinput.generated.NveTextInputValues.InputMode

/** Compose-immutable snapshot of an `nve.text_input` node captured during `NveSceneCapture`. */
@Immutable
data class NveTextInputSnapshot(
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
) : NveComponentSnapshot

/** Pure IME-safe edit reconciliation outcome. */
data class TextFieldEditOutcome(
    val nextValue: TextFieldValue,
    val committedText: String?,
)

/**
 * Pure IME-safe `TextFieldValue` reconciler: preserves active IME composition (`composition != null`)
 * without clamping `maxLength` or emitting `change`, then repairs lone surrogates and clamps
 * Unicode grapheme clusters (`BreakIterator`) once composition commits.
 */
fun reconcileTextFieldValue(
    previousCommittedText: String,
    incoming: TextFieldValue,
    maxLength: Int,
): TextFieldEditOutcome {
    if (incoming.composition != null) {
        return TextFieldEditOutcome(nextValue = incoming, committedText = null)
    }
    val clamped = NveTextInputComposeHints.clampMaxLength(Utf8.wellFormed(incoming.text), maxLength)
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
 * Pluggable Jetpack Compose [NveComposeNativeViewComponent] for `nve.text_input`: controlled
 * `BasicTextField` with synchronous verdict / paired echo suppression, `SceneFact::ValueGeneration`
 * resets, Compose 1.8 autofill hints, grapheme-safe `maxLength`, IME composition events, and
 * generic `sendTableEventText` dispatch.
 */
class NveTextInputComposeComponent : NveComposeNativeViewComponent {
    override val tableKey: Key64 = TextInput.KEY

    override val watchesTypography: Boolean = true

    override fun capture(
        scene: SceneReader,
        table: TableReader,
        nodeIndex: Int,
        resources: NveResourceLookup,
        prev: NveComponentSnapshot?,
        reusable: (Int) -> Boolean,
    ): NveComponentSnapshot? {
        val row = scene.rowOf(table, nodeIndex)
        if (row < 0) return null
        return NveTextInputSnapshot(
            value = scene.text(table, row, TextInput.VALUE),
            placeholder = scene.text(table, row, TextInput.PLACEHOLDER),
            secure = table.bool(row, TextInput.SECURE),
            multiline = table.bool(row, TextInput.MULTILINE),
            readOnly = table.bool(row, TextInput.READ_ONLY),
            inputKind = table.u32(row, TextInput.INPUT_KIND),
            inputMode = table.u32(row, TextInput.INPUT_MODE),
            autofill = if (table.isPresent(row, TextInput.AUTOFILL)) table.u32(row, TextInput.AUTOFILL) else null,
            maxLength = table.u32(row, TextInput.MAX_LENGTH),
            valueGen = scene.facts().valueGenerationAt(nodeIndex),
            listeners = table.events(row, TextInput.EVENTS_WORD),
        )
    }

    @Composable
    override fun Content(
        node: NveNode,
        snapshot: NveComponentSnapshot,
        modifier: Modifier,
        children: @Composable () -> Unit,
    ) {
        Box(modifier)
    }

    @Composable
    override fun Content(
        node: NveNode,
        snapshot: NveComponentSnapshot,
        modifier: Modifier,
        controller: NveSurfaceController,
        visible: Boolean,
        children: @Composable () -> Unit,
    ) {
        val input = snapshot as? NveTextInputSnapshot ?: return
        val enabled = visible && !node.semantics.disabled
        var fieldValue by remember(node.id) { mutableStateOf(TextFieldValue(input.value, TextRange(input.value.length))) }
        var lastCommitted by remember(node.id) { mutableStateOf(input.value) }
        var lastValueGen by remember(node.id) { mutableIntStateOf(input.valueGen) }
        var wasComposing by remember(node.id) { mutableStateOf(false) }
        var lastComposingText by remember(node.id) { mutableStateOf("") }
        // Values sent while paired and not yet echoed, oldest first (capped at 32 like host-cxx `ControlledText`).
        val inFlight = remember(node.id) { ArrayDeque<String>() }

        LaunchedEffect(node.id, input.value, input.valueGen) {
            val genChanged = input.valueGen != lastValueGen
            lastValueGen = input.valueGen
            if (genChanged) {
                inFlight.clear()
                lastCommitted = input.value
                if (fieldValue.composition == null && fieldValue.text != input.value) {
                    val sel = TextRange(
                        fieldValue.selection.start.coerceIn(0, input.value.length),
                        fieldValue.selection.end.coerceIn(0, input.value.length),
                    )
                    fieldValue = TextFieldValue(input.value, sel)
                }
            } else {
                val echoed = inFlight.indexOf(input.value)
                if (echoed >= 0) {
                    repeat(echoed + 1) { inFlight.removeFirst() }
                } else {
                    inFlight.clear()
                    lastCommitted = input.value
                    if (fieldValue.composition == null && fieldValue.text != input.value) {
                        val sel = TextRange(
                            fieldValue.selection.start.coerceIn(0, input.value.length),
                            fieldValue.selection.end.coerceIn(0, input.value.length),
                        )
                        fieldValue = TextFieldValue(input.value, sel)
                    }
                }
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
            if (comp != null && !comp.collapsed) {
                val start = comp.min.coerceIn(0, incoming.text.length)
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

            val outcome = reconcileTextFieldValue(lastCommitted, incoming, input.maxLength)
            val typed = outcome.committedText
            if (typed == null) {
                fieldValue = outcome.nextValue
                return outcome.nextValue.text
            }
            return if (controller.dispatchIsSynchronous) {
                controller.sendTableEventText(TextInput.KEY, TextInput.Event.CHANGE, node.id, typed)
                val verdict = (controller.scene[node.id]?.component as? NveTextInputSnapshot)?.value ?: typed
                lastCommitted = verdict
                val sel = TextRange(
                    outcome.nextValue.selection.start.coerceIn(0, verdict.length),
                    outcome.nextValue.selection.end.coerceIn(0, verdict.length),
                )
                fieldValue = TextFieldValue(verdict, sel)
                verdict
            } else {
                if (inFlight.size >= MAX_IN_FLIGHT_ECHOES) inFlight.removeFirst()
                inFlight.addLast(typed)
                lastCommitted = typed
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

        val masked = NveTextInputHints.isSecure(input.secure, input.inputKind)
        BasicTextField(
            value = fieldValue,
            onValueChange = { incoming -> applyIncoming(incoming) },
            enabled = enabled,
            modifier = with(NveTextInputComposeHints) { modifier.applyAutofillSemantics(input.autofill) }
                .onFocusChanged {
                    if (it.isFocused != focused) {
                        focused = it.isFocused
                        if (!it.isFocused && fieldValue.composition != null) {
                            applyIncoming(fieldValue.copy(composition = null))
                        }
                        controller.focusChanged(node.id, it.isFocused)
                    }
                },
            readOnly = input.readOnly,
            singleLine = !input.multiline,
            textStyle = style,
            visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
            keyboardOptions = NveTextInputComposeHints.keyboardOptions(input),
            keyboardActions = KeyboardActions(
                onDone = { submitAction() },
                onSearch = { submitAction() },
            ),
            decorationBox = { field ->
                if (fieldValue.text.isEmpty() && input.placeholder.isNotEmpty()) {
                    BasicText(input.placeholder, style = style.copy(color = style.color.copy(alpha = 0.5f)))
                }
                field()
            },
        )
    }

    private companion object {
        const val MAX_IN_FLIGHT_ECHOES = 32
    }
}
