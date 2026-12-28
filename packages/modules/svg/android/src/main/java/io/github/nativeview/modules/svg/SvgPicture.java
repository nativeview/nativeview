package io.github.nativeview.modules.svg;

import io.github.nativeview.host.Key64;
import io.github.nativeview.modules.svg.generated.NvSvgPicture;
import java.nio.ByteBuffer;
import java.util.Arrays;

/**
 * {@code nv.res.svg_picture} ({@code nv.svg}) driver over the generated {@link NvSvgPicture}
 * decoder, shared by Android Views ({@link NvSvgAndroidComponent}) and Jetpack Compose
 * ({@code NvSvgPainter}): it replays paths, gradients, stroke dashes, clips, and filter layers
 * onto a host {@link PathCanvas} and mirrors {@code nativeview_svg::view_box_transform} and
 * {@code VectorShape::effective_colors} exactly.
 *
 * <p>Reads are absolute and honour any {@link ByteBuffer#order}; a draw allocates only its small
 * replay state.
 */
public final class SvgPicture {
    private SvgPicture() {}

    /** Resource kind of vector pictures ({@code nv.res.svg_picture}). */
    public static final Key64 KIND = NvSvgPicture.KIND;

    /** Fixed upper bounds matching {@code packages/modules/svg/src/desc.rs}. */
    public static final int MAX_GRADIENT_STOPS = 64;
    public static final int MAX_DASH_INTERVALS = 32;
    public static final int MAX_SCOPE_DEPTH = 32;

    /** Gradient slot discriminants matching {@code GRADIENT_SLOT_FILL} / {@code GRADIENT_SLOT_STROKE}. */
    public static final int GRADIENT_SLOT_FILL = 0;
    public static final int GRADIENT_SLOT_STROKE = 1;

    /** Gradient spread modes matching {@code SPREAD_PAD} / {@code SPREAD_REFLECT} / {@code SPREAD_REPEAT}. */
    public static final int SPREAD_PAD = 0;
    public static final int SPREAD_REFLECT = 1;
    public static final int SPREAD_REPEAT = 2;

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

    public static int decodeSpreadMethod(int value) {
        if (value == SPREAD_REFLECT) return SPREAD_REFLECT;
        if (value == SPREAD_REPEAT) return SPREAD_REPEAT;
        return SPREAD_PAD;
    }

    /** Linear or radial gradient paint server decoded from the picture stream. */
    public static final class Gradient {
        public enum Kind {
            LINEAR,
            RADIAL
        }

        public final Kind kind;
        public final int spread;
        public final float x1, y1, x2, y2;
        public final float cx, cy, r, fx, fy, fr;
        /** 6-float SVG affine matrix {@code [a, b, c, d, e, f]} ({@code x' = a*x + c*y + e, y' = b*x + d*y + f}). */
        public final float[] transform;
        /** Stop positions clamped to {@code [0, 1]} (length {@code stopCount}). */
        public final float[] offsets;
        /** Stop colors as Android ARGB ({@code 0xAARRGGBB}, length {@code stopCount}). */
        public final int[] argbColors;
        public final int stopCount;

        public Gradient(
                Kind kind, int spread,
                float x1, float y1, float x2, float y2,
                float cx, float cy, float r, float fx, float fy, float fr,
                float[] transform, float[] offsets, int[] argbColors, int stopCount) {
            this.kind = kind;
            this.spread = spread;
            this.x1 = x1; this.y1 = y1; this.x2 = x2; this.y2 = y2;
            this.cx = cx; this.cy = cy; this.r = r; this.fx = fx; this.fy = fy; this.fr = fr;
            this.transform = transform;
            this.offsets = offsets;
            this.argbColors = argbColors;
            this.stopCount = stopCount;
        }

        public boolean isValid() { return stopCount >= 2; }

        public boolean isIdentityTransform() {
            return transform[0] == 1f && transform[1] == 0f && transform[2] == 0f
                    && transform[3] == 1f && transform[4] == 0f && transform[5] == 0f;
        }
    }

    /** Stroke dash pattern decoded from {@code StrokeDashPair} / {@code StrokeDashOffset}. */
    public static final class StrokeDash {
        public final float[] intervals;
        public final int count;
        public final float offset;

        public StrokeDash(float[] intervals, int count, float offset) {
            this.intervals = intervals;
            this.count = count;
            this.offset = offset;
        }

        public boolean isActive() { return count >= 2; }
    }

    /** Isolated compositing and filter layer parameters decoded from {@code PushLayer}. */
    public static final class LayerSpec {
        public final float opacity, blurSigma, shadowDx, shadowDy, shadowSigma, morphRx, morphRy, shadowSpread;
        /** Drop-shadow color as Android ARGB ({@code 0xAARRGGBB}) and morphology op ({@code 0=erode, 1=dilate}). */
        public final int shadowArgb, morphOp;

        public LayerSpec(float opacity, float blurSigma, float shadowDx, float shadowDy,
                         float shadowSigma, int shadowArgb) {
            this(opacity, blurSigma, shadowDx, shadowDy, shadowSigma, shadowArgb, 0, 0f, 0f, 0f);
        }

        public LayerSpec(float opacity, float blurSigma, float shadowDx, float shadowDy,
                         float shadowSigma, int shadowArgb, int morphOp, float morphRx, float morphRy, float shadowSpread) {
            this.opacity = Math.max(0f, Math.min(1f, Float.isFinite(opacity) ? opacity : 1f));
            this.blurSigma = (Float.isFinite(blurSigma) && blurSigma > 0f) ? blurSigma : 0f;
            this.shadowDx = Float.isFinite(shadowDx) ? shadowDx : 0f;
            this.shadowDy = Float.isFinite(shadowDy) ? shadowDy : 0f;
            this.shadowSigma = (Float.isFinite(shadowSigma) && shadowSigma > 0f) ? shadowSigma : 0f;
            this.shadowArgb = shadowArgb;
            this.morphOp = morphOp == 1 ? 1 : 0;
            this.morphRx = (Float.isFinite(morphRx) && morphRx > 0f) ? morphRx : 0f;
            this.morphRy = (Float.isFinite(morphRy) && morphRy > 0f) ? morphRy : 0f;
            this.shadowSpread = Float.isFinite(shadowSpread) ? shadowSpread : 0f;
        }

        public boolean hasOpacity() { return opacity < 1f; }
        public boolean hasBlur() { return blurSigma > 0f; }
        public boolean hasShadow() { return (shadowArgb >>> 24) != 0; }
        public boolean hasMorphology() { return morphRx > 0f || morphRy > 0f; }
        public boolean isActive() { return hasOpacity() || hasBlur() || hasShadow() || hasMorphology(); }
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
         * Transform with optional horizontal reflection about the target box ({@code mirror == true}
         * sets {@code scaleX = -scale, translateX = width - ox}). Default delegates to unmirrored.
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
         * Fills (when {@code fill}, using {@code fillGradient} if non-null or solid {@code fillArgb},
         * with {@code evenOdd} or non-zero winding) then strokes (when {@code stroke}, using
         * {@code strokeGradient} if non-null or solid {@code strokeArgb}, with {@code strokeWidth},
         * {@code strokeCap}/{@code strokeJoin}, and optional {@code strokeDash}) the accumulated path,
         * then starts a new one. Solid colors are ARGB ({@code 0xAARRGGBB}); called only for
         * non-empty paths with at least one visible paint.
         */
        void paint(
                boolean fill,
                int fillArgb,
                Gradient fillGradient,
                boolean evenOdd,
                boolean stroke,
                int strokeArgb,
                Gradient strokeGradient,
                float strokeWidth,
                int strokeCap,
                int strokeJoin,
                StrokeDash strokeDash);

        /** Drops an accumulated path that paints nothing. */
        void reset();

        /** Intersects the current clip with the accumulated path ({@code evenOdd} or non-zero) and resets it. */
        void pushClip(boolean evenOdd);

        /** Restores the clip saved by the matching {@link #pushClip(boolean)}. */
        void popClip();

        /** Pushes an isolated compositing/filter layer for subsequent drawing until {@link #popLayer()}. */
        void pushLayer(LayerSpec spec);

        /** Composites and pops the matching {@link #pushLayer(LayerSpec)}. */
        void popLayer();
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
        try {
            NvSvgPicture.streamValidated(buf, offset, replay);
        } finally {
            replay.finish();
        }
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

    private static final class GradientSlot {
        boolean present;
        Gradient.Kind kind = Gradient.Kind.LINEAR;
        int spread = SPREAD_PAD;
        float x1, y1, x2, y2;
        float cx, cy, r, fx, fy, fr;
        float a = 1f, b = 0f, c = 0f, d = 1f, e = 0f, f = 0f;
        final float[] offsets = new float[MAX_GRADIENT_STOPS];
        final int[] argbColors = new int[MAX_GRADIENT_STOPS];
        int stopCount;

        void reset() {
            present = false;
            stopCount = 0;
        }

        void beginLinear(int spread, float x1, float y1, float x2, float y2,
                         float a, float b, float c, float d, float e, float f) {
            this.present = true;
            this.kind = Gradient.Kind.LINEAR;
            this.spread = decodeSpreadMethod(spread);
            this.x1 = x1; this.y1 = y1; this.x2 = x2; this.y2 = y2;
            this.cx = this.cy = this.r = this.fx = this.fy = this.fr = 0f;
            this.a = a; this.b = b; this.c = c; this.d = d; this.e = e; this.f = f;
            this.stopCount = 0;
        }

        void beginRadial(int spread, float cx, float cy, float r, float fx, float fy, float fr,
                         float a, float b, float c, float d, float e, float f) {
            this.present = true;
            this.kind = Gradient.Kind.RADIAL;
            this.spread = decodeSpreadMethod(spread);
            this.x1 = this.y1 = this.x2 = this.y2 = 0f;
            this.cx = cx; this.cy = cy; this.r = r; this.fx = fx; this.fy = fy; this.fr = fr;
            this.a = a; this.b = b; this.c = c; this.d = d; this.e = e; this.f = f;
            this.stopCount = 0;
        }

        void addStop(float offset, int rgba) {
            if (!present || stopCount >= MAX_GRADIENT_STOPS) return;
            float clamped = Math.max(0f, Math.min(1f, Float.isFinite(offset) ? offset : 0f));
            if (stopCount > 0 && clamped < offsets[stopCount - 1]) clamped = offsets[stopCount - 1];
            offsets[stopCount] = clamped;
            argbColors[stopCount] = argb(rgba);
            stopCount++;
        }

        Gradient buildIfValid() {
            if (!present || stopCount < 2) return null;
            return new Gradient(
                    kind,
                    spread,
                    x1, y1, x2, y2,
                    cx, cy, r, fx, fy, fr,
                    new float[] {a, b, c, d, e, f},
                    Arrays.copyOf(offsets, stopCount),
                    Arrays.copyOf(argbColors, stopCount),
                    stopCount);
        }
    }

    private static final class Replay implements NvSvgPicture.Sink {
        private static final byte SCOPE_CLIP = 1;
        private static final byte SCOPE_LAYER = 2;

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

        private final GradientSlot fillSlot = new GradientSlot();
        private final GradientSlot strokeSlot = new GradientSlot();
        private int activeGradientSlot = -1;
        private final float[] dashIntervals = new float[MAX_DASH_INTERVALS];
        private int dashCount, pendingMorphOp, scopeDepth, scopeOverflow;
        private float dashOffset, pendingMorphRx, pendingMorphRy, pendingShadowSpread;
        private final byte[] scopeStack = new byte[MAX_SCOPE_DEPTH];

        Replay(PathCanvas canvas, float width, float height, boolean hasTint, int tint, boolean mirrorHorizontal) {
            this.canvas = canvas;
            this.width = width;
            this.height = height;
            this.hasTint = hasTint;
            this.tint = tint;
            this.mirrorHorizontal = mirrorHorizontal;
        }

        private void resetPendingPaint() {
            fillSlot.reset();
            strokeSlot.reset();
            activeGradientSlot = -1;
            dashCount = pendingMorphOp = 0;
            dashOffset = pendingMorphRx = pendingMorphRy = pendingShadowSpread = 0f;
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
            activeGradientSlot = -1;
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
            activeGradientSlot = -1;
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
            if (!drawable) return;
            activeGradientSlot = -1;
            if (!open) return;
            canvas.close();
            open = false;
            curX = startX;
            curY = startY;
        }

        @Override
        public void onPaintPath(int flags, int fill, int stroke, float strokeWidth) {
            if (!drawable || !hasPath) {
                resetPendingPaint();
                return;
            }
            hasPath = open = false;
            curX = curY = 0f;

            final boolean fillGradFlag = (flags & PAINT_FILL_GRADIENT) != 0;
            final boolean strokeGradFlag = (flags & PAINT_STROKE_GRADIENT) != 0;
            final Gradient fillGrad = fillGradFlag ? fillSlot.buildIfValid() : null;
            final Gradient strokeGrad = (strokeGradFlag && strokeWidth > 0f) ? strokeSlot.buildIfValid() : null;
            final boolean hasSolidFill = !fillGradFlag && (flags & PAINT_FILL) != 0;
            final boolean hasSolidStroke = !strokeGradFlag && (flags & PAINT_STROKE) != 0 && strokeWidth > 0f;
            final boolean fills = hasSolidFill || fillGrad != null;
            final boolean strokes = hasSolidStroke || strokeGrad != null;
            final StrokeDash dash = (strokes && dashCount >= 2)
                    ? new StrokeDash(Arrays.copyOf(dashIntervals, dashCount), dashCount, dashOffset)
                    : null;
            resetPendingPaint();

            if (!fills && !strokes) {
                canvas.reset();
                return;
            }
            final int fillArgb = hasSolidFill
                    ? argb(resolvePaint(fill, (flags & PAINT_FILL_CURRENT_COLOR) != 0, hasTint, tint))
                    : 0;
            final int strokeArgb = hasSolidStroke
                    ? argb(resolvePaint(stroke, (flags & PAINT_STROKE_CURRENT_COLOR) != 0, hasTint, tint))
                    : 0;
            canvas.paint(
                    fills,
                    fillArgb,
                    fillGrad,
                    (flags & PAINT_EVEN_ODD) != 0,
                    strokes,
                    strokeArgb,
                    strokeGrad,
                    strokeWidth,
                    decodeStrokeCap(flags),
                    decodeStrokeJoin(flags),
                    dash);
        }

        @Override
        public void onBeginLinearGradient(int slot, int spread, float x1, float y1, float x2, float y2,
                                          float a, float b, float c, float d, float e, float f) {
            if (!drawable) return;
            if (slot == GRADIENT_SLOT_FILL) {
                fillSlot.beginLinear(spread, x1, y1, x2, y2, a, b, c, d, e, f);
                activeGradientSlot = GRADIENT_SLOT_FILL;
            } else if (slot == GRADIENT_SLOT_STROKE) {
                strokeSlot.beginLinear(spread, x1, y1, x2, y2, a, b, c, d, e, f);
                activeGradientSlot = GRADIENT_SLOT_STROKE;
            } else {
                activeGradientSlot = -1;
            }
        }

        @Override
        public void onBeginRadialGradient(int slot, int spread, float cx, float cy, float r,
                                          float fx, float fy, float fr,
                                          float a, float b, float c, float d, float e, float f) {
            if (!drawable) return;
            if (slot == GRADIENT_SLOT_FILL) {
                fillSlot.beginRadial(spread, cx, cy, r, fx, fy, fr, a, b, c, d, e, f);
                activeGradientSlot = GRADIENT_SLOT_FILL;
            } else if (slot == GRADIENT_SLOT_STROKE) {
                strokeSlot.beginRadial(spread, cx, cy, r, fx, fy, fr, a, b, c, d, e, f);
                activeGradientSlot = GRADIENT_SLOT_STROKE;
            } else {
                activeGradientSlot = -1;
            }
        }

        @Override
        public void onGradientStop(float offset, int color) {
            if (!drawable) return;
            if (activeGradientSlot == GRADIENT_SLOT_FILL) {
                fillSlot.addStop(offset, color);
            } else if (activeGradientSlot == GRADIENT_SLOT_STROKE) {
                strokeSlot.addStop(offset, color);
            }
        }

        @Override
        public void onStrokeDashPair(float on, float off) {
            if (!drawable) return;
            activeGradientSlot = -1;
            if (dashCount + 2 <= MAX_DASH_INTERVALS) {
                dashIntervals[dashCount++] = on;
                dashIntervals[dashCount++] = off;
            }
        }

        @Override
        public void onStrokeDashOffset(float offset) {
            if (!drawable) return;
            activeGradientSlot = -1;
            dashOffset = offset;
        }

        @Override
        public void onPushClip(int evenOdd) {
            resetPendingPaint();
            if (!drawable || !hasPath) return;
            hasPath = open = false;
            curX = curY = 0f;
            if (scopeOverflow == 0 && scopeDepth < MAX_SCOPE_DEPTH) {
                scopeStack[scopeDepth++] = SCOPE_CLIP;
                canvas.pushClip(evenOdd != 0);
            } else { scopeOverflow++; canvas.reset(); }
        }

        @Override
        public void onPopClip() {
            resetPendingPaint();
            if (!drawable) return;
            if (scopeOverflow > 0) { scopeOverflow--; return; }
            if (scopeDepth > 0 && scopeStack[scopeDepth - 1] == SCOPE_CLIP) { scopeDepth--; canvas.popClip(); }
        }

        @Override
        public void onSetLayerMorphology(int morphOp, float rx, float ry, float shadowSpread) {
            if (!drawable) return;
            activeGradientSlot = -1;
            pendingMorphOp = morphOp; pendingMorphRx = rx; pendingMorphRy = ry; pendingShadowSpread = shadowSpread;
        }

        @Override
        public void onPushLayer(float opacity, float blurSigma, float shadowDx, float shadowDy,
                                float shadowSigma, int shadowColor) {
            final int mop = pendingMorphOp;
            final float mrx = pendingMorphRx, mry = pendingMorphRy, msp = pendingShadowSpread;
            resetPendingPaint();
            if (!drawable) return;
            if (scopeOverflow == 0 && scopeDepth < MAX_SCOPE_DEPTH) {
                scopeStack[scopeDepth++] = SCOPE_LAYER;
                canvas.pushLayer(new LayerSpec(opacity, blurSigma, shadowDx, shadowDy, shadowSigma, argb(shadowColor), mop, mrx, mry, msp));
            } else { scopeOverflow++; }
        }

        @Override
        public void onPopLayer() {
            resetPendingPaint();
            if (!drawable) return;
            if (scopeOverflow > 0) { scopeOverflow--; return; }
            if (scopeDepth > 0 && scopeStack[scopeDepth - 1] == SCOPE_LAYER) { scopeDepth--; canvas.popLayer(); }
        }

        void finish() {
            while (scopeDepth > 0) {
                final byte kind = scopeStack[--scopeDepth];
                if (kind == SCOPE_CLIP) canvas.popClip();
                else if (kind == SCOPE_LAYER) canvas.popLayer();
            }
        }
    }
}
