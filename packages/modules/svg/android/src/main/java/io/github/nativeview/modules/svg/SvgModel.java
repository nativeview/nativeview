package io.github.nativeview.modules.svg;

import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.Xxh64;
import io.github.nativeview.modules.svg.generated.NvSvgPicture;
import io.github.nativeview.modules.svg.generated.NvSvgTables;
import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Objects;

/**
 * Pure-JVM decoded model for an {@code nv.svg} row and its validated {@code nv.res.svg_picture}
 * flat binary operation stream, targeting lightweight widget rendering ({@link SvgRemoteViews}).
 *
 * <p>Decodes path geometry, solid/{@code currentColor} paints, and gradient presence with a
 * first-stop fallback color ({@link Paint#isGradient()}). Full gradient, dash, clip, and filter
 * rendering uses {@link SvgPicture} + {@link NvSvgAndroidComponent} / {@code NvSvgPainter}.
 *
 * <p>Enforces exact parity with {@code nativeview_svg::SvgPicture::validate} and {@code NvSvgModel}:
 * rejects unknown opcodes, unknown or non-canonical paint flags, dangling unpainted path commands,
 * shape/command caps, forged XXH64 {@code content_hash} digests, and op-stream payloads exceeding
 * the caller's byte cap (default {@link #MAX_SVG_OP_BYTES} = 2048 bytes for widget budgets).
 */
public final class SvgModel {
    /** Default widget-safe cap on the {@code nv.res.svg_picture} op-stream byte length. */
    public static final int MAX_SVG_OP_BYTES = 2048;

    /** Maximum shapes accepted in a single vector picture ({@code nativeview_svg::MAX_SVG_SHAPES}). */
    public static final int MAX_SHAPES = 4096;

    /** Maximum path commands per shape ({@code nativeview_svg::MAX_SVG_CMDS}). */
    public static final int MAX_COMMANDS_PER_SHAPE = 65536;

    /** Mask of all valid {@code PaintPath.flags} bits single-sourced from {@link NvSvgPicture}. */
    public static final int ALL_PAINT_FLAGS = NvSvgPicture.ALL_PAINT_FLAGS;

    /** Lookup callback returning the raw {@code nv.res.svg_picture} bytes for a resource id. */
    @FunctionalInterface
    public interface ResourceLookup {
        byte[] fetch(int resourceId);
    }

    /**
     * Zero-copy lookup callback borrowing a {@link ByteBuffer} view ({@code position()..limit()})
     * of the {@code nv.res.svg_picture} bytes for a resource id. Reads are absolute and never
     * mutate buffer position or byte order.
     */
    @FunctionalInterface
    public interface BufferResourceLookup {
        ByteBuffer fetch(int resourceId);
    }

    /** Polygon fill rule matching {@code nativeview_svg::FillRule}. */
    public enum FillRule {
        NON_ZERO,
        EVEN_ODD
    }

    /** Paint specification for a shape's fill or stroke ({@code nativeview_svg::Paint}). */
    public static final class Paint {
        private final boolean currentColor;
        private final boolean gradient;
        private final int untintedRgba;

        private Paint(boolean currentColor, boolean gradient, int untintedRgba) {
            this.currentColor = currentColor;
            this.gradient = gradient;
            this.untintedRgba = untintedRgba;
        }

        public static Paint fixed(int packedRgba) {
            return new Paint(false, false, packedRgba);
        }

        public static Paint currentColor(int alpha) {
            return new Paint(true, false, (alpha & 0xFF) << 24);
        }

        /** Gradient paint represented by its first stop color so widget renderers never see transparent black. */
        public static Paint gradient(int fallbackPackedRgba) {
            return new Paint(false, true, fallbackPackedRgba);
        }

        public boolean isCurrentColor() {
            return currentColor;
        }

        public boolean isGradient() {
            return gradient;
        }

        /** Raw packed RGBA word (for {@code currentColor}, RGB is 0 and alpha is in bits 24..31). */
        public int untintedRgba() {
            return untintedRgba;
        }

        public int alpha() {
            return Rgba.a(untintedRgba);
        }

        /** Resolves this paint to packed RGBA under an optional node tint. */
        public int resolveRgba(boolean hasTint, int tintRgba) {
            return SvgPicture.resolvePaint(untintedRgba, currentColor, hasTint, tintRgba);
        }

        /** Resolves this paint to Android {@code 0xAARRGGBB} under an optional node tint. */
        public int resolveArgb(boolean hasTint, int tintRgba) {
            return Rgba.toArgb(resolveRgba(hasTint, tintRgba));
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Paint)) return false;
            final Paint other = (Paint) o;
            return currentColor == other.currentColor && gradient == other.gradient && untintedRgba == other.untintedRgba;
        }

        @Override
        public int hashCode() {
            return Objects.hash(currentColor, gradient, untintedRgba);
        }
    }

    /** Path segment command kind in {@code viewBox} space. */
    public enum CommandKind {
        MOVE_TO,
        LINE_TO,
        QUAD_TO,
        CUBIC_TO,
        CLOSE
    }

    /** Immutable vector path command. */
    public static final class PathCommand {
        public final CommandKind kind;
        public final float x1;
        public final float y1;
        public final float x2;
        public final float y2;
        public final float x;
        public final float y;

        private PathCommand(CommandKind kind, float x1, float y1, float x2, float y2, float x, float y) {
            this.kind = kind;
            this.x1 = x1;
            this.y1 = y1;
            this.x2 = x2;
            this.y2 = y2;
            this.x = x;
            this.y = y;
        }

        public static PathCommand moveTo(float x, float y) {
            return new PathCommand(CommandKind.MOVE_TO, 0f, 0f, 0f, 0f, x, y);
        }

        public static PathCommand lineTo(float x, float y) {
            return new PathCommand(CommandKind.LINE_TO, 0f, 0f, 0f, 0f, x, y);
        }

        public static PathCommand quadTo(float cx, float cy, float x, float y) {
            return new PathCommand(CommandKind.QUAD_TO, cx, cy, 0f, 0f, x, y);
        }

        public static PathCommand cubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) {
            return new PathCommand(CommandKind.CUBIC_TO, c1x, c1y, c2x, c2y, x, y);
        }

        public static PathCommand close() {
            return CLOSE_SINGLETON;
        }

        private static final PathCommand CLOSE_SINGLETON =
                new PathCommand(CommandKind.CLOSE, 0f, 0f, 0f, 0f, 0f, 0f);

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof PathCommand)) return false;
            final PathCommand other = (PathCommand) o;
            return kind == other.kind
                    && Float.compare(x1, other.x1) == 0
                    && Float.compare(y1, other.y1) == 0
                    && Float.compare(x2, other.x2) == 0
                    && Float.compare(y2, other.y2) == 0
                    && Float.compare(x, other.x) == 0
                    && Float.compare(y, other.y) == 0;
        }

        @Override
        public int hashCode() {
            return Objects.hash(kind, x1, y1, x2, y2, x, y);
        }
    }

    /** Validated {@code viewBox} rectangle ({@code width > 0}, {@code height > 0}). */
    public static final class ViewBox {
        public final float x;
        public final float y;
        public final float width;
        public final float height;

        public ViewBox(float x, float y, float width, float height) {
            if (!Float.isFinite(x)
                    || !Float.isFinite(y)
                    || !Float.isFinite(width)
                    || !Float.isFinite(height)
                    || width <= 0f
                    || height <= 0f) {
                throw new IllegalArgumentException("invalid viewBox");
            }
            this.x = x;
            this.y = y;
            this.width = width;
            this.height = height;
        }

        /** Writes {@code {scale, translateX, translateY}} into {@code out}; {@code false} if undrawable. */
        public boolean aspectFitTransform(float dstWidth, float dstHeight, float[] out) {
            if (out == null || out.length < 3 || !Float.isFinite(x) || !Float.isFinite(y)) {
                return false;
            }
            if (!SvgPicture.viewBoxTransform(x, y, width, height, dstWidth, dstHeight, out)) {
                return false;
            }
            return Float.isFinite(out[0]) && Float.isFinite(out[1]) && Float.isFinite(out[2]);
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof ViewBox)) return false;
            final ViewBox other = (ViewBox) o;
            return Float.compare(x, other.x) == 0
                    && Float.compare(y, other.y) == 0
                    && Float.compare(width, other.width) == 0
                    && Float.compare(height, other.height) == 0;
        }

        @Override
        public int hashCode() {
            return Objects.hash(x, y, width, height);
        }
    }

    /** One decoded vector shape ({@code nativeview_svg::VectorShape}). */
    public static final class Shape {
        private final List<PathCommand> commands;
        private final Paint fill;
        private final Paint stroke;
        private final float strokeWidth;
        private final FillRule fillRule;

        public Shape(List<PathCommand> commands, Paint fill, Paint stroke, float strokeWidth, FillRule fillRule) {
            Objects.requireNonNull(commands, "commands");
            Objects.requireNonNull(fillRule, "fillRule");
            if (!Float.isFinite(strokeWidth) || strokeWidth < 0f) {
                throw new IllegalArgumentException("invalid strokeWidth: " + strokeWidth);
            }
            final List<PathCommand> copy = new ArrayList<>(commands.size());
            for (PathCommand cmd : commands) {
                copy.add(Objects.requireNonNull(cmd, "command"));
            }
            this.commands = Collections.unmodifiableList(copy);
            this.fill = fill;
            this.stroke = stroke;
            this.strokeWidth = strokeWidth;
            this.fillRule = fillRule;
        }

        public List<PathCommand> commands() {
            return commands;
        }

        public Paint fill() {
            return fill;
        }

        public Paint stroke() {
            return stroke;
        }

        public float strokeWidth() {
            return strokeWidth;
        }

        public FillRule fillRule() {
            return fillRule;
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Shape)) return false;
            final Shape other = (Shape) o;
            return Float.compare(strokeWidth, other.strokeWidth) == 0
                    && commands.equals(other.commands)
                    && Objects.equals(fill, other.fill)
                    && Objects.equals(stroke, other.stroke)
                    && fillRule == other.fillRule;
        }

        @Override
        public int hashCode() {
            return Objects.hash(commands, fill, stroke, strokeWidth, fillRule);
        }
    }

    private final long contentHash;
    private final ViewBox viewBox;
    private final List<Shape> shapes;
    private final boolean hasTint;
    private final int tintRgba;
    private final boolean mirrorDirectional;
    private final boolean hasCurrentColor;

    SvgModel(
            long contentHash,
            ViewBox viewBox,
            List<Shape> shapes,
            boolean hasTint,
            int tintRgba,
            boolean mirrorDirectional,
            boolean hasCurrentColor) {
        this.contentHash = contentHash;
        this.viewBox = Objects.requireNonNull(viewBox, "viewBox");
        Objects.requireNonNull(shapes, "shapes");
        final List<Shape> copy = new ArrayList<>(shapes.size());
        for (Shape shape : shapes) {
            copy.add(Objects.requireNonNull(shape, "shape"));
        }
        this.shapes = Collections.unmodifiableList(copy);
        this.hasTint = hasTint;
        this.tintRgba = hasTint ? tintRgba : 0;
        this.mirrorDirectional = mirrorDirectional;
        this.hasCurrentColor = hasCurrentColor;
    }

    public boolean hasCurrentColor() {
        return hasCurrentColor;
    }

    public long contentHash() {
        return contentHash;
    }

    public ViewBox viewBox() {
        return viewBox;
    }

    public List<Shape> shapes() {
        return shapes;
    }

    public boolean hasTint() {
        return hasTint;
    }

    /** Packed RGBA8888 tint word (0 when {@link #hasTint()} is {@code false}). */
    public int tintRgba() {
        return tintRgba;
    }

    public boolean mirrorDirectional() {
        return mirrorDirectional;
    }

    /** Decodes {@code nv.res.svg_picture} bytes under the default {@link #MAX_SVG_OP_BYTES} cap. */
    public static SvgModel decode(byte[] pictureBytes, boolean hasTint, int tintRgba, boolean mirrorDirectional) {
        return decode(pictureBytes, hasTint, tintRgba, mirrorDirectional, MAX_SVG_OP_BYTES);
    }

    /** Decodes {@code nv.res.svg_picture} bytes enforcing {@code maxOpBytes} on the op stream. */
    public static SvgModel decode(
            byte[] pictureBytes,
            boolean hasTint,
            int tintRgba,
            boolean mirrorDirectional,
            int maxOpBytes) {
        if (pictureBytes == null) return null;
        return decode(ByteBuffer.wrap(pictureBytes), 0, pictureBytes.length, hasTint, tintRgba, mirrorDirectional, maxOpBytes);
    }

    /** Decodes {@code buf[offset .. offset + length)} without mutating buffer position or byte order. */
    public static SvgModel decode(
            ByteBuffer buf,
            int offset,
            int length,
            boolean hasTint,
            int tintRgba,
            boolean mirrorDirectional,
            int maxOpBytes) {
        if (buf == null
                || offset < 0
                || length < NvSvgPicture.HEADER_SIZE
                || maxOpBytes < 0
                || length > ((Buffer) buf).limit() - offset) {
            return null;
        }
        final int opBytes = length - NvSvgPicture.HEADER_SIZE;
        if (opBytes > maxOpBytes) return null;

        final ByteBuffer leView = buf.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int hashLo = leView.getInt(offset + 4);
        final int hashHi = leView.getInt(offset + 8);
        final long expectedHash = (hashLo & 0xFFFF_FFFFL) | ((long) hashHi << 32);
        final long actualHash = hashPictureBody(buf, offset + 12, length - 12);
        if (actualHash != expectedHash) return null;

        final int[] seenFlags = new int[1];
        if (NvSvgPicture.validate(buf, offset, length, seenFlags) != null) return null;

        final ShapeCollector collector = new ShapeCollector();
        NvSvgPicture.streamValidated(buf, offset, collector);
        if (collector.failed || collector.viewBox == null || !collector.pending.isEmpty()) return null;

        final boolean hasCC = (seenFlags[0] & SvgPicture.PAINT_CURRENT_COLOR_MASK) != 0;
        return new SvgModel(expectedHash, collector.viewBox, collector.shapes, hasTint, tintRgba, mirrorDirectional, hasCC);
    }

    /** Decodes the {@code nv.svg} row attached to {@code node} in {@code reader} under {@link #MAX_SVG_OP_BYTES}. */
    public static SvgModel decode(SceneReader reader, int node, ResourceLookup resources) {
        if (reader == null) return null;
        return decode(reader, reader.findTable(NvSvgTables.Svg.KEY), node, resources, MAX_SVG_OP_BYTES);
    }

    /** Decodes the {@code nv.svg} row of {@code node} using an already-resolved {@link TableReader}. */
    public static SvgModel decode(
            SceneReader reader,
            TableReader table,
            int node,
            ResourceLookup resources,
            int maxOpBytes) {
        if (resources == null) return null;
        return decodeBuffer(
                reader,
                table,
                node,
                id -> {
                    final byte[] payload = resources.fetch(id);
                    return payload == null ? null : ByteBuffer.wrap(payload);
                },
                maxOpBytes);
    }

    /**
     * Zero-copy decodes the {@code nv.svg} row of {@code node} using an already-resolved
     * {@link TableReader} under {@link #MAX_SVG_OP_BYTES}.
     */
    public static SvgModel decode(
            SceneReader reader,
            TableReader table,
            int node,
            BufferResourceLookup resources) {
        return decodeBuffer(reader, table, node, resources, MAX_SVG_OP_BYTES);
    }

    /**
     * Zero-copy decodes the {@code nv.svg} row of {@code node} using an already-resolved
     * {@link TableReader} and caller-supplied {@code maxOpBytes}.
     */
    public static SvgModel decodeBuffer(
            SceneReader reader,
            TableReader table,
            int node,
            BufferResourceLookup resources,
            int maxOpBytes) {
        if (reader == null || table == null || resources == null) return null;
        if (!NvSvgTables.Svg.KEY.equals(table.key()) || table.words() < NvSvgTables.Svg.WORDS) return null;
        final int row = reader.rowOf(table, node);
        if (row < 0) return null;
        final int pictureId = table.u32(row, NvSvgTables.Svg.PICTURE);
        if (pictureId == 0) return null;
        final ByteBuffer payload = resources.fetch(pictureId);
        if (payload == null) return null;
        final boolean hasTint = table.isPresent(row, NvSvgTables.Svg.TINT);
        final int tintRgba = hasTint ? table.color(row, NvSvgTables.Svg.TINT) : 0;
        final boolean mirror = table.bool(row, NvSvgTables.Svg.MIRROR_DIRECTIONAL);
        return decode(payload, payload.position(), payload.remaining(), hasTint, tintRgba, mirror, maxOpBytes);
    }

    private static long hashPictureBody(ByteBuffer buf, int offset, int length) {
        if (buf.hasArray()) {
            return Xxh64.hash(buf.array(), buf.arrayOffset() + offset, length, 0L);
        }
        final ByteBuffer dup = buf.duplicate();
        ((Buffer) dup).position(offset);
        final Xxh64.Hasher hasher = new Xxh64.Hasher(0L);
        final byte[] chunk = new byte[Math.min(length, 256)];
        int remaining = length;
        while (remaining > 0) {
            final int n = Math.min(remaining, chunk.length);
            dup.get(chunk, 0, n);
            hasher.update(chunk, 0, n);
            remaining -= n;
        }
        return hasher.digest();
    }

    private static final class ShapeCollector implements NvSvgPicture.Sink {
        ViewBox viewBox;
        final List<Shape> shapes = new ArrayList<>();
        final List<PathCommand> pending = new ArrayList<>();
        int activeGradientSlot = -1;
        int fillGradStops, fillGradFirstStop, strokeGradStops, strokeGradFirstStop;
        boolean failed;

        private void resetPendingPaint() {
            activeGradientSlot = -1;
            fillGradStops = strokeGradStops = fillGradFirstStop = strokeGradFirstStop = 0;
        }

        @Override
        public void onHeader(int hashLo, int hashHi, float vx, float vy, float vw, float vh) {
            this.viewBox = new ViewBox(vx, vy, vw, vh);
        }

        private void push(PathCommand cmd) {
            activeGradientSlot = -1;
            if (failed) return;
            if (pending.size() >= MAX_COMMANDS_PER_SHAPE) { failed = true; return; }
            pending.add(cmd);
        }

        @Override public void onMoveTo(float x, float y) { push(PathCommand.moveTo(x, y)); }
        @Override public void onLineTo(float x, float y) { push(PathCommand.lineTo(x, y)); }
        @Override public void onQuadTo(float cx, float cy, float x, float y) { push(PathCommand.quadTo(cx, cy, x, y)); }
        @Override public void onCubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) { push(PathCommand.cubicTo(c1x, c1y, c2x, c2y, x, y)); }
        @Override public void onClose() { push(PathCommand.close()); }

        @Override
        public void onPaintPath(int flags, int fill, int stroke, float strokeWidth) {
            if (failed) return;
            if (shapes.size() >= MAX_SHAPES) { failed = true; return; }
            final Paint decodedFill = decodePaint(flags, NvSvgPicture.PAINT_FILL, NvSvgPicture.PAINT_FILL_CURRENT_COLOR,
                    NvSvgPicture.PAINT_FILL_GRADIENT, fill, fillGradStops, fillGradFirstStop);
            final Paint decodedStroke = decodePaint(flags, NvSvgPicture.PAINT_STROKE, NvSvgPicture.PAINT_STROKE_CURRENT_COLOR,
                    NvSvgPicture.PAINT_STROKE_GRADIENT, stroke, strokeGradStops, strokeGradFirstStop);
            final FillRule rule = (flags & NvSvgPicture.PAINT_EVEN_ODD) != 0 ? FillRule.EVEN_ODD : FillRule.NON_ZERO;
            shapes.add(new Shape(pending, decodedFill, decodedStroke, strokeWidth, rule));
            pending.clear();
            resetPendingPaint();
        }

        private void beginGradient(int slot) {
            if (slot == SvgPicture.GRADIENT_SLOT_FILL) { fillGradStops = 0; activeGradientSlot = 0; }
            else if (slot == SvgPicture.GRADIENT_SLOT_STROKE) { strokeGradStops = 0; activeGradientSlot = 1; }
            else { activeGradientSlot = -1; }
        }

        @Override
        public void onBeginLinearGradient(int slot, int spread, float x1, float y1, float x2, float y2,
                                          float a, float b, float c, float d, float e, float f) { beginGradient(slot); }

        @Override
        public void onBeginRadialGradient(int slot, int spread, float cx, float cy, float r,
                                          float fx, float fy, float fr,
                                          float a, float b, float c, float d, float e, float f) { beginGradient(slot); }

        @Override
        public void onGradientStop(float offset, int color) {
            if (activeGradientSlot == 0 && fillGradStops < SvgPicture.MAX_GRADIENT_STOPS) {
                if (fillGradStops == 0) fillGradFirstStop = color;
                fillGradStops++;
            } else if (activeGradientSlot == 1 && strokeGradStops < SvgPicture.MAX_GRADIENT_STOPS) {
                if (strokeGradStops == 0) strokeGradFirstStop = color;
                strokeGradStops++;
            }
        }

        @Override public void onStrokeDashPair(float on, float off) { activeGradientSlot = -1; }
        @Override public void onStrokeDashOffset(float offset) { activeGradientSlot = -1; }
        @Override public void onPushClip(int evenOdd) { pending.clear(); resetPendingPaint(); }
        @Override public void onPopClip() { resetPendingPaint(); }
        @Override public void onSetLayerMorphology(int morphOp, float rx, float ry, float shadowSpread) { activeGradientSlot = -1; }
        @Override public void onPushLayer(float o, float b, float dx, float dy, float s, int c) { resetPendingPaint(); }
        @Override public void onPopLayer() { resetPendingPaint(); }

        private static Paint decodePaint(
                int flags, int presentBit, int currentColorBit, int gradientBit,
                int word, int gradStops, int gradFirstStop) {
            if ((flags & gradientBit) != 0) return gradStops >= 2 ? Paint.gradient(gradFirstStop) : null;
            if ((flags & presentBit) == 0) return null;
            return (flags & currentColorBit) != 0 ? Paint.currentColor(word >>> 24) : Paint.fixed(word);
        }
    }
}
