import CoreGraphics
import Foundation
import NveHost
import NveImageApple
import NveMediaFit
import NveSwiftUI
import SwiftUI

private struct CachedImageSource: Sendable {
    let source: NveImageSource
    let cacheKey: String
}

/// Thread-safe per-surface cache of decoded `NveImageSource` + canonical `cacheKey` keyed by
/// `(sceneEpoch, resourceId)`, invalidated on epoch changes, skipped frames, or `dirtyResources`.
private final class DecodedSourceCache: @unchecked Sendable {
    private static let maxEntriesPerStore = 256
    private static let maxTrackedStores = 16

    private struct StoreState {
        var epoch: UInt32
        var lastFrameId: UInt64?
        var entries: [UInt32: CachedImageSource] = [:]
    }

    private let lock = NSLock()
    private var byStore: [ObjectIdentifier: StoreState] = [:]
    private var _decodeMissCount: UInt64 = 0

    var decodeMissCount: UInt64 {
        lock.lock()
        defer { lock.unlock() }
        return _decodeMissCount
    }

    func resolve(
        resourceId srcId: UInt32,
        store: NveSceneStore,
        scene: NveScene
    ) -> CachedImageSource? {
        let storeKey = ObjectIdentifier(store)
        let epoch = scene.sceneEpoch
        let frameId = scene.frameId

        lock.lock()
        var state = byStore[storeKey] ?? StoreState(epoch: epoch, lastFrameId: nil, entries: [:])
        let sameEpoch = state.epoch == epoch
        if sameEpoch, state.lastFrameId == frameId {
            // Same frame: keep cached entries.
        } else if sameEpoch, let last = state.lastFrameId, frameId == last &+ 1 {
            for dirtyId in scene.dirtyResources {
                state.entries.removeValue(forKey: dirtyId)
            }
        } else {
            state.entries.removeAll(keepingCapacity: true)
        }
        state.epoch = epoch
        state.lastFrameId = frameId
        if let hit = state.entries[srcId] {
            byStore[storeKey] = state
            lock.unlock()
            return hit
        }
        byStore[storeKey] = state
        lock.unlock()

        guard let bytes = store.flatResource(srcId, kind: NveImageSource.kind, in: scene),
              let source = NveImageSource(resourceBytes: bytes)
        else { return nil }
        let cached = CachedImageSource(source: source, cacheKey: source.cacheKey)

        lock.lock()
        var updated = byStore[storeKey] ?? StoreState(epoch: epoch, lastFrameId: frameId, entries: [:])
        if updated.epoch == epoch {
            if updated.entries.count >= Self.maxEntriesPerStore {
                updated.entries.removeAll(keepingCapacity: true)
            }
            updated.entries[srcId] = cached
            if byStore.count >= Self.maxTrackedStores && byStore[storeKey] == nil {
                byStore.removeAll(keepingCapacity: true)
            }
            byStore[storeKey] = updated
        }
        _decodeMissCount &+= 1
        lock.unlock()
        return cached
    }
}

/// SwiftUI `PaintComponent` leaf realizing `nve.image` nodes via `NveImageTables.Image`,
/// `NveImageSource`, `NveMediaFit.NveImagePlacement`, and `NveImageCache` (`NveAppleImageCore`).
public final class NveImagePaintComponent: NveSwiftUIPaintComponent, Sendable {
    public var tableKey: Key64 { NveImageTables.Image.key }
    public let imageCache: NveImageCache
    private let sourceCache = DecodedSourceCache()

    /// Number of cold `NveImageSource` decodes + hashes performed (exposed for cache-hit tests).
    public var sourceDecodeCount: UInt64 { sourceCache.decodeMissCount }

    public init(imageCache: NveImageCache = .shared) {
        self.imageCache = imageCache
    }

    public func accessibilityFallback(
        tables: NveRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int
    ) -> (role: NveAccessibilityRole, label: String)? {
        _ = nodeIndex
        let alt = table.str(rowIndex, NveImageTables.Image.alt).flatMap { tables.scene.text($0) } ?? ""
        return (.image, alt)
    }

    public func paint(_ paintContext: NveSwiftUIPaintContext, into context: inout GraphicsContext) {
        let table = paintContext.table
        let row = paintContext.rowIndex
        guard let srcId = table.resource(row, NveImageTables.Image.src), srcId != 0,
              let cached = sourceCache.resolve(
                  resourceId: srcId, store: paintContext.store, scene: paintContext.tables.scene
              )
        else { return }

        let fit = NveMediaFit.NveImageFit(
            rawValue: table.enumValue(row, NveImageTables.Image.fit) ?? 0
        ) ?? .cover
        let sampling = NveMediaFit.NveImageSampling(
            rawValue: table.enumValue(row, NveImageTables.Image.sampling) ?? 0
        ) ?? .auto
        let tint = NveColor(table.color(row, NveImageTables.Image.tint))

        let rect = paintContext.rect
        let scale = paintContext.displayScale
        let targetPx = CGSize(width: rect.width * scale, height: rect.height * scale)
        let onDecoded: (@Sendable () -> Void)? = paintContext.asyncAllowed
            ? paintContext.store.makeComponentRepaintTrigger()
            : nil

        let decoded: NveDecodedImage?
        switch cached.source {
        case let .url(url):
            decoded = imageCache.decodedImage(
                for: url, targetSizePx: targetPx, fit: fit,
                asyncAllowed: paintContext.asyncAllowed, onDecoded: onDecoded
            )
        case let .encoded(encodedBytes):
            decoded = imageCache.decodedImage(
                encoded: encodedBytes, key: cached.cacheKey, targetSizePx: targetPx, fit: fit,
                asyncAllowed: paintContext.asyncAllowed, onDecoded: onDecoded
            )
        }

        guard let decoded,
              let unclipped = NveMediaFit.NveImagePlacement.unclippedDestRect(
                  dstW: Float(rect.width),
                  dstH: Float(rect.height),
                  natW: Float(decoded.naturalSize.width),
                  natH: Float(decoded.naturalSize.height),
                  fit: fit
              )
        else { return }

        let drawRect = CGRect(
            x: rect.minX + CGFloat(unclipped.x),
            y: rect.minY + CGFloat(unclipped.y),
            width: CGFloat(unclipped.w),
            height: CGFloat(unclipped.h)
        )
        let physW = drawRect.width * scale
        let physH = drawRect.height * scale
        let decW = CGFloat(decoded.image.width)
        let decH = CGFloat(decoded.image.height)
        let isExact = abs(physW - decW) < 0.01 && abs(physH - decH) < 0.01
        let isMinifying = (physW + 0.5 < decW) || (physH + 0.5 < decH)
        let interpolation: Image.Interpolation = switch NveMediaFit.resolveSamplingMode(
            sampling, isExact: isExact, isMinifying: isMinifying
        ) {
        case .nearest: .none
        case .linear: .low
        case .trilinear: .medium
        case .cubic: .high
        }

        let radius = paintContext.cornerRadius
        let clipShape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)
        var imageCtx = context
        imageCtx.clip(to: clipShape)
        var swiftImage = Image(decorative: decoded.image, scale: 1).interpolation(interpolation)
        if let tintColor = NveSceneRenderer.color(tint) {
            swiftImage = swiftImage.renderingMode(.template)
            var resolved = imageCtx.resolve(swiftImage)
            resolved.shading = .color(tintColor)
            imageCtx.draw(resolved, in: drawRect)
        } else {
            imageCtx.draw(swiftImage, in: drawRect)
        }
    }
}
