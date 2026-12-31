package io.github.nativeview.modules.textinput;

import android.content.Context;
import android.os.Build;
import android.text.Editable;
import android.text.InputFilter;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.autofill.AutofillManager;
import android.view.inputmethod.EditorInfo;
import android.widget.EditText;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.host.AndroidKeys;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.KeySend;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.Utf8;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.modules.textinput.generated.NvTextInputSelectionPolicy;
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput;

import java.nio.ByteBuffer;
import java.util.HashMap;
import java.util.Map;

/**
 * Pluggable Android Views {@link NvAndroidNativeViewComponent} for {@code nv.text_input}:
 * mounts native {@link EditText}s with controlled-text echo suppression, {@code ValueGeneration}
 * resets, IME composition clamping/events, grapheme {@code maxLength}, autofill hints, and
 * generic table-event dispatch via {@code EventRingWriter#tableEventText}.
 */
public final class NvTextInputAndroidComponent implements NvAndroidNativeViewComponent {
    private static final InputFilter[] NO_FILTERS = new InputFilter[0];

    private final Map<Integer, NodeState> states = new HashMap<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private final float[] insets = new float[4];
    private final SceneSemantics.TextStyle textStyle = new SceneSemantics.TextStyle();
    private final KeySend keySend = new KeySend();
    private final int[] keyDisp = new int[1];
    private int reconcileDepth;

    @Override public Key64 tableKey() { return TextInput.KEY; }
    @Override public boolean watchesTypography() { return true; }
    @Override public void onReconcileStart() { reconcileDepth++; }
    @Override public void onReconcileEnd() { if (reconcileDepth > 0) reconcileDepth--; }
    @Override public boolean focus(View view) { return view instanceof NvEditText && ((NvEditText) view).focusWithKeyboard(); }
    @Override public boolean blur(View view) { if (view == null) return false; view.clearFocus(); return true; }

    @Override
    public View mount(
            Context context,
            int nodeId,
            int subtag,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density) {
        final NvEditText edit = new NvEditText(context);
        edit.setIncludeFontPadding(false); edit.setMinHeight(0); edit.setMinimumHeight(0);
        edit.setImeOptions(EditorInfo.IME_ACTION_DONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI);
        final NodeState state = new NodeState(edit, host);
        states.put(nodeId, state);

        edit.setOnCommitReady(() -> {
            if (reconcileDepth == 0) commit(nodeId, state, false);
        });
        edit.setOnComposition((eventId, text) -> {
            if (reconcileDepth != 0) return;
            final int bit = compositionListenerBit(eventId);
            if (bit != 0 && (state.listeners & bit) != 0) {
                final String safe = Utf8.wellFormed(text);
                state.host.send(r -> r.tableEventText(
                        TextInput.KEY, eventId, nodeId, nowUs(), 0, 0, 0, 0, 0, 0, 0, safe));
            }
            if ((state.listeners & TextInput.Listeners.SELECTION_RECT) != 0) {
                emitSelectionRect(nodeId, state, NvTextInputSelectionRect.LIVE_QUERY_SENTINEL,
                        NvTextInputSelectionRect.LIVE_QUERY_SENTINEL, 0);
            }
        });
        edit.setOnSelectionChange((selStart, selEnd) -> {
            if (reconcileDepth != 0) return;
            final Editable ed = edit.getText();
            if (!NvEditText.hasActiveComposingSpan(ed)) {
                final CharSequence text = ed == null ? "" : ed;
                if (state.selection.onUserSelection(text, selStart, selEnd, false, state.selScratch)
                        && (state.listeners & TextInput.Listeners.SELECTION_CHANGE) != 0) {
                    final int anchorUtf8 = state.selScratch[0];
                    final int focusUtf8 = state.selScratch[1];
                    state.host.send(r -> r.tableEvent(
                            TextInput.KEY, TextInput.Event.SELECTION_CHANGE, nodeId, nowUs(), 0,
                            anchorUtf8, focusUtf8, NvTextInputSelectionPolicy.TEXT_INPUT_EVENT_SELECTION_PRESENT, 0, 0, 0, null));
                }
            }
            if ((state.listeners & TextInput.Listeners.SELECTION_RECT) != 0) {
                emitSelectionRect(nodeId, state, NvTextInputSelectionRect.LIVE_QUERY_SENTINEL,
                        NvTextInputSelectionRect.LIVE_QUERY_SENTINEL, 0);
            }
        });
        edit.setOnScrollChange(() -> {
            if (reconcileDepth == 0 && (state.listeners & TextInput.Listeners.SELECTION_RECT) != 0) {
                emitSelectionRect(nodeId, state, NvTextInputSelectionRect.LIVE_QUERY_SENTINEL,
                        NvTextInputSelectionRect.LIVE_QUERY_SENTINEL, 0);
            }
        });
        edit.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or_, ob) -> {
            if (states.get(nodeId) != state) return;
            if ((b - t) != (ob - ot)) applyClampedPadding(edit, state, b - t);
            if (state.selectionRect.hasPendingQuery(state.rectQueryGen)) {
                emitSelectionRect(nodeId, state, state.rectQueryStart, state.rectQueryEnd, state.rectQueryGen);
            }
            if (states.get(nodeId) == state && (state.listeners & TextInput.Listeners.SELECTION_RECT) != 0 && edit.hasFocus()) {
                emitSelectionRect(nodeId, state, NvTextInputSelectionRect.LIVE_QUERY_SENTINEL,
                        NvTextInputSelectionRect.LIVE_QUERY_SENTINEL, 0);
            }
        });
        edit.setOnEditorActionListener((v, actionId, event) -> {
            if (reconcileDepth != 0 || !isSubmit(actionId, event)) return false;
            final String text = commit(nodeId, state, true);
            state.host.send(r -> r.tableEventText(
                    TextInput.KEY, TextInput.Event.SUBMIT, nodeId, nowUs(), 0, 0, 0, 0, 0, 0, 0, text));
            commitAutofill(context);
            if (states.get(nodeId) == state && !state.effMulti && state.blurOnSubmit && edit.hasFocus()) {
                edit.clearFocus();
            }
            return true;
        });
        edit.setOnFocusChangeListener((v, focused) -> {
            if (reconcileDepth != 0) return;
            if (!focused && NvEditText.hasActiveComposingSpan(edit.getText())) {
                commit(nodeId, state, true);
            }
            state.host.send(r -> {
                if (focused) r.focus(nodeId, nowUs());
                else r.blur(nodeId, nowUs());
            });
        });
        edit.setOnKeyEvent(ev -> handleKeyEvent(nodeId, state, ev));

        applyRow(state, nodeId, scene, table, host, density, true);
        return edit;
    }

    @Override
    public void sync(
            View view,
            int nodeId,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean full) {
        final NodeState state = states.get(nodeId);
        if (state == null || state.edit != view) return;
        applyRow(state, nodeId, scene, table, host, density, full);
    }

    @Override
    public void unmount(View view, int nodeId) {
        final NodeState state = states.remove(nodeId);
        if (state != null) {
            state.spanApplier.clear(state.edit.getText());
            state.edit.clearListeners();
        } else if (view instanceof NvEditText) {
            ((NvEditText) view).clearListeners();
        }
    }

    @Override
    public void clear() {
        for (NodeState state : states.values()) {
            state.spanApplier.clear(state.edit.getText());
            state.edit.clearListeners();
        }
        states.clear();
    }

    @Override
    public void onDirtyResource(int resourceId, SceneReader scene, TableReader table, FrameHost host, float density) {
        if (resourceId == 0) return;
        for (Map.Entry<Integer, NodeState> entry : states.entrySet()) {
            final NodeState st = entry.getValue();
            if (st.spansResId == resourceId && !st.effectiveSecure) {
                st.spansDirty = true;
                syncSpans(st, resourceId, host);
            }
            if (st.conversationContextResId == resourceId && !st.effectiveSecure) {
                st.conversationContextDirty = true;
                syncConversationContext(st, resourceId, host);
            }
        }
    }

    private void applyRow(
            NodeState st, int nodeId, SceneReader scene, TableReader table, FrameHost host, float density, boolean full) {
        st.host = host;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return;
        final NvEditText edit = st.edit;

        tables.bind(scene);
        final int nextListeners = table.events(row, TextInput.EVENTS_WORD);
        if ((nextListeners & TextInput.Listeners.SELECTION_RECT) == 0
                && (st.listeners & TextInput.Listeners.SELECTION_RECT) != 0) {
            st.selectionRect.onUnsubscribed();
        }
        st.listeners = nextListeners;
        st.density = density;
        final int qStart = table.u32(row, TextInput.RECT_QUERY_START), qEnd = table.u32(row, TextInput.RECT_QUERY_END), qGen = table.u32(row, TextInput.RECT_QUERY_GEN);
        st.rectQueryStart = qStart; st.rectQueryEnd = qEnd; st.rectQueryGen = qGen;
        final boolean runQuery = st.selectionRect.hasPendingQuery(qGen);
        final boolean runLive = (nextListeners & TextInput.Listeners.SELECTION_RECT) != 0 && edit.hasFocus();
        if (runQuery || runLive) {
            edit.post(() -> {
                if (states.get(nodeId) != st) return;
                if (runQuery) emitSelectionRect(nodeId, st, qStart, qEnd, qGen);
                if (runLive && states.get(nodeId) == st) {
                    emitSelectionRect(
                            nodeId, st, NvTextInputSelectionRect.LIVE_QUERY_SENTINEL,
                            NvTextInputSelectionRect.LIVE_QUERY_SENTINEL, 0);
                }
            });
        }

        final String placeholder = scene.text(table, row, TextInput.PLACEHOLDER);
        final CharSequence hint = edit.getHint();
        if (!placeholder.contentEquals(hint == null ? "" : hint)) edit.setHint(placeholder.isEmpty() ? null : placeholder);
        final boolean secure = table.bool(row, TextInput.SECURE), multiline = table.bool(row, TextInput.MULTILINE);
        final int kind = table.u32(row, TextInput.INPUT_KIND), mode = table.u32(row, TextInput.INPUT_MODE);
        final int autofill = table.u32Or(row, TextInput.AUTOFILL, -1);
        final int type = NvTextInputHints.inputType(secure, multiline, kind, mode, autofill);
        final boolean readOnly = table.bool(row, TextInput.READ_ONLY);
        if (st.inputType != type || st.readOnly != readOnly) {
            quietly(() -> { edit.setInputType(type); if (readOnly) edit.setKeyListener(null); });
            st.inputType = type; st.readOnly = readOnly;
        }
        final int ime = NvTextInputHints.imeOptions(multiline, kind, mode, secure);
        if (st.imeOptions != ime) { edit.setImeOptions(ime); st.imeOptions = ime; }
        if (st.autofillHint != autofill) { NvTextInputHints.applyAutofillHints(edit, autofill); st.autofillHint = autofill; }
        final int maxLen = table.u32(row, TextInput.MAX_LENGTH);
        if (st.maxLength != maxLen) {
            edit.setFilters(maxLen > 0 ? new InputFilter[] { new NvEditText.GraphemeLengthFilter(maxLen) } : NO_FILTERS);
            st.maxLength = maxLen;
        }

        final boolean effMulti = NvTextInputHints.effectiveMultiline(multiline, secure, kind);
        final SceneSemantics.TextStyle resolvedStyle = textStyle.resolve(scene, tables, nodeIndex);
        NvSceneRenderer.applyTextStyle(edit, resolvedStyle, scene.facts().layoutDirectionAt(nodeIndex));
        // Single-line centers text/hint/caret vertically (matching Compose/iOS/web); multiline stays top-aligned.
        edit.setGravity((effMulti ? Gravity.TOP : Gravity.CENTER_VERTICAL)
                | (edit.getGravity() & Gravity.HORIZONTAL_GRAVITY_MASK));
        // Derive WCAG AA (>= 4.5:1) muted placeholder tint against the effective background when
        // PLACEHOLDER_COLOR is absent so theme toggles and mid-gray text stay legible.
        final int textArgb = Rgba.toArgb(resolvedStyle.color);
        edit.setCaretColor(textArgb, density);
        final int hintArgb = table.isPresent(row, TextInput.PLACEHOLDER_COLOR)
                ? Rgba.toArgb(table.u32(row, TextInput.PLACEHOLDER_COLOR))
                : NvPlaceholderContrast.resolve(scene, tables, host, nodeIndex, textArgb);
        if (!st.hintColorSet || st.hintColorArgb != hintArgb) {
            edit.setHintTextColor(hintArgb); st.hintColorArgb = hintArgb; st.hintColorSet = true;
        }
        // The text sits in the node's content box (border + app padding, e.g. room for a leading
        // search icon); on compact single-line fields, cap vertical padding so TextView never clips
        // glyphs or defeats Gravity.CENTER_VERTICAL (re-evaluated on layout-only resizes too).
        SceneSemantics.contentInsets(scene, tables, nodeIndex, insets);
        st.effMulti = effMulti;
        st.blurOnSubmit = table.bool(row, TextInput.BLUR_ON_SUBMIT);
        st.padL = Math.round(insets[0] * density); st.padT = Math.round(insets[1] * density);
        st.padR = Math.round(insets[2] * density); st.padB = Math.round(insets[3] * density);
        applyClampedPadding(edit, st, Math.round(Math.max(0f, SceneSemantics.finite(scene.height(nodeIndex), 0f)) * density));

        final String value = scene.text(table, row, TextInput.VALUE);
        final int valueGen = table.u32(row, TextInput.VALUE_GEN);
        final Editable current = edit.getText();
        final boolean composing = NvEditText.hasActiveComposingSpan(current);
        if (composing) {
            st.controlled.deferAppValue(value, valueGen);
        } else if (st.controlled.appPublished(value, current == null ? "" : current.toString(), valueGen)) {
            quietly(() -> showValue(edit, st.controlled.appValue()));
            recordWidgetSelection(st);
        }

        final int selectionStart = table.u32(row, TextInput.SELECTION_START), selectionEnd = table.u32(row, TextInput.SELECTION_END), selectionGen = table.u32(row, TextInput.SELECTION_GEN);
        if (composing || st.awaitingVerdict) {
            // A synchronous edit verdict is still being dispatched: the displayed text is the user's
            // pre-verdict edit, so the requested selection is clamped against the final text in
            // showVerdict instead.
            st.selection.deferAppSelection(selectionStart, selectionEnd, selectionGen);
        } else {
            final CharSequence displayed = edit.getText() == null ? "" : edit.getText();
            if (st.selection.appPublished(displayed, selectionStart, selectionEnd, selectionGen, st.selScratch)) {
                final int startU16 = st.selScratch[0];
                final int endU16 = st.selScratch[1];
                quietly(() -> edit.setSelection(startU16, endU16));
            }
        }

        final boolean effectiveSecure = NvTextInputHints.isSecure(secure, kind);
        final int spansResId = effectiveSecure ? 0 : table.u32(row, TextInput.SPANS);
        final int convResId = effectiveSecure ? 0 : table.u32(row, TextInput.CONVERSATION_CONTEXT);
        if (st.effectiveSecure != effectiveSecure) {
            st.effectiveSecure = effectiveSecure; st.spansDirty = true; st.conversationContextDirty = true;
        }
        if (spansResId != st.spansResId || (spansResId != 0 && (full || scene.isResourceDirty(spansResId)))) st.spansDirty = true;
        if (convResId != st.conversationContextResId || (convResId != 0 && (full || scene.isResourceDirty(convResId)))) st.conversationContextDirty = true;
        syncSpans(st, spansResId, host);
        syncConversationContext(st, convResId, host);
    }

    private static void applyClampedPadding(NvEditText edit, NodeState st, int nodeH) {
        int padT = st.padT, padB = st.padB;
        if (!st.effMulti && padT + padB > 0 && nodeH > 0) {
            final int lineH = Math.max(1, edit.getPaint().getFontMetricsInt(null));
            if (padT + padB + lineH > nodeH) {
                final int maxV = Math.max(0, nodeH - lineH), sum = padT + padB;
                padT = (int) ((long) padT * maxV / sum); padB = maxV - padT;
            }
        }
        if (edit.getPaddingLeft() != st.padL || edit.getPaddingTop() != padT
                || edit.getPaddingRight() != st.padR || edit.getPaddingBottom() != padB) {
            edit.setPadding(st.padL, padT, st.padR, padB);
        }
    }

    /** Returns the latest decoded {@link NvConversationContext} for {@code nodeId} (or {@code null} when absent/secure). */
    public NvConversationContext conversationContextFor(int nodeId) {
        final NodeState st = states.get(nodeId);
        return (st == null || st.effectiveSecure) ? null : st.conversationContext;
    }

    private void syncConversationContext(NodeState st, int convResId, FrameHost host) {
        if (st.effectiveSecure || convResId == 0) {
            st.conversationContextResId = 0; st.conversationContext = null; st.conversationContextDirty = false;
            return;
        }
        if (st.conversationContextDirty || st.conversationContextResId != convResId) {
            st.conversationContextResId = convResId; st.conversationContext = decodeConversationContextResource(host, convResId);
            st.conversationContextDirty = false;
        }
    }

    private static NvConversationContext decodeConversationContextResource(FrameHost host, int resId) {
        if (host == null || resId == 0) return null;
        final ByteBuffer buf = host.resource(resId);
        if (buf == null || !TextInput.CONVERSATION_CONTEXT_RESOURCE_KIND.equals(host.resourceKind())) return null;
        return NvConversationContext.decode(buf);
    }

    private void syncSpans(NodeState st, int spansResId, FrameHost host) {
        if (st.effectiveSecure || spansResId == 0) {
            st.spansResId = 0; st.spans = null; st.spansDirty = false;
            quietly(() -> st.spanApplier.apply(st.edit.getText(), null, 0, st.edit.editGeneration()));
            return;
        }
        if (st.spansDirty || st.spansResId != spansResId) {
            st.spansResId = spansResId; st.spans = decodeSpansResource(host, spansResId); st.spansDirty = false;
        }
        quietly(() -> st.spanApplier.apply(st.edit.getText(), st.spans, st.spansResId, st.edit.editGeneration()));
    }

    private void reapplySpans(NodeState st) {
        if (!st.effectiveSecure && st.spans != null) {
            quietly(() -> st.spanApplier.apply(
                    st.edit.getText(), st.spans, st.spansResId, st.edit.editGeneration()));
        }
    }

    private static NvTextInputSpans decodeSpansResource(FrameHost host, int resId) {
        if (host == null || resId == 0) return null;
        final ByteBuffer buf = host.resource(resId);
        if (buf == null || !TextInput.SPANS_RESOURCE_KIND.equals(host.resourceKind())) return null;
        return NvTextInputSpans.decode(buf);
    }

    private String commit(int nodeId, NodeState st, boolean forceEndComposition) {
        st.edit.clearPendingCommit();
        final Editable e = st.edit.getText();
        if (e == null) return "";
        final boolean endingComposition = forceEndComposition && NvEditText.hasActiveComposingSpan(e);
        final String endedSlice = endingComposition ? st.edit.consumeComposingSlice() : null;
        final int maxLen = Math.max(0, st.maxLength);
        if (forceEndComposition || maxLen > 0) {
            quietly(() -> NvEditText.finishAndClampEditable(e, maxLen, forceEndComposition));
        }
        if (endingComposition && (st.listeners & TextInput.Listeners.COMPOSITION_END) != 0) {
            final String ended = Utf8.wellFormed(endedSlice);
            st.host.send(r -> r.tableEventText(
                    TextInput.KEY, TextInput.Event.COMPOSITION_END, nodeId, nowUs(), 0, 0, 0, 0, 0, 0, 0, ended));
        }
        final String text = Utf8.wellFormed(e);
        final boolean hadPending = st.controlled.hasPendingPublish();
        final String fallbackValue = hadPending ? st.controlled.pendingAppValue() : st.controlled.appValue();
        final int fallbackGen = hadPending ? st.controlled.pendingValueGen() : st.controlled.lastValueGen();
        final int seqBefore = st.controlled.publishSeq();
        if (st.controlled.userEdited(text)) {
            st.selection.consumePendingGenOnUserEdit();
            final int anchorUtf8 = NvTextInputSelection.utf16OffsetToUtf8Byte(text, Math.max(st.edit.getSelectionStart(), 0));
            final int focusUtf8 = NvTextInputSelection.utf16OffsetToUtf8Byte(text, Math.max(st.edit.getSelectionEnd(), 0));
            st.selection.recordSelection(anchorUtf8, focusUtf8);
            final boolean synchronous = st.host.dispatchesSynchronously();
            st.awaitingVerdict = synchronous;
            try {
                st.host.send(r -> r.tableEventText(
                        TextInput.KEY, TextInput.Event.CHANGE, nodeId, nowUs(), 0,
                        anchorUtf8, focusUtf8, NvTextInputSelectionPolicy.TEXT_INPUT_EVENT_SELECTION_PRESENT, 0, 0, 0, text));
            } finally {
                st.awaitingVerdict = false;
            }
            if (synchronous) {
                showVerdict(nodeId, seqBefore, fallbackValue, fallbackGen);
            }
            if (states.get(nodeId) == st) {
                reapplySpans(st);
            }
        } else {
            final boolean valueReplayed = st.controlled.replayPendingPublish(text);
            if (valueReplayed) {
                quietly(() -> {
                    showValue(st.edit, st.controlled.appValue());
                    if (!st.effectiveSecure && st.spans != null) {
                        st.spanApplier.apply(st.edit.getText(), st.spans, st.spansResId, st.edit.editGeneration());
                    }
                });
                recordWidgetSelection(st);
            } else {
                reapplySpans(st);
            }
            replayPendingSelection(st);
        }
        return st.host.dispatchesSynchronously() ? st.controlled.appValue() : st.controlled.dispatched();
    }

    private void showVerdict(int nodeId, int seqBefore, String fallbackValue, int fallbackGen) {
        final NodeState st = states.get(nodeId);
        if (st == null) return;
        final boolean publishedDuringSend = st.controlled.publishSeq() != seqBefore;
        final String verdict = publishedDuringSend ? st.controlled.appValue() : fallbackValue;
        final int verdictGen = publishedDuringSend ? st.controlled.lastValueGen() : fallbackGen;
        if (st.controlled.appAnswered(verdict, verdictGen)) {
            quietly(() -> {
                showValue(st.edit, st.controlled.appValue());
                if (!st.effectiveSecure && st.spans != null) {
                    st.spanApplier.apply(st.edit.getText(), st.spans, st.spansResId, st.edit.editGeneration());
                }
            });
            recordWidgetSelection(st);
        }
        replayPendingSelection(st);
    }

    /** Applies a selection deferred during IME composition or a synchronous verdict to the final text. */
    private void replayPendingSelection(NodeState st) {
        final CharSequence displayed = st.edit.getText() == null ? "" : st.edit.getText();
        if (st.selection.replayPendingSelection(displayed, st.selScratch)) {
            final int startU16 = st.selScratch[0];
            final int endU16 = st.selScratch[1];
            quietly(() -> st.edit.setSelection(startU16, endU16));
        }
    }

    private static void recordWidgetSelection(NodeState st) {
        final Editable ed = st.edit.getText();
        st.selection.recordSelectionUtf16(
                ed == null ? "" : ed,
                Math.max(st.edit.getSelectionStart(), 0),
                Math.max(st.edit.getSelectionEnd(), 0));
    }

    private void emitSelectionRect(int nodeId, NodeState st, int queryStart, int queryEnd, int queryGen) {
        if (queryGen == 0) {
            if ((st.listeners & TextInput.Listeners.SELECTION_RECT) == 0) return;
        } else if (queryGen != st.rectQueryGen || !st.selectionRect.hasPendingQuery(queryGen)) {
            return;
        }
        final boolean composing = NvEditText.hasActiveComposingSpan(st.edit.getText());
        if (!NvTextInputSelectionRect.measureEditText(
                st.edit, st.density, queryStart, queryEnd, composing, queryGen, st.rectScratch)) {
            return;
        }
        if (!st.selectionRect.shouldEmit(st.rectScratch)) return;
        final int p0 = st.rectScratch[0], p1 = st.rectScratch[1], p2 = st.rectScratch[2];
        final int p3 = st.rectScratch[3], p4 = st.rectScratch[4], p5 = st.rectScratch[5];
        final int status = st.host.send(r -> r.tableEvent(
                TextInput.KEY, TextInput.Event.SELECTION_RECT, nodeId, nowUs(), 0,
                p0, p1, p2, p3, p4, p5, null));
        if (status == NvRuntimeAbi.STATUS_OK) {
            if (queryGen != 0) st.selectionRect.ackQuery(queryGen);
        } else if (queryGen == 0) {
            st.selectionRect.onUnsubscribed();
        }
    }

    private boolean handleKeyEvent(int nodeId, NodeState st, KeyEvent ev) {
        if (reconcileDepth != 0 || st.host == null || !st.edit.isEnabled()) return false;
        final int action = ev.getAction();
        if (action != KeyEvent.ACTION_DOWN && action != KeyEvent.ACTION_UP) return false;
        final int code = ev.getKeyCode();
        final boolean down = action == KeyEvent.ACTION_DOWN, composing = NvEditText.hasActiveComposingSpan(st.edit.getText());
        final int flags = NvAbi.EVENT_FLAG_IN_TEXT_INPUT | (composing ? NvAbi.EVENT_FLAG_COMPOSING : 0)
                | (ev.isMetaPressed() ? NvAbi.EVENT_FLAG_MOD_META : 0) | (ev.isCtrlPressed() ? NvAbi.EVENT_FLAG_MOD_CTRL : 0)
                | (ev.isAltPressed() ? NvAbi.EVENT_FLAG_MOD_ALT : 0) | (ev.isShiftPressed() ? NvAbi.EVENT_FLAG_MOD_SHIFT : 0)
                | (ev.getRepeatCount() > 0 ? NvAbi.EVENT_FLAG_MOD_REPEAT : 0);
        keyDisp[0] = NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH;
        keySend.sendEx(st.host, down ? NvAbi.INTERACTION_EVENT_KEY_DOWN : NvAbi.INTERACTION_EVENT_KEY_UP,
                nodeId, nowUs(), AndroidKeys.key(code, ev.getUnicodeChar()), AndroidKeys.code(code), flags, code, keyDisp);
        return down && !composing && (keyDisp[0] & NvRuntimeAbi.INPUT_DISPOSITION_MASK) == NvRuntimeAbi.INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT;
    }

    private void quietly(Runnable change) {
        reconcileDepth++;
        try { change.run(); } finally { reconcileDepth--; }
    }

    private static int compositionListenerBit(int eventId) {
        switch (eventId) {
            case TextInput.Event.COMPOSITION_START: return TextInput.Listeners.COMPOSITION_START;
            case TextInput.Event.COMPOSITION_UPDATE: return TextInput.Listeners.COMPOSITION_UPDATE;
            case TextInput.Event.COMPOSITION_END: return TextInput.Listeners.COMPOSITION_END;
            default: return 0;
        }
    }

    /**
     * An IME action ({@code event == null}) or the ACTION_DOWN half of a hardware Enter
     * ({@code IME_NULL} arrives for both down and up): exactly one submit per press.
     */
    public static boolean isSubmit(int actionId, KeyEvent event) {
        if (event == null) return actionId != EditorInfo.IME_ACTION_NONE && actionId != EditorInfo.IME_NULL;
        return event.getAction() == KeyEvent.ACTION_DOWN
                && (event.getKeyCode() == KeyEvent.KEYCODE_ENTER || event.getKeyCode() == KeyEvent.KEYCODE_NUMPAD_ENTER);
    }

    /** Shows {@code value} unless already shown, keeping the caret / selection (clamped). */
    static void showValue(EditText edit, String value) {
        if (value.contentEquals(edit.getText())) return;
        final int start = NvTextInputSelection.clampUtf16Boundary(value, edit.getSelectionStart());
        final int end = NvTextInputSelection.clampUtf16Boundary(value, edit.getSelectionEnd());
        edit.setText(value);
        edit.setSelection(start, end);
    }

    /** Signals Android's {@link AutofillManager} to commit/save credentials on form submit (API 26+). */
    static void commitAutofill(Context context) {
        if (Build.VERSION.SDK_INT < 26 || context == null) return;
        final AutofillManager am = context.getSystemService(AutofillManager.class);
        if (am != null) am.commit();
    }

    private static long nowUs() {
        return System.nanoTime() / 1000L;
    }

    private static final class NodeState {
        final NvEditText edit;
        FrameHost host;
        final NvControlledText controlled = new NvControlledText();
        final NvTextInputSelection selection = new NvTextInputSelection();
        final NvTextInputSelectionRect selectionRect = new NvTextInputSelectionRect();
        final int[] selScratch = new int[2];
        final int[] rectScratch = new int[6];
        int rectQueryStart = NvTextInputSelectionRect.LIVE_QUERY_SENTINEL;
        int rectQueryEnd = NvTextInputSelectionRect.LIVE_QUERY_SENTINEL;
        int rectQueryGen;
        float density = 1f;
        final NvTextInputSpanApplier spanApplier = new NvTextInputSpanApplier();
        int listeners;
        int inputType = -1;
        int imeOptions = -1;
        int autofillHint = Integer.MIN_VALUE;
        int maxLength = -1;
        int hintColorArgb, padL, padT, padR, padB;
        boolean hintColorSet, effMulti, blurOnSubmit;
        boolean readOnly;
        boolean awaitingVerdict;
        boolean effectiveSecure;
        int spansResId;
        NvTextInputSpans spans;
        boolean spansDirty;
        int conversationContextResId;
        NvConversationContext conversationContext;
        boolean conversationContextDirty;

        NodeState(NvEditText edit, FrameHost host) {
            this.edit = edit;
            this.host = host;
        }
    }
}
