import Foundation
import NativeViewCanvasApple
import NativeViewCanvasSwiftUI
import NativeViewHost

/// Flat little-endian `u32`-word `nv.res.draw_list` encoder using the single-source opcodes
/// exported by `NativeViewCanvasSwiftUI.NvDrawListRenderer`.
public struct DrawListEncoder: Sendable {
    private var words: [UInt32] = [0]
    private var opCount: UInt32 = 0

    public init(capacityWords: Int = 128) {
        words.reserveCapacity(max(1, capacityWords))
    }

    private mutating func pushU32(_ v: UInt32) { words.append(v) }
    private mutating func pushF32(_ v: Float) { words.append(v.bitPattern) }

    public mutating func clear(_ rgba: UInt32) {
        pushU32(NvDrawListRenderer.opClear)
        pushU32(rgba)
        opCount += 1
    }

    public mutating func fillRect(_ x: Float, _ y: Float, _ w: Float, _ h: Float, _ rgba: UInt32) {
        pushU32(NvDrawListRenderer.opFillRect)
        pushF32(x)
        pushF32(y)
        pushF32(w)
        pushF32(h)
        pushU32(rgba)
        opCount += 1
    }

    public mutating func fillRoundedRect(
        _ x: Float,
        _ y: Float,
        _ w: Float,
        _ h: Float,
        _ radius: Float,
        _ rgba: UInt32
    ) {
        pushU32(NvDrawListRenderer.opFillRoundedRect)
        pushF32(x)
        pushF32(y)
        pushF32(w)
        pushF32(h)
        pushF32(max(0.0, radius))
        pushU32(rgba)
        opCount += 1
    }

    public mutating func fillCircle(_ cx: Float, _ cy: Float, _ radius: Float, _ rgba: UInt32) {
        pushU32(NvDrawListRenderer.opFillCircle)
        pushF32(cx)
        pushF32(cy)
        pushF32(max(0.0, radius))
        pushU32(rgba)
        opCount += 1
    }

    public mutating func strokeLine(
        _ x0: Float,
        _ y0: Float,
        _ x1: Float,
        _ y1: Float,
        _ width: Float,
        _ rgba: UInt32
    ) {
        pushU32(NvDrawListRenderer.opStrokeLine)
        pushF32(x0)
        pushF32(y0)
        pushF32(x1)
        pushF32(y1)
        pushF32(max(0.0, width))
        pushU32(rgba)
        opCount += 1
    }

    public mutating func strokePolyline(_ points: [(Float, Float)], _ width: Float, _ rgba: UInt32) {
        pushU32(NvDrawListRenderer.opStrokePolyline)
        pushF32(max(0.0, width))
        pushU32(rgba)
        pushU32(UInt32(points.count))
        for (px, py) in points {
            pushF32(px)
            pushF32(py)
        }
        opCount += 1
    }

    public mutating func clipRect(_ x: Float, _ y: Float, _ w: Float, _ h: Float) {
        pushU32(NvDrawListRenderer.opClipRect)
        pushF32(x)
        pushF32(y)
        pushF32(w)
        pushF32(h)
        opCount += 1
    }

    public mutating func restoreClip() {
        pushU32(NvDrawListRenderer.opRestoreClip)
        opCount += 1
    }

    /// Finishes encoding into a validated flat-word `nv.res.draw_list` byte payload and metrics.
    public func finish() -> (bytes: [UInt8], metrics: DrawListMetrics) {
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
        let metrics = DrawListMetrics(
            opCount: opCount,
            wordCount: outWords.count,
            byteCount: bytes.count
        )
        return (bytes, metrics)
    }
}
