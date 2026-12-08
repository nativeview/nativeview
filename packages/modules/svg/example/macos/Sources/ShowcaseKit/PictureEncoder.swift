import Foundation
import NativeViewHost
import NativeViewSvgApple

/// Flat little-endian `u32`-word `nv.res.svg_picture` encoder using single-source opcodes and
/// paint flags from `NativeViewSvgApple.NvSvgPicture`.
public struct SvgPictureEncoder: Sendable {
    private var words: [UInt32] = []
    private var opCount: UInt32 = 0
    private var shapeCount: Int = 0
    private var hasCurrentColor: Bool = false

    public init(viewBox: (x: Float, y: Float, width: Float, height: Float), contentHash: UInt64 = 1) {
        words.reserveCapacity(192)
        // Header (7 words = 28 bytes): opCount, hashLo, hashHi, vbX, vbY, vbW, vbH.
        words.append(0)
        words.append(UInt32(truncatingIfNeeded: contentHash))
        words.append(UInt32(truncatingIfNeeded: contentHash >> 32))
        words.append(viewBox.x.bitPattern)
        words.append(viewBox.y.bitPattern)
        words.append(max(1e-3, viewBox.width).bitPattern)
        words.append(max(1e-3, viewBox.height).bitPattern)
    }

    private mutating func pushU32(_ v: UInt32) { words.append(v) }
    private mutating func pushF32(_ v: Float) { words.append(v.bitPattern) }

    public mutating func moveTo(_ x: Float, _ y: Float) {
        pushU32(NvSvgPictureOpcode.moveTo.rawValue)
        pushF32(x)
        pushF32(y)
        opCount += 1
    }

    public mutating func lineTo(_ x: Float, _ y: Float) {
        pushU32(NvSvgPictureOpcode.lineTo.rawValue)
        pushF32(x)
        pushF32(y)
        opCount += 1
    }

    public mutating func quadTo(_ cx: Float, _ cy: Float, _ x: Float, _ y: Float) {
        pushU32(NvSvgPictureOpcode.quadTo.rawValue)
        pushF32(cx)
        pushF32(cy)
        pushF32(x)
        pushF32(y)
        opCount += 1
    }

    public mutating func cubicTo(
        _ c1x: Float,
        _ c1y: Float,
        _ c2x: Float,
        _ c2y: Float,
        _ x: Float,
        _ y: Float
    ) {
        pushU32(NvSvgPictureOpcode.cubicTo.rawValue)
        pushF32(c1x)
        pushF32(c1y)
        pushF32(c2x)
        pushF32(c2y)
        pushF32(x)
        pushF32(y)
        opCount += 1
    }

    public mutating func close() {
        pushU32(NvSvgPictureOpcode.close.rawValue)
        opCount += 1
    }

    public mutating func paintPath(
        flags: UInt32,
        fillRgba: UInt32 = 0,
        strokeRgba: UInt32 = 0,
        strokeWidth: Float = 0.0
    ) {
        let maskedFlags = flags & NvSvgPicture.allPaintFlags
        if (maskedFlags & (NvSvgPicture.paintFillCurrentColor | NvSvgPicture.paintStrokeCurrentColor)) != 0 {
            hasCurrentColor = true
        }
        pushU32(NvSvgPictureOpcode.paintPath.rawValue)
        pushU32(maskedFlags)
        pushU32(fillRgba)
        pushU32(strokeRgba)
        pushF32(max(0.0, strokeWidth))
        opCount += 1
        shapeCount += 1
    }

    public mutating func addRect(_ x: Float, _ y: Float, _ w: Float, _ h: Float) {
        moveTo(x, y)
        lineTo(x + w, y)
        lineTo(x + w, y + h)
        lineTo(x, y + h)
        close()
    }

    public mutating func addPolygon(_ pts: [(Float, Float)]) {
        guard let first = pts.first else { return }
        moveTo(first.0, first.1)
        for pt in pts.dropFirst() {
            lineTo(pt.0, pt.1)
        }
        close()
    }

    /// Appends a 4-cubic Bezier circle subpath (k = 0.55228475).
    public mutating func addCircle(cx: Float, cy: Float, radius r: Float) {
        let k: Float = 0.55228475 * r
        moveTo(cx + r, cy)
        cubicTo(cx + r, cy + k, cx + k, cy + r, cx, cy + r)
        cubicTo(cx - k, cy + r, cx - r, cy + k, cx - r, cy)
        cubicTo(cx - r, cy - k, cx - k, cy - r, cx, cy - r)
        cubicTo(cx + k, cy - r, cx + r, cy - k, cx + r, cy)
        close()
    }

    public mutating func addStar(cx: Float, cy: Float, outerR: Float, innerR: Float, points: Int) {
        var pts: [(Float, Float)] = []
        pts.reserveCapacity(points * 2)
        let step = Float.pi / Float(points)
        for i in 0 ..< (points * 2) {
            let r = i.isMultiple(of: 2) ? outerR : innerR
            let angle = -Float.pi * 0.5 + Float(i) * step
            pts.append((cx + r * cos(angle), cy + r * sin(angle)))
        }
        addPolygon(pts)
    }

    public func finish() -> (bytes: [UInt8], metrics: PictureMetrics) {
        var outWords = words
        outWords[0] = opCount
        var bytes: [UInt8] = []
        bytes.reserveCapacity(outWords.count * 4)
        for w in outWords {
            let le = w.littleEndian
            bytes.append(UInt8(truncatingIfNeeded: le))
            bytes.append(UInt8(truncatingIfNeeded: le >> 8))
            bytes.append(UInt8(truncatingIfNeeded: le >> 16))
            bytes.append(UInt8(truncatingIfNeeded: le >> 24))
        }
        let metrics = PictureMetrics(
            shapeCount: shapeCount,
            opCount: opCount,
            byteCount: bytes.count,
            hasCurrentColor: hasCurrentColor
        )
        return (bytes, metrics)
    }
}
