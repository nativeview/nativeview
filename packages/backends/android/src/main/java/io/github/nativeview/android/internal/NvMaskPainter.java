package io.github.nativeview.android.internal;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.BitmapShader;
import android.graphics.Canvas;
import android.graphics.LinearGradient;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PorterDuff;
import android.graphics.PorterDuffXfermode;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Shader;
import android.os.Build;
import android.util.Base64;

import io.github.nativeview.host.BoxShapeNative;
import io.github.nativeview.host.generated.NvMaskImageView;
import io.github.nativeview.host.generated.NvRuntimeAbi;

import java.util.LinkedHashMap;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;

/**
 * Applies {@code Visual::mask_image} (linear, elliptical radial, conic, or image; alpha or Rec.709
 * luminance) to the layer that holds a box's content, for Views and Compose. The shader is built once
 * per mask and size.
 */
public final class NvMaskPainter {
    private static final int MAX_BITMAPS = 32;
    /** Decoded mask images by mode and URI, {@code null} for one that does not decode. */
    private static final LinkedHashMap<String, Bitmap> BITMAPS = new LinkedHashMap<String, Bitmap>(32, 0.75f, true) {
        @Override
        protected boolean removeEldestEntry(Map.Entry<String, Bitmap> eldest) { return size() > MAX_BITMAPS; }
    };

    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private NvMaskImageView mask;
    private Shader shader;
    private boolean shaderBuilt;
    private float shaderW, shaderH;
    private Path[] cutoutPaths;
    private boolean[] cutoutValid;
    private boolean cutoutBuilt;
    private float cutoutW, cutoutH, cutoutDensity;
    private Path legacyInvPath;
    private Rect legacyClipRect;
    private RectF legacyEnclosing, legacyShapeBounds;

    /** Test hook: forces the API &lt; 26 {@code EVEN_ODD} inverse-clip fallback on any SDK level. */
    static boolean forceLegacyClipOut;

    public NvMaskPainter() { paint.setXfermode(new PorterDuffXfermode(PorterDuff.Mode.DST_IN)); }

    /** Sets the mask ({@code null}: none); {@code true} when a repaint is due. */
    public boolean update(NvMaskImageView next) {
        if (Objects.equals(mask, next)) return false;
        mask = next;
        shader = null;
        paint.setShader(null); // It holds the decoded image.
        shaderBuilt = false;
        cutoutBuilt = false;
        return true;
    }

    public boolean isActive() { return mask != null; }

    /** Whether the active mask is a zero-{@code saveLayer} subtractive shape cutout. */
    public boolean isCutout() { return mask != null && mask.tag == NvRuntimeAbi.MASK_IMAGE_TAG_CUTOUT; }

    /** Whether {@code mask} is a cutout mask that also clips paint and hit-testing to the border box. */
    public static boolean clipsToBox(NvMaskImageView mask) {
        return mask != null
                && mask.tag == NvRuntimeAbi.MASK_IMAGE_TAG_CUTOUT
                && (mask.cutoutFlags & NvRuntimeAbi.MASK_CUTOUT_FLAG_CLIP_TO_BOX) != 0;
    }

    /** Whether a cutout mask also clips paint to the node's border box. */
    public boolean clipToBox() {
        return clipsToBox(mask);
    }

    /**
     * Returns {@code false} when {@code mask} is a cutout mask that excludes local point
     * {@code (x, y)} in {@code (0..w, 0..h)} px (outside the box when {@code clip_to_box} is set,
     * or inside any cutout shape); {@code true} otherwise.
     */
    public static boolean containsPoint(
            NvMaskImageView mask, float x, float y, float w, float h, float density) {
        if (mask == null || mask.tag != NvRuntimeAbi.MASK_IMAGE_TAG_CUTOUT) return true;
        final boolean clipToBox = (mask.cutoutFlags & NvRuntimeAbi.MASK_CUTOUT_FLAG_CLIP_TO_BOX) != 0;
        if (!(w > 0f) || !(h > 0f)) return !clipToBox;
        if (clipToBox && !(x >= 0f && y >= 0f && x <= w && y <= h)) return false;
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        final int count = mask.cutoutCount;
        for (int i = 0; i < count; i++) {
            if (BoxShapeNative.containsPointScaled(mask.cutoutShapeBytes(i), x, y, w, h, d)) {
                return false;
            }
        }
        return true;
    }

    /** Whether local point {@code (x, y)} inside {@code (0..w, 0..h)} px passes an active cutout mask. */
    public boolean containsPoint(float x, float y, float w, float h) {
        return containsPoint(mask, x, y, w, h, cutoutBuilt ? cutoutDensity : 1f);
    }

    /** Density-aware variant of {@link #containsPoint(float, float, float, float)}. */
    public boolean containsPoint(float x, float y, float w, float h, float density) {
        return containsPoint(mask, x, y, w, h, density);
    }

    /** Subtracts all {@code 1..=64} cutout shapes from {@code canvas}'s clip at {@code (x, y, w, h)} (density 1). */
    public void clipOut(Canvas canvas, float x, float y, float w, float h) {
        clipOut(canvas, x, y, w, h, 1f);
    }

    /**
     * Applies De Morgan subtractive clipping for all {@code 1..=64} cutout shapes of an active
     * {@code MASK_IMAGE_TAG_CUTOUT} mask with zero {@code saveLayer} allocations.
     *
     * <p>Caller must bracket with {@link Canvas#save()} / {@link Canvas#restoreToCount(int)}.
     */
    public void clipOut(Canvas canvas, float x, float y, float w, float h, float density) {
        if (!isCutout() || !(w > 0f) || !(h > 0f)) return;
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        final int count = mask.cutoutCount;
        if (!cutoutBuilt || cutoutW != w || cutoutH != h || cutoutDensity != d) {
            if (cutoutPaths == null || cutoutPaths.length < count) {
                final Path[] next = new Path[count];
                if (cutoutPaths != null) System.arraycopy(cutoutPaths, 0, next, 0, cutoutPaths.length);
                for (int i = cutoutPaths == null ? 0 : cutoutPaths.length; i < count; i++) next[i] = new Path();
                cutoutPaths = next;
                cutoutValid = new boolean[count];
            }
            for (int i = 0; i < count; i++) {
                cutoutValid[i] = NvBoxContour.shapePath(
                        cutoutPaths[i], mask.cutoutShapeBytes(i), 0f, 0f, w, h, 0f, d);
            }
            cutoutW = w;
            cutoutH = h;
            cutoutDensity = d;
            cutoutBuilt = true;
        }
        final boolean shifted = x != 0f || y != 0f;
        if (shifted) canvas.translate(x, y);
        if (clipToBox()) canvas.clipRect(0f, 0f, w, h);
        final boolean useClipOutPath = !forceLegacyClipOut && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O;
        for (int i = 0; i < count; i++) {
            if (!cutoutValid[i]) continue;
            if (useClipOutPath) {
                canvas.clipOutPath(cutoutPaths[i]);
            } else {
                clipOutEvenOddLegacy(canvas, cutoutPaths[i], w, h);
            }
        }
        if (shifted) canvas.translate(-x, -y);
    }

    private void clipOutEvenOddLegacy(Canvas canvas, Path cutout, float w, float h) {
        if (legacyInvPath == null) {
            legacyInvPath = new Path();
            legacyClipRect = new Rect();
            legacyEnclosing = new RectF();
            legacyShapeBounds = new RectF();
        }
        if (canvas.getClipBounds(legacyClipRect)) {
            legacyEnclosing.set(legacyClipRect);
            legacyEnclosing.union(0f, 0f, w, h);
        } else {
            legacyEnclosing.set(-100000f, -100000f, w + 100000f, h + 100000f);
        }
        cutout.computeBounds(legacyShapeBounds, true);
        legacyEnclosing.union(legacyShapeBounds);
        legacyEnclosing.inset(-4f, -4f);
        legacyInvPath.rewind();
        legacyInvPath.setFillType(Path.FillType.EVEN_ODD);
        legacyInvPath.addRect(legacyEnclosing, Path.Direction.CW);
        legacyInvPath.addPath(cutout);
        canvas.clipPath(legacyInvPath);
    }

    /** Keeps of the current layer what the mask shows of the box at {@code (x, y, w, h)} px. */
    public void paint(Canvas canvas, float x, float y, float w, float h) {
        if (mask == null || !(w > 0f) || !(h > 0f)) return;
        if (!shaderBuilt || shaderW != w || shaderH != h) {
            shader = shader(mask, w, h);
            shaderW = w;
            shaderH = h;
            shaderBuilt = true;
        }
        if (shader == null) return;
        paint.setShader(shader);
        final int saved = canvas.save();
        canvas.translate(x, y);
        canvas.drawRect(0f, 0f, w, h, paint);
        canvas.restoreToCount(saved);
    }

    /** What a mask pixel keeps: its alpha, or its Rec.709 luminance times alpha (CSS Masking 1). */
    private static int coverage(int r, int g, int b, int a, boolean luminance) {
        if (!luminance) return a << 24;
        final int luma = (int) Math.round((0.2126 * r + 0.7152 * g + 0.0722 * b) * (a / 255.0));
        return Math.max(0, Math.min(255, luma)) << 24;
    }

    /** The mask at {@code w} x {@code h} px, or {@code null} when it has nothing to apply. */
    static Shader shader(NvMaskImageView mask, float w, float h) {
        final boolean luminance = mask.mode == NvRuntimeAbi.MASK_MODE_LUMINANCE;
        if (mask.tag == NvRuntimeAbi.MASK_IMAGE_TAG_IMAGE) {
            final Bitmap bitmap = bitmap(mask.uri, luminance);
            if (bitmap == null) return null;
            final BitmapShader image = new BitmapShader(bitmap, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP);
            final Matrix matrix = new Matrix();
            matrix.setScale(w / bitmap.getWidth(), h / bitmap.getHeight());
            image.setLocalMatrix(matrix);
            return image;
        }
        final int n = mask.stopCount;
        if (n < 2) return null;
        final int[] colors = new int[n];
        final float[] offsets = new float[n];
        for (int i = 0; i < n; i++) {
            final int c = mask.stopColor(i);
            colors[i] = coverage(c & 0xFF, (c >>> 8) & 0xFF, (c >>> 16) & 0xFF, c >>> 24, luminance);
            offsets[i] = mask.stopOffset(i);
        }
        final float cx = mask.cx * w, cy = mask.cy * h;
        switch (mask.tag) {
            case NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR: {
                final double rad = Math.toRadians(mask.angleDeg);
                final double dx = Math.sin(rad), dy = -Math.cos(rad);
                final double half = 0.5 * (Math.abs(dx) * w + Math.abs(dy) * h);
                final double mx = w * 0.5, my = h * 0.5;
                return new LinearGradient(
                        (float) (mx - dx * half), (float) (my - dy * half),
                        (float) (mx + dx * half), (float) (my + dy * half),
                        colors, offsets, Shader.TileMode.CLAMP);
            }
            case NvRuntimeAbi.MASK_IMAGE_TAG_RADIAL: {
                final Shader radial = NvBackgroundFillPainter.radial(
                        cx, cy, mask.rx * w * 0.5f, mask.ry * h * 0.5f, colors, offsets);
                if (radial != null) return radial;
                // Without an extent the last stop covers everything.
                final int last = colors[n - 1];
                return new LinearGradient(0f, 0f, w, 0f, last, last, Shader.TileMode.CLAMP);
            }
            case NvRuntimeAbi.MASK_IMAGE_TAG_CONIC:
                return NvBackgroundFillPainter.conic(cx, cy, mask.startAngleRad, colors, offsets);
            default:
                return null;
        }
    }

    private static Bitmap bitmap(String uri, boolean luminance) {
        if (uri == null || uri.isEmpty()) return null;
        final String key = (luminance ? "L|" : "A|") + uri;
        synchronized (BITMAPS) {
            if (BITMAPS.containsKey(key)) return BITMAPS.get(key);
        }
        Bitmap bitmap = decode(uri);
        if (bitmap != null && luminance) bitmap = luminance(bitmap);
        synchronized (BITMAPS) {
            BITMAPS.put(key, bitmap);
        }
        return bitmap;
    }

    private static Bitmap decode(String uri) {
        // URI schemes ignore case (RFC 3986).
        if (uri.regionMatches(true, 0, "file://", 0, 7)) return BitmapFactory.decodeFile(uri.substring(7));
        final int comma = uri.indexOf(',');
        if (!uri.regionMatches(true, 0, "data:", 0, 5) || comma < 0
                || !uri.substring(0, comma).toLowerCase(Locale.ROOT).contains(";base64")) {
            return null;
        }
        try {
            final byte[] bytes = Base64.decode(uri.substring(comma + 1), Base64.DEFAULT);
            return BitmapFactory.decodeByteArray(bytes, 0, bytes.length);
        } catch (IllegalArgumentException notBase64) {
            return null;
        }
    }

    private static Bitmap luminance(Bitmap image) {
        final int w = image.getWidth(), h = image.getHeight();
        final int[] px = new int[w * h];
        image.getPixels(px, 0, w, 0, 0, w, h);
        for (int i = 0; i < px.length; i++) {
            final int c = px[i];
            px[i] = coverage((c >>> 16) & 0xFF, (c >>> 8) & 0xFF, c & 0xFF, c >>> 24, true);
        }
        return Bitmap.createBitmap(px, w, h, Bitmap.Config.ARGB_8888);
    }
}
