package io.github.nativeview.modules.svg;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;

import io.github.nativeview.android.NvAndroidPaintComponent;
import io.github.nativeview.android.NvPaintLayer;
import io.github.nativeview.android.ResourcePaintTableCache;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.svg.generated.NvSvgPicture;
import io.github.nativeview.modules.svg.generated.NvSvgTables;

import java.nio.ByteBuffer;
import java.util.ArrayDeque;
import java.util.Arrays;
import java.util.Deque;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NvAndroidPaintComponent} for {@code nv.svg}: prepares
 * {@code nv.res.svg_picture} payloads table-major from {@link NvSvgTables} and replays paths,
 * linear/radial gradients, stroke dashes, clips, and isolated filter layers onto
 * {@code android.graphics.Path} ({@link Path.FillType#EVEN_ODD} / {@link Path.FillType#WINDING})
 * and {@code Canvas.drawPath} inside the shared container-capable {@code NvAndroidPaintView}.
 */
public final class NvSvgAndroidComponent implements NvAndroidPaintComponent, SvgPicture.PathCanvas {
    private static final class Entry extends ResourcePaintTableCache.Entry {
        byte[] picture;
        boolean hasCurrentColor;
        boolean hasTint;
        int tintRgba;
        boolean mirror;
    }

    private static final class LayerFrame {
        final SvgPicture.LayerSpec spec;
        final Canvas parentCanvas;
        final Bitmap offscreenBitmap;
        final int padX;
        final int padY;

        LayerFrame(SvgPicture.LayerSpec spec, Canvas parentCanvas, Bitmap offscreenBitmap, int padX, int padY) {
            this.spec = spec;
            this.parentCanvas = parentCanvas;
            this.offscreenBitmap = offscreenBitmap;
            this.padX = padX;
            this.padY = padY;
        }
    }

    private final Paint fillPaint = NvAndroidPaintComponent.newFillPaint();
    private final Paint strokePaint = NvAndroidPaintComponent.newStrokePaint();
    private final Paint layerPaint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final Path path = new Path();
    private final int[] seenFlagsScratch = new int[1];
    private final ResourcePaintTableCache<Entry> cache = new ResourcePaintTableCache<>(Entry::new, this::bindRow, true);
    private final Deque<LayerFrame> layers = new ArrayDeque<>();
    private TableReader currentTypo;

    private Canvas activeCanvas;
    private int activeWidth;
    private int activeHeight;
    private float viewScaleX = 1f;
    private float viewScaleY = 1f;
    private float viewTx;
    private float viewTy;

    public NvSvgAndroidComponent() {}

    @Override
    public Key64 tableKey() {
        return NvSvgTables.Svg.KEY;
    }

    @Override
    public NvPaintLayer paintLayer() {
        return NvPaintLayer.BEFORE_BORDERS;
    }

    @Override
    public void clear() {
        cache.clear();
    }

    @Override
    public void prepareBatch(
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean fullSync,
            IntConsumer invalidateNode) {
        currentTypo = scene.findTable(NvTables.Typography.KEY);
        try {
            cache.prepareBatch(scene, table, host, fullSync, invalidateNode);
        } finally {
            currentTypo = null;
        }
    }

    private boolean bindRow(
            Entry entry,
            int nodeId,
            TableReader table,
            int row,
            SceneReader scene,
            FrameHost host,
            boolean forceResource) {
        boolean changed = false;
        final int resId = table.u32(row, NvSvgTables.Svg.PICTURE);
        if (resId != entry.resourceId() || forceResource || scene.isResourceDirty(resId)) {
            cache.indexResource(entry, nodeId, resId);
            final ByteBuffer bytes = resId == 0 ? null : host.resource(resId);
            final ByteBuffer valid = bytes != null && host.resourceKind().equals(SvgPicture.KIND) ? bytes : null;
            final byte[] next = valid == null ? null : new byte[valid.remaining()];
            if (next != null) valid.duplicate().get(next);
            if (!Arrays.equals(next, entry.picture)) {
                entry.picture = next;
                if (next == null) {
                    entry.hasCurrentColor = false;
                } else {
                    seenFlagsScratch[0] = 0;
                    final NvSvgPicture.Error err = NvSvgPicture.validate(next, seenFlagsScratch);
                    entry.hasCurrentColor = err == null
                            && (seenFlagsScratch[0]
                                    & (NvSvgPicture.PAINT_FILL_CURRENT_COLOR | NvSvgPicture.PAINT_STROKE_CURRENT_COLOR)) != 0;
                }
                changed = true;
            }
        }
        final boolean hasTint;
        final int tintRgba;
        if (entry.hasCurrentColor) {
            hasTint = true;
            if (table.isPresent(row, NvSvgTables.Svg.TINT)) {
                tintRgba = table.color(row, NvSvgTables.Svg.TINT);
            } else {
                final int idx = scene.resolve(nodeId);
                tintRgba = idx > 0 ? SceneSemantics.resolveInheritedColor(scene, currentTypo, idx) : 0xFF000000;
            }
        } else {
            hasTint = false;
            tintRgba = 0;
        }
        if (entry.hasTint != hasTint || (hasTint && entry.tintRgba != tintRgba)) {
            entry.hasTint = hasTint;
            entry.tintRgba = tintRgba;
            if (entry.picture != null) changed = true;
        }
        final int nodeIdx = scene.resolve(nodeId);
        final boolean nextMirror = table.bool(row, NvSvgTables.Svg.MIRROR_DIRECTIONAL)
                && nodeIdx > 0 && scene.facts().layoutDirectionAt(nodeIdx) == NvRuntimeAbi.LAYOUT_DIR_RTL;
        if (entry.mirror != nextMirror) {
            entry.mirror = nextMirror;
            if (entry.picture != null) changed = true;
        }
        return changed;
    }

    @Override
    public void paint(int nodeId, Canvas canvas, int widthPx, int heightPx, float density) {
        final Entry entry = cache.get(nodeId);
        if (entry == null || entry.picture == null) return;
        drawPicture(canvas, widthPx, heightPx, entry.picture, entry.hasTint, entry.tintRgba, entry.mirror);
    }

    /** Direct draw helper reusing this component's native {@link Path} and {@link Paint} objects. */
    public boolean drawPicture(Canvas c, int widthPx, int heightPx, byte[] picture, boolean hasTint, int tintRgba) {
        return drawPicture(c, widthPx, heightPx, picture, hasTint, tintRgba, false);
    }

    /** Direct draw helper with optional horizontal mirroring (RTL {@code mirror_directional}). */
    public boolean drawPicture(Canvas c, int widthPx, int heightPx, byte[] picture, boolean hasTint, int tintRgba,
                               boolean mirrorHorizontal) {
        if (picture == null) return false;
        activeCanvas = c;
        activeWidth = widthPx;
        activeHeight = heightPx;
        viewScaleX = 1f;
        viewScaleY = 1f;
        viewTx = 0f;
        viewTy = 0f;
        final int saved = c.save();
        try {
            return SvgPicture.draw(picture, widthPx, heightPx, hasTint, tintRgba, mirrorHorizontal, this);
        } finally {
            while (!layers.isEmpty()) {
                final LayerFrame frame = layers.pop();
                if (frame.offscreenBitmap != null && !frame.offscreenBitmap.isRecycled()) {
                    frame.offscreenBitmap.recycle();
                }
            }
            fillPaint.setShader(null);
            strokePaint.setShader(null);
            strokePaint.setPathEffect(null);
            c.restoreToCount(saved);
            path.rewind();
            activeCanvas = null;
        }
    }

    @Override
    public void transform(float scale, float translateX, float translateY) {
        transform(scale, scale, translateX, translateY);
    }

    @Override
    public void transform(float scaleX, float scaleY, float translateX, float translateY) {
        viewScaleX = scaleX;
        viewScaleY = scaleY;
        viewTx = translateX;
        viewTy = translateY;
        activeCanvas.clipRect(0f, 0f, activeWidth, activeHeight);
        activeCanvas.translate(translateX, translateY);
        activeCanvas.scale(scaleX, scaleY);
    }

    @Override public void moveTo(float x, float y) { path.moveTo(x, y); }
    @Override public void lineTo(float x, float y) { path.lineTo(x, y); }
    @Override public void quadTo(float cx, float cy, float x, float y) { path.quadTo(cx, cy, x, y); }
    @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) {
        path.cubicTo(c1x, c1y, c2x, c2y, x, y);
    }
    @Override public void close() { path.close(); }
    @Override public void reset() { path.rewind(); }

    @Override
    public void paint(
            boolean fill,
            int fillArgb,
            SvgPicture.Gradient fillGradient,
            boolean evenOdd,
            boolean stroke,
            int strokeArgb,
            SvgPicture.Gradient strokeGradient,
            float strokeWidth,
            int strokeCap,
            int strokeJoin,
            SvgPicture.StrokeDash strokeDash) {
        if (fill) {
            path.setFillType(evenOdd ? Path.FillType.EVEN_ODD : Path.FillType.WINDING);
            if (fillGradient != null) {
                final PictureEffects.ResolvedGradient resolved =
                        PictureEffects.resolveGradient(fillGradient, 1f, 1f, 0f, 0f);
                if (resolved != null) {
                    if (resolved.shader != null) {
                        fillPaint.setColor(0xFFFFFFFF);
                        fillPaint.setShader(resolved.shader);
                        activeCanvas.drawPath(path, fillPaint);
                        fillPaint.setShader(null);
                    } else if (resolved.isSolidFallback && (resolved.fallbackArgb >>> 24) != 0) {
                        fillPaint.setShader(null);
                        fillPaint.setColor(resolved.fallbackArgb);
                        activeCanvas.drawPath(path, fillPaint);
                    }
                }
            } else {
                fillPaint.setShader(null);
                fillPaint.setColor(fillArgb);
                activeCanvas.drawPath(path, fillPaint);
            }
        }
        if (stroke) {
            strokePaint.setStrokeWidth(strokeWidth);
            strokePaint.setStrokeCap(strokeCap == SvgPicture.STROKE_CAP_BUTT
                    ? Paint.Cap.BUTT
                    : (strokeCap == SvgPicture.STROKE_CAP_SQUARE ? Paint.Cap.SQUARE : Paint.Cap.ROUND));
            strokePaint.setStrokeJoin(strokeJoin == SvgPicture.STROKE_JOIN_MITER
                    ? Paint.Join.MITER
                    : (strokeJoin == SvgPicture.STROKE_JOIN_BEVEL ? Paint.Join.BEVEL : Paint.Join.ROUND));
            strokePaint.setPathEffect(PictureEffects.createDashEffect(strokeDash, 1f));
            if (strokeGradient != null) {
                final PictureEffects.ResolvedGradient resolved =
                        PictureEffects.resolveGradient(strokeGradient, 1f, 1f, 0f, 0f);
                if (resolved != null) {
                    if (resolved.shader != null) {
                        strokePaint.setColor(0xFFFFFFFF);
                        strokePaint.setShader(resolved.shader);
                        activeCanvas.drawPath(path, strokePaint);
                    } else if (resolved.isSolidFallback && (resolved.fallbackArgb >>> 24) != 0) {
                        strokePaint.setShader(null);
                        strokePaint.setColor(resolved.fallbackArgb);
                        activeCanvas.drawPath(path, strokePaint);
                    }
                }
            } else {
                strokePaint.setShader(null);
                strokePaint.setColor(strokeArgb);
                activeCanvas.drawPath(path, strokePaint);
            }
            strokePaint.setShader(null);
            strokePaint.setPathEffect(null);
        }
        path.rewind();
    }

    @Override
    public void pushClip(boolean evenOdd) {
        path.setFillType(evenOdd ? Path.FillType.EVEN_ODD : Path.FillType.WINDING);
        activeCanvas.save();
        activeCanvas.clipPath(path);
        path.rewind();
    }

    @Override
    public void popClip() {
        activeCanvas.restore();
        path.rewind();
    }

    @Override
    public void pushLayer(SvgPicture.LayerSpec spec) {
        if (!spec.hasBlur() && !spec.hasShadow()) {
            if (spec.hasOpacity()) {
                activeCanvas.saveLayerAlpha(null, Math.round(spec.opacity * 255f));
            } else {
                activeCanvas.save();
            }
            layers.push(new LayerFrame(spec, activeCanvas, null, 0, 0));
            return;
        }

        final float absScale = Math.abs(viewScaleY);
        final int padX = PictureEffects.computeLayerPaddingPx(spec, absScale, true);
        final int padY = PictureEffects.computeLayerPaddingPx(spec, absScale, false);
        final int bmpW = PictureEffects.clampLayerDim(activeWidth + 2 * padX);
        final int bmpH = PictureEffects.clampLayerDim(activeHeight + 2 * padY);
        final Bitmap offBmp = Bitmap.createBitmap(bmpW, bmpH, Bitmap.Config.ARGB_8888);
        final Canvas offCanvas = new Canvas(offBmp);
        offCanvas.translate(padX + viewTx, padY + viewTy);
        offCanvas.scale(viewScaleX, viewScaleY);

        layers.push(new LayerFrame(spec, activeCanvas, offBmp, padX, padY));
        activeCanvas = offCanvas;
    }

    @Override
    public void popLayer() {
        if (layers.isEmpty()) return;
        final LayerFrame frame = layers.pop();
        if (frame.offscreenBitmap == null) {
            activeCanvas.restore();
            return;
        }

        final Canvas parent = frame.parentCanvas;
        activeCanvas = parent;
        final Bitmap raw = frame.offscreenBitmap;
        Bitmap result = raw;
        try {
            result = PictureEffects.applyLayerFilters(raw, frame.spec, viewScaleX, viewScaleY);
            parent.save();
            parent.scale(1f / viewScaleX, 1f / viewScaleY);
            parent.translate(-viewTx, -viewTy);
            layerPaint.setAlpha(Math.round(frame.spec.opacity * 255f));
            parent.drawBitmap(result, -frame.padX, -frame.padY, layerPaint);
            parent.restore();
        } finally {
            if (result != raw && !result.isRecycled()) {
                result.recycle();
            }
            if (!raw.isRecycled()) {
                raw.recycle();
            }
        }
    }
}
