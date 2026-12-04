import CoreGraphics
import Foundation
import NveHost
import NveImageApple
import NveMediaFit
import NveSwiftUI
import SwiftUI

/// SwiftUI `PaintComponent` leaf realizing `nve.image` nodes via `NveImageTables.Image`,
/// `NveImageSource`, `NveMediaFit.NveImagePlacement`, and `NveImageCache` (`NveAppleImageCore`).
public final class NveImagePaintComponent: NveSwiftUIPaintComponent, @unchecked Sendable {
    public var tableKey: Key64 { NveImageTables.Image.key }
    public let imageCache: NveImageCache

    public init(imageCache: NveImageCache = .shared) {
        self.imageCache = imageCache
    }

    public func paint(_ paintContext: NveSwiftUIPaintContext, into context: inout GraphicsContext) {
        let table = paintContext.table
        let row = paintContext.rowIndex
        guard let srcId = table.resource(row, NveImageTables.Image.src), srcId != 0,
              let bytes = paintContext.store.flatResource(
                  srcId, kind: NveImageSource.kind, in: paintContext.tables.scene
              ),
              let source = NveImageSource(resourceBytes: bytes)
        else { return }

        let fit = NveMediaFit.NveImageFit(
            rawValue: table.enumValue(row, NveImageTables.Image.fit) ?? 0
        ) ?? .cover
        let tint = NveColor(table.color(row, NveImageTables.Image.tint))

        let rect = paintContext.rect
        let scale = paintContext.displayScale
        let targetPx = CGSize(width: rect.width * scale, height: rect.height * scale)
        let onDecoded: (@Sendable () -> Void)? = paintContext.asyncAllowed
            ? paintContext.store.makeComponentRepaintTrigger()
            : nil

        let decoded: NveDecodedImage?
        switch source {
        case let .url(url):
            decoded = imageCache.decodedImage(
                for: url, targetSizePx: targetPx, fit: fit,
                asyncAllowed: paintContext.asyncAllowed, onDecoded: onDecoded
            )
        case let .encoded(encodedBytes):
            let key = "nve.res.image_src#\(Xxh64.hash(encodedBytes))"
            decoded = imageCache.decodedImage(
                encoded: encodedBytes, key: key, targetSizePx: targetPx, fit: fit,
                asyncAllowed: paintContext.asyncAllowed, onDecoded: onDecoded
            )
        }

        guard let decoded,
              let placed = NveImageDrawRect.compute(
                  destination: rect, imageSize: decoded.naturalSize, fit: fit
              )
        else { return }

        let radius = paintContext.cornerRadius
        let clipShape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)
        var imageCtx = context
        imageCtx.clip(to: clipShape)
        var swiftImage = Image(decorative: decoded.image, scale: 1)
        if let tintColor = NveSceneRenderer.color(tint) {
            swiftImage = swiftImage.renderingMode(.template)
            var resolved = imageCtx.resolve(swiftImage)
            resolved.shading = .color(tintColor)
            imageCtx.draw(resolved, in: placed.drawRect)
        } else {
            imageCtx.draw(swiftImage, in: placed.drawRect)
        }
    }
}
