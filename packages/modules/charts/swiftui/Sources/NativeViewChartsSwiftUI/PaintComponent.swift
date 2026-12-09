import CoreGraphics
import Foundation
import NativeViewChartsApple
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI

/// SwiftUI `PaintComponent` leaf realizing `nv.chart` nodes via `NvChartSpecModel`,
/// `NvChartPalette` (`NativeViewChartsApple`), and `NvChartCanvasRenderer`.
///
/// Decoded specs and palettes are cached in a lock-guarded bounded LRU keyed by
/// `(store, sceneEpoch, resourceId)` and verified by O(1) CoW storage-pointer identity (with
/// byte-equality fallback) so warm SwiftUI `Canvas` redraws perform zero XXH64 or decode work
/// while in-place resource updates invalidate immediately.
public final class NvChartPaintComponent: NvSwiftUIPaintComponent, Sendable {
    public var tableKey: Key64 { NvChartsTables.Chart.key }

    private static let maxCachedEntries = 64

    private struct CacheKey: Hashable {
        let storeId: ObjectIdentifier
        let sceneEpoch: UInt32
        let resourceId: UInt32
    }

    private struct CachedEntry<Value> {
        let bytes: [UInt8]
        let value: Value?
        var stamp: UInt64
    }

    private struct CacheState {
        var specCache: [CacheKey: CachedEntry<NvChartSpecModel>] = [:]
        var paletteCache: [CacheKey: CachedEntry<NvChartPalette>] = [:]
        var lruClock: UInt64 = 0
        var specDecodeCountForTesting: Int = 0
        var paletteDecodeCountForTesting: Int = 0
    }

    private let cache = NvLockedState(CacheState())
    internal var specDecodeCountForTesting: Int { cache.withLock { $0.specDecodeCountForTesting } }
    internal var paletteDecodeCountForTesting: Int { cache.withLock { $0.paletteDecodeCountForTesting } }

    public init() {}

    public func paint(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        let store = paintContext.store
        let scene = paintContext.tables.scene
        let table = paintContext.table
        let row = paintContext.rowIndex
        guard table.key == NvChartsTables.Chart.key,
              table.words >= NvChartsTables.Chart.words,
              let specId = table.resource(row, NvChartsTables.Chart.spec),
              specId != 0,
              let specBytes = store.flatResource(specId, kind: NvChartsTables.Chart.specResourceKind, in: scene),
              let spec = cachedSpec(store: store, epoch: scene.sceneEpoch, resourceId: specId, bytes: specBytes)
        else { return }

        var palette = NvChartPalette.defaultDark
        if let paletteId = table.resource(row, NvChartsTables.Chart.palette),
           paletteId != 0,
           let palBytes = store.flatResource(paletteId, kind: NvChartsTables.Chart.paletteResourceKind, in: scene),
           let decoded = cachedPalette(store: store, epoch: scene.sceneEpoch, resourceId: paletteId, bytes: palBytes)
        {
            palette = decoded
        }

        let title = table.str(row, NvChartsTables.Chart.title).flatMap { scene.text($0) } ?? ""
        let ariaLabel = table.str(row, NvChartsTables.Chart.ariaLabel).flatMap { scene.text($0) } ?? ""
        let selected = NvChartSelection.decode(table: table, row: row)
        let model = NvChartModel(spec: spec, palette: palette, title: title, ariaLabel: ariaLabel, selected: selected)

        if paintContext.cornerRadius > 0 {
            var clipped = context
            clipped.clip(to: Path(roundedRect: paintContext.rect, cornerRadius: paintContext.cornerRadius))
            NvChartCanvasRenderer.draw(model, in: paintContext.rect, into: &clipped)
        } else {
            NvChartCanvasRenderer.draw(model, in: paintContext.rect, into: &context)
        }
    }

    @inline(__always)
    private static func sameBytes(_ a: [UInt8], _ b: [UInt8]) -> Bool {
        guard a.count == b.count else { return false }
        if a.isEmpty { return true }
        return a.withUnsafeBytes { lhs in
            b.withUnsafeBytes { rhs in
                if lhs.baseAddress == rhs.baseAddress { return true }
                return memcmp(lhs.baseAddress!, rhs.baseAddress!, lhs.count) == 0
            }
        }
    }

    private func cachedSpec(store: NvSceneStore, epoch: UInt32, resourceId: UInt32, bytes: [UInt8]) -> NvChartSpecModel? {
        let key = CacheKey(storeId: ObjectIdentifier(store), sceneEpoch: epoch, resourceId: resourceId)
        let hit: NvChartSpecModel?? = cache.withLock { s in
            if var entry = s.specCache[key], Self.sameBytes(entry.bytes, bytes) {
                s.lruClock &+= 1
                entry.stamp = s.lruClock
                s.specCache[key] = entry
                return .some(entry.value)
            }
            return nil
        }
        if let hit { return hit }

        let decoded = NvChartSpecModel.decode(bytes: bytes)
        cache.withLock { s in
            s.specDecodeCountForTesting += 1
            s.lruClock &+= 1
            if s.specCache.count >= Self.maxCachedEntries, s.specCache[key] == nil,
               let victim = s.specCache.min(by: { $0.value.stamp < $1.value.stamp })?.key
            {
                s.specCache.removeValue(forKey: victim)
            }
            s.specCache[key] = CachedEntry(bytes: bytes, value: decoded, stamp: s.lruClock)
        }
        return decoded
    }

    private func cachedPalette(store: NvSceneStore, epoch: UInt32, resourceId: UInt32, bytes: [UInt8]) -> NvChartPalette? {
        let key = CacheKey(storeId: ObjectIdentifier(store), sceneEpoch: epoch, resourceId: resourceId)
        let hit: NvChartPalette?? = cache.withLock { s in
            if var entry = s.paletteCache[key], Self.sameBytes(entry.bytes, bytes) {
                s.lruClock &+= 1
                entry.stamp = s.lruClock
                s.paletteCache[key] = entry
                return .some(entry.value)
            }
            return nil
        }
        if let hit { return hit }

        let decoded = NvChartPalette.decode(bytes: bytes)
        cache.withLock { s in
            s.paletteDecodeCountForTesting += 1
            s.lruClock &+= 1
            if s.paletteCache.count >= Self.maxCachedEntries, s.paletteCache[key] == nil,
               let victim = s.paletteCache.min(by: { $0.value.stamp < $1.value.stamp })?.key
            {
                s.paletteCache.removeValue(forKey: victim)
            }
            s.paletteCache[key] = CachedEntry(bytes: bytes, value: decoded, stamp: s.lruClock)
        }
        return decoded
    }
}
