#if canImport(SwiftUI)
import NveHost
import SwiftUI

/// Concrete SwiftUI vector renderer for a decoded `NveSvgModel`.
///
/// Builds real SwiftUI `Path`s scaled via uniform `xMidYMid meet` aspect-fit from `model.viewBox`
/// into the view's frame, honoring even-odd vs non-zero winding fills, fixed vs `currentColor`
/// paints (with optional adaptive `tintOverride`), round stroke caps/joins, and RTL directional
/// mirroring — with zero `AnyView` type erasure.
public struct NveSvgPathView: View {
    public nonisolated let model: NveSvgModel
    public nonisolated let tintOverride: Color?

    @Environment(\.layoutDirection) private var layoutDirection

    public nonisolated init(model: NveSvgModel, tintOverride: Color? = nil) {
        self.model = model
        self.tintOverride = tintOverride
    }

    public var body: some View {
        ZStack {
            ForEach(0..<model.shapes.count, id: \.self) { index in
                shapeLayer(model.shapes[index])
            }
        }
        .scaleEffect(x: (model.mirrorDirectional && layoutDirection == .rightToLeft) ? -1 : 1, y: 1)
    }

    @ViewBuilder
    private func shapeLayer(_ shape: NveSvgShape) -> some View {
        if let fill = shape.fill {
            NveSvgSubpathShape(commands: shape.commands, viewBox: model.viewBox)
                .fill(
                    resolvedColor(for: fill),
                    style: FillStyle(eoFill: shape.fillRule == .evenOdd)
                )
        }
        if let stroke = shape.stroke, shape.strokeWidth.isFinite, shape.strokeWidth > 0 {
            NveSvgStrokedSubpathShape(
                commands: shape.commands,
                viewBox: model.viewBox,
                strokeWidth: shape.strokeWidth
            )
            .fill(resolvedColor(for: stroke))
        }
    }

    private func resolvedColor(for paint: NveSvgPaint) -> Color {
        switch paint {
        case .color(let fixed):
            return Self.srgbColor(fixed)
        case .currentColor(let alpha):
            if let tintOverride {
                return tintOverride.opacity(Double(alpha) / 255.0)
            }
            return Self.srgbColor(paint.resolve(tint: model.tint))
        }
    }

    private static func srgbColor(_ rgba: Rgba) -> Color {
        Color(
            .sRGB,
            red: Double(rgba.r) / 255.0,
            green: Double(rgba.g) / 255.0,
            blue: Double(rgba.b) / 255.0,
            opacity: Double(rgba.a) / 255.0
        )
    }

    /// Builds a SwiftUI `Path` for `commands` mapped from `viewBox` into `rect` via `xMidYMid meet`.
    public nonisolated static func buildPath(
        commands: [NveSvgPathCommand],
        viewBox: NveSvgViewBox,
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

        let scale = CGFloat(xform.scale)
        let ox = CGFloat(xform.offsetX)
        let oy = CGFloat(xform.offsetY)

        @inline(__always)
        func pt(_ x: Float, _ y: Float) -> CGPoint {
            CGPoint(x: CGFloat(x) * scale + ox, y: CGFloat(y) * scale + oy)
        }

        var path = Path()
        for cmd in commands {
            switch cmd {
            case let .moveTo(x, y):
                path.move(to: pt(x, y))
            case let .lineTo(x, y):
                path.addLine(to: pt(x, y))
            case let .quadTo(cx, cy, x, y):
                path.addQuadCurve(to: pt(x, y), control: pt(cx, cy))
            case let .cubicTo(c1x, c1y, c2x, c2y, x, y):
                path.addCurve(to: pt(x, y), control1: pt(c1x, c1y), control2: pt(c2x, c2y))
            case .close:
                path.closeSubpath()
            }
        }
        return path
    }
}

private struct NveSvgSubpathShape: Shape {
    let commands: [NveSvgPathCommand]
    let viewBox: NveSvgViewBox

    func path(in rect: CGRect) -> Path {
        NveSvgPathView.buildPath(commands: commands, viewBox: viewBox, in: rect)
    }
}

private struct NveSvgStrokedSubpathShape: Shape {
    let commands: [NveSvgPathCommand]
    let viewBox: NveSvgViewBox
    let strokeWidth: Float

    func path(in rect: CGRect) -> Path {
        guard strokeWidth.isFinite, strokeWidth > 0,
              let xform = viewBox.aspectFitTransform(
                  dstX: Float(rect.minX),
                  dstY: Float(rect.minY),
                  dstWidth: Float(rect.width),
                  dstHeight: Float(rect.height)
              )
        else { return Path() }
        let base = NveSvgPathView.buildPath(commands: commands, viewBox: viewBox, in: rect)
        guard !base.isEmpty else { return base }
        let scaledWidth = CGFloat(strokeWidth * xform.scale)
        guard scaledWidth.isFinite, scaledWidth > 0 else { return Path() }
        return base.strokedPath(StrokeStyle(lineWidth: scaledWidth, lineCap: .round, lineJoin: .round))
    }
}
#endif
