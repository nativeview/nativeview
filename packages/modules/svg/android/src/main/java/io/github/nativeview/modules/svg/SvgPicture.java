package io.github.nativeview.modules.svg;

import io.github.nativeview.host.Key64;
import io.github.nativeview.modules.svg.generated.NvSvgPicture;
import java.nio.ByteBuffer;

/**
 * {@code nv.res.svg_picture} ({@code nv.svg}) driver over the generated {@link NvSvgPicture}
 * decoder, shared by Android Views ({@link NvSvgAndroidComponent}) and Jetpack Compose
 * ({@code NvSvgPainter}): it replays a picture onto a host {@link PathCanvas} and mirrors
 * {@code nativeview_svg::view_box_transform} and {@code VectorShape::effective_colors} exactly.
 *
 * <p>Reads are absolute and honour any {@link ByteBuffer#order}; a draw allocates only its small
 * replay state.
 */
public final class SvgPicture {
    private SvgPicture() {}

    /** Resource kind of vector pictures ({@code nv.res.svg_picture}). */
    public static final Key64 KIND = NvSvgPicture.KIND;

    /** {@code PaintPath.flags} bits single-sourced from {@link NvSvgPicture}. */
    public static final int PAINT_FILL = NvSvgPicture.PAINT_FILL;
    public static final int PAINT_STROKE = NvSvgPicture.PAINT_STROKE;
    public static final int PAINT_EVEN_ODD = NvSvgPicture.PAINT_EVEN_ODD;
    public static final int PAINT_FILL_CURRENT_COLOR = NvSvgPicture.PAINT_FILL_CURRENT_COLOR;
    public static final int PAINT_STROKE_CURRENT_COLOR = NvSvgPicture.PAINT_STROKE_CURRENT_COLOR;
    public static final int PAINT_STROKE_CAP_BUTT = NvSvgPicture.PAINT_STROKE_CAP_BUTT;
    public static final int PAINT_STROKE_CAP_SQUARE = NvSvgPicture.PAINT_STROKE_CAP_SQUARE;
    public static final int PAINT_STROKE_JOIN_MITER = NvSvgPicture.PAINT_STROKE_JOIN_MITER;
    public static final int PAINT_STROKE_JOIN_BEVEL = NvSvgPicture.PAINT_STROKE_JOIN_BEVEL;
    public static final int PAINT_FILL_GRADIENT = NvSvgPicture.PAINT_FILL_GRADIENT;
    public static final int PAINT_STROKE_GRADIENT = NvSvgPicture.PAINT_STROKE_GRADIENT;
    public static final int PAINT_CURRENT_COLOR_MASK = PAINT_FILL_CURRENT_COLOR | PAINT_STROKE_CURRENT_COLOR;

    public static final int STROKE_CAP_ROUND = 0;
    public static final int STROKE_CAP_BUTT = 1;
    public static final int STROKE_CAP_SQUARE = 2;

    public static final int STROKE_JOIN_ROUND = 0;
    public static final int STROKE_JOIN_MITER = 1;
    public static final int STROKE_JOIN_BEVEL = 2;

    public static int decodeStrokeCap(int flags) {
        if ((flags & PAINT_STROKE_CAP_BUTT) != 0) return STROKE_CAP_BUTT;
        if ((flags & PAINT_STROKE_CAP_SQUARE) != 0) return STROKE_CAP_SQUARE;
        return STROKE_CAP_ROUND;
    }

    public static int decodeStrokeJoin(int flags) {
        if ((flags & PAINT_STROKE_JOIN_MITER) != 0) return STROKE_JOIN_MITER;
        if ((flags & PAINT_STROKE_JOIN_BEVEL) != 0) return STROKE_JOIN_BEVEL;
        return STROKE_JOIN_ROUND;
    }

    /**
     * {@code nativeview_svg::Paint::resolve} delegated to generated {@link NvSvgPicture#resolveTintedColor}.
     */
    public static int resolvePaint(int untintedRgba, boolean currentColor, boolean hasTint, int tintRgba) {
        return NvSvgPicture.resolveTintedColor(untintedRgba, currentColor, hasTint, tintRgba);
    }

    /**
     * A host's native vector path API. Coordinates are in {@code viewBox} space after one
     * {@link #transform} (uniform scale, then translate: strokes scale with the picture, as in SVG).
     * Every segment arrives inside an open figure: a segment without one (path start, after
     * {@link #close}) is preceded by {@link #moveTo} at the current point.
     */
    public interface PathCanvas {
        void transform(float scale, float translateX, float translateY);

        /**
         * Transform with optional horizontal reflection about the target box (`mirror == true` sets
         * `scaleX = -scale, translateX = width - ox`). Default delegates to the unmirrored form.
         */
        default void transform(float scaleX, float scaleY, float translateX, float translateY) {
            transform(scaleY, translateX, translateY);
        }

        void moveTo(float x, float y);

        void lineTo(float x, float y);

        void quadTo(float cx, float cy, float x, float y);

        void cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y);

        void close();

        /**
         * Fills (when {@code fill}, with {@code evenOdd} or non-zero winding) then strokes (when
         * {@code stroke}, with {@code strokeCap}/{@code strokeJoin}) the accumulated path, then
         * starts a new one. Colors are ARGB ({@code 0xAARRGGBB}); called only for non-empty paths
         * with a visible paint.
         */
        void paint(boolean fill, int fillArgb, boolean evenOdd, boolean stroke, int strokeArgb, float strokeWidth,
                   int strokeCap, int strokeJoin);

        /** Drops an accumulated path that paints nothing. */
        void reset();
    }

    /**
     * {@code nativeview_svg::view_box_transform}: {@code {scale, translateX, translateY}} mapping the
     * {@code viewBox} into {@code (0, 0, width, height)} (uniform {@code xMidYMid meet}), written
     * into {@code out}; {@code false} when nothing can be drawn. The {@code viewBox} comes from a
     * validated header: finite, with a positive extent.
     */
    public static boolean viewBoxTransform(float vx, float vy, float vw, float vh, float width, float height, float[] out) {
        if (!Float.isFinite(width) || !Float.isFinite(height) || width <= 0f || height <= 0f) return false;
        if (vw <= 1e-6f || vh <= 1e-6f) return false;
        final float scale = Math.min(width / vw, height / vh);
        if (!Float.isFinite(scale) || scale <= 0f) return false;
        out[0] = scale;
        out[1] = (width - vw * scale) * 0.5f - vx * scale;
        out[2] = (height - vh * scale) * 0.5f - vy * scale;
        return true;
    }

    /** {@code r | g << 8 | b << 16 | a << 24} to {@code 0xAARRGGBB}. */
    public static int argb(int rgba) {
        return (rgba & 0xFF00FF00) | ((rgba & 0xFF) << 16) | ((rgba >>> 16) & 0xFF);
    }

    /**
     * Validates {@code buf[offset .. offset + length)} and replays it onto {@code canvas} for a
     * {@code width x height} target; {@code tintRgba} (when {@code hasTint}) is the CSS {@code color}
     * of its {@code currentColor} paints ({@link #resolvePaint}).
     * Returns {@code false}, without a single canvas call, for malformed or undrawable pictures.
     */
    public static boolean draw(ByteBuffer buf, int offset, int length, float width, float height,
                               boolean hasTint, int tintRgba, PathCanvas canvas) {
        return draw(buf, offset, length, width, height, hasTint, tintRgba, false, canvas);
    }

    /**
     * Validates {@code buf[offset .. offset + length)} and replays it onto {@code canvas} for a
     * {@code width x height} target; {@code tintRgba} (when {@code hasTint}) is the CSS {@code color}
     * of its {@code currentColor} paints ({@link #resolvePaint}); {@code mirrorHorizontal} flips
     * horizontally about the target box (RTL {@code mirror_directional}).
     * Returns {@code false}, without a single canvas call, for malformed or undrawable pictures.
     */
    public static boolean draw(ByteBuffer buf, int offset, int length, float width, float height,
                               boolean hasTint, int tintRgba, boolean mirrorHorizontal, PathCanvas canvas) {
        if (NvSvgPicture.validate(buf, offset, length) != null) return false;
        final Replay replay = new Replay(canvas, width, height, hasTint, tintRgba, mirrorHorizontal);
        NvSvgPicture.streamValidated(buf, offset, replay);
        return replay.drawable;
    }

    /** {@link #draw(ByteBuffer, int, int, float, float, boolean, int, PathCanvas)} over a whole array. */
    public static boolean draw(byte[] bytes, float width, float height, boolean hasTint, int tintRgba, PathCanvas canvas) {
        return draw(bytes, width, height, hasTint, tintRgba, false, canvas);
    }

    /** {@link #draw(ByteBuffer, int, int, float, float, boolean, int, boolean, PathCanvas)} over a whole array. */
    public static boolean draw(byte[] bytes, float width, float height, boolean hasTint, int tintRgba,
                               boolean mirrorHorizontal, PathCanvas canvas) {
        return bytes != null && draw(ByteBuffer.wrap(bytes), 0, bytes.length, width, height,
                hasTint, tintRgba, mirrorHorizontal, canvas);
    }

    private static final class Replay implements NvSvgPicture.Sink {
        private final PathCanvas canvas;
        private final float width;
        private final float height;
        private final boolean hasTint;
        private final int tint;
        private final boolean mirrorHorizontal;
        private final float[] transform = new float[3];
        boolean drawable;
        private boolean hasPath;
        private boolean open;
        private float startX, startY, curX, curY;

        Replay(PathCanvas canvas, float width, float height, boolean hasTint, int tint, boolean mirrorHorizontal) {
            this.canvas = canvas;
            this.width = width;
            this.height = height;
            this.hasTint = hasTint;
            this.tint = tint;
            this.mirrorHorizontal = mirrorHorizontal;
        }

        @Override
        public void onHeader(int contentHashLo, int contentHashHi, float viewBoxX, float viewBoxY,
                             float viewBoxWidth, float viewBoxHeight) {
            drawable = viewBoxTransform(viewBoxX, viewBoxY, viewBoxWidth, viewBoxHeight, width, height, transform);
            if (drawable) {
                final float scale = transform[0];
                final float tx = mirrorHorizontal ? (width - transform[1]) : transform[1];
                canvas.transform(mirrorHorizontal ? -scale : scale, scale, tx, transform[2]);
            }
        }

        private boolean segment() {
            if (!drawable) return false;
            hasPath = true;
            if (!open) {
                open = true;
                startX = curX;
                startY = curY;
                canvas.moveTo(curX, curY);
            }
            return true;
        }

        @Override
        public void onMoveTo(float x, float y) {
            if (!drawable) return;
            hasPath = open = true;
            startX = curX = x;
            startY = curY = y;
            canvas.moveTo(x, y);
        }

        @Override
        public void onLineTo(float x, float y) {
            if (!segment()) return;
            canvas.lineTo(x, y);
            curX = x;
            curY = y;
        }

        @Override
        public void onQuadTo(float cx, float cy, float x, float y) {
            if (!segment()) return;
            canvas.quadTo(cx, cy, x, y);
            curX = x;
            curY = y;
        }

        @Override
        public void onCubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) {
            if (!segment()) return;
            canvas.cubicTo(c1x, c1y, c2x, c2y, x, y);
            curX = x;
            curY = y;
        }

        @Override
        public void onClose() {
            if (!drawable || !open) return;
            canvas.close();
            open = false;
            curX = startX;
            curY = startY;
        }

        @Override
        public void onPaintPath(int flags, int fill, int stroke, float strokeWidth) {
            if (!drawable || !hasPath) return;
            hasPath = open = false;
            curX = curY = 0f;
            final boolean fills = (flags & PAINT_FILL) != 0;
            final boolean strokes = (flags & PAINT_STROKE) != 0 && strokeWidth > 0f;
            if (!fills && !strokes) {
                canvas.reset();
                return;
            }
            canvas.paint(fills, argb(resolvePaint(fill, (flags & PAINT_FILL_CURRENT_COLOR) != 0, hasTint, tint)),
                    (flags & PAINT_EVEN_ODD) != 0, strokes,
                    argb(resolvePaint(stroke, (flags & PAINT_STROKE_CURRENT_COLOR) != 0, hasTint, tint)), strokeWidth,
                    decodeStrokeCap(flags), decodeStrokeJoin(flags));
        }

        @Override
        public void onBeginLinearGradient(int slot, int spread, float x1, float y1, float x2, float y2,
                                          float a, float b, float c, float d, float e, float f) {}

        @Override
        public void onBeginRadialGradient(int slot, int spread, float cx, float cy, float r,
                                          float fx, float fy, float fr,
                                          float a, float b, float c, float d, float e, float f) {}

        @Override
        public void onGradientStop(float offset, int color) {}

        @Override
        public void onStrokeDashPair(float on, float off) {}

        @Override
        public void onStrokeDashOffset(float offset) {}

        @Override
        public void onPushClip(int evenOdd) {
            if (!drawable || !hasPath) return;
            hasPath = open = false;
            curX = curY = 0f;
            canvas.reset();
        }

        @Override
        public void onPopClip() {}

        @Override
        public void onPushLayer(float opacity, float blurSigma, float shadowDx, float shadowDy,
                                float shadowSigma, int shadowColor) {}

        @Override
        public void onPopLayer() {}
    }
}
