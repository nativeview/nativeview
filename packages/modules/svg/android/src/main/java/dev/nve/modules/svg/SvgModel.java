package dev.nve.modules.svg;

import dev.nve.host.Rgba;
import dev.nve.host.SceneReader;
import dev.nve.host.SvgPicture;
import dev.nve.host.TableReader;
import dev.nve.host.Xxh64;
import dev.nve.host.generated.NveModuleTables;
import dev.nve.host.generated.NveSvgPicture;
import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Objects;

/**
 * Pure-JVM decoded model for an {@code nve.svg} row and its validated {@code nve.res.svg_picture}
 * flat binary operation stream.
 *
 * <p>Enforces exact parity with {@code nve_svg::SvgPicture::validate} and {@code NveSvgModel}:
 * rejects unknown opcodes, unknown or non-canonical paint flags, dangling unpainted path commands,
 * shape/command caps, forged XXH64 {@code content_hash} digests, and op-stream payloads exceeding
 * the caller's byte cap (default {@link #MAX_SVG_OP_BYTES} = 2048 bytes for widget budgets).
 */
public final class SvgModel {
    /** Default widget-safe cap on the {@code nve.res.svg_picture} op-stream byte length. */
    public static final int MAX_SVG_OP_BYTES = 2048;

    /** Maximum shapes accepted in a single vector picture ({@code nve_svg::MAX_SVG_SHAPES}). */
    public static final int MAX_SHAPES = 4096;

    /** Maximum path commands per shape ({@code nve_svg::MAX_SVG_CMDS}). */
    public static final int MAX_COMMANDS_PER_SHAPE = 65536;

    /** Mask of all valid {@code PaintPath.flags} bits. */
    public static final int ALL_PAINT_FLAGS =
            SvgPicture.PAINT_FILL
                    | SvgPicture.PAINT_STROKE
                    | SvgPicture.PAINT_EVEN_ODD
                    | SvgPicture.PAINT_FILL_CURRENT_COLOR
                    | SvgPicture.PAINT_STROKE_CURRENT_COLOR;

    /** Lookup callback returning the raw {@code nve.res.svg_picture} bytes for a resource id. */
    @FunctionalInterface
    public interface ResourceLookup {
        byte[] fetch(int resourceId);
    }

    /**
     * Zero-copy lookup callback borrowing a {@link ByteBuffer} view ({@code position()..limit()})
     * of the {@code nve.res.svg_picture} bytes for a resource id. Reads are absolute and never
     * mutate buffer position or byte order.
     */
    @FunctionalInterface
    public interface BufferResourceLookup {
        ByteBuffer fetch(int resourceId);
    }

    /** Polygon fill rule matching {@code nve_svg::FillRule}. */
    public enum FillRule {
        NON_ZERO,
        EVEN_ODD
    }

    /** Paint specification for a shape's fill or stroke ({@code nve_svg::Paint}). */
    public static final class Paint {
        private final boolean currentColor;
        private final int untintedRgba;

        private Paint(boolean currentColor, int untintedRgba) {
            this.currentColor = currentColor;
            this.untintedRgba = untintedRgba;
        }

        public static Paint fixed(int packedRgba) {
            return new Paint(false, packedRgba);
        }

        public static Paint currentColor(int alpha) {
            return new Paint(true, (alpha & 0xFF) << 24);
        }

        public boolean isCurrentColor() {
            return currentColor;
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
            return currentColor == other.currentColor && untintedRgba == other.untintedRgba;
        }

        @Override
        public int hashCode() {
            return Objects.hash(currentColor, untintedRgba);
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

    /** One decoded vector shape ({@code nve_svg::VectorShape}). */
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

    SvgModel(
            long contentHash,
            ViewBox viewBox,
            List<Shape> shapes,
            boolean hasTint,
            int tintRgba,
            boolean mirrorDirectional) {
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

    /** Decodes {@code nve.res.svg_picture} bytes under the default {@link #MAX_SVG_OP_BYTES} cap. */
    public static SvgModel decode(byte[] pictureBytes, boolean hasTint, int tintRgba, boolean mirrorDirectional) {
        return decode(pictureBytes, hasTint, tintRgba, mirrorDirectional, MAX_SVG_OP_BYTES);
    }

    /** Decodes {@code nve.res.svg_picture} bytes enforcing {@code maxOpBytes} on the op stream. */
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
                || length < NveSvgPicture.HEADER_SIZE
                || maxOpBytes < 0
                || length > ((Buffer) buf).limit() - offset) {
            return null;
        }
        final int opBytes = length - NveSvgPicture.HEADER_SIZE;
        if (opBytes > maxOpBytes) return null;

        final int hashLo = readLeInt(buf, offset + 4);
        final int hashHi = readLeInt(buf, offset + 8);
        final long expectedHash = (hashLo & 0xFFFF_FFFFL) | ((long) hashHi << 32);
        final long actualHash = hashPictureBody(buf, offset + 12, length - 12);
        if (actualHash != expectedHash) return null;

        if (NveSvgPicture.validate(buf, offset, length) != null) return null;

        final ShapeCollector collector = new ShapeCollector();
        NveSvgPicture.streamValidated(buf, offset, collector);
        if (collector.failed || collector.viewBox == null || !collector.pending.isEmpty()) return null;

        return new SvgModel(expectedHash, collector.viewBox, collector.shapes, hasTint, tintRgba, mirrorDirectional);
    }

    /** Decodes the {@code nve.svg} row attached to {@code node} in {@code reader} under {@link #MAX_SVG_OP_BYTES}. */
    public static SvgModel decode(SceneReader reader, int node, ResourceLookup resources) {
        if (reader == null) return null;
        return decode(reader, reader.findTable(NveModuleTables.Svg.KEY), node, resources, MAX_SVG_OP_BYTES);
    }

    /** Decodes the {@code nve.svg} row of {@code node} using an already-resolved {@link TableReader}. */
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
     * Zero-copy decodes the {@code nve.svg} row of {@code node} using an already-resolved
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
     * Zero-copy decodes the {@code nve.svg} row of {@code node} using an already-resolved
     * {@link TableReader} and caller-supplied {@code maxOpBytes}.
     */
    public static SvgModel decodeBuffer(
            SceneReader reader,
            TableReader table,
            int node,
            BufferResourceLookup resources,
            int maxOpBytes) {
        if (reader == null || table == null || resources == null) return null;
        if (!NveModuleTables.Svg.KEY.equals(table.key()) || table.words() < NveModuleTables.Svg.WORDS) return null;
        final int row = reader.rowOf(table, node);
        if (row < 0) return null;
        final int pictureId = table.u32(row, NveModuleTables.Svg.PICTURE);
        if (pictureId == 0) return null;
        final ByteBuffer payload = resources.fetch(pictureId);
        if (payload == null) return null;
        final boolean hasTint = table.isPresent(row, NveModuleTables.Svg.TINT);
        final int tintRgba = hasTint ? table.color(row, NveModuleTables.Svg.TINT) : 0;
        final boolean mirror = table.bool(row, NveModuleTables.Svg.MIRROR_DIRECTIONAL);
        return decode(payload, payload.position(), payload.remaining(), hasTint, tintRgba, mirror, maxOpBytes);
    }

    private static int readLeInt(ByteBuffer buf, int pos) {
        final int v = buf.getInt(pos);
        return buf.order() == ByteOrder.LITTLE_ENDIAN ? v : Integer.reverseBytes(v);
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

    private static final class ShapeCollector implements NveSvgPicture.Sink {
        ViewBox viewBox;
        final List<Shape> shapes = new ArrayList<>();
        final List<PathCommand> pending = new ArrayList<>();
        boolean failed;

        @Override
        public void onHeader(
                int contentHashLo,
                int contentHashHi,
                float viewBoxX,
                float viewBoxY,
                float viewBoxWidth,
                float viewBoxHeight) {
            this.viewBox = new ViewBox(viewBoxX, viewBoxY, viewBoxWidth, viewBoxHeight);
        }

        private void push(PathCommand cmd) {
            if (failed) return;
            if (pending.size() >= MAX_COMMANDS_PER_SHAPE) {
                failed = true;
                return;
            }
            pending.add(cmd);
        }

        @Override
        public void onMoveTo(float x, float y) {
            push(PathCommand.moveTo(x, y));
        }

        @Override
        public void onLineTo(float x, float y) {
            push(PathCommand.lineTo(x, y));
        }

        @Override
        public void onQuadTo(float cx, float cy, float x, float y) {
            push(PathCommand.quadTo(cx, cy, x, y));
        }

        @Override
        public void onCubicTo(float c1x, float c1y, float c2x, float c2y, float x, float y) {
            push(PathCommand.cubicTo(c1x, c1y, c2x, c2y, x, y));
        }

        @Override
        public void onClose() {
            push(PathCommand.close());
        }

        @Override
        public void onPaintPath(int flags, int fill, int stroke, float strokeWidth) {
            if (failed) return;
            if ((flags & ~ALL_PAINT_FLAGS) != 0
                    || shapes.size() >= MAX_SHAPES
                    || !Float.isFinite(strokeWidth)
                    || strokeWidth < 0f) {
                failed = true;
                return;
            }
            final Paint decodedFill = decodePaint(flags, SvgPicture.PAINT_FILL, SvgPicture.PAINT_FILL_CURRENT_COLOR, fill);
            final Paint decodedStroke = decodePaint(flags, SvgPicture.PAINT_STROKE, SvgPicture.PAINT_STROKE_CURRENT_COLOR, stroke);
            if (failed) return;
            final FillRule rule = (flags & SvgPicture.PAINT_EVEN_ODD) != 0 ? FillRule.EVEN_ODD : FillRule.NON_ZERO;
            shapes.add(new Shape(pending, decodedFill, decodedStroke, strokeWidth, rule));
            pending.clear();
        }

        private Paint decodePaint(int flags, int presentBit, int currentColorBit, int word) {
            final boolean isPresent = (flags & presentBit) != 0;
            final boolean isCurrent = (flags & currentColorBit) != 0;
            if (!isPresent) {
                if (isCurrent || word != 0) {
                    failed = true;
                }
                return null;
            }
            if (isCurrent) {
                if ((word & 0x00FF_FFFF) != 0) {
                    failed = true;
                    return null;
                }
                return Paint.currentColor(word >>> 24);
            }
            return Paint.fixed(word);
        }
    }
}
