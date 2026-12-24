package io.github.nativeview.android.internal;

import android.annotation.TargetApi;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.BitmapShader;
import android.graphics.BlendMode;
import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.LinearGradient;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.PorterDuff;
import android.graphics.PorterDuffXfermode;
import android.graphics.RadialGradient;
import android.graphics.Shader;
import android.graphics.SweepGradient;
import android.os.Build;
import android.util.Base64;
import android.view.View;

import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Objects;
import java.util.function.Consumer;

import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvMaskImageView;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

/**
 * {@code Visual::mix_blend_mode} and {@code Visual::mask_image} ({@link NvMaskImageView}) on Android
 * Views: hardware-layer isolated blend compositing across all 17 CSS modes (API 29+ {@link
 * BlendMode}, {@link PorterDuff.Mode} fallback below 29) and {@code DST_IN} linear / elliptical
 * radial / conic / image masking with exact Rec.709 premultiplied luminance-to-alpha conversion.
 */
public final class NvViewBlendMask {
    private NvViewBlendMask() {}

    private static final int MAX_MASK_BITMAP_CACHE = 32;
    private static final LinkedHashMap<String, Bitmap> MASK_BITMAP_CACHE =
            new LinkedHashMap<String, Bitmap>(32, 0.75f, true) {
                @Override
                protected boolean removeEldestEntry(Map.Entry<String, Bitmap> eldest) {
                    return size() > MAX_MASK_BITMAP_CACHE;
                }
            };

    /** Per-view blend/mask state reused across frames. */
    static final class State {
        int blendMode = NvTables.Values.BlendMode.NORMAL;
        int lastMaskRes;
        NvMaskImageView mask;
        Paint layerPaint;
        ColorFilter appliedColorFilter;
        int appliedLayerBlend = NvTables.Values.BlendMode.NORMAL;
    }

    /** Per-view cached {@code Visual::mask_image} shader & {@code DST_IN} draw helper (zero draw-loop allocs). */
    public static final class MaskHelper {
        private NvMaskImageView mask;
        private Paint dstInPaint;
        private Shader cachedShader;
        private float cachedW = -1f, cachedH = -1f;
        private boolean shaderValid;

        public boolean isActive() { return mask != null; }

        public void set(View view, NvMaskImageView next) {
            if (Objects.equals(mask, next)) return;
            mask = next;
            shaderValid = false;
            cachedShader = null;
            if (next != null) view.setWillNotDraw(false);
            view.invalidate();
        }

        public void draw(View view, Canvas c, float scrollX, float scrollY, Consumer<Canvas> drawBody) {
            final float w = view.getWidth(), h = view.getHeight();
            if (mask == null || !(w > 0f) || !(h > 0f)) {
                drawBody.accept(c);
                return;
            }
            if (dstInPaint == null) dstInPaint = newDstInPaint();
            if (!shaderValid || cachedW != w || cachedH != h) {
                cachedW = w;
                cachedH = h;
                cachedShader = buildMaskShader(mask, w, h);
                shaderValid = true;
            }
            final int save = c.saveLayer(scrollX, scrollY, scrollX + w, scrollY + h, null);
            try {
                drawBody.accept(c);
                if (cachedShader != null) {
                    dstInPaint.setShader(cachedShader);
                    if (scrollX != 0f || scrollY != 0f) {
                        final int ms = c.save();
                        c.translate(scrollX, scrollY);
                        c.drawRect(0f, 0f, w, h, dstInPaint);
                        c.restoreToCount(ms);
                    } else {
                        c.drawRect(0f, 0f, w, h, dstInPaint);
                    }
                    dstInPaint.setShader(null);
                }
            } finally {
                c.restoreToCount(save);
            }
        }
    }

    static boolean isDirty(SceneReader s, State st) {
        return st.lastMaskRes != 0 && s.isResourceDirty(st.lastMaskRes);
    }

    @TargetApi(29)
    static BlendMode toAndroidBlendMode(int mode) {
        switch (mode) {
            case NvTables.Values.BlendMode.MULTIPLY: return BlendMode.MULTIPLY;
            case NvTables.Values.BlendMode.SCREEN: return BlendMode.SCREEN;
            case NvTables.Values.BlendMode.OVERLAY: return BlendMode.OVERLAY;
            case NvTables.Values.BlendMode.DARKEN: return BlendMode.DARKEN;
            case NvTables.Values.BlendMode.LIGHTEN: return BlendMode.LIGHTEN;
            case NvTables.Values.BlendMode.COLOR_DODGE: return BlendMode.COLOR_DODGE;
            case NvTables.Values.BlendMode.COLOR_BURN: return BlendMode.COLOR_BURN;
            case NvTables.Values.BlendMode.HARD_LIGHT: return BlendMode.HARD_LIGHT;
            case NvTables.Values.BlendMode.SOFT_LIGHT: return BlendMode.SOFT_LIGHT;
            case NvTables.Values.BlendMode.DIFFERENCE: return BlendMode.DIFFERENCE;
            case NvTables.Values.BlendMode.EXCLUSION: return BlendMode.EXCLUSION;
            case NvTables.Values.BlendMode.HUE: return BlendMode.HUE;
            case NvTables.Values.BlendMode.SATURATION: return BlendMode.SATURATION;
            case NvTables.Values.BlendMode.COLOR: return BlendMode.COLOR;
            case NvTables.Values.BlendMode.LUMINOSITY: return BlendMode.LUMINOSITY;
            case NvTables.Values.BlendMode.PLUS_LIGHTER: return BlendMode.PLUS;
            default: return BlendMode.SRC_OVER;
        }
    }

    static PorterDuff.Mode toPorterDuffFallback(int mode) {
        switch (mode) {
            case NvTables.Values.BlendMode.MULTIPLY: return PorterDuff.Mode.MULTIPLY;
            case NvTables.Values.BlendMode.SCREEN: return PorterDuff.Mode.SCREEN;
            case NvTables.Values.BlendMode.OVERLAY: return PorterDuff.Mode.OVERLAY;
            case NvTables.Values.BlendMode.DARKEN: return PorterDuff.Mode.DARKEN;
            case NvTables.Values.BlendMode.LIGHTEN: return PorterDuff.Mode.LIGHTEN;
            case NvTables.Values.BlendMode.PLUS_LIGHTER: return PorterDuff.Mode.ADD;
            default: return null;
        }
    }

    static void apply(
            View view, State st, NvViewFilters.State filters, TableReader v, int row, SceneReader s, FrameHost surface) {
        final int rawMode = v.u32(row, NvTables.Visual.MIX_BLEND_MODE);
        final int mode = SceneSemantics.isValidBlendMode(rawMode) ? rawMode : NvTables.Values.BlendMode.NORMAL;
        st.blendMode = mode;
        syncLayerPaint(view, st, filters);
        final int maskRes = v.u32(row, NvTables.Visual.MASK_IMAGE);
        NvMaskImageView nextMask = st.mask;
        if (maskRes == 0) {
            nextMask = null;
        } else if (surface != null && (maskRes != st.lastMaskRes || s.isResourceDirty(maskRes))) {
            // The shader is built when the view draws, after the frame; the view owns its values.
            nextMask = surface.resource(maskRes, NvMaskImageView.KIND, NvMaskImageView::decode);
        }
        st.lastMaskRes = maskRes;
        if (!Objects.equals(nextMask, st.mask)) {
            st.mask = nextMask;
            if (view instanceof NvBoxViews.MaskImageTarget) {
                ((NvBoxViews.MaskImageTarget) view).setMaskImage(nextMask);
            }
        }
    }

    /** Merges API < 31 filter {@link ColorFilter} and {@code mix-blend-mode} onto one shared layer {@link Paint}. */
    static void syncLayerPaint(View view, State st, NvViewFilters.State filters) {
        final ColorFilter cf = Build.VERSION.SDK_INT < 31 ? filters.colorFilter : null;
        final int mode = st.blendMode;
        if (cf == st.appliedColorFilter && mode == st.appliedLayerBlend) return;
        st.appliedColorFilter = cf;
        st.appliedLayerBlend = mode;
        final boolean hasBlend;
        final PorterDuff.Mode pdFallback;
        if (mode == NvTables.Values.BlendMode.NORMAL) {
            hasBlend = false;
            pdFallback = null;
        } else if (Build.VERSION.SDK_INT >= 29) {
            hasBlend = true;
            pdFallback = null;
        } else {
            pdFallback = toPorterDuffFallback(mode);
            hasBlend = pdFallback != null;
        }
        if (cf == null && !hasBlend) {
            if (st.layerPaint != null) {
                st.layerPaint.setColorFilter(null);
                if (Build.VERSION.SDK_INT >= 29) st.layerPaint.setBlendMode(null);
                else st.layerPaint.setXfermode(null);
            }
            if (view.getLayerType() == View.LAYER_TYPE_HARDWARE) view.setLayerType(View.LAYER_TYPE_NONE, null);
            return;
        }
        if (st.layerPaint == null) st.layerPaint = new Paint();
        st.layerPaint.setColorFilter(cf);
        if (Build.VERSION.SDK_INT >= 29) {
            st.layerPaint.setBlendMode(hasBlend ? toAndroidBlendMode(mode) : null);
        } else {
            st.layerPaint.setXfermode(pdFallback != null ? new PorterDuffXfermode(pdFallback) : null);
        }
        view.setLayerType(View.LAYER_TYPE_HARDWARE, st.layerPaint);
    }

    /** Exact CSS Masking L1 mask stop color: alpha channel for alpha mode, Rec.709 {@code luma * a} for luminance. */
    static int maskStopArgb(int rgba, boolean luminance) {
        final int a = (rgba >>> 24) & 0xFF;
        if (!luminance) return a << 24;
        final int r = rgba & 0xFF;
        final int g = (rgba >>> 8) & 0xFF;
        final int b = (rgba >>> 16) & 0xFF;
        final int luma = Math.max(0, Math.min(255, (int) Math.round((0.2126 * r + 0.7152 * g + 0.0722 * b) * (a / 255.0))));
        return luma << 24;
    }

    static Shader buildMaskShader(NvMaskImageView mask, float w, float h) {
        if (mask == null || !(w > 0f) || !(h > 0f)) return null;
        final boolean lum = mask.mode == NvRuntimeAbi.MASK_MODE_LUMINANCE;
        if (mask.tag == NvRuntimeAbi.MASK_IMAGE_TAG_IMAGE) {
            final Bitmap bmp = decodeMaskBitmap(mask.uri, lum);
            if (bmp == null || bmp.getWidth() <= 0 || bmp.getHeight() <= 0) return null;
            final BitmapShader sh = new BitmapShader(bmp, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP);
            final Matrix m = new Matrix();
            m.setScale(w / bmp.getWidth(), h / bmp.getHeight());
            sh.setLocalMatrix(m);
            return sh;
        }
        final int n = mask.stopCount;
        if (n < 2) return null;
        final int[] colors = new int[n];
        final float[] offsets = new float[n];
        for (int i = 0; i < n; i++) {
            colors[i] = maskStopArgb(mask.stopColor(i), lum);
            offsets[i] = mask.stopOffset(i);
        }
        if (mask.tag == NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR) {
            final double rad = Math.toRadians(mask.angleDeg);
            final double dx = Math.sin(rad), dy = -Math.cos(rad);
            final double half = 0.5 * (Math.abs(dx) * w + Math.abs(dy) * h);
            final double cx = w * 0.5, cy = h * 0.5;
            return new LinearGradient(
                    (float) (cx - dx * half), (float) (cy - dy * half),
                    (float) (cx + dx * half), (float) (cy + dy * half),
                    colors, offsets, Shader.TileMode.CLAMP);
        }
        if (mask.tag == NvRuntimeAbi.MASK_IMAGE_TAG_RADIAL) {
            final float cx = mask.cx * w, cy = mask.cy * h;
            final float rx = mask.rx * w * 0.5f, ry = mask.ry * h * 0.5f;
            if (rx <= 1e-6f || ry <= 1e-6f) {
                final int last = colors[n - 1];
                return new LinearGradient(0f, 0f, w, 0f, new int[]{last, last}, new float[]{0f, 1f}, Shader.TileMode.CLAMP);
            }
            final float r = Math.max(rx, ry);
            final RadialGradient grad = new RadialGradient(cx, cy, r, colors, offsets, Shader.TileMode.CLAMP);
            if (Math.abs(rx - ry) > 1e-4f && r > 0f) {
                final Matrix m = new Matrix();
                m.setScale(rx / r, ry / r, cx, cy);
                grad.setLocalMatrix(m);
            }
            return grad;
        }
        if (mask.tag == NvRuntimeAbi.MASK_IMAGE_TAG_CONIC) {
            final float cx = mask.cx * w, cy = mask.cy * h;
            final SweepGradient grad = new SweepGradient(cx, cy, colors, offsets);
            final Matrix m = new Matrix();
            m.setRotate((float) Math.toDegrees(mask.startAngleRad) - 90f, cx, cy);
            grad.setLocalMatrix(m);
            return grad;
        }
        return null;
    }

    private static Bitmap decodeMaskBitmap(String uri, boolean luminance) {
        if (uri == null || uri.isEmpty()) return null;
        final String key = (luminance ? "L|" : "A|") + uri;
        synchronized (MASK_BITMAP_CACHE) {
            if (MASK_BITMAP_CACHE.containsKey(key)) return MASK_BITMAP_CACHE.get(key);
        }
        Bitmap raw = null;
        if (uri.startsWith("data:")) {
            final int comma = uri.indexOf(',');
            if (comma > 0 && uri.substring(0, comma).toLowerCase(java.util.Locale.ROOT).contains(";base64")) {
                try {
                    final byte[] bytes = Base64.decode(uri.substring(comma + 1), Base64.DEFAULT);
                    raw = BitmapFactory.decodeByteArray(bytes, 0, bytes.length);
                } catch (IllegalArgumentException ignored) {
                    raw = null;
                }
            }
        } else if (uri.startsWith("file://")) {
            raw = BitmapFactory.decodeFile(uri.substring(7));
        }
        Bitmap result = raw;
        if (raw != null && luminance) {
            final int w = raw.getWidth(), h = raw.getHeight();
            if (w <= 0 || h <= 0) {
                result = null;
            } else {
                final int[] px = new int[w * h];
                raw.getPixels(px, 0, w, 0, 0, w, h);
                for (int i = 0; i < px.length; i++) {
                    final int argb = px[i];
                    final int a = (argb >>> 24) & 0xFF;
                    final int r = (argb >>> 16) & 0xFF;
                    final int g = (argb >>> 8) & 0xFF;
                    final int b = argb & 0xFF;
                    final int luma = Math.max(0, Math.min(255, (int) Math.round((0.2126 * r + 0.7152 * g + 0.0722 * b) * (a / 255.0))));
                    px[i] = luma << 24;
                }
                result = Bitmap.createBitmap(px, w, h, Bitmap.Config.ARGB_8888);
            }
        }
        synchronized (MASK_BITMAP_CACHE) {
            MASK_BITMAP_CACHE.put(key, result);
        }
        return result;
    }

    static Paint newDstInPaint() {
        final Paint p = new Paint(Paint.ANTI_ALIAS_FLAG);
        p.setXfermode(new PorterDuffXfermode(PorterDuff.Mode.DST_IN));
        return p;
    }
}
