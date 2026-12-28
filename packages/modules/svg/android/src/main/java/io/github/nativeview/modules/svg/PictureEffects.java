package io.github.nativeview.modules.svg;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.DashPathEffect;
import android.graphics.LinearGradient;
import android.graphics.Matrix;
import android.graphics.RadialGradient;
import android.graphics.RuntimeShader;
import android.graphics.Shader;
import android.os.Build;

/**
 * Shared {@code android.graphics.*} helpers for {@link SvgPicture} gradients, dash effects, and
 * isolated layer filters (Gaussian blur + drop shadow), used by both Android Views
 * ({@link NvSvgAndroidComponent}) and Jetpack Compose ({@code NvSvgPainter}).
 */
public final class PictureEffects {
    /** Maximum 1D Gaussian half-kernel radius in pixels (matches {@code nv::svg::filter::kMaxBlurRadius}). */
    public static final int MAX_BLUR_RADIUS = 64;
    /** Maximum morphological / spread radius in pixels (matches {@code nv::svg::filter::kMaxMorphRadius}). */
    public static final int MAX_MORPH_RADIUS = 128;

    /** Maximum blur/shadow standard deviation in pixels (matches {@code nv::svg::filter::kMaxBlurSigma}). */
    public static final float MAX_BLUR_SIGMA = 256f;

    /** Maximum per-axis offscreen layer bitmap dimension in pixels (matches {@code kMaxLayerDim}). */
    public static final int MAX_LAYER_DIM = 4096;

    /**
     * AGSL two-point conical gradient shader for API 33+ off-center/conical radial gradients.
     * Coordinates arrive in gradient-local space (via {@link Shader#setLocalMatrix}).
     */
    private static final String CONICAL_GRADIENT_AGSL =
            "uniform float2 fCenter;\n"
            + "uniform float fRadius;\n"
            + "uniform float2 cCenter;\n"
            + "uniform float cRadius;\n"
            + "uniform int spreadMode;\n"
            + "uniform int stopCount;\n"
            + "uniform float offsets[64];\n"
            + "uniform float4 colors[64];\n"
            + "half4 main(float2 p) {\n"
            + "    float2 cd = cCenter - fCenter;\n"
            + "    float dr = cRadius - fRadius;\n"
            + "    float2 pd = p - fCenter;\n"
            + "    float a = dot(cd, cd) - dr * dr;\n"
            + "    float b = dot(pd, cd) + fRadius * dr;\n"
            + "    float c = dot(pd, pd) - fRadius * fRadius;\n"
            + "    float t = -1.0;\n"
            + "    bool valid = false;\n"
            + "    if (abs(a) <= 1e-6) {\n"
            + "        if (abs(b) > 1e-6) {\n"
            + "            float cand = c / (2.0 * b);\n"
            + "            if (fRadius + cand * dr >= 0.0) { t = cand; valid = true; }\n"
            + "        }\n"
            + "    } else {\n"
            + "        float disc = b * b - a * c;\n"
            + "        if (disc >= 0.0) {\n"
            + "            float s = sqrt(disc);\n"
            + "            float t1 = (b + s) / a;\n"
            + "            float t2 = (b - s) / a;\n"
            + "            float tHi = max(t1, t2);\n"
            + "            float tLo = min(t1, t2);\n"
            + "            if (fRadius + tHi * dr >= 0.0) { t = tHi; valid = true; }\n"
            + "            else if (fRadius + tLo * dr >= 0.0) { t = tLo; valid = true; }\n"
            + "        }\n"
            + "    }\n"
            + "    if (!valid) return half4(0.0);\n"
            + "    if (spreadMode == 2) {\n"
            + "        t = t - floor(t);\n"
            + "    } else if (spreadMode == 1) {\n"
            + "        float m = mod(t, 2.0);\n"
            + "        if (m < 0.0) m += 2.0;\n"
            + "        t = (m > 1.0) ? (2.0 - m) : m;\n"
            + "    } else {\n"
            + "        t = clamp(t, 0.0, 1.0);\n"
            + "    }\n"
            + "    float4 col = colors[0];\n"
            + "    if (t <= offsets[0]) {\n"
            + "        col = colors[0];\n"
            + "    } else if (t >= offsets[stopCount - 1]) {\n"
            + "        col = colors[stopCount - 1];\n"
            + "    } else {\n"
            + "        for (int i = 1; i < 64; i++) {\n"
            + "            if (i >= stopCount) break;\n"
            + "            if (t <= offsets[i]) {\n"
            + "                float span = offsets[i] - offsets[i - 1];\n"
            + "                float f = (span > 1e-6) ? ((t - offsets[i - 1]) / span) : 1.0;\n"
            + "                col = mix(colors[i - 1], colors[i], f);\n"
            + "                break;\n"
            + "            }\n"
            + "        }\n"
            + "    }\n"
            + "    return half4(col.rgb * col.a, col.a);\n"
            + "}\n";

    private PictureEffects() {}

    /** Result of resolving an {@link SvgPicture.Gradient} into a native shader or SVG fallback fill. */
    public static final class ResolvedGradient {
        public final Shader shader;
        public final boolean isSolidFallback;
        public final int fallbackArgb;

        private ResolvedGradient(Shader shader, boolean isSolidFallback, int fallbackArgb) {
            this.shader = shader;
            this.isSolidFallback = isSolidFallback;
            this.fallbackArgb = fallbackArgb;
        }

        static ResolvedGradient shader(Shader shader) {
            return new ResolvedGradient(shader, false, 0);
        }

        static ResolvedGradient solid(int argb) {
            return new ResolvedGradient(null, true, argb);
        }
    }

    public static Shader.TileMode tileMode(int spread) {
        if (spread == SvgPicture.SPREAD_REFLECT) return Shader.TileMode.MIRROR;
        if (spread == SvgPicture.SPREAD_REPEAT) return Shader.TileMode.REPEAT;
        return Shader.TileMode.CLAMP;
    }

    /**
     * Resolves {@code gradient} into an {@link android.graphics.Shader} (or SVG solid fallback when
     * degenerate), composing {@code gradient.transform} followed by the caller's view transform
     * {@code (viewScaleX, viewScaleY, viewTx, viewTy)}. Returns {@code null} for invalid gradients or
     * singular affine matrices.
     */
    public static ResolvedGradient resolveGradient(
            SvgPicture.Gradient gradient,
            float viewScaleX,
            float viewScaleY,
            float viewTx,
            float viewTy) {
        if (gradient == null || !gradient.isValid()) return null;
        final float[] t = gradient.transform;
        final float det = t[0] * t[3] - t[1] * t[2];
        if (!Float.isFinite(det) || Math.abs(det) <= 1e-12f) return null;

        final Matrix localMatrix = buildLocalMatrix(gradient, viewScaleX, viewScaleY, viewTx, viewTy);
        final Shader.TileMode mode = tileMode(gradient.spread);
        final int lastArgb = gradient.argbColors[gradient.stopCount - 1];

        if (gradient.kind == SvgPicture.Gradient.Kind.LINEAR) {
            if (Math.hypot(gradient.x2 - gradient.x1, gradient.y2 - gradient.y1) <= 1e-6) {
                return ResolvedGradient.solid(lastArgb);
            }
            final LinearGradient shader = new LinearGradient(
                    gradient.x1, gradient.y1, gradient.x2, gradient.y2,
                    gradient.argbColors, gradient.offsets, mode);
            if (localMatrix != null) shader.setLocalMatrix(localMatrix);
            return ResolvedGradient.shader(shader);
        }

        // Radial gradient.
        final float r = gradient.r;
        final float fr = gradient.fr;
        final boolean concentric = Math.abs(gradient.fx - gradient.cx) <= 1e-6f
                && Math.abs(gradient.fy - gradient.cy) <= 1e-6f;
        if (r <= 1e-6f && fr <= 1e-6f) {
            return ResolvedGradient.solid(lastArgb);
        }
        if (concentric && Math.abs(fr - r) <= 1e-6f) {
            return ResolvedGradient.solid(lastArgb);
        }
        if (concentric && fr <= 1e-6f) {
            final RadialGradient shader = new RadialGradient(
                    gradient.cx, gradient.cy, r, gradient.argbColors, gradient.offsets, mode);
            if (localMatrix != null) shader.setLocalMatrix(localMatrix);
            return ResolvedGradient.shader(shader);
        }
        if (concentric && gradient.spread == SvgPicture.SPREAD_PAD && r > fr) {
            final float[] remapped = new float[gradient.stopCount];
            final float span = r - fr;
            for (int i = 0; i < gradient.stopCount; i++) {
                remapped[i] = Math.max(0f, Math.min(1f, (fr + gradient.offsets[i] * span) / r));
            }
            final RadialGradient shader = new RadialGradient(
                    gradient.cx, gradient.cy, r, gradient.argbColors, remapped, mode);
            if (localMatrix != null) shader.setLocalMatrix(localMatrix);
            return ResolvedGradient.shader(shader);
        }

        // Off-center focal point or non-trivial two-point conical radial gradient.
        if (Build.VERSION.SDK_INT >= 33) {
            final Shader conical = tryCreateConicalShaderApi33(gradient, localMatrix);
            if (conical != null) {
                return ResolvedGradient.shader(conical);
            }
        }

        // Graceful fallback for API < 33: centered radial gradient at the outer circle.
        final float fallbackRadius = Math.max(r, fr);
        if (fallbackRadius <= 1e-6f) {
            return ResolvedGradient.solid(lastArgb);
        }
        final RadialGradient fallback = new RadialGradient(
                gradient.cx, gradient.cy, fallbackRadius, gradient.argbColors, gradient.offsets, mode);
        if (localMatrix != null) fallback.setLocalMatrix(localMatrix);
        return ResolvedGradient.shader(fallback);
    }

    private static Shader tryCreateConicalShaderApi33(SvgPicture.Gradient g, Matrix localMatrix) {
        if (Build.VERSION.SDK_INT < 33) return null;
        try {
            final RuntimeShader shader = new RuntimeShader(CONICAL_GRADIENT_AGSL);
            shader.setFloatUniform("fCenter", g.fx, g.fy);
            shader.setFloatUniform("fRadius", g.fr);
            shader.setFloatUniform("cCenter", g.cx, g.cy);
            shader.setFloatUniform("cRadius", g.r);
            shader.setIntUniform("spreadMode", g.spread);
            shader.setIntUniform("stopCount", g.stopCount);
            final float[] offsets = new float[SvgPicture.MAX_GRADIENT_STOPS];
            final float[] colors = new float[SvgPicture.MAX_GRADIENT_STOPS * 4];
            for (int i = 0; i < g.stopCount; i++) {
                offsets[i] = g.offsets[i];
                final int argb = g.argbColors[i];
                final int base = i * 4;
                colors[base] = ((argb >>> 16) & 0xFF) / 255f;
                colors[base + 1] = ((argb >>> 8) & 0xFF) / 255f;
                colors[base + 2] = (argb & 0xFF) / 255f;
                colors[base + 3] = ((argb >>> 24) & 0xFF) / 255f;
            }
            shader.setFloatUniform("offsets", offsets);
            shader.setFloatUniform("colors", colors);
            if (localMatrix != null) shader.setLocalMatrix(localMatrix);
            return shader;
        } catch (Throwable ignored) {
            return null;
        }
    }

    private static Matrix buildLocalMatrix(
            SvgPicture.Gradient g,
            float viewScaleX,
            float viewScaleY,
            float viewTx,
            float viewTy) {
        final boolean hasGradTransform = !g.isIdentityTransform();
        final boolean hasViewTransform =
                viewScaleX != 1f || viewScaleY != 1f || viewTx != 0f || viewTy != 0f;
        if (!hasGradTransform && !hasViewTransform) return null;

        final Matrix matrix = new Matrix();
        if (hasGradTransform) {
            final float[] t = g.transform; // SVG matrix(a b c d e f) -> row-major [a c e; b d f; 0 0 1]
            matrix.setValues(new float[] {
                t[0], t[2], t[4],
                t[1], t[3], t[5],
                0f,   0f,   1f
            });
        }
        if (viewScaleX != 1f || viewScaleY != 1f) {
            matrix.postScale(viewScaleX, viewScaleY);
        }
        if (viewTx != 0f || viewTy != 0f) {
            matrix.postTranslate(viewTx, viewTy);
        }
        return matrix;
    }

    /**
     * Builds a {@link DashPathEffect} scaled by {@code scale}, or {@code null} if {@code dash} is
     * absent or has zero total dash cycle length (solid stroke per SVG spec).
     */
    public static DashPathEffect createDashEffect(SvgPicture.StrokeDash dash, float scale) {
        if (dash == null || !dash.isActive() || !Float.isFinite(scale) || scale <= 0f) return null;
        final float[] scaled = new float[dash.count];
        float sum = 0f;
        for (int i = 0; i < dash.count; i++) {
            final float v = Math.max(0f, dash.intervals[i] * scale);
            scaled[i] = v;
            sum += v;
        }
        if (sum <= 1e-6f) return null;
        return new DashPathEffect(scaled, dash.offset * scale);
    }

    /** Bounded pixel dimensions and per-axis padding for an offscreen blur/shadow layer bitmap. */
    public static final class LayerBounds {
        public final int widthPx;
        public final int heightPx;
        public final int padX;
        public final int padY;

        LayerBounds(int widthPx, int heightPx, int padX, int padY) {
            this.widthPx = widthPx;
            this.heightPx = heightPx;
            this.padX = padX;
            this.padY = padY;
        }
    }

    /** Clamps {@code sigma * absScale} in double space into {@code [0, MAX_BLUR_SIGMA]}. */
    public static float clampSigmaPx(float sigma, double absScale) {
        if (!Float.isFinite(sigma) || sigma <= 0f || !Double.isFinite(absScale) || absScale <= 0.0) return 0f;
        final double scaled = (double) sigma * absScale;
        if (!Double.isFinite(scaled)) return MAX_BLUR_SIGMA;
        return (float) Math.max(0.0, Math.min(MAX_BLUR_SIGMA, scaled));
    }

    /**
     * Computes bounded offscreen layer dimensions ({@code <= MAX_LAYER_DIM}) and per-axis padding
     * using {@code blurSigma + shadowSigma} + {@code |shadowDx|} / {@code |shadowDy|}, clamping
     * padding in double space to {@code [0, (MAX_LAYER_DIM - active) / 2]} before casting to
     * {@code int} so signed-int overflow and offscreen composite drift cannot occur.
     */
    public static LayerBounds computeLayerBounds(
            SvgPicture.LayerSpec spec,
            double activeWidthPx,
            double activeHeightPx,
            float absScale) {
        final double rawW = Double.isFinite(activeWidthPx) && activeWidthPx > 0.0 ? Math.ceil(activeWidthPx) : 1.0;
        final double rawH = Double.isFinite(activeHeightPx) && activeHeightPx > 0.0 ? Math.ceil(activeHeightPx) : 1.0;
        final int activeW = (int) (Double.isFinite(rawW) ? Math.max(1.0, Math.min(MAX_LAYER_DIM, rawW)) : MAX_LAYER_DIM);
        final int activeH = (int) (Double.isFinite(rawH) ? Math.max(1.0, Math.min(MAX_LAYER_DIM, rawH)) : MAX_LAYER_DIM);
        final int maxPadX = Math.max(0, (MAX_LAYER_DIM - activeW) / 2);
        final int maxPadY = Math.max(0, (MAX_LAYER_DIM - activeH) / 2);

        final double scale = Float.isFinite(absScale) && absScale > 0f ? Math.abs((double) absScale) : 0.0;
        final double blurSigma = spec.hasBlur() ? clampSigmaPx(spec.blurSigma, scale) : 0.0;
        final double shadowSigma = spec.hasShadow() ? clampSigmaPx(spec.shadowSigma, scale) : 0.0;
        final double morphX = spec.hasMorphology() ? clampMorphPx(spec.morphRx, scale) : 0.0;
        final double morphY = spec.hasMorphology() ? clampMorphPx(spec.morphRy, scale) : 0.0;
        final double spreadPad = (spec.hasShadow() && Float.isFinite(spec.shadowSpread) && spec.shadowSpread > 0f)
                ? clampMorphPx(spec.shadowSpread, scale) : 0.0;
        final double sigmaPad = (blurSigma + shadowSigma) * 3.0 + spreadPad;
        final double dxAbs = spec.hasShadow() && Float.isFinite(spec.shadowDx) ? Math.abs((double) spec.shadowDx * scale) : 0.0;
        final double dyAbs = spec.hasShadow() && Float.isFinite(spec.shadowDy) ? Math.abs((double) spec.shadowDy * scale) : 0.0;
        final double rawPadX = Math.ceil(sigmaPad + morphX + dxAbs);
        final double rawPadY = Math.ceil(sigmaPad + morphY + dyAbs);
        final int padX = (int) (Double.isFinite(rawPadX) ? Math.max(0.0, Math.min(maxPadX, rawPadX)) : maxPadX);
        final int padY = (int) (Double.isFinite(rawPadY) ? Math.max(0.0, Math.min(maxPadY, rawPadY)) : maxPadY);
        return new LayerBounds(activeW + 2 * padX, activeH + 2 * padY, padX, padY);
    }

    public static float clampMorphPx(float radius, double scale) {
        if (!Float.isFinite(radius) || radius <= 0f || !Double.isFinite(scale) || scale <= 0.0) return 0f;
        final double scaled = (double) radius * scale;
        return Double.isFinite(scaled) ? (float) Math.max(0.0, Math.min(MAX_MORPH_RADIUS, scaled)) : MAX_MORPH_RADIUS;
    }

    /**
     * Applies {@code spec}'s morphology, Gaussian blur, and/or drop-shadow filters to {@code offscreen}.
     */
    public static Bitmap applyLayerFilters(
            Bitmap offscreen,
            SvgPicture.LayerSpec spec,
            float scaleX,
            float scaleY) {
        final double absScale = Float.isFinite(scaleY) ? Math.abs((double) scaleY) : 0.0;
        final double absScaleX = Float.isFinite(scaleX) ? Math.abs((double) scaleX) : absScale;
        if (spec.hasMorphology()) {
            morphBitmapInPlace(offscreen, spec.morphOp, clampMorphPx(spec.morphRx, absScaleX), clampMorphPx(spec.morphRy, absScale));
        }
        if (spec.hasBlur()) {
            blurBitmapInPlace(offscreen, clampSigmaPx(spec.blurSigma, absScale));
        }
        if (spec.hasShadow()) {
            final double maxShift = (double) MAX_LAYER_DIM * 2.0;
            final double rawDx = (double) spec.shadowDx * (double) scaleX;
            final double rawDy = (double) spec.shadowDy * (double) scaleY;
            final float dxPx = Double.isFinite(rawDx) ? (float) Math.max(-maxShift, Math.min(maxShift, rawDx)) : 0f;
            final float dyPx = Double.isFinite(rawDy) ? (float) Math.max(-maxShift, Math.min(maxShift, rawDy)) : 0f;
            final float spreadPx = Math.copySign(clampMorphPx(Math.abs(spec.shadowSpread), absScale), spec.shadowSpread);
            return compositeDropShadow(offscreen, dxPx, dyPx, clampSigmaPx(spec.shadowSigma, absScale), spec.shadowArgb, spreadPx);
        }
        return offscreen;
    }

    private static void morphChannel1D(int[] src, int[] dst, int len, int stride, int off0, int shift, int r, boolean dilate, int[] q) {
        int head = 0, tail = 0;
        for (int p = 0, lim = Math.min(r, len); p < lim; p++) {
            final int v = (src[off0 + p * stride] >>> shift) & 0xFF;
            if (dilate) { while (tail > head && ((src[off0 + q[tail - 1] * stride] >>> shift) & 0xFF) <= v) tail--; }
            else { while (tail > head && ((src[off0 + q[tail - 1] * stride] >>> shift) & 0xFF) >= v) tail--; }
            q[tail++] = p;
        }
        for (int i = 0; i < len; i++) {
            if (i + r < len) {
                final int v = (src[off0 + (i + r) * stride] >>> shift) & 0xFF;
                if (dilate) { while (tail > head && ((src[off0 + q[tail - 1] * stride] >>> shift) & 0xFF) <= v) tail--; }
                else { while (tail > head && ((src[off0 + q[tail - 1] * stride] >>> shift) & 0xFF) >= v) tail--; }
                q[tail++] = i + r;
            }
            while (head < tail && q[head] + r < i) head++;
            final int outV = (!dilate && (i < r || i + r >= len)) ? 0 : ((src[off0 + q[head] * stride] >>> shift) & 0xFF);
            dst[off0 + i * stride] |= (outV << shift);
        }
    }

    private static void morphFloat1D(float[] src, float[] dst, int len, int stride, int off0, int r, boolean dilate, int[] q) {
        int head = 0, tail = 0;
        for (int p = 0, lim = Math.min(r, len); p < lim; p++) {
            final float v = src[off0 + p * stride];
            if (dilate) { while (tail > head && src[off0 + q[tail - 1] * stride] <= v) tail--; }
            else { while (tail > head && src[off0 + q[tail - 1] * stride] >= v) tail--; }
            q[tail++] = p;
        }
        for (int i = 0; i < len; i++) {
            if (i + r < len) {
                final float v = src[off0 + (i + r) * stride];
                if (dilate) { while (tail > head && src[off0 + q[tail - 1] * stride] <= v) tail--; }
                else { while (tail > head && src[off0 + q[tail - 1] * stride] >= v) tail--; }
                q[tail++] = i + r;
            }
            while (head < tail && q[head] + r < i) head++;
            dst[off0 + i * stride] = (!dilate && (i < r || i + r >= len)) ? 0f : src[off0 + q[head] * stride];
        }
    }

    /** O(W * H) separable 2-pass morphological erode ({@code morphOp == 0}) or dilate ({@code morphOp == 1}) on ARGB_8888. */
    public static void morphBitmapInPlace(Bitmap bitmap, int morphOp, float rxPx, float ryPx) {
        final int w = bitmap.getWidth(), h = bitmap.getHeight();
        final int rx = Math.max(0, Math.min(MAX_MORPH_RADIUS, Math.round(Float.isFinite(rxPx) ? Math.max(0f, rxPx) : 0f)));
        final int ry = Math.max(0, Math.min(MAX_MORPH_RADIUS, Math.round(Float.isFinite(ryPx) ? Math.max(0f, ryPx) : 0f)));
        if (w <= 0 || h <= 0 || (rx == 0 && ry == 0)) return;
        final boolean dilate = morphOp == 1;
        final int count = w * h;
        final int[] px = new int[count], tmp = new int[count], q = new int[Math.max(w, h)];
        bitmap.getPixels(px, 0, w, 0, 0, w, h);
        for (int i = 0; i < count; i++) {
            final int c = px[i], a = (c >>> 24) & 0xFF;
            px[i] = (a << 24) | (((((c >>> 16) & 0xFF) * a + 127) / 255) << 16)
                    | (((((c >>> 8) & 0xFF) * a + 127) / 255) << 8) | (((c & 0xFF) * a + 127) / 255);
        }
        if (rx > 0) {
            for (int y = 0; y < h; y++) {
                final int row = y * w;
                for (int sh = 0; sh < 32; sh += 8) morphChannel1D(px, tmp, w, 1, row, sh, rx, dilate, q);
            }
        } else { System.arraycopy(px, 0, tmp, 0, count); }
        final int[] out = ry > 0 ? new int[count] : tmp;
        if (ry > 0) {
            for (int x = 0; x < w; x++) for (int sh = 0; sh < 32; sh += 8) morphChannel1D(tmp, out, h, w, x, sh, ry, dilate, q);
        }
        for (int i = 0; i < count; i++) {
            final int c = out[i], a = (c >>> 24) & 0xFF;
            if (a == 0) { px[i] = 0; continue; }
            final int r = Math.min(a, (c >>> 16) & 0xFF), g = Math.min(a, (c >>> 8) & 0xFF), b = Math.min(a, c & 0xFF);
            px[i] = (a << 24) | (clampByte((r * 255 + (a >> 1)) / a) << 16)
                    | (clampByte((g * 255 + (a >> 1)) / a) << 8) | clampByte((b * 255 + (a >> 1)) / a);
        }
        bitmap.setPixels(px, 0, w, 0, 0, w, h);
    }

    private static int buildGaussianKernel(float sigmaPx, float[] out) {
        if (!Float.isFinite(sigmaPx) || sigmaPx <= 0.05f) return 0;
        final float clampedSigma = Math.min(sigmaPx, MAX_BLUR_SIGMA);
        final float clampedR = Math.max(1f, Math.min(MAX_BLUR_RADIUS, (float) Math.ceil(clampedSigma * 3f)));
        final int rad = (int) clampedR;
        final float inv2s2 = 1f / (2f * clampedSigma * clampedSigma);
        float sum = 0f;
        for (int i = -rad; i <= rad; i++) {
            final float w = (float) Math.exp(-(i * i) * inv2s2);
            out[i + rad] = w;
            sum += w;
        }
        final float invSum = sum > 0f ? (1f / sum) : 1f;
        for (int i = 0; i <= 2 * rad; i++) {
            out[i] *= invSum;
        }
        return rad;
    }

    private static int clampByte(int v) {
        return v < 0 ? 0 : (v > 255 ? 255 : v);
    }

    /** Separable 2-pass Gaussian blur on straight ARGB_8888 {@link Bitmap} via alpha-weighted float channels. */
    public static void blurBitmapInPlace(Bitmap bitmap, float sigmaPx) {
        final int w = bitmap.getWidth();
        final int h = bitmap.getHeight();
        if (w <= 0 || h <= 0) return;

        final float[] kernel = new float[2 * MAX_BLUR_RADIUS + 1];
        final int rad = buildGaussianKernel(sigmaPx, kernel);
        if (rad <= 0) return;

        final int count = w * h;
        final int[] pixels = new int[count];
        bitmap.getPixels(pixels, 0, w, 0, 0, w, h);
        final float[] tmp = new float[count * 4];

        // Horizontal pass: straight ARGB -> alpha-weighted (a, r*a, g*a, b*a).
        for (int y = 0; y < h; y++) {
            final int rowOff = y * w;
            for (int x = 0; x < w; x++) {
                float a = 0f, ra = 0f, ga = 0f, ba = 0f;
                final int kMin = Math.max(-rad, -x);
                final int kMax = Math.min(rad, w - 1 - x);
                for (int k = kMin; k <= kMax; k++) {
                    final int px = pixels[rowOff + x + k];
                    final int a8 = (px >>> 24) & 0xFF;
                    if (a8 == 0) continue;
                    final float alpha = a8 * (1f / 255f);
                    final float kw = kernel[k + rad];
                    final float aw = alpha * kw;
                    a += aw;
                    ra += ((px >>> 16) & 0xFF) * aw;
                    ga += ((px >>> 8) & 0xFF) * aw;
                    ba += (px & 0xFF) * aw;
                }
                final int base = (rowOff + x) * 4;
                tmp[base] = a;
                tmp[base + 1] = ra;
                tmp[base + 2] = ga;
                tmp[base + 3] = ba;
            }
        }

        // Vertical pass: alpha-weighted float -> straight ARGB.
        for (int y = 0; y < h; y++) {
            final int rowOff = y * w, kMin = Math.max(-rad, -y), kMax = Math.min(rad, h - 1 - y);
            for (int x = 0; x < w; x++) {
                float a = 0f, ra = 0f, ga = 0f, ba = 0f;
                for (int k = kMin; k <= kMax; k++) {
                    final float kw = kernel[k + rad];
                    final int base = ((y + k) * w + x) * 4;
                    a += tmp[base] * kw; ra += tmp[base + 1] * kw; ga += tmp[base + 2] * kw; ba += tmp[base + 3] * kw;
                }
                final int a8 = clampByte(Math.round(a * 255f));
                if (a8 == 0) { pixels[rowOff + x] = 0; } else {
                    final float invA = 1f / a;
                    pixels[rowOff + x] = (a8 << 24) | (clampByte(Math.round(ra * invA)) << 16)
                            | (clampByte(Math.round(ga * invA)) << 8) | clampByte(Math.round(ba * invA));
                }
            }
        }
        bitmap.setPixels(pixels, 0, w, 0, 0, w, h);
    }

    /** Renders an offset, Gaussian-blurred drop shadow from {@code src} alpha and composites {@code src} over it. */
    public static Bitmap compositeDropShadow(Bitmap src, float dxPx, float dyPx, float sigmaPx, int shadowArgb) {
        return compositeDropShadow(src, dxPx, dyPx, sigmaPx, shadowArgb, 0f);
    }

    /** Renders an offset, optionally spread and Gaussian-blurred drop shadow and composites {@code src} over it. */
    public static Bitmap compositeDropShadow(Bitmap src, float dxPx, float dyPx, float sigmaPx, int shadowArgb, float spreadPx) {
        final int w = src.getWidth(), h = src.getHeight(), count = w * h;
        final int[] srcPixels = new int[count];
        src.getPixels(srcPixels, 0, w, 0, 0, w, h);
        final float[] alpha = new float[count];
        if (Float.isFinite(dxPx) && Float.isFinite(dyPx)) {
            final float wf = w, hf = h;
            for (int y = 0; y < h; y++) {
                final float sy = y - dyPx;
                if (!Float.isFinite(sy) || sy < -1f || sy >= hf) continue;
                final int y0 = (int) Math.floor(sy), rowOff = y * w;
                final float fy = sy - y0;
                for (int x = 0; x < w; x++) {
                    final float sx = x - dxPx;
                    if (!Float.isFinite(sx) || sx < -1f || sx >= wf) continue;
                    final int x0 = (int) Math.floor(sx);
                    final float fx = sx - x0;
                    final float top = sampleAlpha(srcPixels, w, h, x0, y0) + (sampleAlpha(srcPixels, w, h, x0 + 1, y0) - sampleAlpha(srcPixels, w, h, x0, y0)) * fx;
                    final float bot = sampleAlpha(srcPixels, w, h, x0, y0 + 1) + (sampleAlpha(srcPixels, w, h, x0 + 1, y0 + 1) - sampleAlpha(srcPixels, w, h, x0, y0 + 1)) * fx;
                    alpha[rowOff + x] = top + (bot - top) * fy;
                }
            }
        }
        if (Float.isFinite(spreadPx) && spreadPx != 0f) {
            final int sr = Math.max(0, Math.min(MAX_MORPH_RADIUS, Math.round(Math.abs(spreadPx))));
            if (sr > 0) {
                final boolean dil = spreadPx > 0f;
                final float[] stmp = new float[count];
                final int[] q = new int[Math.max(w, h)];
                for (int y = 0; y < h; y++) morphFloat1D(alpha, stmp, w, 1, y * w, sr, dil, q);
                for (int x = 0; x < w; x++) morphFloat1D(stmp, alpha, h, w, x, sr, dil, q);
            }
        }

        final float[] kernel = new float[2 * MAX_BLUR_RADIUS + 1];
        final int rad = buildGaussianKernel(sigmaPx, kernel);
        if (rad > 0) {
            final float[] tmp = new float[count];
            for (int y = 0; y < h; y++) {
                final int rowOff = y * w;
                for (int x = 0; x < w; x++) {
                    float acc = 0f;
                    final int kMin = Math.max(-rad, -x);
                    final int kMax = Math.min(rad, w - 1 - x);
                    for (int k = kMin; k <= kMax; k++) {
                        acc += alpha[rowOff + x + k] * kernel[k + rad];
                    }
                    tmp[rowOff + x] = acc;
                }
            }
            for (int y = 0; y < h; y++) {
                final int rowOff = y * w;
                final int kMin = Math.max(-rad, -y);
                final int kMax = Math.min(rad, h - 1 - y);
                for (int x = 0; x < w; x++) {
                    float acc = 0f;
                    for (int k = kMin; k <= kMax; k++) {
                        acc += tmp[(y + k) * w + x] * kernel[k + rad];
                    }
                    alpha[rowOff + x] = acc;
                }
            }
        }

        final float sa = ((shadowArgb >>> 24) & 0xFF) * (1f / 255f);
        final int shadowRgb = shadowArgb & 0x00FFFFFF;
        final int[] shadowPixels = new int[count];
        for (int i = 0; i < count; i++) {
            final int a8 = clampByte(Math.round(alpha[i] * sa * 255f));
            shadowPixels[i] = a8 == 0 ? 0 : ((a8 << 24) | shadowRgb);
        }

        final Bitmap out = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        out.setPixels(shadowPixels, 0, w, 0, 0, w, h);
        new Canvas(out).drawBitmap(src, 0f, 0f, null);
        return out;
    }

    private static float sampleAlpha(int[] pixels, int w, int h, int x, int y) {
        if (x < 0 || y < 0 || x >= w || y >= h) return 0f;
        return ((pixels[y * w + x] >>> 24) & 0xFF) * (1f / 255f);
    }
}
