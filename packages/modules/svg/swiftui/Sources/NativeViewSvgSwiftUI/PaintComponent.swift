import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSvgApple
import NativeViewSvgAppleCore
import NativeViewSwiftUI
import SwiftUI

/// SwiftUI `PaintComponent` leaf realizing `nv.svg` nodes via `NvSvgTables.Svg` and
/// `NvSvgPictureRenderer` (`NativeViewSvgAppleCore`).
public final class NvSvgPaintComponent: NvSwiftUIPaintComponent, @unchecked Sendable {
    public var tableKey: Key64 { NvSvgTables.Svg.key }

    public init() {}

    public func paint(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        guard let res = paintContext.table.resource(paintContext.rowIndex, NvSvgTables.Svg.picture),
              res != 0,
              let bytes = paintContext.store.flatResource(res, kind: NvSvgPicture.kind, in: paintContext.tables.scene)
        else { return }
        let tint = paintContext.table.color(paintContext.rowIndex, NvSvgTables.Svg.tint)?.packed
            ?? paintContext.tables.textStyle(paintContext.nodeIndex).color?.packed
        if paintContext.cornerRadius > 0 {
            var clipped = context
            clipped.clip(to: Path(roundedRect: paintContext.rect, cornerRadius: paintContext.cornerRadius))
            NvSvgPictureRenderer.draw(bytes, into: clipped, in: paintContext.rect, tint: tint)
        } else {
            NvSvgPictureRenderer.draw(bytes, into: context, in: paintContext.rect, tint: tint)
        }
    }
}
