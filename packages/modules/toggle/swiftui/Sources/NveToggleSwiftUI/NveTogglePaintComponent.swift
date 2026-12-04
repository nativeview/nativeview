import CoreGraphics
import Foundation
import NveHost
import NveSwiftUI
import NveToggleApple
import SwiftUI

/// SwiftUI `PaintComponent` leaf realizing `nve.toggle` nodes via `NveToggleModel` (`NveToggleApple`).
///
/// Paints a rounded capsule track and circular thumb when the node has no visual fallback children
/// (ignoring `display: none` and hidden form inputs so `nve-ui::Switch` children render seamlessly).
public final class NveTogglePaintComponent: NveSwiftUIPaintComponent, Sendable {
    public var tableKey: Key64 { NveToggleTables.Toggle.key }

    public init() {}

    public func paint(_ paintContext: NveSwiftUIPaintContext, into context: inout GraphicsContext) {
        if hasVisualChildren(paintContext.tables, nodeIndex: paintContext.nodeIndex) {
            return
        }
        guard let model = NveToggleModel.decode(
            table: paintContext.table,
            row: paintContext.rowIndex,
            resolveText: { paintContext.tables.scene.text($0) }
        ) else { return }

        if paintContext.cornerRadius > 0 {
            var clipped = context
            clipped.clip(to: Path(roundedRect: paintContext.rect, cornerRadius: paintContext.cornerRadius))
            Self.draw(model, in: paintContext.rect, into: &clipped)
        } else {
            Self.draw(model, in: paintContext.rect, into: &context)
        }
    }

    /// Paints a decoded `NveToggleModel` directly into `rect` of `context`.
    public static func draw(_ model: NveToggleModel, in rect: CGRect, into context: inout GraphicsContext) {
        let w = rect.width
        let h = rect.height
        guard w.isFinite, h.isFinite, w > 0, h > 0 else { return }

        let trackH = min(h, w / 1.5)
        let trackW = min(trackH * 1.8, w)
        guard trackH > 0, trackW > 0 else { return }

        let ox = rect.minX + (w - trackW) * 0.5
        let oy = rect.minY + (h - trackH) * 0.5
        let radius = trackH * 0.5

        let trackRgba: Rgba
        if model.checked {
            let base = model.tint ?? Rgba(r: 0, g: 122, b: 255, a: 255)
            let alpha = model.disabled ? base.a / 2 : base.a
            trackRgba = Rgba(r: base.r, g: base.g, b: base.b, a: alpha)
        } else {
            trackRgba = Rgba(r: 142, g: 142, b: 147, a: model.disabled ? 48 : 96)
        }

        let trackRect = CGRect(x: ox, y: oy, width: trackW, height: trackH)
        context.fill(
            Path(roundedRect: trackRect, cornerRadius: radius),
            with: .color(NveSceneRenderer.color(NveColor(trackRgba)) ?? .clear)
        )

        let inset = min(min(max(trackH * 0.1, 1.5), 3.0), trackH * 0.4)
        let thumbR = max(trackH * 0.5 - inset, 1.0)
        let thumbCx = model.checked ? (ox + trackW - inset - thumbR) : (ox + inset + thumbR)
        let thumbCy = oy + trackH * 0.5
        let thumbRect = CGRect(x: thumbCx - thumbR, y: thumbCy - thumbR, width: thumbR * 2, height: thumbR * 2)
        let thumbAlpha: UInt8 = model.disabled ? 180 : 255
        context.fill(
            Path(ellipseIn: thumbRect),
            with: .color(NveSceneRenderer.color(NveColor(Rgba(r: 255, g: 255, b: 255, a: thumbAlpha))) ?? .clear)
        )
    }

    private func hasVisualChildren(_ tables: NveRuntimeTables, nodeIndex: Int) -> Bool {
        guard let kids = tables.scene.children(of: nodeIndex) else { return false }
        let tiTable = tables.scene.table(key: NveTables.TextInput.key)
        for raw in kids {
            guard let childIdx = tables.scene.index(of: NodeId(raw: raw)) else { continue }
            if tables.isDisplayNone(childIdx) { continue }
            if let tiTable,
               let tiRow = tiTable.row(ofNode: childIdx),
               tiTable.bits(tiRow, NveTables.TextInput.inputKind) == NveInputKind.hidden.rawValue
            { continue }
            return true
        }
        return false
    }
}
