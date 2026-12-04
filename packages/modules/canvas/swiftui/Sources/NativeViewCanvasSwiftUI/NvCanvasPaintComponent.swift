import CoreGraphics
import Foundation
import NativeViewCanvasApple
import NativeViewCanvasAppleCore
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI

/// SwiftUI `PaintComponent` leaf realizing `nv.canvas` nodes via `NvCanvasTables.Canvas` and
/// `NvDrawListRenderer` (`NativeViewCanvasAppleCore`).
public final class NvCanvasPaintComponent: NvSwiftUIPaintComponent, @unchecked Sendable {
    public var tableKey: Key64 { NvCanvasTables.Canvas.key }

    public init() {}

    public func paint(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        guard let res = paintContext.table.resource(paintContext.rowIndex, NvCanvasTables.Canvas.drawList),
              res != 0,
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
