package dev.nve.modules.datetext;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Typeface;
import dev.nve.host.Rgba;
import dev.nve.host.SceneReader;
import dev.nve.host.SceneSemantics;
import dev.nve.host.TableReader;
import dev.nve.host.generated.NveTables;

/**
 * Reusable zero-steady-state-allocation Android {@link Canvas} painter for {@code nve.date_text}
 * matching {@code nve-date-text-skia}: formats all 6 {@link DateTextModel.Mode}s via
 * {@link DateTextModel#formatInto} and renders with inherited {@code Typography}.
 *
 * <p>Shared by {@link NveDateTextAndroidComponent} (Android Views) and
 * {@code NveDateTextComposeComponent} (Jetpack Compose).
 */
public final class DateTextCanvasPainter {
    private static final int COLOR_BIT = NveTables.Typography.COLOR.explicitMask();
    private static final int FONT_SIZE_BIT = NveTables.Typography.FONT_SIZE.explicitMask();
    private static final int FONT_WEIGHT_BIT = NveTables.Typography.FONT_WEIGHT.explicitMask();
    private static final int FONT_STYLE_BIT = NveTables.Typography.FONT_STYLE.explicitMask();
    private static final int TEXT_ALIGN_BIT = NveTables.Typography.TEXT_ALIGN.explicitMask();
    private static final int STYLE_FIELDS =
            COLOR_BIT | FONT_SIZE_BIT | FONT_WEIGHT_BIT | FONT_STYLE_BIT | TEXT_ALIGN_BIT;

    private static final Typeface TF_NORMAL = Typeface.DEFAULT;
    private static final Typeface TF_BOLD = Typeface.DEFAULT_BOLD;
    private static final Typeface TF_ITALIC = Typeface.create(Typeface.DEFAULT, Typeface.ITALIC);
    private static final Typeface TF_BOLD_ITALIC = Typeface.create(Typeface.DEFAULT, Typeface.BOLD_ITALIC);

    /** Resolved inherited typography values for {@code nve.date_text} rendering. */
    public static final class ResolvedTypography {
        public final int colorRgba;
        /** Explicit font size in dp, or {@code 0f} when unset (falls back to box-height scaling). */
        public final float fontSizeDp;
        public final int fontWeight;
        public final boolean italic;
        public final int textAlign;

        public ResolvedTypography(int colorRgba, float fontSizeDp, int fontWeight, boolean italic, int textAlign) {
            this.colorRgba = colorRgba;
            this.fontSizeDp = fontSizeDp;
            this.fontWeight = fontWeight;
            this.italic = italic;
            this.textAlign = textAlign;
        }
    }

    private final Paint textPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint.FontMetrics fontMetrics = new Paint.FontMetrics();
    private final StringBuilder scratchBuf = new StringBuilder(32);

    /** Resolves inherited {@code nve.typography} for {@code nodeIndex}. */
    public static ResolvedTypography resolveTypography(SceneReader scene, int nodeIndex) {
        int color = SceneSemantics.DEFAULT_COLOR;
        float fontSizeDp = 0f;
        int fontWeight = SceneSemantics.DEFAULT_FONT_WEIGHT;
        boolean italic = false;
        int align = NveTables.Values.TextAlign.START;
        if (scene == null || nodeIndex <= 0) {
            return new ResolvedTypography(color, fontSizeDp, fontWeight, italic, align);
        }
        final TableReader typo = scene.findTable(NveTables.Typography.KEY);
        int pending = STYLE_FIELDS;
        for (int i = nodeIndex, steps = 0; typo != null && i > 0 && pending != 0 && steps < scene.nodeCapacity(); steps++) {
            final int row = scene.rowOf(typo, i);
            if (row >= 0) {
                final int set = typo.explicitMask(row) & pending;
                if ((set & COLOR_BIT) != 0) color = typo.color(row, NveTables.Typography.COLOR);
                if ((set & FONT_SIZE_BIT) != 0) {
                    final float fs = typo.f32(row, NveTables.Typography.FONT_SIZE);
                    if (Float.isFinite(fs) && fs > 0f) fontSizeDp = fs;
                }
                if ((set & FONT_WEIGHT_BIT) != 0) fontWeight = typo.u32(row, NveTables.Typography.FONT_WEIGHT);
                if ((set & FONT_STYLE_BIT) != 0) {
                    italic = typo.u32(row, NveTables.Typography.FONT_STYLE) != NveTables.Values.FontStyle.NORMAL;
                }
                if ((set & TEXT_ALIGN_BIT) != 0) align = typo.u32(row, NveTables.Typography.TEXT_ALIGN);
                pending &= ~set;
            }
            final int parent = scene.parent(i);
            i = parent == 0 ? 0 : scene.resolve(parent);
        }
        return new ResolvedTypography(color, fontSizeDp, fontWeight, italic, align);
    }

    /** Formats and paints an {@code nve.date_text} node into {@code (0, 0, widthPx, heightPx)} at {@code density}. */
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
            int textAlign) {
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
        DateTextModel.formatInto(startEpochS, targetEpochS, mode, fallback, nowEpochS, scratchBuf);
        if (scratchBuf.length() == 0) return false;

        final float d = (Float.isFinite(density) && density > 0f) ? density : 1f;
        final float textSizePx = (Float.isFinite(fontSizeDp) && fontSizeDp > 0f)
                ? (fontSizeDp * d)
                : clamp(heightPx * 0.65f, 10.0f * d, 28.0f * d);
        if (textSizePx <= 0f) return false;

        final boolean bold = fontWeight >= 600;
        textPaint.setTypeface(bold ? (italic ? TF_BOLD_ITALIC : TF_BOLD) : (italic ? TF_ITALIC : TF_NORMAL));
        textPaint.setTextSize(textSizePx);
        textPaint.setColor(Rgba.toArgb(colorRgba));

        final float x;
        switch (textAlign) {
            case NveTables.Values.TextAlign.CENTER:
                textPaint.setTextAlign(Paint.Align.CENTER);
                x = widthPx * 0.5f;
                break;
            case NveTables.Values.TextAlign.RIGHT:
            case NveTables.Values.TextAlign.END:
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
