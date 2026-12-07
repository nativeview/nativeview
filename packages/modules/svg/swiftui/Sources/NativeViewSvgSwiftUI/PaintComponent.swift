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
        var seenFlags: UInt32 = 0
        guard NvSvgPicture.validate(bytes, seenFlags: &seenFlags) == nil else { return }
        let hasCurrentColor = (seenFlags & (NvSvgPicture.paintFillCurrentColor | NvSvgPicture.paintStrokeCurrentColor)) != 0
        let tint: UInt32? = hasCurrentColor
            ? (paintContext.table.color(paintContext.rowIndex, NvSvgTables.Svg.tint)?.packed
                ?? paintContext.tables.textColor(paintContext.nodeIndex)?.packed)
            : nil
        let mirror = (paintContext.table.bool(paintContext.rowIndex, NvSvgTables.Svg.mirrorDirectional) ?? false)
            && paintContext.tables.scene.facts.layoutDirectionAt(UInt32(paintContext.nodeIndex)) == nvLayoutDirRtl
        if paintContext.cornerRadius > 0 {
            var clipped = context
            clipped.clip(to: Path(roundedRect: paintContext.rect, cornerRadius: paintContext.cornerRadius))
            NvSvgPictureRenderer.draw(bytes, into: clipped, in: paintContext.rect, tint: tint, mirrorHorizontal: mirror)
        } else {
            NvSvgPictureRenderer.draw(bytes, into: context, in: paintContext.rect, tint: tint, mirrorHorizontal: mirror)
        }
    }
}
