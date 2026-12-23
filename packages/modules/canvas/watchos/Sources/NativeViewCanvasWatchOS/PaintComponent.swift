import CoreGraphics
import Foundation
import NativeViewCanvasApple
import NativeViewCanvasAppleCore
import NativeViewHost
import NativeViewWatchOS
import SwiftUI

/// SwiftUI `PaintComponent` leaf realizing `nv.canvas` nodes via `NvCanvasTables.Canvas` and
/// `NvDrawListRenderer` (`NativeViewCanvasAppleCore`).
public final class NvCanvasPaintComponent: NvSwiftUIPaintComponent, Sendable {
    public var tableKey: Key64 { NvCanvasTables.Canvas.key }

    public init() {}

    public func paint(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        let decoded = NvCanvasTables.Canvas.Row.decode(table: paintContext.table, row: paintContext.rowIndex)
        let res = decoded.drawList
        guard res != 0,
              let bytes = paintContext.store.flatResource(res, kind: NvDrawList.kind, in: paintContext.tables.scene),
              !bytes.isEmpty
        else { return }
        let rect = paintContext.rect
        let cornerRadius = paintContext.cornerRadius
        context.drawLayer { layerCtx in
            _ = bytes.withUnsafeBytes { raw in
                try? NvDrawListRenderer.draw(raw, into: &layerCtx, in: rect, cornerRadius: cornerRadius)
            }
        }
    }
}
