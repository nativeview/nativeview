import CoreGraphics
import Foundation
import NveHost
import NveSvgApple
import NveSvgAppleCore
import NveSwiftUI
import SwiftUI

/// SwiftUI `PaintComponent` leaf realizing `nve.svg` nodes via `NveSvgTables.Svg` and
/// `NveSvgPictureRenderer` (`NveSvgAppleCore`).
public final class NveSvgPaintComponent: NveSwiftUIPaintComponent, @unchecked Sendable {
    public var tableKey: Key64 { NveSvgTables.Svg.key }

    public init() {}

    public func paint(_ paintContext: NveSwiftUIPaintContext, into context: inout GraphicsContext) {
        guard let res = paintContext.table.resource(paintContext.rowIndex, NveSvgTables.Svg.picture),
              res != 0,
              let bytes = paintContext.store.flatResource(res, kind: NveSvgPicture.kind, in: paintContext.tables.scene)
        else { return }
        let tint = paintContext.table.color(paintContext.rowIndex, NveSvgTables.Svg.tint)?.packed
        NveSvgPictureRenderer.draw(bytes, into: context, in: paintContext.rect, tint: tint)
    }
}
