import Foundation
import NveHost
import SwiftUI

/// SwiftUI renderer for flat `nve.res.svg_picture` bytes (`nve.svg`): the generated
/// `NveHost.NveSvgPicture` decoder replayed onto SwiftUI `Path`s, filled with
/// `FillStyle(eoFill:)` and stroked with round caps / joins in a `GraphicsContext`.
///
/// Mirrors `nve_svg::view_box_transform` (uniform `xMidYMid meet`) and `nve_svg::Paint::resolve`
/// (a tint reaches only `currentColor` paints, keeps their opacity, never adds a paint).
public enum NveSvgPictureRenderer {
    /// `PaintPath.flags` bits (`nve_svg::PAINT_*`).
    public static let paintFill: UInt32 = 1 << 0
    public static let paintStroke: UInt32 = 1 << 1
    public static let paintEvenOdd: UInt32 = 1 << 2
    public static let paintFillCurrentColor: UInt32 = 1 << 3
    public static let paintStrokeCurrentColor: UInt32 = 1 << 4

    /// `nve_svg::Paint::resolve` on packed RGBA: a `currentColor` paint (`untinted` is black at its
    /// opacity) takes `tint.rgb` at `(tint.a * opacity + 127) / 255`; fixed colors never change.
    public static func resolvePaint(_ untinted: UInt32, currentColor: Bool, tint: UInt32?) -> UInt32 {
        guard currentColor, let tint else { return untinted }
        let alpha = ((tint >> 24) * (untinted >> 24) + 127) / 255
        return (tint & 0x00FF_FFFF) | alpha << 24
    }

    /// `(scale, offsetX, offsetY)` mapping the `viewBox` (from a validated header: finite, with a
    /// positive extent) into `(0, 0, width, height)`; `nil` when nothing can be drawn.
    public static func viewBoxTransform(
        viewBox vb: (x: Float, y: Float, width: Float, height: Float),
        width: Float,
        height: Float
    ) -> (scale: Float, offsetX: Float, offsetY: Float)? {
        guard width.isFinite, height.isFinite, width > 0, height > 0, vb.width > 1e-6, vb.height > 1e-6 else { return nil }
        let scale = min(width / vb.width, height / vb.height)
        guard scale.isFinite, scale > 0 else { return nil }
        return (scale, (width - vb.width * scale) * 0.5 - vb.x * scale, (height - vb.height * scale) * 0.5 - vb.y * scale)
    }

    /// Validates `raw` and paints it into `bounds` of `context`; `tint` (packed
    /// `r | g << 8 | b << 16 | a << 24`) is the CSS `color` of its `currentColor` paints
    /// (`resolvePaint`). Returns `false` (nothing drawn) for empty, malformed, or
    /// undrawable pictures.
    @discardableResult
    public static func draw(
        _ raw: UnsafeRawBufferPointer,
        into context: GraphicsContext,
        in bounds: CGRect,
        tint: UInt32? = nil
    ) -> Bool {
        guard NveSvgPicture.validate(raw) == nil,
              bounds.origin.x.isFinite, bounds.origin.y.isFinite
        else { return false }
        var sink = PathSink(ctx: context, bounds: bounds, tint: tint)
        NveSvgPicture.streamValidated(raw, into: &sink)
        return sink.drawable
    }

    /// Convenience overload for byte arrays.
    @discardableResult
    public static func draw(_ bytes: [UInt8], into context: GraphicsContext, in bounds: CGRect, tint: UInt32? = nil) -> Bool {
        bytes.withUnsafeBytes { draw($0, into: context, in: bounds, tint: tint) }
    }
}

/// Maps the `viewBox` into `bounds` on the header (delivered before any op), then accumulates one
/// SwiftUI `Path` per shape and paints it on `PaintPath`. Segments outside an open figure (path
/// start, after `Close`) start at the current point, as SVG defines it.
private struct PathSink: NveSvgPictureSink {
    var ctx: GraphicsContext
    let bounds: CGRect
    let tint: UInt32?
    var drawable = false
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
    ) {
        guard let t = NveSvgPictureRenderer.viewBoxTransform(
            viewBox: (viewBoxX, viewBoxY, viewBoxWidth, viewBoxHeight),
            width: Float(bounds.width), height: Float(bounds.height)
        ) else { return }
        drawable = true
        ctx.clip(to: Path(bounds))
        ctx.translateBy(x: bounds.minX + CGFloat(t.offsetX), y: bounds.minY + CGFloat(t.offsetY))
        ctx.scaleBy(x: CGFloat(t.scale), y: CGFloat(t.scale))
    }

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
        guard drawable, !path.isEmpty else { return }
        typealias R = NveSvgPictureRenderer
        let fill = R.resolvePaint(fill, currentColor: flags & R.paintFillCurrentColor != 0, tint: tint)
        let stroke = R.resolvePaint(stroke, currentColor: flags & R.paintStrokeCurrentColor != 0, tint: tint)
        if flags & R.paintFill != 0, let c = Self.color(fill) {
            ctx.fill(path, with: .color(c), style: FillStyle(eoFill: flags & R.paintEvenOdd != 0))
        }
        if flags & R.paintStroke != 0, strokeWidth > 0, let c = Self.color(stroke) {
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
