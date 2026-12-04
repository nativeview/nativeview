import CoreGraphics
import Foundation
import NveChartsApple
import NveHost
import NveSwiftUI
import SwiftUI

/// SwiftUI `PaintComponent` leaf realizing `nve.chart` nodes via `NveChartSpecModel`,
/// `NveChartPalette` (`NveChartsApple`), and `NveChartCanvasRenderer`.
public final class NveChartPaintComponent: NveSwiftUIPaintComponent, Sendable {
    public var tableKey: Key64 { NveChartsTables.Chart.key }

    public init() {}

    public func paint(_ paintContext: NveSwiftUIPaintContext, into context: inout GraphicsContext) {
        let store = paintContext.store
        let scene = paintContext.tables.scene
        let table = paintContext.table
        let row = paintContext.rowIndex
        guard table.key == NveChartsTables.Chart.key,
              table.words >= NveChartsTables.Chart.words,
              let specId = table.resource(row, NveChartsTables.Chart.spec),
              specId != 0,
              let specBytes = store.flatResource(specId, kind: NveChartsTables.Chart.specResourceKind, in: scene),
              let spec = NveChartSpecModel.decode(bytes: specBytes)
        else { return }

        var palette = NveChartPalette.defaultDark
        if let paletteId = table.resource(row, NveChartsTables.Chart.palette),
           paletteId != 0,
           let palBytes = store.flatResource(paletteId, kind: NveChartsTables.Chart.paletteResourceKind, in: scene),
           let decoded = NveChartPalette.decode(bytes: palBytes)
        {
            palette = decoded
        }

        let title = table.str(row, NveChartsTables.Chart.title).flatMap { scene.text($0) } ?? ""
        let ariaLabel = table.str(row, NveChartsTables.Chart.ariaLabel).flatMap { scene.text($0) } ?? ""
        let model = NveChartModel(spec: spec, palette: palette, title: title, ariaLabel: ariaLabel)

        if paintContext.cornerRadius > 0 {
            var clipped = context
            clipped.clip(to: Path(roundedRect: paintContext.rect, cornerRadius: paintContext.cornerRadius))
            NveChartCanvasRenderer.draw(model, in: paintContext.rect, into: &clipped)
        } else {
            NveChartCanvasRenderer.draw(model, in: paintContext.rect, into: &context)
        }
    }
}
