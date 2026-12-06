import CoreGraphics
import Foundation
import NativeViewGaugeApple
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI

/// SwiftUI `PaintComponent` leaf realizing `nv.gauge` nodes via `NvGaugeModel` (`NativeViewGaugeApple`).
public final class NvGaugePaintComponent: NvSwiftUIPaintComponent, Sendable {
    public static let defaultTextColor = NvColor(Rgba(r: 0, g: 0, b: 0, a: 255))!
    public var tableKey: Key64 { NvGaugeTables.Gauge.key }

    public init() {}

    public func paint(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        guard let model = NvGaugeModel.decode(
            table: paintContext.table,
            row: paintContext.rowIndex,
            resolveText: { paintContext.tables.scene.text($0) }
        ) else { return }
        let inherited = paintContext.tables.textStyle(paintContext.nodeIndex).color ?? Self.defaultTextColor

        if paintContext.cornerRadius > 0 {
            var clipped = context
            clipped.clip(to: Path(roundedRect: paintContext.rect, cornerRadius: paintContext.cornerRadius))
            Self.draw(model, in: paintContext.rect, inheritedTextColor: inherited, into: &clipped)
        } else {
            Self.draw(model, in: paintContext.rect, inheritedTextColor: inherited, into: &context)
        }
    }

    /// Paints a decoded `NvGaugeModel` directly into `rect` of `context`.
    public static func draw(
        _ model: NvGaugeModel,
        in rect: CGRect,
        inheritedTextColor: NvColor = defaultTextColor,
        into context: inout GraphicsContext
    ) {
        let w = rect.width
        let h = rect.height
        guard w.isFinite, h.isFinite, w > 0, h > 0 else { return }

        let frac = model.normalizedFraction
        let fg = NvColor(model.tint) ?? inheritedTextColor
        let fgColor = NvSceneRenderer.color(fg) ?? .clear
        let trackColor = Color(.sRGB, red: fg.red, green: fg.green, blue: fg.blue, opacity: max(fg.alpha * 0.2, 24.0 / 255.0))

        switch model.style {
        case .circular, .circularCapacity:
            let diameter = min(w, h)
            let strokeW = min(min(max(diameter * 0.14, 2.0), 12.0), diameter * 0.45)
            let radius = (diameter - strokeW) * 0.5
            guard radius > 0 else { return }
            let center = CGPoint(x: rect.midX, y: rect.midY)
            let ringStyle = StrokeStyle(lineWidth: strokeW, lineCap: .round)

            var trackPath = Path()
            trackPath.addArc(center: center, radius: radius, startAngle: .degrees(0), endAngle: .degrees(360), clockwise: false)
            context.stroke(trackPath, with: .color(trackColor), style: ringStyle)

            if frac > 0 {
                var arcPath = Path()
                arcPath.addArc(
                    center: center,
                    radius: radius,
                    startAngle: .degrees(-90),
                    endAngle: .degrees(-90 + frac * 360.0),
                    clockwise: false
                )
                context.stroke(arcPath, with: .color(fgColor), style: ringStyle)
            }

            if !model.valueText.isEmpty {
                let fontSize = min(max(diameter * 0.25, 8.0), 28.0)
                let resolved = context.resolve(
                    Text(model.valueText)
                        .font(.system(size: fontSize, weight: .semibold))
                        .foregroundColor(NvSceneRenderer.color(inheritedTextColor) ?? .black)
                )
                context.draw(resolved, at: center, anchor: .center)
            }

        case .linear, .linearCapacity:
            let barH: CGFloat = h <= 12.0 ? h : 8.0
            let y = rect.minY + (h - barH) * 0.5
            let r = min(barH * 0.5, w * 0.5)
            let trackRect = CGRect(x: rect.minX, y: y, width: w, height: barH)
            let trackPath = Path(roundedRect: trackRect, cornerRadius: r)
            context.fill(trackPath, with: .color(trackColor))

            if frac > 0 {
                let fillW = w * CGFloat(frac)
                let fillRect = CGRect(x: rect.minX, y: y, width: fillW, height: barH)
                var barCtx = context
                barCtx.clip(to: trackPath)
                barCtx.fill(Path(roundedRect: fillRect, cornerRadius: r), with: .color(fgColor))
            }
        }
    }
}
