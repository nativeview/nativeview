package dev.nve.android;

import android.content.Context;
import android.text.Editable;
import android.text.SpanWatcher;
import android.text.Spannable;
import android.text.Spanned;
import android.text.TextWatcher;
import android.view.inputmethod.BaseInputConnection;
import android.widget.EditText;

/**
 * Thin {@link EditText} subclass tracking {@link #onBeginBatchEdit()} / {@link #onEndBatchEdit()}
 * nesting so IME composing-span removal and text edits inside an active
 * {@link android.view.inputmethod.InputConnection} batch (e.g. {@code setComposingText} /
 * {@code commitText} calling {@code removeComposingSpans} before {@code Editable.replace}) never
 * mutate the {@link Editable} mid-batch or emit bogus mid-composition {@code textChange} events.
 */
final class NveEditText extends EditText {
    private final ComposingFinishWatcher composingWatcher = new ComposingFinishWatcher();
    private Runnable onCommitReady;
    private int batchDepth;
    private boolean pendingCommit;

    NveEditText(Context context) {
        super(context);
        setEditableFactory(new Editable.Factory() {
            @Override
            public Editable newEditable(CharSequence source) {
                final Editable ed = super.newEditable(source);
                pendingCommit = false;
                composingWatcher.reset(ed);
                ed.setSpan(composingWatcher, 0, ed.length(), Spanned.SPAN_INCLUSIVE_INCLUSIVE);
                return ed;
            }
        });
        final Editable current = getText();
        if (current != null) {
            composingWatcher.reset(current);
            current.setSpan(composingWatcher, 0, current.length(), Spanned.SPAN_INCLUSIVE_INCLUSIVE);
        }
        addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {}

            @Override
            public void afterTextChanged(Editable e) {
                if (batchDepth > 0) {
                    if (!NveViewStyle.hasActiveComposingSpan(e)) pendingCommit = true;
                    return;
                }
                if (!NveViewStyle.hasActiveComposingSpan(e)) notifyCommitReady();
            }
        });
    }

    void setOnCommitReady(Runnable onCommitReady) {
        this.onCommitReady = onCommitReady;
    }

    void clearPendingCommit() {
        pendingCommit = false;
    }

    @Override
    public void onBeginBatchEdit() {
        super.onBeginBatchEdit();
        batchDepth++;
    }

    @Override
    public void onEndBatchEdit() {
        super.onEndBatchEdit();
        if (batchDepth > 0 && --batchDepth == 0) {
            flushPendingCommit();
        }
    }

    private void flushPendingCommit() {
        if (!pendingCommit || NveViewStyle.hasActiveComposingSpan(getText())) return;
        pendingCommit = false;
        notifyCommitReady();
    }

    private void notifyCommitReady() {
        if (onCommitReady != null) onCommitReady.run();
    }

    private final class ComposingFinishWatcher implements SpanWatcher {
        private boolean hadComposing;

        void reset(Spannable text) {
            hadComposing = BaseInputConnection.getComposingSpanStart(text) >= 0;
        }

        @Override
        public void onSpanAdded(Spannable text, Object what, int start, int end) {
            if ((text.getSpanFlags(what) & Spanned.SPAN_COMPOSING) != 0) {
                hadComposing = true;
                pendingCommit = false;
            }
        }

        @Override
        public void onSpanChanged(Spannable text, Object what, int ostart, int oend, int nstart, int nend) {
            if ((text.getSpanFlags(what) & Spanned.SPAN_COMPOSING) != 0) {
                hadComposing = true;
                pendingCommit = false;
            }
        }

        @Override
        public void onSpanRemoved(Spannable text, Object what, int start, int end) {
            if (hadComposing && BaseInputConnection.getComposingSpanStart(text) < 0) {
                hadComposing = false;
                if (batchDepth > 0) {
                    pendingCommit = true;
                } else {
                    notifyCommitReady();
                }
            }
        }
    }
}
