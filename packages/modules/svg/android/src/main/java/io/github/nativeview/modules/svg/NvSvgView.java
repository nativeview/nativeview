package io.github.nativeview.modules.svg;

import android.content.Context;
import android.graphics.Canvas;
import android.util.AttributeSet;
import android.view.View;

import io.github.nativeview.modules.svg.generated.NvSvgPicture;

import java.util.Arrays;

/**
 * Standalone Android {@link View} rendering a validated flat {@code nv.res.svg_picture} payload
 * directly onto {@link Canvas} via {@link NvSvgAndroidComponent} (full paths, gradients, dashes,
 * clips, and isolated filter layers).
 */
public final class NvSvgView extends View {
    private final NvSvgAndroidComponent renderer = new NvSvgAndroidComponent();
    private final int[] seenFlags = new int[1];

    private byte[] pictureBytes;
    private boolean hasCurrentColor;
    private boolean hasTint;
    private int tintRgba;
    private boolean mirrorDirectional;
    private float opacity = 1f;

    public NvSvgView(Context context) {
        super(context);
    }

    public NvSvgView(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    public NvSvgView(Context context, AttributeSet attrs, int defStyleAttr) {
        super(context, attrs, defStyleAttr);
    }

    /** Sets the canonical little-endian {@code nv.res.svg_picture} bytes to render. */
    public boolean setPictureBytes(byte[] bytes) {
        if (bytes == null || bytes.length == 0) {
            if (this.pictureBytes != null) {
                this.pictureBytes = null;
                this.hasCurrentColor = false;
                invalidate();
            }
            return false;
        }
        seenFlags[0] = 0;
        final NvSvgPicture.Error err = NvSvgPicture.validate(bytes, seenFlags);
        if (err != null) {
            this.pictureBytes = null;
            this.hasCurrentColor = false;
            invalidate();
            return false;
        }
        final boolean cc = (seenFlags[0]
                & (NvSvgPicture.PAINT_FILL_CURRENT_COLOR | NvSvgPicture.PAINT_STROKE_CURRENT_COLOR)) != 0;
        if (!Arrays.equals(this.pictureBytes, bytes)) {
            this.pictureBytes = bytes.clone();
            this.hasCurrentColor = cc;
            invalidate();
        }
        return true;
    }

    public byte[] getPictureBytes() {
        return pictureBytes == null ? null : pictureBytes.clone();
    }

    /**
     * Sets the optional RGBA tint ({@code r | g << 8 | b << 16 | a << 24}) replacing
     * {@code currentColor} paints, or {@code null} to clear tinting.
     */
    public void setTint(Integer rgba) {
        final boolean nextHasTint = rgba != null;
        final int nextRgba = nextHasTint ? rgba : 0;
        if (hasTint != nextHasTint || (nextHasTint && tintRgba != nextRgba)) {
            hasTint = nextHasTint;
            tintRgba = nextRgba;
            invalidate();
        }
    }

    public Integer getTint() {
        return hasTint ? tintRgba : null;
    }

    /** Mirrors horizontally when the view's resolved layout direction is RTL. */
    public void setMirrorDirectional(boolean mirror) {
        if (mirrorDirectional != mirror) {
            mirrorDirectional = mirror;
            invalidate();
        }
    }

    public boolean isMirrorDirectional() {
        return mirrorDirectional;
    }

    /** Sets overall view opacity in {@code [0, 1]}. */
    public void setOpacity(float value) {
        final float clamped = Float.isFinite(value) ? Math.max(0f, Math.min(1f, value)) : 1f;
        if (opacity != clamped) {
            opacity = clamped;
            setAlpha(clamped);
            invalidate();
        }
    }

    public float getOpacity() {
        return opacity;
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        if (pictureBytes == null || opacity <= 0f) return;
        final int w = getWidth();
        final int h = getHeight();
        if (w <= 0 || h <= 0) return;
        final boolean mirror = mirrorDirectional && getLayoutDirection() == LAYOUT_DIRECTION_RTL;
        final boolean applyTint = hasCurrentColor && hasTint;
        renderer.drawPicture(canvas, w, h, pictureBytes, applyTint, tintRgba, mirror);
    }
}
