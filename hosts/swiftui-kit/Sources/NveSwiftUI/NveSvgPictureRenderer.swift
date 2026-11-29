import Foundation
import NveHost
import SwiftUI

/// SwiftUI renderer for flat `nve.res.svg_picture` bytes (`nve.svg`): the generated
/// `NveHost.NveSvgPicture` decoder replayed onto SwiftUI `Path`s, filled with
/// `FillStyle(eoFill:)` and stroked with round caps / joins in a `GraphicsContext`.
///
/// Mirrors `nve_svg::view_box_transform` (uniform `xMidYMid meet`) and
/// `VectorShape::effective_colors` (a tint recolors the paints a shape has, never adds one).
public enum NveSvgPictureRenderer {
    /// `PaintPath.flags` bits (`nve_svg::PAINT_*`).
    public static let paintFill: UInt32 = 1 << 0
    public static let paintStroke: UInt32 = 1 << 1
    public static let paintEvenOdd: UInt32 = 1 << 2

    /// `(scale, offsetX, offsetY)` mapping the `viewBox` into `(0, 0, width, height)`; `nil` when
    /// nothing can be drawn.
    public static func viewBoxTransform(
        viewBox: (x: Float, y: Float, width: Float, height: Float),
        width: Float,
        height: Float
    ) -> (scale: Float, offsetX: Float, offsetY: Float)? {
        let vx = viewBox.x.isFinite ? viewBox.x : 0
        let vy = viewBox.y.isFinite ? viewBox.y : 0
        let vw = viewBox.width.isFinite && viewBox.width > 0 ? viewBox.width : 24
        let vh = viewBox.height.isFinite && viewBox.height > 0 ? viewBox.height : 24
        guard width.isFinite, height.isFinite, width > 0, height > 0, vw > 1e-6, vh > 1e-6 else { return nil }
        let scale = min(width / vw, height / vh)
        guard scale.isFinite, scale > 0 else { return nil }
        return (scale, (width - vw * scale) * 0.5 - vx * scale, (height - vh * scale) * 0.5 - vy * scale)
    }

    /// Validates `raw` and paints it into `bounds` of `context`, recolored by `tint` (packed
    /// `r | g << 8 | b << 16 | a << 24`). Returns `false` (nothing drawn) for empty, malformed, or
    /// undrawable pictures.
    @discardableResult
    public static func draw(
        _ raw: UnsafeRawBufferPointer,
        into context: inout GraphicsContext,
        in bounds: CGRect,
        tint: UInt32? = nil
    ) -> Bool {
        guard NveSvgPicture.validate(raw) == nil,
              bounds.origin.x.isFinite, bounds.origin.y.isFinite
        else { return false }
        var header = HeaderSink()
        NveSvgPicture.streamValidated(raw, into: &header)
        guard let t = viewBoxTransform(
            viewBox: header.viewBox, width: Float(bounds.width), height: Float(bounds.height)
        ) else { return false }
        var ctx = context
        ctx.clip(to: Path(bounds))
        ctx.translateBy(x: bounds.minX + CGFloat(t.offsetX), y: bounds.minY + CGFloat(t.offsetY))
        ctx.scaleBy(x: CGFloat(t.scale), y: CGFloat(t.scale))
        var sink = PathSink(ctx: ctx, tint: tint)
        NveSvgPicture.streamValidated(raw, into: &sink)
        return true
    }

    /// Convenience overload for byte arrays.
    @discardableResult
    public static func draw(_ bytes: [UInt8], into context: inout GraphicsContext, in bounds: CGRect, tint: UInt32? = nil) -> Bool {
        bytes.withUnsafeBytes { draw($0, into: &context, in: bounds, tint: tint) }
    }
}

/// Reads only the picture header (`viewBox`); `streamValidated` delivers it before any op.
private struct HeaderSink: NveSvgPictureSink {
    var viewBox: (x: Float, y: Float, width: Float, height: Float) = (0, 0, 0, 0)

    mutating func onHeader(
        contentHashLo: UInt32, contentHashHi: UInt32,
        viewBoxX: Float, viewBoxY: Float, viewBoxWidth: Float, viewBoxHeight: Float
    ) {
        viewBox = (viewBoxX, viewBoxY, viewBoxWidth, viewBoxHeight)
    }
    mutating func onMoveTo(x: Float, y: Float) {}
    mutating func onLineTo(x: Float, y: Float) {}
    mutating func onQuadTo(cx: Float, cy: Float, x: Float, y: Float) {}
    mutating func onCubicTo(c1x: Float, c1y: Float, c2x: Float, c2y: Float, x: Float, y: Float) {}
    mutating func onClose() {}
    mutating func onPaintPath(flags: UInt32, fill: UInt32, stroke: UInt32, strokeWidth: Float) {}
}

/// Accumulates one SwiftUI `Path` per shape and paints it on `PaintPath`. Segments outside an open
/// figure (path start, after `Close`) start at the current point, as SVG defines it.
private struct PathSink: NveSvgPictureSink {
    let ctx: GraphicsContext
    let tint: UInt32?
    var path = Path()
    var open = false
    var start = CGPoint.zero
    var current = CGPoint.zero

    private mutating func ensureOpen() {
        guard !open else { return }
        open = true
        start = current
        path.move(to: current)
    }

    mutating func onHeader(
        contentHashLo: UInt32, contentHashHi: UInt32,
        viewBoxX: Float, viewBoxY: Float, viewBoxWidth: Float, viewBoxHeight: Float
    ) {}

    mutating func onMoveTo(x: Float, y: Float) {
        current = CGPoint(x: CGFloat(x), y: CGFloat(y))
        start = current
        open = true
        path.move(to: current)
    }

    mutating func onLineTo(x: Float, y: Float) {
        ensureOpen()
        current = CGPoint(x: CGFloat(x), y: CGFloat(y))
        path.addLine(to: current)
    }

    mutating func onQuadTo(cx: Float, cy: Float, x: Float, y: Float) {
        ensureOpen()
        current = CGPoint(x: CGFloat(x), y: CGFloat(y))
        path.addQuadCurve(to: current, control: CGPoint(x: CGFloat(cx), y: CGFloat(cy)))
    }

    mutating func onCubicTo(c1x: Float, c1y: Float, c2x: Float, c2y: Float, x: Float, y: Float) {
        ensureOpen()
        current = CGPoint(x: CGFloat(x), y: CGFloat(y))
        path.addCurve(
            to: current,
            control1: CGPoint(x: CGFloat(c1x), y: CGFloat(c1y)),
            control2: CGPoint(x: CGFloat(c2x), y: CGFloat(c2y))
        )
    }

    mutating func onClose() {
        guard open else { return }
        path.closeSubpath()
        open = false
        current = start
    }

    mutating func onPaintPath(flags: UInt32, fill: UInt32, stroke: UInt32, strokeWidth: Float) {
        defer {
            path = Path()
            open = false
            current = .zero
        }
        guard !path.isEmpty else { return }
        if flags & NveSvgPictureRenderer.paintFill != 0, let c = Self.color(tint ?? fill) {
            ctx.fill(path, with: .color(c), style: FillStyle(eoFill: flags & NveSvgPictureRenderer.paintEvenOdd != 0))
        }
        if flags & NveSvgPictureRenderer.paintStroke != 0, strokeWidth > 0, let c = Self.color(tint ?? stroke) {
            ctx.stroke(
                path, with: .color(c),
                style: StrokeStyle(lineWidth: CGFloat(strokeWidth), lineCap: .round, lineJoin: .round)
            )
        }
    }

    private static func color(_ packed: UInt32) -> Color? {
        NveSceneRenderer.color(NveColor(Rgba(packed: packed)))
    }
}
