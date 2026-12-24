package io.github.nativeview.modules.gauge;

import android.content.Context;
import android.graphics.Canvas;
import android.util.AttributeSet;
import android.view.View;
import java.util.Objects;

/**
 * Standalone Android {@link View} rendering a circular or linear gauge via
 * {@link GaugeCanvasPainter} with zero NativeView scene or controller dependency.
 */
public final class NvGaugeView extends View {
    private static final int DEFAULT_TEXT_COLOR_RGBA = 0xFF000000;

    private final GaugeCanvasPainter painter = new GaugeCanvasPainter();
    private float value = 0.0f;
    private float min = 0.0f;
    private float max = 1.0f;
    private GaugeModel.Style style = GaugeModel.Style.CIRCULAR;
    private String label = "";
    private String valueText = "";
    private boolean hasTint = false;
    private int tintRgba = 0;
    private int textColorRgba = DEFAULT_TEXT_COLOR_RGBA;

    public NvGaugeView(Context context) {
        super(context);
        setWillNotDraw(false);
    }

    public NvGaugeView(Context context, AttributeSet attrs) {
        super(context, attrs);
        setWillNotDraw(false);
    }

    public NvGaugeView(Context context, AttributeSet attrs, int defStyleAttr) {
        super(context, attrs, defStyleAttr);
        setWillNotDraw(false);
    }

    public float getValue() {
        return value;
    }

    public void setValue(float value) {
        if (Float.floatToRawIntBits(this.value) == Float.floatToRawIntBits(value)) return;
        this.value = value;
        invalidate();
    }

    public float getMin() {
        return min;
    }

    public void setMin(float min) {
        if (Float.floatToRawIntBits(this.min) == Float.floatToRawIntBits(min)) return;
        this.min = min;
        invalidate();
    }

    public float getMax() {
        return max;
    }

    public void setMax(float max) {
        if (Float.floatToRawIntBits(this.max) == Float.floatToRawIntBits(max)) return;
        this.max = max;
        invalidate();
    }

    public GaugeModel.Style getStyle() {
        return style;
    }

    public void setStyle(GaugeModel.Style style) {
        final GaugeModel.Style resolved = style != null ? style : GaugeModel.Style.CIRCULAR;
        if (this.style == resolved) return;
        this.style = resolved;
        invalidate();
    }

    public String getLabel() {
        return label;
    }

    public void setLabel(String label) {
        final String resolved = label != null ? label : "";
        if (Objects.equals(this.label, resolved)) return;
        this.label = resolved;
        syncAccessibility();
    }

    public String getValueText() {
        return valueText;
    }

    public void setValueText(String valueText) {
        final String resolved = valueText != null ? valueText : "";
        if (Objects.equals(this.valueText, resolved)) return;
        this.valueText = resolved;
        syncAccessibility();
        invalidate();
    }

    public boolean hasTint() {
        return hasTint;
    }

    public int getTintRgba() {
        return tintRgba;
    }

    /** Sets an explicit packed RGBA8888 fill tint (or {@code null} to inherit {@link #getTextColorRgba()}). */
    public void setTintRgba(Integer rgba) {
        final boolean nextHas = rgba != null;
        final int nextVal = nextHas ? rgba : 0;
        if (this.hasTint == nextHas && this.tintRgba == nextVal) return;
        this.hasTint = nextHas;
        this.tintRgba = nextVal;
        invalidate();
    }

    /** Sets an explicit Android ARGB color ({@code 0xAARRGGBB}) as the fill tint. */
    public void setTintArgb(Integer argb) {
        if (argb == null) {
            setTintRgba(null);
            return;
        }
        final int c = argb;
        final int rgba = ((c & 0xFF00_0000))
                | ((c & 0x0000_00FF) << 16)
                | (c & 0x0000_FF00)
                | ((c >>> 16) & 0x0000_00FF);
        setTintRgba(rgba);
    }

    public int getTextColorRgba() {
        return textColorRgba;
    }

    /** Sets the packed RGBA8888 fallback foreground & value-text color. */
    public void setTextColorRgba(int rgba) {
        if (this.textColorRgba == rgba) return;
        this.textColorRgba = rgba;
        invalidate();
    }

    /** Applies all properties from a {@link GaugeModel} snapshot in one invalidation. */
    public void setModel(GaugeModel model) {
        Objects.requireNonNull(model, "model");
        this.value = model.value();
        this.min = model.min();
        this.max = model.max();
        this.style = model.style();
        this.label = model.label();
        this.valueText = model.valueText();
        this.hasTint = model.hasTint();
        this.tintRgba = model.tintRgba();
        syncAccessibility();
        invalidate();
    }

    /** Returns the normalized fraction in {@code [0.0, 1.0]}. */
    public float getNormalizedFraction() {
        return GaugeModel.normalize(value, min, max);
    }

    private void syncAccessibility() {
        if (!label.isEmpty() && !valueText.isEmpty()) {
            setContentDescription(label + ": " + valueText);
        } else if (!label.isEmpty()) {
            setContentDescription(label);
        } else if (!valueText.isEmpty()) {
            setContentDescription(valueText);
        } else {
            setContentDescription(null);
        }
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
                getNormalizedFraction(),
                style.isCircular(),
                valueText,
                hasTint,
                tintRgba,
                textColorRgba);
    }
}
