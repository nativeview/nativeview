package io.github.nativeview.modules.textinput;

import android.graphics.Typeface;
import android.os.Build;
import android.text.Editable;
import android.text.Spanned;
import android.text.TextPaint;
import android.text.style.BackgroundColorSpan;
import android.text.style.ForegroundColorSpan;
import android.text.style.MetricAffectingSpan;
import android.text.style.StrikethroughSpan;
import android.text.style.StyleSpan;
import android.text.style.TypefaceSpan;
import android.text.style.UnderlineSpan;

import java.util.ArrayList;
import java.util.List;

/**
 * Applies and removes {@link NvTextInputSpans} on an Android {@link Editable} while tracking ONLY
 * its own span instances so Android's IME {@code SPAN_COMPOSING} underlines and selection markers
 * are never disturbed.
 */
final class NvTextInputSpanApplier {
    private final List<Object> applied = new ArrayList<>();
    private Editable lastEditable;
    private String lastText = "";
    private int lastEditGen = -1;
    private int lastResId;
    private long lastHash;
    private boolean hadSpans;

    /**
     * Synchronizes {@code spans} onto {@code editable} without rewriting text or modifying
     * selection / IME composing spans. Skips work when {@code (editable, editGen, text, resId,
     * contentHash)} is unchanged.
     */
    void apply(Editable editable, NvTextInputSpans spans, int resId, int editGen) {
        if (editable == null) {
            applied.clear();
            lastEditable = null;
            lastText = "";
            lastEditGen = -1;
            lastResId = 0;
            lastHash = 0L;
            hadSpans = false;
            return;
        }
        final boolean hasSpans = spans != null && !spans.isEmpty();
        final long hash = hasSpans ? spans.contentHash() : 0L;
        final int effectiveResId = hasSpans ? resId : 0;
        final String currentText = editable.toString();

        if (!hasSpans && !hadSpans && lastEditable == editable) {
            lastEditGen = editGen;
            return;
        }
        if (hasSpans
                && hadSpans
                && lastEditable == editable
                && lastEditGen == editGen
                && lastResId == effectiveResId
                && lastHash == hash
                && currentText.equals(lastText)) {
            return;
        }

        clearFrom(editable);
        lastEditable = editable;
        lastText = currentText;
        lastEditGen = editGen;
        lastResId = effectiveResId;
        lastHash = hash;
        hadSpans = hasSpans;

        if (!hasSpans || currentText.isEmpty()) {
            return;
        }

        spans.forEachClamped(currentText, (span, start, end) -> {
            if (!span.hasStyle()) return;
            if (span.colorRgba != 0) {
                attach(editable, new ForegroundColorSpan(span.colorArgb()), start, end);
            }
            if (span.backgroundRgba != 0) {
                attach(editable, new BackgroundColorSpan(span.backgroundArgb()), start, end);
            }
            if (span.isMonospace()) {
                attach(editable, new TypefaceSpan("monospace"), start, end);
            }
            final Object weightOrStyle = createWeightOrStyleSpan(span.fontWeight, span.isItalic());
            if (weightOrStyle != null) {
                attach(editable, weightOrStyle, start, end);
            }
            if (span.isUnderline()) {
                attach(editable, new UnderlineSpan(), start, end);
            }
            if (span.isStrikethrough()) {
                attach(editable, new StrikethroughSpan(), start, end);
            }
        });
    }

    /** Removes ONLY the span instances previously attached by this applier. */
    void clear(Editable editable) {
        clearFrom(editable);
        lastEditable = null;
        lastText = "";
        lastEditGen = -1;
        lastResId = 0;
        lastHash = 0L;
        hadSpans = false;
    }

    private void clearFrom(Editable editable) {
        if (applied.isEmpty()) return;
        if (editable != null) {
            for (Object obj : applied) {
                editable.removeSpan(obj);
            }
        }
        applied.clear();
    }

    private void attach(Editable editable, Object span, int start, int end) {
        editable.setSpan(span, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE);
        applied.add(span);
    }

    private static Object createWeightOrStyleSpan(int fontWeight, boolean italic) {
        if (fontWeight <= 0) {
            return italic ? new StyleSpan(Typeface.ITALIC) : null;
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P && fontWeight != 700) {
            return new WeightTypefaceSpan(fontWeight, italic);
        }
        if (fontWeight >= 600) {
            return new StyleSpan(italic ? Typeface.BOLD_ITALIC : Typeface.BOLD);
        }
        return italic ? new StyleSpan(Typeface.ITALIC) : null;
    }

    /** API 28+ variable/numeric CSS font-weight span preserving inherited family and slant. */
    static final class WeightTypefaceSpan extends MetricAffectingSpan {
        final int weight;
        final boolean italic;

        WeightTypefaceSpan(int weight, boolean italic) {
            this.weight = weight;
            this.italic = italic;
        }

        @Override
        public void updateDrawState(TextPaint ds) {
            applyTypeface(ds);
        }

        @Override
        public void updateMeasureState(TextPaint paint) {
            applyTypeface(paint);
        }

        private void applyTypeface(TextPaint paint) {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P) return;
            final Typeface current = paint.getTypeface();
            final Typeface base = current != null ? current : Typeface.DEFAULT;
            final boolean effectiveItalic = italic || (current != null && current.isItalic());
            paint.setTypeface(Typeface.create(base, weight, effectiveItalic));
        }
    }
}
