import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewImageApple
import NativeViewMediaFit
import NativeViewSwiftUI
import SwiftUI

private struct CachedImageSource: Sendable {
    let source: NvImageSource
    let cacheKey: String
}

/// Thread-safe per-surface cache of decoded `NvImageSource` + canonical `cacheKey` keyed by
/// `(sceneEpoch, resourceId)`, invalidated on epoch changes, skipped frames, or `dirtyResources`.
private final class DecodedSourceCache: Sendable {
    private static let maxEntriesPerStore = 256
    private static let maxTrackedStores = 16

    private struct StoreState {
        var epoch: UInt32
        var lastFrameId: UInt64?
        var entries: [UInt32: CachedImageSource] = [:]
    }

    private struct CacheState {
        var byStore: [ObjectIdentifier: StoreState] = [:]
        var decodeMissCount: UInt64 = 0
    }

    private let state = NvLockedState(CacheState())

    var decodeMissCount: UInt64 {
        state.withLock { $0.decodeMissCount }
    }

    func resolve(
        resourceId srcId: UInt32,
        store: NvSceneStore,
        scene: NvScene
    ) -> CachedImageSource? {
        let storeKey = ObjectIdentifier(store)
        let epoch = scene.sceneEpoch
        let frameId = scene.frameId

        if let hit: CachedImageSource = state.withLock({ s in
            var entry = s.byStore[storeKey] ?? StoreState(epoch: epoch, lastFrameId: nil, entries: [:])
            let sameEpoch = entry.epoch == epoch
            if sameEpoch, entry.lastFrameId == frameId {
                // Same frame: keep cached entries.
            } else if sameEpoch, let last = entry.lastFrameId, frameId == last &+ 1 {
                for dirtyId in scene.dirtyResources {
                    entry.entries.removeValue(forKey: dirtyId)
                }
            } else {
                entry.entries.removeAll(keepingCapacity: true)
            }
            entry.epoch = epoch
            entry.lastFrameId = frameId
            let found = entry.entries[srcId]
            s.byStore[storeKey] = entry
            return found
        }) {
            return hit
        }

        guard let bytes = store.flatResource(srcId, kind: NvImageSource.kind, in: scene),
              let source = NvImageSource(resourceBytes: bytes)
        else { return nil }
        let cached = CachedImageSource(source: source, cacheKey: source.cacheKey)

        state.withLock { s in
            var updated = s.byStore[storeKey] ?? StoreState(epoch: epoch, lastFrameId: frameId, entries: [:])
            if updated.epoch == epoch {
                if updated.entries.count >= Self.maxEntriesPerStore {
                    updated.entries.removeAll(keepingCapacity: true)
                }
                updated.entries[srcId] = cached
                if s.byStore.count >= Self.maxTrackedStores && s.byStore[storeKey] == nil {
                    s.byStore.removeAll(keepingCapacity: true)
                }
                s.byStore[storeKey] = updated
            }
            s.decodeMissCount &+= 1
        }
        return cached
    }
}

/// SwiftUI `PaintComponent` leaf realizing `nv.image` nodes via `NvImageTables.Image`,
/// `NvImageSource`, `NativeViewMediaFit.NvImagePlacement`, and `NvImageCache` (`NativeViewAppleImageCore`).
public final class NvImagePaintComponent: NvSwiftUIPaintComponent, Sendable {
    public var tableKey: Key64 { NvImageTables.Image.key }
    public let imageCache: NvImageCache
    private let sourceCache = DecodedSourceCache()

    /// Number of cold `NvImageSource` decodes + hashes performed (exposed for cache-hit tests).
    public var sourceDecodeCount: UInt64 { sourceCache.decodeMissCount }

    public init(imageCache: NvImageCache = .shared) {
        self.imageCache = imageCache
    }

    public func onMemoryPressure(_ level: NvMemoryPressureLevel) {
        imageCache.trimMemory(level)
    }

    public func accessibilityFallback(
        tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int
    ) -> (role: NvAccessibilityRole, label: String)? {
        _ = nodeIndex
        let alt = table.str(rowIndex, NvImageTables.Image.alt).flatMap { tables.scene.text($0) } ?? ""
        return (.image, alt)
    }

    public func paint(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        let table = paintContext.table
        let row = paintContext.rowIndex
        guard let srcId = table.resource(row, NvImageTables.Image.src), srcId != 0,
              let cached = sourceCache.resolve(
                  resourceId: srcId, store: paintContext.store, scene: paintContext.tables.scene
              )
        else { return }

        let framing = Self.framing(table, row)
        let fit = framing.fit
        let sampling = NativeViewMediaFit.NvImageSampling(
            rawValue: table.enumValue(row, NvImageTables.Image.sampling) ?? 0
        ) ?? .auto
        let tint = NvColor(table.color(row, NvImageTables.Image.tint))

        let rect = paintContext.rect
        let scale = paintContext.displayScale
        let target = framing.viewBox.decodeTarget(dstW: Float(rect.width * scale), dstH: Float(rect.height * scale))
        let targetPx = CGSize(width: CGFloat(target.w), height: CGFloat(target.h))
        let onDecoded: (@Sendable () -> Void)? = paintContext.asyncAllowed
            ? paintContext.store.makeComponentRepaintTrigger()
            : nil

        let decoded: NvDecodedImage?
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
              let placed = NvImageDrawRect.compute(destination: rect, imageSize: decoded.naturalSize, framing: framing)
        else { return }

        let drawRect = placed.drawRect
        let physW = drawRect.width * scale
        let physH = drawRect.height * scale
        let decW = CGFloat(decoded.image.width)
        let decH = CGFloat(decoded.image.height)
        let isExact = abs(physW - decW) < 0.01 && abs(physH - decH) < 0.01
        let isMinifying = (physW + 0.5 < decW) || (physH + 0.5 < decH)
        let interpolation: Image.Interpolation = switch NativeViewMediaFit.resolveSamplingMode(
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
        imageCtx.clip(to: Path(placed.destRect))
        var swiftImage = Image(decorative: decoded.image, scale: 1).interpolation(interpolation)
        if let tintColor = NvSceneRenderer.color(tint) {
            swiftImage = swiftImage.renderingMode(.template)
            var resolved = imageCtx.resolve(swiftImage)
            resolved.shading = .color(tintColor)
            imageCtx.draw(resolved, in: drawRect)
        } else {
            imageCtx.draw(swiftImage, in: drawRect)
        }
    }

    /// The row's framing (`fit`, `position_*`, `view_*`).
    static func framing(_ table: TableReader, _ row: Int) -> NativeViewMediaFit.NvFraming {
        let f = { (spec: FieldSpec, fallback: Float) in table.f32(row, spec) ?? fallback }
        return NativeViewMediaFit.NvFraming(
            fit: NativeViewMediaFit.NvImageFit(rawValue: table.enumValue(row, NvImageTables.Image.fit) ?? 0) ?? .cover,
            position: NativeViewMediaFit.NvObjectPosition(
                x: f(NvImageTables.Image.positionX, 0.5), y: f(NvImageTables.Image.positionY, 0.5)
            ),
            viewBox: NativeViewMediaFit.NvViewBox(
                x: f(NvImageTables.Image.viewX, 0), y: f(NvImageTables.Image.viewY, 0),
                w: f(NvImageTables.Image.viewW, 1), h: f(NvImageTables.Image.viewH, 1)
            )
        )
    }
}
