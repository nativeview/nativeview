package io.github.nativeview.modules.datetext;

import android.content.Context;
import android.graphics.Canvas;
import android.os.Build;
import android.util.AttributeSet;
import android.view.View;
import io.github.nativeview.host.generated.NvTables;
import java.util.Objects;

/**
 * Standalone Android {@link View} rendering live countdown, timer, relative, offset, UTC time,
 * and UTC date text via {@link DateTextCanvasPainter} with zero NativeView scene or controller
 * dependency.
 */
public final class NvDateTextView extends View {
    private static final int DEFAULT_TEXT_COLOR_RGBA = 0xFF000000;

    private final DateTextCanvasPainter painter = new DateTextCanvasPainter();
    private long startEpochS = 0L;
    private long targetEpochS = 0L;
    private DateTextModel.Mode mode = DateTextModel.Mode.TIMER;
    private DateTextModel.RelativeStyle relativeStyle = DateTextModel.RelativeStyle.COMPACT;
    private String fallback = "";
    private String timeZone = "";
    private String locale = "";
    private int colorRgba = DEFAULT_TEXT_COLOR_RGBA;
    private float fontSizeDp = 0f;
    private int fontWeight = 400;
    private boolean italic = false;
    private int textAlign = NvTables.Values.TextAlign.START;
    private float letterSpacingDp = 0f;
    private Long fixedNowEpochS = null;
    private boolean tickScheduled = false;

    private final Runnable tickRunnable = () -> {
        tickScheduled = false;
        if (!isAttachedToWindow() || !shouldTickLive()) return;
        syncAccessibility();
        invalidate();
        scheduleNextTick();
    };

    public NvDateTextView(Context context) {
        super(context);
        setWillNotDraw(false);
    }

    public NvDateTextView(Context context, AttributeSet attrs) {
        super(context, attrs);
        setWillNotDraw(false);
    }

    public NvDateTextView(Context context, AttributeSet attrs, int defStyleAttr) {
        super(context, attrs, defStyleAttr);
        setWillNotDraw(false);
    }

    public long getStartEpochS() {
        return startEpochS;
    }

    public void setStartEpochS(long startEpochS) {
        if (this.startEpochS == startEpochS) return;
        this.startEpochS = startEpochS;
        onPropsChanged();
    }

    public long getTargetEpochS() {
        return targetEpochS;
    }

    public void setTargetEpochS(long targetEpochS) {
        if (this.targetEpochS == targetEpochS) return;
        this.targetEpochS = targetEpochS;
        onPropsChanged();
    }

    /** Sets both start and target anchors from Unix epoch milliseconds (floor-divided to seconds). */
    public void setEpochMs(long startEpochMs, long targetEpochMs) {
        final long nextStart = Math.floorDiv(startEpochMs, 1000L);
        final long nextTarget = Math.floorDiv(targetEpochMs, 1000L);
        if (this.startEpochS == nextStart && this.targetEpochS == nextTarget) return;
        this.startEpochS = nextStart;
        this.targetEpochS = nextTarget;
        onPropsChanged();
    }

    public DateTextModel.Mode getMode() {
        return mode;
    }

    public void setMode(DateTextModel.Mode mode) {
        final DateTextModel.Mode resolved = mode != null ? mode : DateTextModel.Mode.TIMER;
        if (this.mode == resolved) return;
        this.mode = resolved;
        onPropsChanged();
    }

    public String getFallback() {
        return fallback;
    }

    public void setFallback(String fallback) {
        final String resolved = fallback != null ? fallback : "";
        if (Objects.equals(this.fallback, resolved)) return;
        this.fallback = resolved;
        onPropsChanged();
    }

    public int getColorRgba() {
        return colorRgba;
    }

    public void setColorRgba(int rgba) {
        if (this.colorRgba == rgba) return;
        this.colorRgba = rgba;
        invalidate();
    }

    /** Sets text color from an Android ARGB int ({@code 0xAARRGGBB}). */
    public void setColorArgb(int argb) {
        final int rgba = (argb & 0xFF00_0000)
                | ((argb & 0x0000_00FF) << 16)
                | (argb & 0x0000_FF00)
                | ((argb >>> 16) & 0x0000_00FF);
        setColorRgba(rgba);
    }

    public float getFontSizeDp() {
        return fontSizeDp;
    }

    public void setFontSizeDp(float fontSizeDp) {
        if (Float.floatToRawIntBits(this.fontSizeDp) == Float.floatToRawIntBits(fontSizeDp)) return;
        this.fontSizeDp = fontSizeDp;
        invalidate();
    }

    public int getFontWeight() {
        return fontWeight;
    }

    public void setFontWeight(int fontWeight) {
        if (this.fontWeight == fontWeight) return;
        this.fontWeight = fontWeight;
        invalidate();
    }

    public boolean isItalic() {
        return italic;
    }

    public void setItalic(boolean italic) {
        if (this.italic == italic) return;
        this.italic = italic;
        invalidate();
    }

    public int getTextAlign() {
        return textAlign;
    }

    public void setTextAlign(int textAlign) {
        if (this.textAlign == textAlign) return;
        this.textAlign = textAlign;
        invalidate();
    }

    public float getLetterSpacingDp() {
        return letterSpacingDp;
    }

    public void setLetterSpacingDp(float letterSpacingDp) {
        if (Float.floatToRawIntBits(this.letterSpacingDp) == Float.floatToRawIntBits(letterSpacingDp)) return;
        this.letterSpacingDp = letterSpacingDp;
        invalidate();
    }

    /** Pins the evaluation clock to {@code epochSeconds} (or {@code null} for live system wall clock). */
    public void setFixedNowEpochSeconds(Long epochSeconds) {
        if (Objects.equals(this.fixedNowEpochS, epochSeconds)) return;
        this.fixedNowEpochS = epochSeconds;
        onPropsChanged();
    }

    public DateTextModel.RelativeStyle getRelativeStyle() {
        return relativeStyle;
    }

    public void setRelativeStyle(DateTextModel.RelativeStyle relativeStyle) {
        final DateTextModel.RelativeStyle resolved =
                relativeStyle != null ? relativeStyle : DateTextModel.RelativeStyle.COMPACT;
        if (this.relativeStyle == resolved) return;
        this.relativeStyle = resolved;
        onPropsChanged();
    }

    public String getTimeZone() {
        return timeZone;
    }

    public void setTimeZone(String timeZone) {
        final String resolved = timeZone != null ? timeZone : "";
        if (Objects.equals(this.timeZone, resolved)) return;
        this.timeZone = resolved;
        onPropsChanged();
    }

    public String getLocale() {
        return locale;
    }

    public void setLocale(String locale) {
        final String resolved = locale != null ? locale : "";
        if (Objects.equals(this.locale, resolved)) return;
        this.locale = resolved;
        onPropsChanged();
    }

    /** Applies all anchor/mode/fallback/timezone/locale properties from a {@link DateTextModel}. */
    public void setModel(DateTextModel model) {
        Objects.requireNonNull(model, "model");
        this.startEpochS = model.startEpochS();
        this.targetEpochS = model.targetEpochS();
        this.mode = model.mode();
        this.relativeStyle = model.relativeStyle();
        this.fallback = model.fallback();
        this.timeZone = model.timeZone();
        this.locale = model.locale();
        onPropsChanged();
    }

    /** Formats the current text at the active clock (pinned or live system wall clock). */
    public String getFormattedText() {
        final StringBuilder out = new StringBuilder(48);
        DateTextModel.formatInto(
                startEpochS, targetEpochS, mode, relativeStyle, timeZone, locale, fallback, currentEpochSeconds(), out);
        return out.toString();
    }

    /** Formats the localized exact local + UTC hover tooltip for the active anchor epoch. */
    public String getTooltipTextString() {
        final long anchor = targetEpochS != 0L ? targetEpochS : startEpochS;
        return anchor == 0L ? "" : DateTextModel.formatTooltip(anchor, timeZone, locale);
    }

    private long currentEpochSeconds() {
        return fixedNowEpochS != null ? fixedNowEpochS : Math.floorDiv(System.currentTimeMillis(), 1000L);
    }

    private boolean shouldTickLive() {
        return fixedNowEpochS == null && DateTextModel.isTimeVarying(startEpochS, targetEpochS, mode, fallback);
    }

    private void onPropsChanged() {
        syncAccessibility();
        cancelTick();
        if (isAttachedToWindow() && shouldTickLive()) {
            scheduleNextTick();
        }
        invalidate();
    }

    private void syncAccessibility() {
        final String formatted = getFormattedText();
        setContentDescription(formatted.isEmpty() ? null : formatted);
        if (Build.VERSION.SDK_INT >= 26) {
            final String tip = getTooltipTextString();
            setTooltipText(tip.isEmpty() ? null : tip);
        }
    }

    private void scheduleNextTick() {
        if (tickScheduled) return;
        final long nowMs = System.currentTimeMillis();
        final long delayMs = DateTextModel.nextChangeDelayMs(
                startEpochS, targetEpochS, mode, relativeStyle, timeZone, fallback, nowMs);
        if (delayMs < 0L) return;
        tickScheduled = true;
        postDelayed(tickRunnable, delayMs);
    }

    private void cancelTick() {
        if (!tickScheduled) return;
        removeCallbacks(tickRunnable);
        tickScheduled = false;
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        if (shouldTickLive()) {
            scheduleNextTick();
        }
    }

    @Override
    protected void onDetachedFromWindow() {
        cancelTick();
        super.onDetachedFromWindow();
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        final int w = getWidth();
        final int h = getHeight();
        if (w <= 0 || h <= 0) return;
        final float density = getResources() != null && getResources().getDisplayMetrics() != null
                ? getResources().getDisplayMetrics().density
                : 1.0f;
        painter.draw(
                canvas,
                w,
                h,
                density,
                startEpochS,
                targetEpochS,
                mode,
                relativeStyle,
                timeZone,
                locale,
                fallback,
                currentEpochSeconds(),
                colorRgba,
                fontSizeDp,
                fontWeight,
                italic,
                textAlign,
                letterSpacingDp);
    }
}
