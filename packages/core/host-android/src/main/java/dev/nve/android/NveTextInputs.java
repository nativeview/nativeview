package dev.nve.android;

import android.content.Context;
import android.text.Editable;
import android.view.KeyEvent;
import android.view.inputmethod.EditorInfo;
import android.widget.EditText;

import dev.nve.host.FrameHost;
import dev.nve.host.SceneSemantics.Kind;
import dev.nve.host.Utf8;

/**
 * Text input views of one {@link NveSceneRenderer}: IME composition commit and {@code maxLength}
 * clamping, {@code textChange} / submit / focus / blur events, and the controlled-field verdict
 * that shows the app's value again. Callbacks fired while the renderer applies a frame are not
 * user input ({@link NveSceneRenderer#reconciling}).
 */
final class NveTextInputs {
    private final Context context;
    private final NveSceneRenderer renderer;

    NveTextInputs(Context context, NveSceneRenderer renderer) {
        this.context = context;
        this.renderer = renderer;
    }

    NveEditText create(int id, FrameHost surface) {
        final NveEditText edit = new NveEditText(context);
        edit.setIncludeFontPadding(false);
        edit.setImeOptions(EditorInfo.IME_ACTION_DONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI);
        edit.setOnCommitReady(() -> {
            if (!renderer.reconciling()) commit(id, edit, surface, false);
        });
        edit.setOnEditorActionListener((v, actionId, event) -> {
            if (renderer.reconciling() || !isSubmit(actionId, event)) return false;
            final String text = commit(id, edit, surface, true);
            surface.send(r -> r.submit(id, NveSceneRenderer.now(), text));
            NveViewStyle.commitAutofill(context);
            return true;
        });
        edit.setOnFocusChangeListener((v, focused) -> {
            if (renderer.reconciling()) return;  // detaching / re-adding views moves focus without the user
            if (!focused && NveViewStyle.hasActiveComposingSpan(edit.getText())) {
                commit(id, edit, surface, true);
            }
            surface.send(r -> {
                if (focused) r.focus(id, NveSceneRenderer.now());
                else r.blur(id, NveSceneRenderer.now());
            });
        });
        return edit;
    }

    /** Finalizes IME composition, clamps to {@code maxLength} graphemes, emits {@code textChange} if changed. */
    private String commit(int id, NveEditText edit, FrameHost surface, boolean forceEndComposition) {
        edit.clearPendingCommit();
        final Editable e = edit.getText();
        if (e == null) return "";
        final NveViewNode n = renderer.node(id);
        final int maxLen = n != null ? n.style.maxLength : 0;
        if (forceEndComposition || maxLen > 0) {
            renderer.quietly(() -> NveViewStyle.finishAndClampEditable(e, maxLen, forceEndComposition));
        }
        final String text = Utf8.wellFormed(e);  // IMEs can leave lone surrogates
        if (n == null || !text.equals(n.lastDispatchedValue)) {
            if (n != null) n.lastDispatchedValue = text;
            surface.send(r -> r.textChange(id, NveSceneRenderer.now(), text));
            if (surface.dispatchesSynchronously()) showVerdict(id);
        }
        return n != null && surface.dispatchesSynchronously() ? n.value : text;
    }

    /**
     * A local app has answered a text change by the time {@code send} returns: an accepted edit
     * already arrived as a frame, so an input still differing from its runtime value was
     * rejected (a controlled field) and shows the app's value again. A paired server answers
     * later, so its fields keep the user's typing.
     */
    private void showVerdict(int id) {
        final NveViewNode n = renderer.node(id);
        if (n == null || n.kind != Kind.INPUT) return;
        n.lastDispatchedValue = n.value;
        renderer.quietly(() -> showValue((EditText) n.view, n.value));
    }

    /**
     * An IME action ({@code event == null}) or the ACTION_DOWN half of a hardware Enter
     * ({@code IME_NULL} arrives for both down and up): exactly one submit per press.
     */
    static boolean isSubmit(int actionId, KeyEvent event) {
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
}
