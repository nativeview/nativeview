import Foundation
import NveHost

/// Polygon fill rule matching `nve_svg::FillRule`.
public enum NveSvgFillRule: UInt8, Hashable, Sendable {
    case nonZero = 0
    case evenOdd = 1
}

/// Paint specification for a vector shape's fill or stroke (`nve_svg::Paint`).
public enum NveSvgPaint: Hashable, Sendable {
    /// Fixed authored RGBA color (never altered by a node tint).
    case color(Rgba)
    /// SVG `currentColor`: inherits node tint (or opaque black when untinted) at `alpha / 255`.
    case currentColor(alpha: UInt8)

    /// Resolves this paint under an optional node `tint`, bit-identical to `nve_svg::Paint::resolve`.
    public func resolve(tint: Rgba?) -> Rgba {
        switch self {
        case .color(let fixed):
            return fixed
        case .currentColor(let alpha):
            guard let t = tint else {
                return Rgba(r: 0, g: 0, b: 0, a: alpha)
            }
            let combinedAlpha = UInt8((UInt32(t.a) * UInt32(alpha) + 127) / 255)
            return Rgba(r: t.r, g: t.g, b: t.b, a: combinedAlpha)
        }
    }
}

/// Typed path segment command in `viewBox` coordinate space (`nve_svg::VectorPathCmd`).
public enum NveSvgPathCommand: Hashable, Sendable {
    case moveTo(x: Float, y: Float)
    case lineTo(x: Float, y: Float)
    case quadTo(cx: Float, cy: Float, x: Float, y: Float)
    case cubicTo(c1x: Float, c1y: Float, c2x: Float, c2y: Float, x: Float, y: Float)
    case close
}

/// Validated `viewBox` rectangle (`x`, `y`, positive `width`, positive `height`).
public struct NveSvgViewBox: Hashable, Sendable {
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
    /// into `(dstX, dstY, dstWidth, dstHeight)`, matching `nve_svg::view_box_transform`.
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

/// One decoded vector shape (`nve_svg::VectorShape`).
public struct NveSvgShape: Hashable, Sendable {
    public let commands: [NveSvgPathCommand]
    public let fill: NveSvgPaint?
    public let stroke: NveSvgPaint?
    public let strokeWidth: Float
    public let fillRule: NveSvgFillRule

    public init(
        commands: [NveSvgPathCommand],
        fill: NveSvgPaint?,
        stroke: NveSvgPaint?,
        strokeWidth: Float,
        fillRule: NveSvgFillRule
    ) {
        self.commands = commands
        self.fill = fill
        self.stroke = stroke
        self.strokeWidth = strokeWidth
        self.fillRule = fillRule
    }
}

/// Decoded `nve.svg` row + validated `nve.res.svg_picture` flat op stream.
public struct NveSvgModel: Hashable, Sendable {
    /// `PaintPath.flags` bit constants matching `nve_svg::PAINT_*`.
    public static let paintFillFlag: UInt32 = 1 << 0
    public static let paintStrokeFlag: UInt32 = 1 << 1
    public static let paintEvenOddFlag: UInt32 = 1 << 2
    public static let paintFillCurrentColorFlag: UInt32 = 1 << 3
    public static let paintStrokeCurrentColorFlag: UInt32 = 1 << 4
    public static let allPaintFlags: UInt32 =
        paintFillFlag | paintStrokeFlag | paintEvenOddFlag | paintFillCurrentColorFlag | paintStrokeCurrentColorFlag

    public static let maxShapes = 4096
    public static let maxCommandsPerShape = 65536

    public let contentHash: UInt64
    public let viewBox: NveSvgViewBox
    public let shapes: [NveSvgShape]
    public let tint: Rgba?
    public let mirrorDirectional: Bool

    public init(
        contentHash: UInt64,
        viewBox: NveSvgViewBox,
        shapes: [NveSvgShape],
        tint: Rgba? = nil,
        mirrorDirectional: Bool = false
    ) {
        self.contentHash = contentHash
        self.viewBox = viewBox
        self.shapes = shapes
        self.tint = tint
        self.mirrorDirectional = mirrorDirectional
    }

    /// Decodes a validated `nve.res.svg_picture` flat binary payload into a `Sendable` model.
    ///
    /// Rejects malformed streams, unknown opcodes, non-finite/non-positive `viewBox` extents,
    /// non-canonical paint flags, dangling unpainted path commands, cap violations, and forged
    /// `content_hash` digests (exact parity with `nve_svg::SvgPicture::validate`).
    public static func decode(
        pictureBytes raw: UnsafeRawBufferPointer,
        tint: Rgba? = nil,
        mirrorDirectional: Bool = false
    ) -> NveSvgModel? {
        guard NveSvgPicture.validate(raw) == nil, raw.count >= NveSvgPicture.headerSize else { return nil }
        let hashLo = UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: 4, as: UInt32.self))
        let hashHi = UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: 8, as: UInt32.self))
        let expectedHash = UInt64(hashLo) | (UInt64(hashHi) << 32)
        // Verify `content_hash` (XXH64 over bytes 12..) BEFORE allocating shapes/commands.
        let bodySlice = UnsafeRawBufferPointer(rebasing: raw[12..<raw.count])
        var hasher = Xxh64Hasher(seed: 0)
        hasher.update(bodySlice)
        guard hasher.digest() == expectedHash else { return nil }

        var collector = ShapeCollector()
        NveSvgPicture.streamValidated(raw, into: &collector)
        guard !collector.failed, collector.pendingCommands.isEmpty else { return nil }
        return NveSvgModel(
            contentHash: expectedHash,
            viewBox: collector.viewBox,
            shapes: collector.shapes,
            tint: tint,
            mirrorDirectional: mirrorDirectional
        )
    }

    public static func decode(
        pictureBytes: [UInt8],
        tint: Rgba? = nil,
        mirrorDirectional: Bool = false
    ) -> NveSvgModel? {
        pictureBytes.withUnsafeBytes { decode(pictureBytes: $0, tint: tint, mirrorDirectional: mirrorDirectional) }
    }

    public static func decode(
        pictureData: Data,
        tint: Rgba? = nil,
        mirrorDirectional: Bool = false
    ) -> NveSvgModel? {
        pictureData.withUnsafeBytes { decode(pictureBytes: $0, tint: tint, mirrorDirectional: mirrorDirectional) }
    }

    /// Decodes the `nve.svg` table row attached to `node` in `reader`, borrowing its
    /// `nve.res.svg_picture` payload bytes without copying via `resourcePayload`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        resourcePayload: (UInt32, (UnsafeRawBufferPointer) -> NveSvgModel?) -> NveSvgModel?
    ) -> NveSvgModel? {
        guard let table = reader.table(key: NveModuleTables.Svg.key) else { return nil }
        return decode(reader: reader, table: table, node: node, resourcePayload: resourcePayload)
    }

    /// Decodes the `nve.svg` row of `node` using an already-resolved `TableReader`,
    /// borrowing its `nve.res.svg_picture` payload bytes without copying via `resourcePayload`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int,
        resourcePayload: (UInt32, (UnsafeRawBufferPointer) -> NveSvgModel?) -> NveSvgModel?
    ) -> NveSvgModel? {
        guard table.key == NveModuleTables.Svg.key,
              table.words >= NveModuleTables.Svg.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row, resourcePayload: resourcePayload)
    }

    /// Decodes row `row` from a validated `nve.svg` `TableReader`, borrowing its
    /// `nve.res.svg_picture` payload bytes without copying via `resourcePayload`.
    public static func decode(
        table: TableReader,
        row: Int,
        resourcePayload: (UInt32, (UnsafeRawBufferPointer) -> NveSvgModel?) -> NveSvgModel?
    ) -> NveSvgModel? {
        guard table.key == NveModuleTables.Svg.key,
              table.words >= NveModuleTables.Svg.words,
              let pictureId = table.resource(row, NveModuleTables.Svg.picture),
              pictureId != 0,
              let mirror = table.bool(row, NveModuleTables.Svg.mirrorDirectional)
        else { return nil }
        let tint = table.color(row, NveModuleTables.Svg.tint)
        return resourcePayload(pictureId) { raw in
            decode(pictureBytes: raw, tint: tint, mirrorDirectional: mirror)
        }
    }

    /// Decodes the `nve.svg` table row attached to `node` in `reader`, fetching its `nve.res.svg_picture`
    /// bytes via `resourcePayload`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        resourcePayload: (UInt32) -> Data?
    ) -> NveSvgModel? {
        decode(reader: reader, node: node) { rid, consume in
            guard let payload = resourcePayload(rid) else { return nil }
            return payload.withUnsafeBytes(consume)
        }
    }

    /// Decodes the `nve.svg` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int,
        resourcePayload: (UInt32) -> Data?
    ) -> NveSvgModel? {
        decode(reader: reader, table: table, node: node) { rid, consume in
            guard let payload = resourcePayload(rid) else { return nil }
            return payload.withUnsafeBytes(consume)
        }
    }

    /// Decodes row `row` from a validated `nve.svg` `TableReader`.
    public static func decode(
        table: TableReader,
        row: Int,
        resourcePayload: (UInt32) -> Data?
    ) -> NveSvgModel? {
        decode(table: table, row: row) { rid, consume in
            guard let payload = resourcePayload(rid) else { return nil }
            return payload.withUnsafeBytes(consume)
        }
    }
}

private struct ShapeCollector: NveSvgPictureSink {
    var viewBox = NveSvgViewBox(x: 0, y: 0, width: 0, height: 0)
    var shapes: [NveSvgShape] = []
    var pendingCommands: [NveSvgPathCommand] = []
    var failed = false

    mutating func onHeader(
        contentHashLo: UInt32,
        contentHashHi: UInt32,
        viewBoxX: Float,
        viewBoxY: Float,
        viewBoxWidth: Float,
        viewBoxHeight: Float
    ) {
        viewBox = NveSvgViewBox(x: viewBoxX, y: viewBoxY, width: viewBoxWidth, height: viewBoxHeight)
    }

    mutating func onMoveTo(x: Float, y: Float) {
        appendCommand(.moveTo(x: x, y: y))
    }

    mutating func onLineTo(x: Float, y: Float) {
        appendCommand(.lineTo(x: x, y: y))
    }

    mutating func onQuadTo(cx: Float, cy: Float, x: Float, y: Float) {
        appendCommand(.quadTo(cx: cx, cy: cy, x: x, y: y))
    }

    mutating func onCubicTo(c1x: Float, c1y: Float, c2x: Float, c2y: Float, x: Float, y: Float) {
        appendCommand(.cubicTo(c1x: c1x, c1y: c1y, c2x: c2x, c2y: c2y, x: x, y: y))
    }

    mutating func onClose() {
        appendCommand(.close)
    }

    mutating func onPaintPath(flags: UInt32, fill: UInt32, stroke: UInt32, strokeWidth: Float) {
        guard !failed else { return }
        guard (flags & ~NveSvgModel.allPaintFlags) == 0,
              shapes.count < NveSvgModel.maxShapes,
              strokeWidth.isFinite, strokeWidth >= 0,
              let decodedFill = decodePaint(
                  flags: flags,
                  presentBit: NveSvgModel.paintFillFlag,
                  currentColorBit: NveSvgModel.paintFillCurrentColorFlag,
                  word: fill
              ),
              let decodedStroke = decodePaint(
                  flags: flags,
                  presentBit: NveSvgModel.paintStrokeFlag,
                  currentColorBit: NveSvgModel.paintStrokeCurrentColorFlag,
                  word: stroke
              )
        else {
            failed = true
            return
        }
        let rule: NveSvgFillRule = (flags & NveSvgModel.paintEvenOddFlag) != 0 ? .evenOdd : .nonZero
        shapes.append(NveSvgShape(
            commands: pendingCommands,
            fill: decodedFill,
            stroke: decodedStroke,
            strokeWidth: strokeWidth,
            fillRule: rule
        ))
        pendingCommands.removeAll(keepingCapacity: true)
    }

    private mutating func appendCommand(_ cmd: NveSvgPathCommand) {
        guard !failed else { return }
        guard pendingCommands.count < NveSvgModel.maxCommandsPerShape else {
            failed = true
            return
        }
        pendingCommands.append(cmd)
    }

    /// Returns `nil` when invalid/non-canonical, `.some(nil)` when absent, `.some(paint)` when present.
    private func decodePaint(
        flags: UInt32,
        presentBit: UInt32,
        currentColorBit: UInt32,
        word: UInt32
    ) -> NveSvgPaint?? {
        let isPresent = (flags & presentBit) != 0
        let isCurrent = (flags & currentColorBit) != 0
        if !isPresent {
            guard !isCurrent, word == 0 else { return nil }
            return .some(nil)
        }
        if isCurrent {
            guard (word & 0x00FF_FFFF) == 0 else { return nil }
            return .some(.currentColor(alpha: UInt8(truncatingIfNeeded: word >> 24)))
        }
        return .some(.color(Rgba(packed: word)))
    }
}
