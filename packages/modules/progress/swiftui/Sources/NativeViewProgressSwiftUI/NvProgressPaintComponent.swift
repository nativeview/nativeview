import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewProgressApple
import NativeViewSwiftUI
import SwiftUI

/// SwiftUI `PaintComponent` leaf realizing `nv.progress` nodes via `NvProgressModel`
/// (`NativeViewProgressApple`).
public final class NvProgressPaintComponent: NvSwiftUIPaintComponent, Sendable {
    public static let defaultFallbackColor = NvColor(Rgba(r: 0, g: 0, b: 0, a: 255))!
    public var tableKey: Key64 { NvProgressTables.Progress.key }

    /// Optional pinned wall-clock timestamp (Unix seconds) for deterministic timer-interval rendering.
    public let fixedNowEpochS: Int64?

    public init(fixedNowEpochS: Int64? = nil) {
        self.fixedNowEpochS = fixedNowEpochS
    }

    public func isTimeVarying(tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> Bool {
        guard fixedNowEpochS == nil,
              let model = NvProgressModel.decode(table: table, row: rowIndex)
        else { return false }
        return model.hasTimerInterval
    }

    public func paint(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        guard let model = NvProgressModel.decode(table: paintContext.table, row: paintContext.rowIndex) else {
            return
        }
        let nowEpochS = fixedNowEpochS ?? Int64(Date().timeIntervalSince1970)
        let fgFallback = paintContext.tables.textStyle(paintContext.nodeIndex).color ?? Self.defaultFallbackColor

        if paintContext.cornerRadius > 0 {
            var clipped = context
            clipped.clip(to: Path(roundedRect: paintContext.rect, cornerRadius: paintContext.cornerRadius))
            Self.draw(model, at: nowEpochS, in: paintContext.rect, fallbackColor: fgFallback, into: &clipped)
        } else {
            Self.draw(model, at: nowEpochS, in: paintContext.rect, fallbackColor: fgFallback, into: &context)
        }
    }

    /// Paints a decoded `NvProgressModel` evaluated at `nowEpochS` directly into `rect`.
    public static func draw(
        _ model: NvProgressModel,
        at nowEpochS: Int64,
        in rect: CGRect,
        fallbackColor: NvColor = defaultFallbackColor,
        into context: inout GraphicsContext
    ) {
        let w = rect.width
        let h = rect.height
        guard w.isFinite, h.isFinite, w > 0, h > 0 else { return }

        let fg = NvColor(model.tint) ?? fallbackColor
        let fgColor = NvSceneRenderer.color(fg) ?? .clear
        let bgColor = Color(.sRGB, red: fg.red, green: fg.green, blue: fg.blue, opacity: max(fg.alpha * 0.2, 24.0 / 255.0))

        let barH: CGFloat = h <= 12.0 ? h : 8.0
        let top = rect.minY + (h - barH) * 0.5
        let rad = min(barH * 0.5, w * 0.5)
        let trackRect = CGRect(x: rect.minX, y: top, width: w, height: barH)
        let trackPath = Path(roundedRect: trackRect, cornerRadius: rad)
        context.fill(trackPath, with: .color(bgColor))

        let segment: (CGFloat, CGFloat)?
        if let frac = model.fraction(at: nowEpochS) {
            segment = frac > 0 ? (rect.minX, w * CGFloat(frac)) : nil
        } else {
            // Indeterminate centered capsule (35% width, parity with ProgressSkiaSystem).
            segment = (rect.minX + w * 0.325, w * 0.35)
        }

        if let (segX, segW) = segment, segW > 0 {
            var barCtx = context
            barCtx.clip(to: trackPath)
            let segRect = CGRect(x: segX, y: top, width: segW, height: barH)
            barCtx.fill(Path(roundedRect: segRect, cornerRadius: rad), with: .color(fgColor))
        }
    }
}
