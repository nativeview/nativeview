#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI

/// Concrete SwiftUI vector renderer for a decoded `NvSvgModel`.
///
/// Builds real SwiftUI `Path`s scaled via uniform `xMidYMid meet` aspect-fit from `model.viewBox`
/// into the view's frame, honoring even-odd vs non-zero winding fills, fixed vs `currentColor`
/// paints (with optional adaptive `tintOverride`), round stroke caps/joins, and RTL directional
/// mirroring — with zero `AnyView` type erasure.
public struct NvSvgPathView: View {
    public nonisolated let model: NvSvgModel
    public nonisolated let tintOverride: Color?

    @Environment(\.layoutDirection) private var layoutDirection

    public nonisolated init(model: NvSvgModel, tintOverride: Color? = nil) {
        self.model = model
        self.tintOverride = tintOverride
    }

    public var body: some View {
        ZStack {
            ForEach(0..<model.shapes.count, id: \.self) { index in
                shapeLayer(model.shapes[index])
            }
        }
        // Pin inner `Shape` layers to `.leftToRight` so SwiftUI's automatic RTL `Shape` mirroring
        // never flips non-directional graphics or cancels out our explicit `mirrorDirectional` flip.
        .environment(\.layoutDirection, .leftToRight)
        .scaleEffect(x: (model.mirrorDirectional && layoutDirection == .rightToLeft) ? -1 : 1, y: 1)
        .clipped()
    }

    @ViewBuilder
    private func shapeLayer(_ shape: NvSvgShape) -> some View {
        if !shape.commands.isEmpty {
            if let fill = shape.fill, let fillColor = resolvedColor(for: fill) {
                NvSvgSubpathShape(commands: shape.commands, viewBox: model.viewBox)
                    .fill(
                        fillColor,
                        style: FillStyle(eoFill: shape.fillRule == .evenOdd)
                    )
            }
            if let stroke = shape.stroke,
               shape.strokeWidth.isFinite,
               shape.strokeWidth > 0,
               let strokeColor = resolvedColor(for: stroke)
            {
                NvSvgStrokedSubpathShape(
                    commands: shape.commands,
                    viewBox: model.viewBox,
                    strokeWidth: shape.strokeWidth,
                    strokeCap: shape.strokeCap,
                    strokeJoin: shape.strokeJoin
                )
                .fill(strokeColor)
            }
        }
    }

    private func resolvedColor(for paint: NvSvgPaint) -> Color? {
        switch paint {
        case .color(let fixed), .gradient(let fixed):
            guard fixed.a != 0 else { return nil }
            return fixed.swiftUIColor
        case .currentColor(let alpha):
            guard alpha != 0 else { return nil }
            if let tintOverride {
                return tintOverride.opacity(Double(alpha) / 255.0)
            }
            let resolved = paint.resolve(tint: model.tint)
            guard resolved.a != 0 else { return nil }
            return resolved.swiftUIColor
        }
    }

    /// Builds a SwiftUI `Path` for `commands` mapped from `viewBox` into `rect` via `xMidYMid meet`.
    public nonisolated static func buildPath(
        commands: [NvSvgPathCommand],
        viewBox: NvSvgViewBox,
        in rect: CGRect
    ) -> Path {
        guard !commands.isEmpty,
              let xform = viewBox.aspectFitTransform(
                  dstX: Float(rect.minX),
                  dstY: Float(rect.minY),
                  dstWidth: Float(rect.width),
                  dstHeight: Float(rect.height)
              )
        else { return Path() }
        return buildPath(commands: commands, transform: xform)
    }

    /// Builds a SwiftUI `Path` for `commands` using a precomputed `(scale, offsetX, offsetY)` transform.
    internal nonisolated static func buildPath(
        commands: [NvSvgPathCommand],
        transform xform: (scale: Float, offsetX: Float, offsetY: Float)
    ) -> Path {
        guard !commands.isEmpty else { return Path() }

        let scale = CGFloat(xform.scale)
        let ox = CGFloat(xform.offsetX)
        let oy = CGFloat(xform.offsetY)

        @inline(__always)
        func pt(_ x: Float, _ y: Float) -> CGPoint {
            CGPoint(x: CGFloat(x) * scale + ox, y: CGFloat(y) * scale + oy)
        }

        var path = Path()
        var open = false
        var startX: Float = 0
        var startY: Float = 0
        var curX: Float = 0
        var curY: Float = 0

        @inline(__always)
        func ensureOpen() {
            if !open {
                path.move(to: pt(curX, curY))
                startX = curX
                startY = curY
                open = true
            }
        }

        for cmd in commands {
            switch cmd {
            case let .moveTo(x, y):
                path.move(to: pt(x, y))
                startX = x
                startY = y
                curX = x
                curY = y
                open = true
            case let .lineTo(x, y):
                ensureOpen()
                path.addLine(to: pt(x, y))
                curX = x
                curY = y
            case let .quadTo(cx, cy, x, y):
                ensureOpen()
                path.addQuadCurve(to: pt(x, y), control: pt(cx, cy))
                curX = x
                curY = y
            case let .cubicTo(c1x, c1y, c2x, c2y, x, y):
                ensureOpen()
                path.addCurve(to: pt(x, y), control1: pt(c1x, c1y), control2: pt(c2x, c2y))
                curX = x
                curY = y
            case .close:
                guard open else { continue }
                path.closeSubpath()
                curX = startX
                curY = startY
                open = false
            }
        }
        return path
    }
}

private struct NvSvgSubpathShape: Shape {
    let commands: [NvSvgPathCommand]
    let viewBox: NvSvgViewBox

    func path(in rect: CGRect) -> Path {
        NvSvgPathView.buildPath(commands: commands, viewBox: viewBox, in: rect)
    }
}

private struct NvSvgStrokedSubpathShape: Shape {
    let commands: [NvSvgPathCommand]
    let viewBox: NvSvgViewBox
    let strokeWidth: Float
    let strokeCap: NvSvgStrokeCap
    let strokeJoin: NvSvgStrokeJoin

    func path(in rect: CGRect) -> Path {
        guard !commands.isEmpty,
              strokeWidth.isFinite, strokeWidth > 0,
              let xform = viewBox.aspectFitTransform(
                  dstX: Float(rect.minX),
                  dstY: Float(rect.minY),
                  dstWidth: Float(rect.width),
                  dstHeight: Float(rect.height)
              )
        else { return Path() }
        let base = NvSvgPathView.buildPath(commands: commands, transform: xform)
        guard !base.isEmpty else { return base }
        let scaledWidth = CGFloat(strokeWidth * xform.scale)
        guard scaledWidth.isFinite, scaledWidth > 0 else { return Path() }
        let cap: CGLineCap = switch strokeCap {
        case .round: .round
        case .butt: .butt
        case .square: .square
        }
        let join: CGLineJoin = switch strokeJoin {
        case .round: .round
        case .miter: .miter
        case .bevel: .bevel
        }
        return base.strokedPath(StrokeStyle(lineWidth: scaledWidth, lineCap: cap, lineJoin: join))
    }
}
#endif
