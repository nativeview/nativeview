import Foundation
import NativeViewHost

/// Stroke line-cap style matching `nativeview_svg::StrokeCap`.
public enum NvSvgStrokeCap: UInt8, Hashable, Sendable {
    case round = 0
    case butt = 1
    case square = 2
}

/// Stroke line-join style matching `nativeview_svg::StrokeJoin`.
public enum NvSvgStrokeJoin: UInt8, Hashable, Sendable {
    case round = 0
    case miter = 1
    case bevel = 2
}

/// Polygon fill rule matching `nativeview_svg::FillRule`.
public enum NvSvgFillRule: UInt8, Hashable, Sendable {
    case nonZero = 0
    case evenOdd = 1
}

/// Paint specification for a vector shape's fill or stroke (`nativeview_svg::Paint`).
public enum NvSvgPaint: Hashable, Sendable {
    /// Fixed authored RGBA color (never altered by a node tint).
    case color(Rgba)
    /// SVG `currentColor`: inherits node tint (or opaque black when untinted) at `alpha / 255`.
    case currentColor(alpha: UInt8)
    /// Gradient paint server (`PAINT_FILL_GRADIENT` / `PAINT_STROKE_GRADIENT`) represented by its
    /// first stop color for lightweight widget path renderers (`NvSvgPathView`), avoiding
    /// misdecoding the canonical zero paint word as transparent black.
    case gradient(fallback: Rgba)

    /// `true` when this paint originated from a gradient paint server.
    public var isGradient: Bool {
        if case .gradient = self { return true }
        return false
    }

    /// Resolves this paint under an optional node `tint`, delegated to generated `NvSvgPicture.resolveTintedColor`.
    public func resolve(tint: Rgba?) -> Rgba {
        switch self {
        case .color(let fixed):
            return fixed
        case .currentColor(let alpha):
            let resolved = NvSvgPicture.resolveTintedColor(UInt32(alpha) << 24, tinted: true, tint: tint?.packed)
            return Rgba(packed: resolved)
        case .gradient(let fallback):
            return fallback
        }
    }
}

/// Typed path segment command in `viewBox` coordinate space (`nativeview_svg::VectorPathCmd`).
public enum NvSvgPathCommand: Hashable, Sendable {
    case moveTo(x: Float, y: Float)
    case lineTo(x: Float, y: Float)
    case quadTo(cx: Float, cy: Float, x: Float, y: Float)
    case cubicTo(c1x: Float, c1y: Float, c2x: Float, c2y: Float, x: Float, y: Float)
    case close
}

/// Validated `viewBox` rectangle (`x`, `y`, positive `width`, positive `height`).
public struct NvSvgViewBox: Hashable, Sendable {
    public let x: Float
    public let y: Float
    public let width: Float
    public let height: Float

    public init(x: Float, y: Float, width: Float, height: Float) {
        self.x = x
        self.y = y
        self.width = width
        self.height = height
    }

    /// Uniform `xMidYMid meet` transform `(scale, offsetX, offsetY)` mapping `viewBox` coordinates
    /// into `(dstX, dstY, dstWidth, dstHeight)`, matching `nativeview_svg::view_box_transform`.
    public func aspectFitTransform(
        dstX: Float = 0,
        dstY: Float = 0,
        dstWidth: Float,
        dstHeight: Float
    ) -> (scale: Float, offsetX: Float, offsetY: Float)? {
        guard x.isFinite, y.isFinite, width.isFinite, height.isFinite,
              dstX.isFinite, dstY.isFinite, dstWidth.isFinite, dstHeight.isFinite,
              dstWidth > 0, dstHeight > 0,
              width > 1e-6, height > 1e-6
        else { return nil }
        let scale = Swift.min(dstWidth / width, dstHeight / height)
        guard scale.isFinite, scale > 0 else { return nil }
        let offsetX = dstX + (dstWidth - width * scale) * 0.5 - x * scale
        let offsetY = dstY + (dstHeight - height * scale) * 0.5 - y * scale
        guard offsetX.isFinite, offsetY.isFinite else { return nil }
        return (scale, offsetX, offsetY)
    }
}

/// One decoded vector shape (`nativeview_svg::VectorShape`).
public struct NvSvgShape: Hashable, Sendable {
    public let commands: [NvSvgPathCommand]
    public let fill: NvSvgPaint?
    public let stroke: NvSvgPaint?
    public let strokeWidth: Float
    public let strokeCap: NvSvgStrokeCap
    public let strokeJoin: NvSvgStrokeJoin
    public let fillRule: NvSvgFillRule

    public init(
        commands: [NvSvgPathCommand],
        fill: NvSvgPaint?,
        stroke: NvSvgPaint?,
        strokeWidth: Float,
        fillRule: NvSvgFillRule,
        strokeCap: NvSvgStrokeCap = .round,
        strokeJoin: NvSvgStrokeJoin = .round
    ) {
        self.commands = commands
        self.fill = fill
        self.stroke = stroke
        self.strokeWidth = strokeWidth
        self.strokeCap = strokeCap
        self.strokeJoin = strokeJoin
        self.fillRule = fillRule
    }
}

/// Decoded `nv.svg` row + validated `nv.res.svg_picture` flat op stream for lightweight widget path
/// rendering (`NvSvgPathView`).
///
/// Decodes path geometry, solid and `currentColor` paints, and gradient presence with a first-stop
/// fallback color (`.gradient(fallback:)`). Full gradient, dash, clip, and filter-layer rendering
/// uses `NvSvgPictureRenderer` / `NativeViewSvgAppleCore`.
public struct NvSvgModel: Hashable, Sendable {
    /// `PaintPath.flags` bit constants single-sourced from `NvSvgPicture.generated.swift`.
    public static let paintFillFlag: UInt32 = NvSvgPicture.paintFill
    public static let paintStrokeFlag: UInt32 = NvSvgPicture.paintStroke
    public static let paintEvenOddFlag: UInt32 = NvSvgPicture.paintEvenOdd
    public static let paintFillCurrentColorFlag: UInt32 = NvSvgPicture.paintFillCurrentColor
    public static let paintStrokeCurrentColorFlag: UInt32 = NvSvgPicture.paintStrokeCurrentColor
    public static let paintFillGradientFlag: UInt32 = NvSvgPicture.paintFillGradient
    public static let paintStrokeGradientFlag: UInt32 = NvSvgPicture.paintStrokeGradient
    public static let allPaintFlags: UInt32 = NvSvgPicture.allPaintFlags

    public static let maxShapes = 4096
    public static let maxCommandsPerShape = 65536

    public let contentHash: UInt64
    public let viewBox: NvSvgViewBox
    public let shapes: [NvSvgShape]
    public let tint: Rgba?
    public let mirrorDirectional: Bool
    public let hasCurrentColor: Bool

    public init(
        contentHash: UInt64,
        viewBox: NvSvgViewBox,
        shapes: [NvSvgShape],
        tint: Rgba? = nil,
        mirrorDirectional: Bool = false,
        hasCurrentColor: Bool? = nil
    ) {
        self.contentHash = contentHash
        self.viewBox = viewBox
        self.shapes = shapes
        self.tint = tint
        self.mirrorDirectional = mirrorDirectional
        self.hasCurrentColor = hasCurrentColor ?? shapes.contains { s in
            if case .currentColor = s.fill { return true }
            if case .currentColor = s.stroke { return true }
            return false
        }
    }

    /// Decodes a validated `nv.res.svg_picture` flat binary payload into a `Sendable` model.
    ///
    /// Rejects malformed streams, unknown opcodes, non-finite/non-positive `viewBox` extents,
    /// non-canonical paint flags, dangling unpainted path commands, cap violations, and forged
    /// `content_hash` digests (exact parity with `nativeview_svg::SvgPicture::validate`).
    public static func decode(
        pictureBytes raw: UnsafeRawBufferPointer,
        tint: Rgba? = nil,
        mirrorDirectional: Bool = false
    ) -> NvSvgModel? {
        var seenFlags: UInt32 = 0
        guard NvSvgPicture.validate(raw, seenFlags: &seenFlags) == nil, raw.count >= NvSvgPicture.headerSize else {
            return nil
        }
        let hashLo = UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: 4, as: UInt32.self))
        let hashHi = UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: 8, as: UInt32.self))
        let expectedHash = UInt64(hashLo) | (UInt64(hashHi) << 32)
        // Verify `content_hash` (XXH64 over bytes 12..) BEFORE allocating shapes/commands.
        let bodySlice = UnsafeRawBufferPointer(rebasing: raw[12..<raw.count])
        var hasher = Xxh64Hasher(seed: 0)
        hasher.update(bodySlice)
        guard hasher.digest() == expectedHash else { return nil }

        var collector = ShapeCollector()
        NvSvgPicture.streamValidated(raw, into: &collector)
        guard !collector.failed, collector.pendingCommands.isEmpty else { return nil }
        let hasCC = (seenFlags & (NvSvgPicture.paintFillCurrentColor | NvSvgPicture.paintStrokeCurrentColor)) != 0
        return NvSvgModel(
            contentHash: expectedHash,
            viewBox: collector.viewBox,
            shapes: collector.shapes,
            tint: tint,
            mirrorDirectional: mirrorDirectional,
            hasCurrentColor: hasCC
        )
    }

    public static func decode(
        pictureBytes: [UInt8],
        tint: Rgba? = nil,
        mirrorDirectional: Bool = false
    ) -> NvSvgModel? {
        pictureBytes.withUnsafeBytes { decode(pictureBytes: $0, tint: tint, mirrorDirectional: mirrorDirectional) }
    }

    public static func decode(
        pictureData: Data,
        tint: Rgba? = nil,
        mirrorDirectional: Bool = false
    ) -> NvSvgModel? {
        pictureData.withUnsafeBytes { decode(pictureBytes: $0, tint: tint, mirrorDirectional: mirrorDirectional) }
    }

    /// Decodes the `nv.svg` table row attached to `node` in `reader`, borrowing its
    /// `nv.res.svg_picture` payload bytes without copying via `resourcePayload`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        resourcePayload: (UInt32, (UnsafeRawBufferPointer) -> NvSvgModel?) -> NvSvgModel?
    ) -> NvSvgModel? {
        guard let table = reader.table(key: NvSvgTables.Svg.key) else { return nil }
        return decode(reader: reader, table: table, node: node, resourcePayload: resourcePayload)
    }

    /// Decodes the `nv.svg` row of `node` using an already-resolved `TableReader`,
    /// borrowing its `nv.res.svg_picture` payload bytes without copying via `resourcePayload`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int,
        resourcePayload: (UInt32, (UnsafeRawBufferPointer) -> NvSvgModel?) -> NvSvgModel?
    ) -> NvSvgModel? {
        guard table.key == NvSvgTables.Svg.key,
              table.words >= NvSvgTables.Svg.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row, resourcePayload: resourcePayload)
    }

    /// Decodes row `row` from a validated `nv.svg` `TableReader`, borrowing its
    /// `nv.res.svg_picture` payload bytes without copying via `resourcePayload`.
    public static func decode(
        table: TableReader,
        row: Int,
        resourcePayload: (UInt32, (UnsafeRawBufferPointer) -> NvSvgModel?) -> NvSvgModel?
    ) -> NvSvgModel? {
        guard table.key == NvSvgTables.Svg.key,
              table.words >= NvSvgTables.Svg.words,
              let pictureId = table.resource(row, NvSvgTables.Svg.picture),
              pictureId != 0,
              let mirror = table.bool(row, NvSvgTables.Svg.mirrorDirectional)
        else { return nil }
        let tint = table.color(row, NvSvgTables.Svg.tint)
        return resourcePayload(pictureId) { raw in
            decode(pictureBytes: raw, tint: tint, mirrorDirectional: mirror)
        }
    }

    /// Decodes the `nv.svg` table row attached to `node` in `reader`, fetching its `nv.res.svg_picture`
    /// bytes via `resourcePayload`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        resourcePayload: (UInt32) -> Data?
    ) -> NvSvgModel? {
        decode(reader: reader, node: node) { rid, consume in
            guard let payload = resourcePayload(rid) else { return nil }
            return payload.withUnsafeBytes(consume)
        }
    }

    /// Decodes the `nv.svg` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int,
        resourcePayload: (UInt32) -> Data?
    ) -> NvSvgModel? {
        decode(reader: reader, table: table, node: node) { rid, consume in
            guard let payload = resourcePayload(rid) else { return nil }
            return payload.withUnsafeBytes(consume)
        }
    }

    /// Decodes row `row` from a validated `nv.svg` `TableReader`.
    public static func decode(
        table: TableReader,
        row: Int,
        resourcePayload: (UInt32) -> Data?
    ) -> NvSvgModel? {
        decode(table: table, row: row) { rid, consume in
            guard let payload = resourcePayload(rid) else { return nil }
            return payload.withUnsafeBytes(consume)
        }
    }
}

private struct ShapeCollector: NvSvgPictureSink {
    private static let maxGradientStops = 64
    var viewBox = NvSvgViewBox(x: 0, y: 0, width: 0, height: 0)
    var shapes: [NvSvgShape] = []
    var pendingCommands: [NvSvgPathCommand] = []
    var activeGradientSlot: Int = -1
    var fillGradientStops: Int = 0
    var fillGradientFirstStop: Rgba? = nil
    var strokeGradientStops: Int = 0
    var strokeGradientFirstStop: Rgba? = nil
    var failed = false

    private mutating func resetPendingPaint() {
        activeGradientSlot = -1
        fillGradientStops = 0
        fillGradientFirstStop = nil
        strokeGradientStops = 0
        strokeGradientFirstStop = nil
    }

    mutating func onHeader(
        contentHashLo: UInt32,
        contentHashHi: UInt32,
        viewBoxX: Float,
        viewBoxY: Float,
        viewBoxWidth: Float,
        viewBoxHeight: Float
    ) {
        viewBox = NvSvgViewBox(x: viewBoxX, y: viewBoxY, width: viewBoxWidth, height: viewBoxHeight)
    }

    mutating func onMoveTo(x: Float, y: Float) {
        activeGradientSlot = -1
        appendCommand(.moveTo(x: x, y: y))
    }

    mutating func onLineTo(x: Float, y: Float) {
        activeGradientSlot = -1
        appendCommand(.lineTo(x: x, y: y))
    }

    mutating func onQuadTo(cx: Float, cy: Float, x: Float, y: Float) {
        activeGradientSlot = -1
        appendCommand(.quadTo(cx: cx, cy: cy, x: x, y: y))
    }

    mutating func onCubicTo(c1x: Float, c1y: Float, c2x: Float, c2y: Float, x: Float, y: Float) {
        activeGradientSlot = -1
        appendCommand(.cubicTo(c1x: c1x, c1y: c1y, c2x: c2x, c2y: c2y, x: x, y: y))
    }

    mutating func onClose() {
        activeGradientSlot = -1
        appendCommand(.close)
    }

    mutating func onPaintPath(flags: UInt32, fill: UInt32, stroke: UInt32, strokeWidth: Float) {
        guard !failed else { return }
        guard shapes.count < NvSvgModel.maxShapes else {
            failed = true
            return
        }
        let decodedFill: NvSvgPaint?
        if (flags & NvSvgPicture.paintFillGradient) != 0 {
            decodedFill = (fillGradientStops >= 2) ? fillGradientFirstStop.map { .gradient(fallback: $0) } : nil
        } else if (flags & NvSvgPicture.paintFill) != 0 {
            decodedFill = (flags & NvSvgPicture.paintFillCurrentColor) != 0
                ? .currentColor(alpha: UInt8(truncatingIfNeeded: fill >> 24))
                : .color(Rgba(packed: fill))
        } else {
            decodedFill = nil
        }
        let decodedStroke: NvSvgPaint?
        if (flags & NvSvgPicture.paintStrokeGradient) != 0 {
            decodedStroke = (strokeGradientStops >= 2) ? strokeGradientFirstStop.map { .gradient(fallback: $0) } : nil
        } else if (flags & NvSvgPicture.paintStroke) != 0 {
            decodedStroke = (flags & NvSvgPicture.paintStrokeCurrentColor) != 0
                ? .currentColor(alpha: UInt8(truncatingIfNeeded: stroke >> 24))
                : .color(Rgba(packed: stroke))
        } else {
            decodedStroke = nil
        }
        let rule: NvSvgFillRule = (flags & NvSvgPicture.paintEvenOdd) != 0 ? .evenOdd : .nonZero
        let cap: NvSvgStrokeCap = (flags & NvSvgPicture.paintStrokeCapButt) != 0
            ? .butt
            : ((flags & NvSvgPicture.paintStrokeCapSquare) != 0 ? .square : .round)
        let join: NvSvgStrokeJoin = (flags & NvSvgPicture.paintStrokeJoinMiter) != 0
            ? .miter
            : ((flags & NvSvgPicture.paintStrokeJoinBevel) != 0 ? .bevel : .round)
        shapes.append(NvSvgShape(
            commands: pendingCommands,
            fill: decodedFill,
            stroke: decodedStroke,
            strokeWidth: strokeWidth,
            fillRule: rule,
            strokeCap: cap,
            strokeJoin: join
        ))
        pendingCommands.removeAll(keepingCapacity: true)
        resetPendingPaint()
    }

    private mutating func beginGradient(slot: UInt32) {
        if slot == 0 {
            fillGradientStops = 0
            fillGradientFirstStop = nil
            activeGradientSlot = 0
        } else if slot == 1 {
            strokeGradientStops = 0
            strokeGradientFirstStop = nil
            activeGradientSlot = 1
        } else {
            activeGradientSlot = -1
        }
    }

    mutating func onBeginLinearGradient(
        slot: UInt32, spread: UInt32, x1: Float, y1: Float, x2: Float, y2: Float,
        a: Float, b: Float, c: Float, d: Float, e: Float, f: Float
    ) {
        beginGradient(slot: slot)
    }

    mutating func onBeginRadialGradient(
        slot: UInt32, spread: UInt32, cx: Float, cy: Float, r: Float, fx: Float, fy: Float, fr: Float,
        a: Float, b: Float, c: Float, d: Float, e: Float, f: Float
    ) {
        beginGradient(slot: slot)
    }

    mutating func onGradientStop(offset: Float, color: UInt32) {
        if activeGradientSlot == 0, fillGradientStops < Self.maxGradientStops {
            if fillGradientStops == 0 { fillGradientFirstStop = Rgba(packed: color) }
            fillGradientStops += 1
        } else if activeGradientSlot == 1, strokeGradientStops < Self.maxGradientStops {
            if strokeGradientStops == 0 { strokeGradientFirstStop = Rgba(packed: color) }
            strokeGradientStops += 1
        }
    }

    mutating func onStrokeDashPair(on: Float, off: Float) {
        activeGradientSlot = -1
    }

    mutating func onStrokeDashOffset(offset: Float) {
        activeGradientSlot = -1
    }

    mutating func onPushClip(evenOdd: UInt32) {
        pendingCommands.removeAll(keepingCapacity: true)
        resetPendingPaint()
    }

    mutating func onPopClip() {
        resetPendingPaint()
    }

    mutating func onSetLayerMorphology(morphOp: UInt32, rx: Float, ry: Float, shadowSpread: Float) {
        activeGradientSlot = -1
    }

    mutating func onPushLayer(
        opacity: Float, blurSigma: Float, shadowDx: Float, shadowDy: Float, shadowSigma: Float, shadowColor: UInt32
    ) {
        resetPendingPaint()
    }

    mutating func onPopLayer() {
        resetPendingPaint()
    }

    private mutating func appendCommand(_ cmd: NvSvgPathCommand) {
        guard !failed else { return }
        guard pendingCommands.count < NvSvgModel.maxCommandsPerShape else {
            failed = true
            return
        }
        pendingCommands.append(cmd)
    }
}
