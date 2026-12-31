package io.github.nativeview.modules.textinput;

import android.content.Context;
import android.graphics.Rect;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.text.Editable;
import android.text.InputFilter;
import android.text.NoCopySpan;
import android.text.SpanWatcher;
import android.text.Spannable;
import android.text.Spanned;
import android.text.TextWatcher;
import android.text.style.UnderlineSpan;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewParent;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputConnectionWrapper;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;

import io.github.nativeview.android.NvAndroidViewSurface;
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput.Event;

/**
 * Pure-SDK {@link EditText} subclass tracking {@link #onBeginBatchEdit()} /
 * {@link #onEndBatchEdit()} nesting and IME composing spans so composing-span removal and text
 * edits inside an active {@link android.view.inputmethod.InputConnection} batch never mutate the
 * {@link Editable} mid-batch, never flap {@code compositionEnd}/{@code compositionStart} mid-batch,
 * and never emit bogus mid-composition {@code change} events.
 */
final class NvEditText extends EditText {
    @FunctionalInterface
    interface CompositionListener {
        void onComposition(int eventId, String text);
    }

    @FunctionalInterface
    interface SelectionListener {
        void onSelectionChanged(int selStart, int selEnd);
    }

    @FunctionalInterface
    interface KeyInterceptor {
        boolean onKeyEvent(KeyEvent event);
    }

    /** Non-visual {@code SPAN_COMPOSING} marker keeping IME composition bounds intact when underlines are omitted. */
    private static final Object COMPOSING_MARKER = new NoCopySpan() {};

    private final ComposingFinishWatcher composingWatcher = new ComposingFinishWatcher();
    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private Runnable onCommitReady;
    private CompositionListener onComposition;
    private SelectionListener onSelectionChange;
    private Runnable onScrollChange;
    private KeyInterceptor onKeyEvent;
    private KeyEvent lastKeyRef;
    private long lastKeyDownTime, lastKeyEventTime;
    private int lastKeyAction, lastKeyCode, lastKeyRepeat;
    private boolean hasLastKey, lastKeyConsumed;
    private int batchDepth;
    private int textChangeDepth;
    private boolean pendingKeyboard;
    private GradientDrawable caret;
    private int caretColor;
    private boolean pendingCommit;
    private boolean pendingSelectionChange;
    private boolean pendingStripUnderline;
    private boolean stripPosted;
    private boolean strippingUnderline;
    private final Runnable deferredStripTask = () -> {
        stripPosted = false;
        if (pendingStripUnderline && batchDepth == 0) {
            pendingStripUnderline = false;
            stripComposingUnderlines(getText());
        }
    };
    private boolean suppressComposingUnderline;
    private boolean composingActive;
    private String lastComposing = "";
    private int editGeneration;

    NvEditText(Context context) {
        super(context);
        // The app draws what is around a field. Android would underline it.
        setBackground(null);
        setEditableFactory(new Editable.Factory() {
            @Override
            public Editable newEditable(CharSequence source) {
                final Editable ed = super.newEditable(source);
                pendingCommit = false;
                pendingSelectionChange = false;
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
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {
                textChangeDepth++;
            }

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {}

            @Override
            public void afterTextChanged(Editable e) {
                editGeneration++;
                if (textChangeDepth > 0) textChangeDepth--;
                if (batchDepth > 0) {
                    if (!hasActiveComposingSpan(e)) pendingCommit = true;
                    return;
                }
                if (pendingStripUnderline) {
                    pendingStripUnderline = false;
                    stripComposingUnderlines(e);
                }
                syncCompositionState(e);
                if (!hasActiveComposingSpan(e)) {
                    notifyCommitReady();
                    if (textChangeDepth == 0) flushPendingSelection();
                }
            }
        });
    }

    /** Gives the caret the colour of the text, as on the other platforms. Android's has one of the theme of the window. */
    void setCaretColor(int argb, float density) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q || (caret != null && caretColor == argb)) return;
        if (caret == null) {
            caret = new GradientDrawable();
            caret.setSize(Math.max(1, Math.round(2f * density)), 0);
        }
        caret.setColor(argb);
        caretColor = argb;
        setTextCursorDrawable(caret);
    }

    /**
     * Takes the focus that the app or the engine moved here. On a touch screen this opens the keyboard, as a tap does; with
     * a remote control or a hardware keyboard, it stays closed.
     */
    boolean focusWithKeyboard() {
        if (!requestFocus()) return false;
        pendingKeyboard = isInTouchMode() && getShowSoftInputOnFocus();
        showPendingKeyboard();
        return true;
    }

    /** The system opens the keyboard only for a window that has the focus itself, so a field in a new window waits for it. */
    private void showPendingKeyboard() {
        if (!pendingKeyboard || !hasWindowFocus()) return;
        pendingKeyboard = false;
        post(() -> {
            final InputMethodManager keyboard = getContext().getSystemService(InputMethodManager.class);
            if (keyboard != null && isFocused()) keyboard.showSoftInput(this, 0);
        });
    }

    @Override
    public void onWindowFocusChanged(boolean hasWindowFocus) {
        super.onWindowFocusChanged(hasWindowFocus);
        showPendingKeyboard();
    }

    /**
     * The keyboard closes with the field, unless another one has the focus after the next frame, in which the app may answer
     * with one. The system leaves it open. The app hears of the focus first and may take the field away at once, so the window
     * is that from before. A window that opened in the meantime decides about the keyboard itself.
     */
    @Override
    protected void onFocusChanged(boolean focused, int direction, Rect previouslyFocusedRect) {
        final View root = getRootView();
        final IBinder window = hasWindowFocus() ? getWindowToken() : null;
        super.onFocusChanged(focused, direction, previouslyFocusedRect);
        if (focused) return;
        pendingKeyboard = false;
        if (window == null) return;
        root.postOnAnimation(() -> root.post(() -> {
            if (!root.hasWindowFocus()) return;
            final View next = root.findFocus();
            final InputMethodManager keyboard = getContext().getSystemService(InputMethodManager.class);
            if (keyboard != null && (next == null || !next.onCheckIsTextEditor())) keyboard.hideSoftInputFromWindow(window, 0);
        }));
    }

    void setOnCommitReady(Runnable onCommitReady) {
        this.onCommitReady = onCommitReady;
    }

    void setOnComposition(CompositionListener onComposition) {
        this.onComposition = onComposition;
    }

    void setOnSelectionChange(SelectionListener onSelectionChange) {
        this.onSelectionChange = onSelectionChange;
    }

    void setOnScrollChange(Runnable onScrollChange) {
        this.onScrollChange = onScrollChange;
    }

    void setOnKeyEvent(KeyInterceptor onKeyEvent) {
        this.onKeyEvent = onKeyEvent;
    }

    void clearPendingCommit() {
        pendingCommit = false;
    }

    /** Monotonic counter bumped on every text mutation (including inside IME batch edits). */
    int editGeneration() {
        return editGeneration;
    }

    void clearCompositionTracking() {
        composingActive = false;
        lastComposing = "";
    }

    /**
     * Captures the active IME composing slice (from the live composing span when non-empty, else
     * {@code lastComposing}) and clears composition tracking before a forced composition end.
     */
    String consumeComposingSlice() {
        final Editable current = getText();
        final String live = current != null ? composingSlice(current) : "";
        final String slice = !live.isEmpty() ? live : lastComposing;
        clearCompositionTracking();
        return slice;
    }

    void clearListeners() {
        mainHandler.removeCallbacks(deferredStripTask);
        stripPosted = false;
        pendingStripUnderline = false;
        pendingSelectionChange = false;
        onCommitReady = null;
        onComposition = null;
        onSelectionChange = null;
        onScrollChange = null;
        onKeyEvent = null;
        lastKeyRef = null;
        hasLastKey = false;
        setOnEditorActionListener(null);
        setOnFocusChangeListener(null);
    }

    private NvAndroidViewSurface findSurface() {
        for (ViewParent p = getParent(); p != null; p = p.getParent()) {
            if (p instanceof NvAndroidViewSurface) return (NvAndroidViewSurface) p;
        }
        return null;
    }

    private boolean matchesLastKey(KeyEvent e) {
        if (!hasLastKey || e == null) return false;
        return e == lastKeyRef || ((e.getDownTime() != 0L || e.getEventTime() != 0L)
                && e.getDownTime() == lastKeyDownTime && e.getEventTime() == lastKeyEventTime
                && e.getAction() == lastKeyAction && e.getKeyCode() == lastKeyCode && e.getRepeatCount() == lastKeyRepeat);
    }

    private boolean interceptKeyEvent(KeyEvent event) {
        if (event == null || !isEnabled()) return false;
        final NvAndroidViewSurface surface = findSurface();
        if (surface != null) return surface.dispatchTextKey(event, hasActiveComposingSpan(getText()));
        if (onKeyEvent == null) return false;
        if (matchesLastKey(event)) return lastKeyConsumed;
        final boolean prevented = onKeyEvent.onKeyEvent(event);
        lastKeyRef = event; lastKeyDownTime = event.getDownTime(); lastKeyEventTime = event.getEventTime();
        lastKeyAction = event.getAction(); lastKeyCode = event.getKeyCode(); lastKeyRepeat = event.getRepeatCount();
        lastKeyConsumed = prevented; hasLastKey = true;
        return prevented;
    }

    @Override public boolean onKeyPreIme(int keyCode, KeyEvent event) { return interceptKeyEvent(event) || super.onKeyPreIme(keyCode, event); }

    @Override public boolean dispatchKeyEvent(KeyEvent event) {
        if (interceptKeyEvent(event)) { if (matchesLastKey(event)) { hasLastKey = false; lastKeyRef = null; } return true; }
        try { return super.dispatchKeyEvent(event); } finally { if (matchesLastKey(event)) { hasLastKey = false; lastKeyRef = null; } }
    }

    @Override public InputConnection onCreateInputConnection(EditorInfo outAttrs) {
        final InputConnection ic = super.onCreateInputConnection(outAttrs);
        return ic == null ? null : new InputConnectionWrapper(ic, false) {
            @Override public boolean sendKeyEvent(KeyEvent event) { return interceptKeyEvent(event) || super.sendKeyEvent(event); }
        };
    }

    @Override
    protected void onDetachedFromWindow() {
        mainHandler.removeCallbacks(deferredStripTask);
        stripPosted = false;
        super.onDetachedFromWindow();
    }

    @Override
    public void setInputType(int type) {
        super.setInputType(type);
        setSuppressComposingUnderline(NvTextInputHints.isSuggestionsDisabled(type));
    }

    /** Omits default IME composing-text underlines when suggestions/autocorrect are disabled (RN #59470). */
    void setSuppressComposingUnderline(boolean suppress) {
        suppressComposingUnderline = suppress;
        if (suppress && batchDepth == 0) {
            stripComposingUnderlines(getText());
        }
    }

    boolean isSuppressComposingUnderline() {
        return suppressComposingUnderline;
    }

    @Override
    public void onBeginBatchEdit() {
        super.onBeginBatchEdit();
        batchDepth++;
    }

    @Override
    public void onEndBatchEdit() {
        if (batchDepth == 1 && (pendingStripUnderline || suppressComposingUnderline)) {
            pendingStripUnderline = false;
            stripComposingUnderlines(getText());
        }
        super.onEndBatchEdit();
        if (batchDepth > 0 && --batchDepth == 0) {
            syncCompositionState(getText());
            flushPendingCommit();
            if (textChangeDepth == 0) flushPendingSelection();
        }
    }

    @Override
    protected void onScrollChanged(int horiz, int vert, int oldHoriz, int oldVert) {
        super.onScrollChanged(horiz, vert, oldHoriz, oldVert);
        if (onScrollChange != null && (horiz != oldHoriz || vert != oldVert)) {
            onScrollChange.run();
        }
    }

    @Override
    protected void onSelectionChanged(int selStart, int selEnd) {
        super.onSelectionChanged(selStart, selEnd);
        if (onSelectionChange == null || selStart < 0 || selEnd < 0) return;
        // Ignore stale callbacks fired by a replaced Editable's sendToSpanWatchers() after a
        // synchronous verdict called setText() inside afterTextChanged().
        if (selStart != getSelectionStart() || selEnd != getSelectionEnd()) return;
        if (batchDepth > 0 || textChangeDepth > 0) {
            pendingSelectionChange = true;
            return;
        }
        if (hasActiveComposingSpan(getText())) {
            pendingSelectionChange = true;
            return;
        }
        pendingSelectionChange = false;
        onSelectionChange.onSelectionChanged(selStart, selEnd);
    }

    private void stripComposingUnderlines(Spannable text) {
        if (!suppressComposingUnderline || strippingUnderline || text == null || text.length() == 0) return;
        final UnderlineSpan[] underlines = text.getSpans(0, text.length(), UnderlineSpan.class);
        if (underlines == null || underlines.length == 0) return;
        int preservedStart = -1;
        int preservedEnd = -1;
        boolean hasComposingUnderline = false;
        for (UnderlineSpan u : underlines) {
            if ((text.getSpanFlags(u) & Spanned.SPAN_COMPOSING) == 0) continue;
            hasComposingUnderline = true;
            final int s = text.getSpanStart(u);
            final int e = text.getSpanEnd(u);
            if (s >= 0 && e > s) {
                preservedStart = preservedStart < 0 ? s : Math.min(preservedStart, s);
                preservedEnd = Math.max(preservedEnd, e);
            }
        }
        if (!hasComposingUnderline) return;
        strippingUnderline = true;
        try {
            // Insert non-visual COMPOSING_MARKER BEFORE removing composing UnderlineSpans so no
            // observer ever sees a transient gap with getComposingSpanStart(text) < 0.
            if (preservedStart >= 0 && preservedEnd > preservedStart) {
                text.setSpan(COMPOSING_MARKER, preservedStart, preservedEnd,
                        Spanned.SPAN_EXCLUSIVE_EXCLUSIVE | Spanned.SPAN_COMPOSING);
            }
            for (UnderlineSpan u : underlines) {
                if ((text.getSpanFlags(u) & Spanned.SPAN_COMPOSING) != 0) {
                    text.removeSpan(u);
                }
            }
        } finally {
            strippingUnderline = false;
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

    private void flushPendingSelection() {
        if (!pendingSelectionChange || batchDepth > 0 || textChangeDepth > 0) return;
        if (hasActiveComposingSpan(getText())) return;
        pendingSelectionChange = false;
        if (onSelectionChange == null) return;
        final int selStart = getSelectionStart();
        final int selEnd = getSelectionEnd();
        if (selStart >= 0 && selEnd >= 0) {
            onSelectionChange.onSelectionChanged(selStart, selEnd);
        }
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
        return NvTextInputHints.clampGraphemes(text, maxGraphemes);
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
            final int end = NvTextInputHints.advanceGraphemes(e, 0, e.length(), maxGraphemes);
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
            final int kept = NvTextInputHints.countGraphemes(dest, 0, dstart)
                    + NvTextInputHints.countGraphemes(dest, dend, dest.length());
            final int keep = maxGraphemes - kept;
            if (keep <= 0) return "";
            final int insertEnd = NvTextInputHints.advanceGraphemes(source, start, end, keep);
            return insertEnd >= end ? null : source.subSequence(start, insertEnd);
        }
    }

    private final class ComposingFinishWatcher implements SpanWatcher {
        private boolean hadComposing;

        void reset(Spannable text) {
            hadComposing = BaseInputConnection.getComposingSpanStart(text) >= 0;
        }

        private void onComposingSpanTouched(Spannable text, Object what) {
            if (strippingUnderline) return;
            if ((text.getSpanFlags(what) & Spanned.SPAN_COMPOSING) != 0) {
                hadComposing = true;
                pendingCommit = false;
                if (suppressComposingUnderline && what instanceof UnderlineSpan) {
                    // Never mutate Spannable synchronously inside a SpanWatcher callback: defer
                    // to onEndBatchEdit / afterTextChanged or a coalesced main-looper post.
                    pendingStripUnderline = true;
                    if (batchDepth == 0 && !stripPosted) {
                        stripPosted = true;
                        mainHandler.post(deferredStripTask);
                    }
                }
                if (batchDepth == 0) syncCompositionState(text);
            }
        }

        @Override
        public void onSpanAdded(Spannable text, Object what, int start, int end) {
            if (strippingUnderline) return;
            onComposingSpanTouched(text, what);
        }

        @Override
        public void onSpanChanged(Spannable text, Object what, int ostart, int oend, int nstart, int nend) {
            if (strippingUnderline) return;
            onComposingSpanTouched(text, what);
        }

        @Override
        public void onSpanRemoved(Spannable text, Object what, int start, int end) {
            if (strippingUnderline) return;
            if (hadComposing && BaseInputConnection.getComposingSpanStart(text) < 0) {
                hadComposing = false;
                if (batchDepth > 0) {
                    pendingCommit = true;
                } else {
                    syncCompositionState(text);
                    notifyCommitReady();
                    if (textChangeDepth == 0) flushPendingSelection();
                }
            }
        }
    }
}
