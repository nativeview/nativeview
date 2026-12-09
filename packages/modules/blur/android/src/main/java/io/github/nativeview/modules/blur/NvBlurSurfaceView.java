package io.github.nativeview.modules.blur;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Outline;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.RenderEffect;
import android.graphics.Shader;
import android.os.Build;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewOutlineProvider;
import android.widget.FrameLayout;
import io.github.nativeview.host.ClipGeometry;
import io.github.nativeview.host.Rgba;

/**
 * Native Android Views backdrop blur surface ({@code nv.blur_surface}):
 * uses API 31+ {@link RenderEffect#createBlurEffect} on a dedicated backdrop layer clipped to
 * circular or G2 continuous squircle corners, falls back gracefully to translucent frost + tint
 * on API &lt; 31, hosts NV children sharp and unblurred inside {@link #contentContainer()}, and
 * clears its {@link RenderEffect} cleanly on {@link #detach()}.
 */
public final class NvBlurSurfaceView extends FrameLayout {
    private static final class Api31 {
        private Api31() {}

        static void applyBlurEffect(View view, float radiusPx) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                if (radiusPx > 0.0f) {
                    view.setRenderEffect(RenderEffect.createBlurEffect(radiusPx, radiusPx, Shader.TileMode.CLAMP));
                } else {
                    view.setRenderEffect(null);
                }
            }
        }

        static void clearRenderEffect(View view) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                view.setRenderEffect(null);
            }
        }
    }

    private final class ClippedEffectsContainer extends FrameLayout {
        private final Path clipPath = new Path();
        private final RectF clipRect = new RectF();
        private final ClipGeometry.PathSink clipSink = new ClipGeometry.PathSink() {
            @Override
            public void moveTo(float px, float py) {
                clipPath.moveTo(px, py);
            }

            @Override
            public void lineTo(float px, float py) {
                clipPath.lineTo(px, py);
            }

            @Override
            public void cubicTo(float c1x, float c1y, float c2x, float c2y, float px, float py) {
                clipPath.cubicTo(c1x, c1y, c2x, c2y, px, py);
            }

            @Override
            public void close() {
                clipPath.close();
            }
        };

        ClippedEffectsContainer(Context context) {
            super(context);
            setWillNotDraw(true);
            setClickable(false);
            setFocusable(false);
            setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        }

        void syncOutline() {
            final float rPx = currentBorderRadiusPx();
            if (rPx > 0.0f && !continuousCorners) {
                setOutlineProvider(new ViewOutlineProvider() {
                    @Override
                    public void getOutline(View view, Outline outline) {
                        final int w = view.getWidth();
                        final int h = view.getHeight();
                        if (w <= 0 || h <= 0) return;
                        final float clamped = BlurProps.clampCornerRadius(rPx, w, h);
                        outline.setRoundRect(0, 0, w, h, clamped);
                    }
                });
                setClipToOutline(true);
            } else {
                setClipToOutline(false);
                setOutlineProvider(ViewOutlineProvider.BACKGROUND);
            }
            invalidateOutline();
        }

        @Override
        protected void dispatchDraw(Canvas canvas) {
            final int w = getWidth();
            final int h = getHeight();
            if (w <= 0 || h <= 0) return;
            final float rPx = BlurProps.clampCornerRadius(currentBorderRadiusPx(), w, h);
            final int save = canvas.save();
            try {
                clipRect.set(0.0f, 0.0f, w, h);
                if (rPx > 0.0f) {
                    clipPath.rewind();
                    if (continuousCorners) {
                        ClipGeometry.emitContinuousRRect(0.0f, 0.0f, w, h, rPx, clipSink);
                    } else {
                        clipPath.addRoundRect(clipRect, rPx, rPx, Path.Direction.CW);
                    }
                    canvas.clipPath(clipPath);
                } else {
                    canvas.clipRect(clipRect);
                }
                super.dispatchDraw(canvas);
            } finally {
                canvas.restoreToCount(save);
            }
        }
    }

    private final class ColorLayerView extends View {
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private int argb;

        ColorLayerView(Context context) {
            super(context);
            paint.setStyle(Paint.Style.FILL);
            setClickable(false);
            setFocusable(false);
            setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
        }

        void setFillArgb(int nextArgb) {
            if (argb != nextArgb) {
                argb = nextArgb;
                paint.setColor(nextArgb);
                invalidate();
            }
        }

        @Override
        protected void onDraw(Canvas canvas) {
            if (((argb >>> 24) & 0xFF) == 0) return;
            canvas.drawRect(0.0f, 0.0f, getWidth(), getHeight(), paint);
        }
    }

    private final ClippedEffectsContainer effectsContainer;
    private final ColorLayerView backdropView;
    private final ColorLayerView tintView;
    private final FrameLayout contentContainer;

    private BlurProps props;
    private float density = 1.0f;
    private float appliedBlurRadiusPx;
    private boolean renderEffectActive;
    private float borderRadiusDp;
    private boolean continuousCorners;

    public NvBlurSurfaceView(Context context) {
        super(context);
        setWillNotDraw(true);

        effectsContainer = new ClippedEffectsContainer(context);
        backdropView = new ColorLayerView(context);
        tintView = new ColorLayerView(context);
        contentContainer = new FrameLayout(context);
        contentContainer.setClipChildren(false);
        contentContainer.setClipToPadding(false);

        final LayoutParams fill = new LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT);
        effectsContainer.addView(backdropView, new LayoutParams(fill));
        effectsContainer.addView(tintView, new LayoutParams(fill));
        addView(effectsContainer, new LayoutParams(fill));
        addView(contentContainer, new LayoutParams(fill));
    }

    /** Child container hosting NV child views sharp and unblurred above the blur backdrop. */
    public ViewGroup contentContainer() {
        return contentContainer;
    }

    /** Current applied logical blur radius in physical pixels. */
    public float blurRadiusPx() {
        return appliedBlurRadiusPx;
    }

    /** True iff an API 31+ {@link RenderEffect} is currently attached to the backdrop view. */
    public boolean hasRenderEffect() {
        return renderEffectActive;
    }

    /** Current decoded {@link BlurProps}, or {@code null} after {@link #detach()}. */
    public BlurProps currentProps() {
        return props;
    }

    private float currentBorderRadiusPx() {
        return borderRadiusDp > 0.0f ? borderRadiusDp * density : 0.0f;
    }

    /** Applies {@code nextProps} at {@code nextDensity}. */
    public void applyProps(BlurProps nextProps, float nextDensity) {
        final float d = Float.isFinite(nextDensity) && nextDensity > 0.0f ? nextDensity : 1.0f;
        if (props != null && props.equals(nextProps) && Float.floatToRawIntBits(density) == Float.floatToRawIntBits(d)) {
            return;
        }
        props = nextProps;
        density = d;
        borderRadiusDp = nextProps.borderRadiusDp;
        continuousCorners = nextProps.continuousCorners;

        final boolean show = nextProps.hasEffect();
        effectsContainer.setVisibility(show ? VISIBLE : INVISIBLE);

        final float radiusPx = show ? nextProps.blurRadiusDp() * d : 0.0f;
        appliedBlurRadiusPx = radiusPx;

        final int frostRgba = (show && radiusPx > 0.0f)
                ? BlurProps.materialFrostTintRgba(nextProps.material, nextProps.intensity)
                : 0;
        backdropView.setFillArgb(frostRgba != 0 ? Rgba.toArgb(frostRgba) : 0);

        final int tintRgba = show ? nextProps.effectiveTintRgba() : 0;
        tintView.setFillArgb(tintRgba != 0 ? Rgba.toArgb(tintRgba) : 0);

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && radiusPx > 0.0f) {
            Api31.applyBlurEffect(backdropView, radiusPx);
            renderEffectActive = true;
        } else {
            if (renderEffectActive) {
                Api31.clearRenderEffect(backdropView);
                renderEffectActive = false;
            }
        }

        effectsContainer.syncOutline();
        effectsContainer.invalidate();
    }

    /** Releases native {@link RenderEffect} handles and resets state cleanly on unmount. */
    public void detach() {
        if (renderEffectActive) {
            Api31.clearRenderEffect(backdropView);
            renderEffectActive = false;
        }
        appliedBlurRadiusPx = 0.0f;
        backdropView.setFillArgb(0);
        tintView.setFillArgb(0);
        effectsContainer.setClipToOutline(false);
        effectsContainer.setOutlineProvider(ViewOutlineProvider.BACKGROUND);
        props = null;
    }

    @Override
    protected void onDetachedFromWindow() {
        super.onDetachedFromWindow();
        if (renderEffectActive) {
            Api31.clearRenderEffect(backdropView);
            renderEffectActive = false;
        }
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        if (props != null && appliedBlurRadiusPx > 0.0f && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S
                && !renderEffectActive) {
            Api31.applyBlurEffect(backdropView, appliedBlurRadiusPx);
            renderEffectActive = true;
        }
    }
}
