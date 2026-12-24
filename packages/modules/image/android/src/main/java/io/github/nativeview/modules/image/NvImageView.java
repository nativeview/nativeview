package io.github.nativeview.modules.image;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.PorterDuff;
import android.graphics.PorterDuffColorFilter;
import android.util.AttributeSet;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.mediafit.MediaFitPlacement;
import io.github.nativeview.mediafit.generated.NvMediaFitValues;
import java.util.Arrays;
import java.util.Objects;

/**
 * Standalone Android {@link android.widget.ImageView} backed by {@link NvBitmapCache} and shared
 * {@link MediaFitPlacement} framing with zero NativeView scene or controller dependency.
 */
public final class NvImageView extends FramedImageView {
    private NvBitmapCache cache = NvBitmapCache.shared();
    private String url;
    private byte[] encodedBytes;
    private String cacheKey = "";
    private String alt = "";
    private Integer tintRgba;
    private int loadGeneration = 0;

    public NvImageView(Context context) {
        super(context);
    }

    public NvImageView(Context context, AttributeSet attrs) {
        super(context, attrs);
    }

    public NvImageView(Context context, AttributeSet attrs, int defStyleAttr) {
        super(context, attrs, defStyleAttr);
    }

    /** Overrides the backing {@link NvBitmapCache} (defaults to {@link NvBitmapCache#shared()}). */
    public void setCache(NvBitmapCache cache) {
        this.cache = cache != null ? cache : NvBitmapCache.shared();
        reload();
    }

    public String getUrl() {
        return url;
    }

    /** Loads an image from a URL ({@code https://}, {@code asset://}, {@code file://}, {@code data:}). */
    public void setUrl(String url) {
        if (Objects.equals(this.url, url) && this.encodedBytes == null) return;
        this.url = url;
        this.encodedBytes = null;
        this.cacheKey = url != null ? url : "";
        reload();
    }

    /** Loads an image from inline encoded bytes (PNG, JPEG, WebP, etc.). */
    public void setEncodedBytes(byte[] bytes) {
        final byte[] copy = bytes != null ? Arrays.copyOf(bytes, bytes.length) : null;
        this.url = null;
        this.encodedBytes = copy;
        this.cacheKey = copy != null && copy.length > 0 ? NvBitmapCache.encodedKey(0, copy) : "";
        reload();
    }

    /** Loads an image from a decoded {@link ImageSource}. */
    public void setSource(ImageSource source) {
        if (source == null) {
            setUrl(null);
            return;
        }
        final byte[] b = source.bytes();
        if (b != null) {
            setEncodedBytes(b);
        } else {
            setUrl(source.url);
        }
    }

    /** Sets the {@link NvMediaFitValues.ImageFit} placement mode. */
    public void setFit(int fit) {
        final MediaFitPlacement.Framing current = framing();
        setFraming(new MediaFitPlacement.Framing(
                fit,
                current.positionX,
                current.positionY,
                current.viewX,
                current.viewY,
                current.viewW,
                current.viewH));
    }

    /** Updates the full {@link MediaFitPlacement.Framing} (fit, position, view box). */
    @Override
    public void setFraming(MediaFitPlacement.Framing next) {
        super.setFraming(next != null ? next : MediaFitPlacement.Framing.of(NvMediaFitValues.ImageFit.COVER));
        reload();
    }

    public String getAlt() {
        return alt;
    }

    /** Sets the accessible alternative text ({@link #setContentDescription}). */
    public void setAlt(String alt) {
        final String resolved = alt != null ? alt : "";
        if (Objects.equals(this.alt, resolved)) return;
        this.alt = resolved;
        setContentDescription(resolved.isEmpty() ? null : resolved);
    }

    /** Sets an optional packed RGBA8888 template tint ({@code null} clears tinting). */
    public void setTintRgba(Integer rgba) {
        if (Objects.equals(this.tintRgba, rgba)) return;
        this.tintRgba = rgba;
        if (rgba != null) {
            setColorFilter(new PorterDuffColorFilter(Rgba.toArgb(rgba), PorterDuff.Mode.SRC_IN));
        } else {
            clearColorFilter();
        }
    }

    /** Sets an optional Android ARGB ({@code 0xAARRGGBB}) template tint ({@code null} clears tinting). */
    public void setTintArgb(Integer argb) {
        if (argb == null) {
            setTintRgba(null);
            return;
        }
        final int c = argb;
        final int rgba = (c & 0xFF00_0000)
                | ((c & 0x0000_00FF) << 16)
                | (c & 0x0000_FF00)
                | ((c >>> 16) & 0x0000_00FF);
        setTintRgba(rgba);
    }

    @Override
    protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);
        if (w > 0 && h > 0 && (w != oldw || h != oldh)) {
            reload();
        }
    }

    private void reload() {
        final int gen = ++loadGeneration;
        if (cacheKey.isEmpty()) {
            setImageBitmap(null);
            return;
        }
        final Context ctx = getContext();
        final Context appCtx = ctx != null && ctx.getApplicationContext() != null
                ? ctx.getApplicationContext()
                : ctx;
        if (appCtx == null) return;

        final int w = Math.max(0, getWidth() - getPaddingLeft() - getPaddingRight());
        final int h = Math.max(0, getHeight() - getPaddingTop() - getPaddingBottom());
        final float[] target = framing().decodeTarget(w, h);
        final int reqW = Math.max(0, Math.round(target[0]));
        final int reqH = Math.max(0, Math.round(target[1]));
        final int fit = framing().fit;

        final Bitmap immediate = cache.lookupOrLoad(
                appCtx,
                cacheKey,
                encodedBytes,
                url,
                reqW,
                reqH,
                fit,
                true,
                bitmap -> post(() -> {
                    if (gen == loadGeneration && bitmap != null) {
                        setImageBitmap(bitmap);
                    }
                }));
        if (immediate != null) {
            setImageBitmap(immediate);
        }
    }
}
