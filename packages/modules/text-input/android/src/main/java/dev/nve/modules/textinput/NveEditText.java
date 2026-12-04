package dev.nve.modules.textinput;

import android.content.Context;
import android.text.Editable;
import android.text.InputFilter;
import android.text.SpanWatcher;
import android.text.Spannable;
import android.text.Spanned;
import android.text.TextWatcher;
import android.view.inputmethod.BaseInputConnection;
import android.widget.EditText;

import dev.nve.modules.textinput.generated.NveTextInputTables.TextInput.Event;

import java.text.BreakIterator;

/**
 * Pure-SDK {@link EditText} subclass tracking {@link #onBeginBatchEdit()} /
 * {@link #onEndBatchEdit()} nesting and IME composing spans so composing-span removal and text
 * edits inside an active {@link android.view.inputmethod.InputConnection} batch never mutate the
 * {@link Editable} mid-batch, never flap {@code compositionEnd}/{@code compositionStart} mid-batch,
 * and never emit bogus mid-composition {@code change} events.
 */
final class NveEditText extends EditText {
    @FunctionalInterface
    interface CompositionListener {
        void onComposition(int eventId, String text);
    }

    private final ComposingFinishWatcher composingWatcher = new ComposingFinishWatcher();
    private Runnable onCommitReady;
    private CompositionListener onComposition;
    private int batchDepth;
    private boolean pendingCommit;
    private boolean composingActive;
    private String lastComposing = "";

    NveEditText(Context context) {
        super(context);
        setEditableFactory(new Editable.Factory() {
            @Override
            public Editable newEditable(CharSequence source) {
                final Editable ed = super.newEditable(source);
                pendingCommit = false;
                resetCompositionState(ed);
                composingWatcher.reset(ed);
                ed.setSpan(composingWatcher, 0, ed.length(), Spanned.SPAN_INCLUSIVE_INCLUSIVE);
                return ed;
            }
        });
        final Editable current = getText();
        if (current != null) {
            resetCompositionState(current);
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
                    if (!hasActiveComposingSpan(e)) pendingCommit = true;
                    return;
                }
                syncCompositionState(e);
                if (!hasActiveComposingSpan(e)) notifyCommitReady();
            }
        });
    }

    void setOnCommitReady(Runnable onCommitReady) {
        this.onCommitReady = onCommitReady;
    }

    void setOnComposition(CompositionListener onComposition) {
        this.onComposition = onComposition;
    }

    void clearPendingCommit() {
        pendingCommit = false;
    }

    void clearCompositionTracking() {
        composingActive = false;
        lastComposing = "";
    }

    void clearListeners() {
        onCommitReady = null;
        onComposition = null;
        setOnEditorActionListener(null);
        setOnFocusChangeListener(null);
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
            syncCompositionState(getText());
            flushPendingCommit();
        }
    }

    private void resetCompositionState(Spannable text) {
        composingActive = BaseInputConnection.getComposingSpanStart(text) >= 0;
        lastComposing = composingActive ? composingSlice(text) : "";
    }

    private void syncCompositionState(Spannable text) {
        if (batchDepth > 0 || text == null) return;
        final boolean nowComposing = BaseInputConnection.getComposingSpanStart(text) >= 0;
        if (nowComposing) {
            final String slice = composingSlice(text);
            if (!composingActive) {
                composingActive = true;
                lastComposing = slice;
                notifyComposition(Event.COMPOSITION_START, slice);
            } else if (!slice.equals(lastComposing)) {
                lastComposing = slice;
                notifyComposition(Event.COMPOSITION_UPDATE, slice);
            }
        } else if (composingActive) {
            composingActive = false;
            final String ended = lastComposing;
            lastComposing = "";
            notifyComposition(Event.COMPOSITION_END, ended);
        }
    }

    private void flushPendingCommit() {
        if (!pendingCommit || hasActiveComposingSpan(getText())) return;
        pendingCommit = false;
        notifyCommitReady();
    }

    private void notifyCommitReady() {
        if (onCommitReady != null) onCommitReady.run();
    }

    private void notifyComposition(int eventId, String text) {
        if (onComposition != null) onComposition.onComposition(eventId, text);
    }

    private static String composingSlice(Spannable text) {
        final int start = BaseInputConnection.getComposingSpanStart(text);
        final int end = BaseInputConnection.getComposingSpanEnd(text);
        if (start < 0 || end <= start || end > text.length()) return "";
        return text.subSequence(start, end).toString();
    }

    /** Returns {@code true} when {@code cs} carries an active IME {@link Spanned#SPAN_COMPOSING} span. */
    static boolean hasActiveComposingSpan(CharSequence cs) {
        return cs instanceof Spannable && BaseInputConnection.getComposingSpanStart((Spannable) cs) >= 0;
    }

    /**
     * Returns {@code text} truncated to at most {@code maxGraphemes} Unicode grapheme clusters
     * (never splitting surrogate pairs or ZWJ sequences).
     */
    static String clampGraphemes(CharSequence text, int maxGraphemes) {
        if (text == null) return "";
        final String s = text.toString();
        if (maxGraphemes <= 0) return s;
        final int end = GraphemeLengthFilter.advanceGraphemes(s, 0, s.length(), maxGraphemes);
        return end >= s.length() ? s : s.substring(0, end);
    }

    /**
     * Optionally clears active IME composing spans and clamps {@code e} in place to at most
     * {@code maxGraphemes} Unicode grapheme clusters (preserving selection bounds safely).
     */
    static void finishAndClampEditable(Editable e, int maxGraphemes, boolean forceEndComposition) {
        if (e == null) return;
        if (forceEndComposition && hasActiveComposingSpan(e)) {
            BaseInputConnection.removeComposingSpans(e);
        }
        if (maxGraphemes > 0) {
            final int end = GraphemeLengthFilter.advanceGraphemes(e, 0, e.length(), maxGraphemes);
            if (end < e.length()) {
                e.delete(end, e.length());
            }
        }
    }

    /**
     * Pure-SDK Unicode grapheme-cluster {@link InputFilter} that enforces {@code maxLength}
     * without splitting surrogate pairs or ZWJ emoji sequences and never truncates active IME
     * composing spans (CJK / Hangul / dead-key preedit).
     */
    static final class GraphemeLengthFilter implements InputFilter {
        private final int maxGraphemes;

        GraphemeLengthFilter(int maxGraphemes) {
            this.maxGraphemes = Math.max(0, maxGraphemes);
        }

        int getMax() {
            return maxGraphemes;
        }

        @Override
        public CharSequence filter(CharSequence source, int start, int end, Spanned dest, int dstart, int dend) {
            if (maxGraphemes <= 0) return null;
            if (hasActiveComposingSpan(source)) return null;
            if (dest instanceof Spannable) {
                final int compStart = BaseInputConnection.getComposingSpanStart((Spannable) dest);
                final int compEnd = BaseInputConnection.getComposingSpanEnd((Spannable) dest);
                if (compStart >= 0 && compEnd > compStart && !(dstart <= compStart && dend >= compEnd)) {
                    return null;
                }
            }
            final int kept = countGraphemes(dest, 0, dstart) + countGraphemes(dest, dend, dest.length());
            final int keep = maxGraphemes - kept;
            if (keep <= 0) return "";
            final int insertEnd = advanceGraphemes(source, start, end, keep);
            return insertEnd >= end ? null : source.subSequence(start, insertEnd);
        }

        private static int countGraphemes(CharSequence cs, int start, int end) {
            if (end <= start) return 0;
            final BreakIterator it = BreakIterator.getCharacterInstance();
            it.setText(cs.subSequence(start, end).toString());
            int count = 0;
            while (it.next() != BreakIterator.DONE) count++;
            return count;
        }

        static int advanceGraphemes(CharSequence cs, int start, int end, int limit) {
            if (limit <= 0 || end <= start) return start;
            final BreakIterator it = BreakIterator.getCharacterInstance();
            it.setText(cs.subSequence(start, end).toString());
            int count = 0;
            int pos = 0;
            int next;
            while (count < limit && (next = it.next()) != BreakIterator.DONE) {
                pos = next;
                count++;
            }
            return start + pos;
        }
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
                if (batchDepth == 0) syncCompositionState(text);
            }
        }

        @Override
        public void onSpanChanged(Spannable text, Object what, int ostart, int oend, int nstart, int nend) {
            if ((text.getSpanFlags(what) & Spanned.SPAN_COMPOSING) != 0) {
                hadComposing = true;
                pendingCommit = false;
                if (batchDepth == 0) syncCompositionState(text);
            }
        }

        @Override
        public void onSpanRemoved(Spannable text, Object what, int start, int end) {
            if (hadComposing && BaseInputConnection.getComposingSpanStart(text) < 0) {
                hadComposing = false;
                if (batchDepth > 0) {
                    pendingCommit = true;
                } else {
                    syncCompositionState(text);
                    notifyCommitReady();
                }
            }
        }
    }
}
