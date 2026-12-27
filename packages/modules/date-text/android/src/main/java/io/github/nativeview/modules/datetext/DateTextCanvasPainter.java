package io.github.nativeview.modules.datetext;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.os.Build;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.generated.NvTables;

/**
 * Reusable zero-steady-state-allocation Android {@link Canvas} painter for {@code nv.date_text}
 * matching {@code nativeview-date-text-skia}: formats all 6 {@link DateTextModel.Mode}s via
 * {@link DateTextModel#formatInto} and renders with inherited {@code Typography} (including
 * {@code letterSpacing} and full API 28+ {@code fontWeight}).
 *
 * <p>Shared by {@link NvDateTextAndroidComponent} (Android Views) and
 * {@code NvDateTextComposeComponent} (Jetpack Compose).
 */
public final class DateTextCanvasPainter {
    private static final Typeface TF_NORMAL = Typeface.DEFAULT;
    private static final Typeface TF_BOLD = Typeface.DEFAULT_BOLD;
    private static final Typeface TF_ITALIC = Typeface.create(Typeface.DEFAULT, Typeface.ITALIC);
    private static final Typeface TF_BOLD_ITALIC = Typeface.create(Typeface.DEFAULT, Typeface.BOLD_ITALIC);

    // Bounded cache for standard 100..900 weights x {normal, italic} on API 28+ (index 0..17).
    private static final Typeface[] STD_WEIGHT_CACHE = new Typeface[18];

    private final Paint textPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint.FontMetrics fontMetrics = new Paint.FontMetrics();
    private final StringBuilder scratchBuf = new StringBuilder(32);

    private int cachedWeight = Integer.MIN_VALUE;
    private boolean cachedItalic;
    private Typeface cachedTypeface;

    private Typeface resolveTypeface(int fontWeight, boolean italic) {
        final int w = Math.max(1, Math.min(1000, fontWeight));
        if (Build.VERSION.SDK_INT < 28) {
            final boolean bold = w >= 600;
            return bold ? (italic ? TF_BOLD_ITALIC : TF_BOLD) : (italic ? TF_ITALIC : TF_NORMAL);
        }
        if (w >= 100 && w <= 900 && (w % 100) == 0) {
            final int slot = ((w / 100) - 1) * 2 + (italic ? 1 : 0);
            Typeface tf = STD_WEIGHT_CACHE[slot];
            if (tf == null) {
                tf = Typeface.create(Typeface.DEFAULT, w, italic);
                STD_WEIGHT_CACHE[slot] = tf;
            }
            return tf;
        }
        if (cachedTypeface != null && cachedWeight == w && cachedItalic == italic) {
            return cachedTypeface;
        }
        cachedWeight = w;
        cachedItalic = italic;
        cachedTypeface = Typeface.create(Typeface.DEFAULT, w, italic);
        return cachedTypeface;
    }

    /** Formats and paints an {@code nv.date_text} node into {@code (0, 0, widthPx, heightPx)} at {@code density}. */
    public boolean draw(
            Canvas canvas,
            float widthPx,
            float heightPx,
            float density,
            long startEpochS,
            long targetEpochS,
            DateTextModel.Mode mode,
            String fallback,
            long nowEpochS,
            int colorRgba,
            float fontSizeDp,
            int fontWeight,
            boolean italic,
            int textAlign,
            float letterSpacingDp) {
        return draw(
                canvas,
                widthPx,
                heightPx,
                density,
                startEpochS,
                targetEpochS,
                mode,
                DateTextModel.RelativeStyle.COMPACT,
                "",
                "",
                fallback,
                nowEpochS,
                colorRgba,
                fontSizeDp,
                fontWeight,
                italic,
                textAlign,
                letterSpacingDp);
    }

    /** Formats and paints an {@code nv.date_text} node with relative style, timezone, and locale. */
    public boolean draw(
            Canvas canvas,
            float widthPx,
            float heightPx,
            float density,
            long startEpochS,
            long targetEpochS,
            DateTextModel.Mode mode,
            DateTextModel.RelativeStyle relativeStyle,
            String timeZone,
            String locale,
            String fallback,
            long nowEpochS,
            int colorRgba,
            float fontSizeDp,
            int fontWeight,
            boolean italic,
            int textAlign,
            float letterSpacingDp) {
        if (canvas == null
                || mode == null
                || !Float.isFinite(widthPx)
                || !Float.isFinite(heightPx)
                || widthPx <= 0f
                || heightPx <= 0f) {
            return false;
        }
        if ((colorRgba >>> 24) == 0) return false;

        scratchBuf.setLength(0);
        DateTextModel.formatInto(
                startEpochS, targetEpochS, mode, relativeStyle, timeZone, locale, fallback, nowEpochS, scratchBuf);
        if (scratchBuf.length() == 0) return false;

        final float d = (Float.isFinite(density) && density > 0f) ? density : 1f;
        final float textSizePx = (Float.isFinite(fontSizeDp) && fontSizeDp > 0f)
                ? (fontSizeDp * d)
                : clamp(heightPx * 0.65f, 10.0f * d, 28.0f * d);
        if (textSizePx <= 0f) return false;

        textPaint.setTypeface(resolveTypeface(fontWeight, italic));
        textPaint.setTextSize(textSizePx);
        textPaint.setLetterSpacing(
                (Float.isFinite(letterSpacingDp) && letterSpacingDp != 0f)
                        ? (letterSpacingDp * d) / textSizePx
                        : 0f);
        textPaint.setColor(Rgba.toArgb(colorRgba));

        final float x;
        switch (textAlign) {
            case NvTables.Values.TextAlign.CENTER:
                textPaint.setTextAlign(Paint.Align.CENTER);
                x = widthPx * 0.5f;
                break;
            case NvTables.Values.TextAlign.RIGHT:
            case NvTables.Values.TextAlign.END:
                textPaint.setTextAlign(Paint.Align.RIGHT);
                x = widthPx;
                break;
            default:
                textPaint.setTextAlign(Paint.Align.LEFT);
                x = 0f;
                break;
        }

        textPaint.getFontMetrics(fontMetrics);
        final float baselineY = heightPx * 0.5f - (fontMetrics.ascent + fontMetrics.descent) * 0.5f;

        final int saved = canvas.save();
        try {
            canvas.clipRect(0f, 0f, widthPx, heightPx);
            canvas.drawText(scratchBuf, 0, scratchBuf.length(), x, baselineY, textPaint);
            return true;
        } finally {
            canvas.restoreToCount(saved);
        }
    }

    private static float clamp(float value, float min, float max) {
        return Math.max(min, Math.min(max, value));
    }
}
