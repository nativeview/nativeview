import CoreGraphics
import Foundation
import NveChartsApple
import NveHost
import NveSwiftUI
import SwiftUI

/// SwiftUI `PaintComponent` leaf realizing `nve.chart` nodes via `NveChartSpecModel`,
/// `NveChartPalette` (`NveChartsApple`), and `NveChartCanvasRenderer`.
///
/// Decoded specs and palettes are cached in a lock-guarded bounded LRU keyed by
/// `(store, sceneEpoch, resourceId)` and verified by O(1) CoW storage-pointer identity (with
/// byte-equality fallback) so warm SwiftUI `Canvas` redraws perform zero XXH64 or decode work
/// while in-place resource updates invalidate immediately.
public final class NveChartPaintComponent: NveSwiftUIPaintComponent, @unchecked Sendable {
    public var tableKey: Key64 { NveChartsTables.Chart.key }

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

    private let lock = NSLock()
    private var specCache: [CacheKey: CachedEntry<NveChartSpecModel>] = [:]
    private var paletteCache: [CacheKey: CachedEntry<NveChartPalette>] = [:]
    private var lruClock: UInt64 = 0
    internal private(set) var specDecodeCountForTesting: Int = 0
    internal private(set) var paletteDecodeCountForTesting: Int = 0

    public init() {}

    public func paint(_ paintContext: NveSwiftUIPaintContext, into context: inout GraphicsContext) {
        let store = paintContext.store
        let scene = paintContext.tables.scene
        let table = paintContext.table
        let row = paintContext.rowIndex
        guard table.key == NveChartsTables.Chart.key,
              table.words >= NveChartsTables.Chart.words,
              let specId = table.resource(row, NveChartsTables.Chart.spec),
              specId != 0,
              let specBytes = store.flatResource(specId, kind: NveChartsTables.Chart.specResourceKind, in: scene),
              let spec = cachedSpec(store: store, epoch: scene.sceneEpoch, resourceId: specId, bytes: specBytes)
        else { return }

        var palette = NveChartPalette.defaultDark
        if let paletteId = table.resource(row, NveChartsTables.Chart.palette),
           paletteId != 0,
           let palBytes = store.flatResource(paletteId, kind: NveChartsTables.Chart.paletteResourceKind, in: scene),
           let decoded = cachedPalette(store: store, epoch: scene.sceneEpoch, resourceId: paletteId, bytes: palBytes)
        {
            palette = decoded
        }

        let title = table.str(row, NveChartsTables.Chart.title).flatMap { scene.text($0) } ?? ""
        let ariaLabel = table.str(row, NveChartsTables.Chart.ariaLabel).flatMap { scene.text($0) } ?? ""
        let selected = NveChartSelection.decode(table: table, row: row)
        let model = NveChartModel(spec: spec, palette: palette, title: title, ariaLabel: ariaLabel, selected: selected)

        if paintContext.cornerRadius > 0 {
            var clipped = context
            clipped.clip(to: Path(roundedRect: paintContext.rect, cornerRadius: paintContext.cornerRadius))
            NveChartCanvasRenderer.draw(model, in: paintContext.rect, into: &clipped)
        } else {
            NveChartCanvasRenderer.draw(model, in: paintContext.rect, into: &context)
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

    private func cachedSpec(store: NveSceneStore, epoch: UInt32, resourceId: UInt32, bytes: [UInt8]) -> NveChartSpecModel? {
        let key = CacheKey(storeId: ObjectIdentifier(store), sceneEpoch: epoch, resourceId: resourceId)
        lock.lock()
        if var hit = specCache[key], Self.sameBytes(hit.bytes, bytes) {
            lruClock &+= 1
            hit.stamp = lruClock
            specCache[key] = hit
            lock.unlock()
            return hit.value
        }
        lock.unlock()

        let decoded = NveChartSpecModel.decode(bytes: bytes)
        lock.lock()
        specDecodeCountForTesting += 1
        lruClock &+= 1
        if specCache.count >= Self.maxCachedEntries, specCache[key] == nil,
           let victim = specCache.min(by: { $0.value.stamp < $1.value.stamp })?.key
        {
            specCache.removeValue(forKey: victim)
        }
        specCache[key] = CachedEntry(bytes: bytes, value: decoded, stamp: lruClock)
        lock.unlock()
        return decoded
    }

    private func cachedPalette(store: NveSceneStore, epoch: UInt32, resourceId: UInt32, bytes: [UInt8]) -> NveChartPalette? {
        let key = CacheKey(storeId: ObjectIdentifier(store), sceneEpoch: epoch, resourceId: resourceId)
        lock.lock()
        if var hit = paletteCache[key], Self.sameBytes(hit.bytes, bytes) {
            lruClock &+= 1
            hit.stamp = lruClock
            paletteCache[key] = hit
            lock.unlock()
            return hit.value
        }
        lock.unlock()

        let decoded = NveChartPalette.decode(bytes: bytes)
        lock.lock()
        paletteDecodeCountForTesting += 1
        lruClock &+= 1
        if paletteCache.count >= Self.maxCachedEntries, paletteCache[key] == nil,
           let victim = paletteCache.min(by: { $0.value.stamp < $1.value.stamp })?.key
        {
            paletteCache.removeValue(forKey: victim)
        }
        paletteCache[key] = CachedEntry(bytes: bytes, value: decoded, stamp: lruClock)
        lock.unlock()
        return decoded
    }
}
