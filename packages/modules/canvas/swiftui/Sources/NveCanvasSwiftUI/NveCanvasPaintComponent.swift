import CoreGraphics
import Foundation
import NveCanvasApple
import NveCanvasAppleCore
import NveHost
import NveSwiftUI
import SwiftUI

/// SwiftUI `PaintComponent` leaf realizing `nve.canvas` nodes via `NveCanvasTables.Canvas` and
/// `NveDrawListRenderer` (`NveCanvasAppleCore`).
public final class NveCanvasPaintComponent: NveSwiftUIPaintComponent, @unchecked Sendable {
    public var tableKey: Key64 { NveCanvasTables.Canvas.key }

    public init() {}

    public func paint(_ paintContext: NveSwiftUIPaintContext, into context: inout GraphicsContext) {
        guard let res = paintContext.table.resource(paintContext.rowIndex, NveCanvasTables.Canvas.drawList),
              res != 0,
              let bytes = paintContext.store.flatResource(res, kind: NveDrawList.kind, in: paintContext.tables.scene),
              !bytes.isEmpty
        else { return }
        let rect = paintContext.rect
        let cornerRadius = paintContext.cornerRadius
        context.drawLayer { layerCtx in
            _ = bytes.withUnsafeBytes { raw in
                try? NveDrawListRenderer.draw(raw, into: &layerCtx, in: rect, cornerRadius: cornerRadius)
            }
        }
    }
}
