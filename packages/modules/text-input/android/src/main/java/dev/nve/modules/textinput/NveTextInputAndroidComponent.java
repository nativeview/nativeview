package dev.nve.modules.textinput;

import android.content.Context;
import android.os.Build;
import android.text.Editable;
import android.text.InputFilter;
import android.view.KeyEvent;
import android.view.View;
import android.view.autofill.AutofillManager;
import android.view.inputmethod.EditorInfo;
import android.widget.EditText;

import dev.nve.android.NveAndroidNativeViewComponent;
import dev.nve.android.NveSceneRenderer;
import dev.nve.host.FrameHost;
import dev.nve.host.Key64;
import dev.nve.host.SceneReader;
import dev.nve.host.SceneSemantics;
import dev.nve.host.TableReader;
import dev.nve.host.Utf8;
import dev.nve.modules.textinput.generated.NveTextInputTables.TextInput;
import dev.nve.modules.textinput.generated.NveTextInputValues.AutofillHint;

import java.util.ArrayDeque;
import java.util.HashMap;
import java.util.Iterator;
import java.util.Map;

/**
 * Pluggable Android Views {@link NveAndroidNativeViewComponent} for {@code nve.text_input}:
 * mounts native {@link EditText}s with controlled-text echo suppression, {@code ValueGeneration}
 * resets, IME composition clamping/events, grapheme {@code maxLength}, autofill hints, and
 * generic table-event dispatch via {@code EventRingWriter#tableEventText}.
 */
public final class NveTextInputAndroidComponent implements NveAndroidNativeViewComponent {
    private static final InputFilter[] NO_FILTERS = new InputFilter[0];
    private static final int MAX_IN_FLIGHT_ECHOES = 32;

    private final Map<Integer, NodeState> states = new HashMap<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private final SceneSemantics.TextStyle textStyle = new SceneSemantics.TextStyle();
    private int reconcileDepth;

    @Override
    public Key64 tableKey() {
        return TextInput.KEY;
    }

    @Override
    public void onReconcileStart() {
        reconcileDepth++;
    }

    @Override
    public void onReconcileEnd() {
        if (reconcileDepth > 0) reconcileDepth--;
    }

    @Override
    public boolean focus(View view) {
        return view != null && view.requestFocus();
    }

    @Override
    public boolean blur(View view) {
        if (view == null) return false;
        view.clearFocus();
        return true;
    }

    @Override
    public View mount(
            Context context,
            int nodeId,
            int subtag,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density) {
        final NveEditText edit = new NveEditText(context);
        edit.setIncludeFontPadding(false);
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
        });
        edit.setOnEditorActionListener((v, actionId, event) -> {
            if (reconcileDepth != 0 || !isSubmit(actionId, event)) return false;
            final String text = commit(nodeId, state, true);
            state.host.send(r -> r.tableEventText(
                    TextInput.KEY, TextInput.Event.SUBMIT, nodeId, nowUs(), 0, 0, 0, 0, 0, 0, 0, text));
            commitAutofill(context);
            return true;
        });
        edit.setOnFocusChangeListener((v, focused) -> {
            if (reconcileDepth != 0) return;
            if (!focused && NveEditText.hasActiveComposingSpan(edit.getText())) {
                commit(nodeId, state, true);
            }
            state.host.send(r -> {
                if (focused) r.focus(nodeId, nowUs());
                else r.blur(nodeId, nowUs());
            });
        });

        applyRow(state, nodeId, scene, table, host);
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
        applyRow(state, nodeId, scene, table, host);
    }

    @Override
    public void unmount(View view, int nodeId) {
        final NodeState state = states.remove(nodeId);
        if (state != null) {
            state.edit.clearListeners();
        } else if (view instanceof NveEditText) {
            ((NveEditText) view).clearListeners();
        }
    }

    @Override
    public void clear() {
        for (NodeState state : states.values()) {
            state.edit.clearListeners();
        }
        states.clear();
    }

    private void applyRow(NodeState st, int nodeId, SceneReader scene, TableReader table, FrameHost host) {
        st.host = host;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return;
        final NveEditText edit = st.edit;

        tables.bind(scene);
        st.listeners = table.events(row, TextInput.EVENTS_WORD);

        final String placeholder = scene.text(table, row, TextInput.PLACEHOLDER);
        final CharSequence hint = edit.getHint();
        if (!placeholder.contentEquals(hint == null ? "" : hint)) {
            edit.setHint(placeholder.isEmpty() ? null : placeholder);
        }

        final boolean secure = table.bool(row, TextInput.SECURE);
        final boolean multiline = table.bool(row, TextInput.MULTILINE);
        final int kind = table.u32(row, TextInput.INPUT_KIND);
        final int mode = table.u32(row, TextInput.INPUT_MODE);
        final int autofill = table.u32Or(row, TextInput.AUTOFILL, -1);
        final int type = NveTextInputHints.inputType(secure, multiline, kind, mode, autofill);
        final boolean readOnly = table.bool(row, TextInput.READ_ONLY);
        if (st.inputType != type || st.readOnly != readOnly) {
            quietly(() -> {
                edit.setInputType(type);
                if (readOnly) edit.setKeyListener(null);
            });
            st.inputType = type;
            st.readOnly = readOnly;
        }

        final int ime = NveTextInputHints.imeOptions(multiline, kind, mode);
        if (st.imeOptions != ime) {
            edit.setImeOptions(ime);
            st.imeOptions = ime;
        }

        if (Build.VERSION.SDK_INT >= 26 && st.autofillHint != autofill) {
            if (autofill < 0) {
                edit.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_AUTO);
                edit.setAutofillHints((String[]) null);
            } else if (autofill == AutofillHint.OFF) {
                edit.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);
                edit.setAutofillHints((String[]) null);
            } else {
                final String[] hints = NveTextInputHints.autofillHints(autofill);
                edit.setImportantForAutofill(hints != null ? View.IMPORTANT_FOR_AUTOFILL_YES : View.IMPORTANT_FOR_AUTOFILL_AUTO);
                edit.setAutofillHints(hints);
            }
            st.autofillHint = autofill;
        }

        final int maxLen = table.u32(row, TextInput.MAX_LENGTH);
        if (st.maxLength != maxLen) {
            edit.setFilters(maxLen > 0 ? new InputFilter[] { new NveEditText.GraphemeLengthFilter(maxLen) } : NO_FILTERS);
            st.maxLength = maxLen;
        }

        NveSceneRenderer.applyTextStyle(edit, textStyle.resolve(scene, tables, nodeIndex));

        final String value = scene.text(table, row, TextInput.VALUE);
        final int valueGen = scene.facts().valueGenerationAt(nodeIndex);
        if (!NveEditText.hasActiveComposingSpan(edit.getText())) {
            reconcilePublishedValue(st, value, valueGen);
        } else {
            st.appValue = value;
            st.lastValueGen = valueGen;
        }
    }

    private void reconcilePublishedValue(NodeState st, String value, int valueGen) {
        final boolean write;
        if (st.synced && valueGen != st.lastValueGen) {
            st.lastValueGen = valueGen;
            st.lastDispatched = value;
            st.inFlight.clear();
            st.appValue = value;
            write = !value.contentEquals(st.edit.getText());
        } else {
            st.lastValueGen = valueGen;
            if (popEcho(st.inFlight, value)) {
                write = false;
            } else if (!st.synced || !value.equals(st.appValue)) {
                st.lastDispatched = value;
                st.inFlight.clear();
                write = !value.contentEquals(st.edit.getText());
            } else {
                write = false;
            }
            st.appValue = value;
            st.synced = true;
        }
        if (write) {
            quietly(() -> showValue(st.edit, value));
        }
    }

    private String commit(int nodeId, NodeState st, boolean forceEndComposition) {
        st.edit.clearPendingCommit();
        final Editable e = st.edit.getText();
        if (e == null) return "";
        final boolean endingComposition = forceEndComposition && NveEditText.hasActiveComposingSpan(e);
        final int maxLen = Math.max(0, st.maxLength);
        if (forceEndComposition || maxLen > 0) {
            quietly(() -> NveEditText.finishAndClampEditable(e, maxLen, forceEndComposition));
        }
        if (endingComposition && (st.listeners & TextInput.Listeners.COMPOSITION_END) != 0) {
            final String ended = Utf8.wellFormed(e);
            st.host.send(r -> r.tableEventText(
                    TextInput.KEY, TextInput.Event.COMPOSITION_END, nodeId, nowUs(), 0, 0, 0, 0, 0, 0, 0, ended));
        }
        final String text = Utf8.wellFormed(e);
        if (!text.equals(st.lastDispatched)) {
            st.lastDispatched = text;
            if (!st.host.dispatchesSynchronously()) {
                if (st.inFlight.size() >= MAX_IN_FLIGHT_ECHOES) st.inFlight.removeFirst();
                st.inFlight.addLast(text);
            }
            st.host.send(r -> r.tableEventText(
                    TextInput.KEY, TextInput.Event.CHANGE, nodeId, nowUs(), 0, 0, 0, 0, 0, 0, 0, text));
            if (st.host.dispatchesSynchronously()) {
                showVerdict(nodeId);
            }
        }
        return st.host.dispatchesSynchronously() ? st.appValue : text;
    }

    private void showVerdict(int nodeId) {
        final NodeState st = states.get(nodeId);
        if (st == null) return;
        st.inFlight.clear();
        st.lastDispatched = st.appValue;
        quietly(() -> showValue(st.edit, st.appValue));
    }

    private void quietly(Runnable change) {
        reconcileDepth++;
        try {
            change.run();
        } finally {
            reconcileDepth--;
        }
    }

    private static boolean popEcho(ArrayDeque<String> inFlight, String value) {
        if (inFlight.isEmpty()) return false;
        int matchIdx = -1;
        int idx = 0;
        for (String pending : inFlight) {
            if (pending.equals(value)) {
                matchIdx = idx;
                break;
            }
            idx++;
        }
        if (matchIdx < 0) return false;
        final Iterator<String> it = inFlight.iterator();
        for (int k = 0; k <= matchIdx && it.hasNext(); k++) {
            it.next();
            it.remove();
        }
        return true;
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
        final int start = Math.min(Math.max(edit.getSelectionStart(), 0), value.length());
        final int end = Math.min(Math.max(edit.getSelectionEnd(), 0), value.length());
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
        final NveEditText edit;
        FrameHost host;
        final ArrayDeque<String> inFlight = new ArrayDeque<>();
        String appValue = "";
        String lastDispatched = "";
        int lastValueGen;
        boolean synced;
        int listeners;
        int inputType = -1;
        int imeOptions = -1;
        int autofillHint = Integer.MIN_VALUE;
        int maxLength = -1;
        boolean readOnly;

        NodeState(NveEditText edit, FrameHost host) {
            this.edit = edit;
            this.host = host;
        }
    }
}
