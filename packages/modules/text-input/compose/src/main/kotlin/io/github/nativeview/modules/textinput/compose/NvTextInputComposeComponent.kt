package io.github.nativeview.modules.textinput.compose

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.absolutePadding
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalAutofillManager
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.NvControlViews
import io.github.nativeview.host.AndroidKeys
import io.github.nativeview.host.generated.NvSceneFacts
import io.github.nativeview.modules.textinput.NvTextInputSelectionRect
import io.github.nativeview.compose.NvComponentSnapshot
import io.github.nativeview.compose.NvComposeNativeViewComponent
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.compose.toCompose
import io.github.nativeview.host.Key64
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.SceneSemantics
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.Utf8
import io.github.nativeview.modules.textinput.NvControlledText
import io.github.nativeview.modules.textinput.NvTextInputHints
import io.github.nativeview.modules.textinput.NvTextInputSelection
import io.github.nativeview.modules.textinput.NvTextInputSpans
import io.github.nativeview.modules.textinput.generated.NvTextInputSelectionPolicy
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import io.github.nativeview.modules.textinput.generated.NvTextInputValues.InputMode
import kotlin.math.roundToInt

/** Compose-immutable snapshot of an `nv.text_input` node captured during `NvSceneCapture`. */
@Immutable
data class NvTextInputSnapshot(
    val value: String,
    val placeholder: String = "",
    val placeholderColorRgba: Int? = null,
    val secure: Boolean = false,
    val multiline: Boolean = false,
    val readOnly: Boolean = false,
    val blurOnSubmit: Boolean = false,
    val inputKind: Int = 0,
    val inputMode: Int = InputMode.TEXT,
    val autofill: Int? = null,
    val maxLength: Int = 0,
    val valueGen: Int = 0,
    val listeners: Int = 0,
    val spansResId: Int = 0,
    val spans: NvTextInputSpans? = null,
    val conversationContextResId: Int = 0,
    val conversationContext: io.github.nativeview.modules.textinput.NvConversationContext? = null,
    val selectionStart: Int = 0,
    val selectionEnd: Int = 0,
    val selectionGen: Int = 0,
    val rectQueryStart: Int = NvTextInputSelectionRect.LIVE_QUERY_SENTINEL,
    val rectQueryEnd: Int = NvTextInputSelectionRect.LIVE_QUERY_SENTINEL,
    val rectQueryGen: Int = 0,
    /** Content-box insets (border + app padding, dp) the text sits inside: [SceneSemantics.contentInsets]. */
    val insets: NvTextInsets = NvTextInsets.ZERO,
) : NvComponentSnapshot {
    override val resourceId: Int get() = spansResId
}

/** Physical content-box insets of a text input, in dp. */
@Immutable
data class NvTextInsets(val left: Float, val top: Float, val right: Float, val bottom: Float) {
    companion object {
        val ZERO = NvTextInsets(0f, 0f, 0f, 0f)
    }
}

/** Pure IME-safe edit reconciliation outcome. */
data class TextFieldEditOutcome(
    val nextValue: TextFieldValue,
    val committedText: String?,
)

private fun hasActiveComposition(composition: TextRange?): Boolean =
    composition != null && !composition.collapsed

private fun clampTextRange(text: String, selection: TextRange): TextRange = TextRange(
    NvTextInputSelection.clampUtf16Boundary(text, selection.start),
    NvTextInputSelection.clampUtf16Boundary(text, selection.end),
)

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
    val sel = clampTextRange(clamped, incoming.selection)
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
    override val ownsFocusAndClick: Boolean get() = true

    override val watchesTypography: Boolean = true

    private val tables = SceneSemantics.Tables()
    private val insetScratch = FloatArray(4)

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
        val rawConvId = if (masked) 0 else table.u32(row, TextInput.CONVERSATION_CONTEXT)
        val prevSnap = prev as? NvTextInputSnapshot
        val spans = when {
            masked || rawSpansId == 0 -> null
            prevSnap != null && prevSnap.spansResId == rawSpansId && reusable(rawSpansId) -> prevSnap.spans
            else -> decodeSpansResource(resources, rawSpansId)
        }
        val conversationContext = when {
            masked || rawConvId == 0 -> null
            prevSnap != null && prevSnap.conversationContextResId == rawConvId && reusable(rawConvId) ->
                prevSnap.conversationContext
            else -> decodeConversationContextResource(resources, rawConvId)
        }
        return NvTextInputSnapshot(
            value = scene.text(table, row, TextInput.VALUE),
            placeholder = scene.text(table, row, TextInput.PLACEHOLDER),
            placeholderColorRgba = if (table.isPresent(row, TextInput.PLACEHOLDER_COLOR)) {
                table.u32(row, TextInput.PLACEHOLDER_COLOR)
            } else {
                null
            },
            secure = secure,
            multiline = table.bool(row, TextInput.MULTILINE),
            readOnly = table.bool(row, TextInput.READ_ONLY),
            blurOnSubmit = table.bool(row, TextInput.BLUR_ON_SUBMIT),
            inputKind = inputKind,
            inputMode = table.u32(row, TextInput.INPUT_MODE),
            autofill = if (table.isPresent(row, TextInput.AUTOFILL)) table.u32(row, TextInput.AUTOFILL) else null,
            maxLength = table.u32(row, TextInput.MAX_LENGTH),
            valueGen = table.u32(row, TextInput.VALUE_GEN),
            listeners = table.events(row, TextInput.EVENTS_WORD),
            spansResId = rawSpansId,
            spans = spans,
            conversationContextResId = rawConvId,
            conversationContext = conversationContext,
            selectionStart = table.u32(row, TextInput.SELECTION_START),
            selectionEnd = table.u32(row, TextInput.SELECTION_END),
            selectionGen = table.u32(row, TextInput.SELECTION_GEN),
            rectQueryStart = table.u32(row, TextInput.RECT_QUERY_START),
            rectQueryEnd = table.u32(row, TextInput.RECT_QUERY_END),
            rectQueryGen = table.u32(row, TextInput.RECT_QUERY_GEN),
            insets = captureInsets(scene, nodeIndex, prevSnap?.insets),
        )
    }

    private fun captureInsets(scene: SceneReader, nodeIndex: Int, prev: NvTextInsets?): NvTextInsets {
        SceneSemantics.contentInsets(scene, tables.bind(scene), nodeIndex, insetScratch)
        val (l, t, r, b) = insetScratch
        return if (prev != null && prev.left == l && prev.top == t && prev.right == r && prev.bottom == b) {
            prev
        } else {
            NvTextInsets(l, t, r, b)
        }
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
        val selectionTracker = remember(node.id) { NvTextInputSelection() }
        val rectTracker = remember(node.id) { NvTextInputSelectionRect() }
        val selScratch = remember(node.id) { IntArray(2) }
        val rectScratch = remember(node.id) { IntArray(6) }
        var textLayout by remember(node.id) { mutableStateOf<TextLayoutResult?>(null) }
        var layoutCoords by remember(node.id) { mutableStateOf<LayoutCoordinates?>(null) }
        var textCoords by remember(node.id) { mutableStateOf<LayoutCoordinates?>(null) }
        val scrollState = rememberScrollState()
        val densityVal = LocalDensity.current.density
        var fieldValue by remember(node.id) {
            val initialSelection = if (input.selectionGen != 0 &&
                selectionTracker.appPublished(input.value, input.selectionStart, input.selectionEnd, input.selectionGen, selScratch)
            ) {
                TextRange(selScratch[0], selScratch[1])
            } else {
                val end = input.value.length
                selectionTracker.recordSelectionUtf16(input.value, end, end)
                TextRange(end)
            }
            mutableStateOf(TextFieldValue(input.value, initialSelection))
        }
        val controlled = remember(node.id) {
            NvControlledText().apply { appPublished(input.value, input.value, input.valueGen) }
        }
        var wasComposing by remember(node.id) { mutableStateOf(false) }
        var lastComposingText by remember(node.id) { mutableStateOf("") }

        LaunchedEffect(
            node.id,
            input.value,
            input.valueGen,
            input.selectionStart,
            input.selectionEnd,
            input.selectionGen,
        ) {
            if (hasActiveComposition(fieldValue.composition)) {
                controlled.deferAppValue(input.value, input.valueGen)
                selectionTracker.deferAppSelection(input.selectionStart, input.selectionEnd, input.selectionGen)
                return@LaunchedEffect
            }
            var nextText = fieldValue.text
            var nextSel = fieldValue.selection
            var changed = false
            if (controlled.appPublished(input.value, fieldValue.text, input.valueGen)) {
                nextText = controlled.appValue()
                nextSel = clampTextRange(nextText, fieldValue.selection)
                changed = true
            }
            if (selectionTracker.appPublished(nextText, input.selectionStart, input.selectionEnd, input.selectionGen, selScratch)) {
                nextSel = TextRange(selScratch[0], selScratch[1])
                changed = true
            } else if (changed) {
                selectionTracker.recordSelectionUtf16(nextText, nextSel.start, nextSel.end)
            }
            if (changed) {
                fieldValue = TextFieldValue(nextText, nextSel)
            }
        }

        // `onFocusChanged` reports the initial (unfocused) state on attach: only transitions are events.
        var focused by remember(node.id) { mutableStateOf(false) }
        val style = node.textStyle.toCompose(LocalDensity.current)
        val autofillManager = LocalAutofillManager.current
        val focusManager = LocalFocusManager.current
        val keyboardController = LocalSoftwareKeyboardController.current

        fun emitCompositionIfSubscribed(eventId: Int, bit: Int, text: String) {
            if ((input.listeners and bit) != 0) {
                controller.sendTableEventText(TextInput.KEY, eventId, node.id, Utf8.wellFormed(text))
            }
        }

        fun maybeEmitSelectionChange(text: String, selection: TextRange) {
            if (selectionTracker.onUserSelection(text, selection.start, selection.end, false, selScratch) &&
                (input.listeners and TextInput.Listeners.SELECTION_CHANGE) != 0
            ) {
                controller.sendTableEvent(
                    tableKey = TextInput.KEY,
                    eventId = TextInput.Event.SELECTION_CHANGE,
                    nodeId = node.id,
                    p0 = selScratch[0],
                    p1 = selScratch[1],
                    p2 = NvTextInputSelectionPolicy.TEXT_INPUT_EVENT_SELECTION_PRESENT,
                )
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
                if (!hasActiveComposition(outcome.nextValue.composition)) {
                    var nextText = outcome.nextValue.text
                    var nextSel = outcome.nextValue.selection
                    var hostApplied = false
                    if (controlled.replayPendingPublish(nextText)) {
                        nextText = controlled.appValue()
                        nextSel = clampTextRange(nextText, nextSel)
                        hostApplied = true
                    }
                    if (selectionTracker.replayPendingSelection(nextText, selScratch)) {
                        nextSel = TextRange(selScratch[0], selScratch[1])
                        hostApplied = true
                    } else if (hostApplied) {
                        selectionTracker.recordSelectionUtf16(nextText, nextSel.start, nextSel.end)
                    }
                    if (hostApplied) {
                        fieldValue = TextFieldValue(nextText, nextSel)
                        return nextText
                    }
                    fieldValue = outcome.nextValue
                    maybeEmitSelectionChange(outcome.nextValue.text, outcome.nextValue.selection)
                    return outcome.nextValue.text
                }
                fieldValue = outcome.nextValue
                return outcome.nextValue.text
            }
            if (!controlled.userEdited(typed)) {
                fieldValue = outcome.nextValue
                maybeEmitSelectionChange(outcome.nextValue.text, outcome.nextValue.selection)
                return controlled.dispatched()
            }
            selectionTracker.consumePendingGenOnUserEdit()
            val anchorUtf8 = NvTextInputSelection.utf16OffsetToUtf8Byte(typed, outcome.nextValue.selection.start)
            val focusUtf8 = NvTextInputSelection.utf16OffsetToUtf8Byte(typed, outcome.nextValue.selection.end)
            selectionTracker.recordSelection(anchorUtf8, focusUtf8)
            return if (controller.dispatchIsSynchronous) {
                controller.sendTableEventText(
                    tableKey = TextInput.KEY,
                    eventId = TextInput.Event.CHANGE,
                    nodeId = node.id,
                    text = typed,
                    p0 = anchorUtf8,
                    p1 = focusUtf8,
                    p2 = NvTextInputSelectionPolicy.TEXT_INPUT_EVENT_SELECTION_PRESENT,
                )
                val verdictSnap = controller.scene[node.id]?.component as? NvTextInputSnapshot
                val verdict = verdictSnap?.value ?: typed
                val verdictGen = verdictSnap?.valueGen ?: controlled.lastValueGen()
                val textRewritten = controlled.appAnswered(verdict, verdictGen)
                val nextText = if (textRewritten) verdict else outcome.nextValue.text
                var nextSel = if (textRewritten) {
                    clampTextRange(nextText, outcome.nextValue.selection)
                } else {
                    outcome.nextValue.selection
                }
                if (verdictSnap != null &&
                    selectionTracker.appPublished(
                        nextText,
                        verdictSnap.selectionStart,
                        verdictSnap.selectionEnd,
                        verdictSnap.selectionGen,
                        selScratch,
                    )
                ) {
                    nextSel = TextRange(selScratch[0], selScratch[1])
                } else if (textRewritten) {
                    selectionTracker.recordSelectionUtf16(nextText, nextSel.start, nextSel.end)
                }
                fieldValue = TextFieldValue(nextText, nextSel)
                verdict
            } else {
                fieldValue = outcome.nextValue
                controller.sendTableEventText(
                    tableKey = TextInput.KEY,
                    eventId = TextInput.Event.CHANGE,
                    nodeId = node.id,
                    text = typed,
                    p0 = anchorUtf8,
                    p1 = focusUtf8,
                    p2 = NvTextInputSelectionPolicy.TEXT_INPUT_EVENT_SELECTION_PRESENT,
                )
                typed
            }
        }

        val masked = NvTextInputHints.isSecure(input.secure, input.inputKind)
        val singleLine = !NvTextInputHints.effectiveMultiline(input.multiline, input.secure, input.inputKind)

        fun emitSelectionRect(queryStart: Int, queryEnd: Int, queryGen: Int): Boolean {
            if (queryGen == 0) {
                if ((input.listeners and TextInput.Listeners.SELECTION_RECT) == 0) return false
            } else if (queryGen != input.rectQueryGen || !rectTracker.hasPendingQuery(queryGen)) {
                return false
            }
            val measured = NvTextInputComposeRect.measureInto(
                fieldCoords = layoutCoords,
                textCoords = textCoords,
                layout = textLayout,
                text = fieldValue.text,
                selection = fieldValue.selection,
                composing = hasActiveComposition(fieldValue.composition),
                masked = masked,
                density = densityVal,
                queryStart = queryStart,
                queryEnd = queryEnd,
                queryGen = queryGen,
                outPayload = rectScratch,
            )
            if (!measured) return false
            if (!rectTracker.shouldEmit(rectScratch)) return true
            val status = controller.sendTableEvent(
                tableKey = TextInput.KEY, eventId = TextInput.Event.SELECTION_RECT, nodeId = node.id,
                p0 = rectScratch[0], p1 = rectScratch[1], p2 = rectScratch[2],
                p3 = rectScratch[3], p4 = rectScratch[4], p5 = rectScratch[5],
            )
            if (status == 0) {
                if (queryGen != 0) rectTracker.ackQuery(queryGen)
                return true
            }
            if (queryGen == 0) rectTracker.onUnsubscribed()
            return false
        }

        LaunchedEffect(node.id, input.listeners) {
            if ((input.listeners and TextInput.Listeners.SELECTION_RECT) == 0) rectTracker.onUnsubscribed()
        }
        LaunchedEffect(node.id, focused, fieldValue.composition) {
            if (focused) controller.activeTextInputComposing = hasActiveComposition(fieldValue.composition)
        }
        DisposableEffect(node.id) {
            onDispose {
                if (focused) controller.activeTextInputComposing = false
                if (controller.activeTextInputNodeId == node.id) controller.activeTextInputNodeId = 0
            }
        }
        LaunchedEffect(node.id, textLayout, fieldValue, layoutCoords, singleLine, masked) {
            val tl = textLayout ?: return@LaunchedEffect
            val vp = layoutCoords ?: return@LaunchedEffect
            if (!vp.isAttached) return@LaunchedEffect
            val layoutMatches = if (masked) tl.layoutInput.text.length == fieldValue.text.length else tl.layoutInput.text.text == fieldValue.text
            if (!layoutMatches) return@LaunchedEffect
            val target = NvTextInputComposeRect.updateScrollOffsetPx(
                scrollState.value.toFloat(), tl, fieldValue.selection.end,
                vp.size.width.toFloat(), vp.size.height.toFloat(), singleLine,
            ).roundToInt()
            if (target != scrollState.value) scrollState.scrollTo(target)
        }
        LaunchedEffect(
            node.id, input.listeners, input.rectQueryGen, input.rectQueryStart, input.rectQueryEnd,
            fieldValue, textLayout, layoutCoords, textCoords, scrollState.value, focused,
        ) {
            val runQuery = rectTracker.hasPendingQuery(input.rectQueryGen)
            val runLive = (input.listeners and TextInput.Listeners.SELECTION_RECT) != 0 && focused
            if (runQuery) emitSelectionRect(input.rectQueryStart, input.rectQueryEnd, input.rectQueryGen)
            if (runLive) emitSelectionRect(NvTextInputSelectionRect.LIVE_QUERY_SENTINEL, NvTextInputSelectionRect.LIVE_QUERY_SENTINEL, 0)
        }

        val submitAction: () -> Unit = {
            val finalText = applyIncoming(fieldValue.copy(composition = null))
            autofillManager?.commit()
            controller.sendTableEventText(TextInput.KEY, TextInput.Event.SUBMIT, node.id, finalText)
            val live = controller.scene[node.id]?.component as? NvTextInputSnapshot ?: input
            val liveSingleLine = !NvTextInputHints.effectiveMultiline(live.multiline, live.secure, live.inputKind)
            if (liveSingleLine && live.blurOnSubmit && focused && controller.activeTextInputNodeId == node.id) {
                focusManager.clearFocus(force = false)
                keyboardController?.hide()
            }
        }
        val currentSubmit by rememberUpdatedState(submitAction)
        val keyboardActions = remember(node.id) {
            KeyboardActions(
                onDone = { currentSubmit() },
                onSearch = { currentSubmit() },
            )
        }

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
            onTextLayout = { textLayout = it },
            enabled = enabled,
            modifier = with(NvTextInputComposeHints) { modifier.applyAutofillSemantics(input.autofill) }
                // The text sits in the node's content box (border + app padding, e.g. room for a
                // leading search icon), as a web `<input>` insets it.
                .absolutePadding(input.insets.left.dp, input.insets.top.dp, input.insets.right.dp, input.insets.bottom.dp)
                .onGloballyPositioned { layoutCoords = it }
                .onPreviewKeyEvent { ev ->
                    val down = ev.type == KeyEventType.KeyDown
                    if (!down && ev.type != KeyEventType.KeyUp) return@onPreviewKeyEvent false
                    val composing = hasActiveComposition(fieldValue.composition)
                    val nativeEv = ev.nativeKeyEvent
                    val keyCode = nativeEv.keyCode
                    // Ancestor `NvSurface` already dispatched non-composing Tab, paste, and close keys once.
                    if (!composing) {
                        val plainTab = NvControlViews.isTraversalKey(nativeEv)
                        val paste = down && NvControlViews.isPasteKey(keyCode, ev.isCtrlPressed, ev.isAltPressed, ev.isMetaPressed)
                        if (plainTab || paste || NvSceneFacts.isCloseRequestKey(AndroidKeys.key(keyCode, 0))) {
                            return@onPreviewKeyEvent false
                        }
                    }
                    val mods = NvControlViews.keyModifiers(nativeEv)
                    val key = AndroidKeys.key(keyCode, NvControlViews.keyCharacter(nativeEv))
                    val code = AndroidKeys.code(keyCode)
                    controller.dispatchKeyPreventDefault(node.id, down, key, code, mods, keyCode, composing)
                }
                .onFocusChanged {
                    if (it.isFocused != focused) {
                        focused = it.isFocused
                        if (!it.isFocused) {
                            controller.activeTextInputComposing = false
                            if (controller.activeTextInputNodeId == node.id) controller.activeTextInputNodeId = 0
                            if (hasActiveComposition(fieldValue.composition)) {
                                applyIncoming(fieldValue.copy(composition = null))
                            }
                        } else {
                            controller.activeTextInputNodeId = node.id
                            controller.activeTextInputComposing = hasActiveComposition(fieldValue.composition)
                        }
                        controller.focusChanged(node.id, it.isFocused)
                    }
                },
            readOnly = input.readOnly,
            singleLine = singleLine,
            textStyle = style,
            cursorBrush = SolidColor(style.color),
            visualTransformation = visualTransformation,
            keyboardOptions = NvTextInputComposeHints.keyboardOptions(input),
            keyboardActions = keyboardActions,
            decorationBox = { field ->
                val minW = with(LocalDensity.current) { (layoutCoords?.size?.width ?: 0).toDp() }
                val minH = with(LocalDensity.current) { (layoutCoords?.size?.height ?: 0).toDp() }
                Box(
                    Modifier.fillMaxSize().clipToBounds().then(
                        if (singleLine) Modifier.horizontalScroll(scrollState) else Modifier.verticalScroll(scrollState),
                    ),
                ) {
                    Box(
                        Modifier.defaultMinSize(minWidth = minW, minHeight = minH),
                        contentAlignment = if (singleLine) Alignment.CenterStart else Alignment.TopStart,
                    ) {
                        if (fieldValue.text.isEmpty() && input.placeholder.isNotEmpty()) {
                            val phColor = input.placeholderColorRgba?.let { rgba ->
                                Color(Rgba.toArgb(rgba))
                            } ?: style.color.copy(alpha = 0.5f)
                            BasicText(input.placeholder, style = style.copy(color = phColor))
                        }
                        Box(Modifier.onGloballyPositioned { textCoords = it }) { field() }
                    }
                }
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

        fun decodeConversationContextResource(
            resources: NvResourceLookup,
            resId: Int,
        ): io.github.nativeview.modules.textinput.NvConversationContext? {
            if (resId == 0) return null
            val res = resources.resource(resId) ?: return null
            if (res.kind != TextInput.CONVERSATION_CONTEXT_RESOURCE_KIND) return null
            return io.github.nativeview.modules.textinput.NvConversationContext.decode(res.bytes)
        }
    }
}
