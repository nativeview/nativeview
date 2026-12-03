import CNveAbi
import CoreGraphics
import Foundation
import NveHost
import SwiftUI

/// Paint order of a SwiftUI `PaintComponent` relative to node borders and child nodes.
public enum NveSwiftUIPaintPhase: UInt8, Sendable {
    /// Drawn after the node's background fill and before its border stroke and children.
    case beforeBorders = 0
    /// Drawn after the node's children.
    case foreground = 1
}

/// Borrowed per-node context handed to `NveSwiftUIPaintComponent.paint(_:into:)`.
public struct NveSwiftUIPaintContext {
    public let tables: NveRuntimeTables
    public let table: TableReader
    public let rowIndex: Int
    public let nodeIndex: Int
    public let nodeId: NodeId
    public let rect: CGRect
    public let cornerRadius: CGFloat
    public let store: NveSceneStore
    public let phase: NveSwiftUIPaintPhase

    public init(
        tables: NveRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int,
        nodeId: NodeId, rect: CGRect, cornerRadius: CGFloat, store: NveSceneStore, phase: NveSwiftUIPaintPhase
    ) {
        self.tables = tables; self.table = table; self.rowIndex = rowIndex; self.nodeIndex = nodeIndex
        self.nodeId = nodeId; self.rect = rect; self.cornerRadius = cornerRadius; self.store = store; self.phase = phase
    }
}

/// Zero-coupling SwiftUI canvas painter for an opt-in capability module (`nve.svg`, `nve.canvas`, etc.).
public protocol NveSwiftUIPaintComponent: AnyObject, Sendable {
    var tableKey: Key64 { get }
    var phase: NveSwiftUIPaintPhase { get }
    func paint(_ paintContext: NveSwiftUIPaintContext, into context: inout GraphicsContext)
}

public extension NveSwiftUIPaintComponent {
    var phase: NveSwiftUIPaintPhase { .beforeBorders }
}

/// 128-slot dense LUT + 128-bit bitmask registry of SwiftUI `PaintComponent`s indexed by `primary_slot`.
public final class NveSwiftUIComponentRegistry: @unchecked Sendable {
    public static let maxSlots = 128
    private let lock = NSLock()
    private var entries: [any NveSwiftUIPaintComponent] = []
    private var revision: UInt64 = 0
    private var isBound = false, boundEpoch: UInt32 = 0, boundTableCount = -1, boundRevision: UInt64 = 0
    private var slots: [(component: any NveSwiftUIPaintComponent, tableIndex: Int)?] = Array(repeating: nil, count: maxSlots)
    private var maskLo: UInt64 = 0, maskHi: UInt64 = 0

    public init(_ components: [any NveSwiftUIPaintComponent] = []) {
        for component in components { register(component) }
    }

    public func register(_ component: any NveSwiftUIPaintComponent) {
        lock.lock(); defer { lock.unlock() }
        entries.removeAll { $0.tableKey == component.tableKey }
        entries.append(component)
        revision &+= 1
    }

    public func unregister(tableKey: Key64) {
        lock.lock(); defer { lock.unlock() }
        let before = entries.count
        entries.removeAll { $0.tableKey == tableKey }
        if entries.count != before { revision &+= 1 }
    }

    public var count: Int { lock.lock(); defer { lock.unlock() }; return entries.count }

    public func bindIfNeeded(scene: NveScene) {
        let epoch = scene.sceneEpoch, tableCount = scene.tables.count
        lock.lock(); defer { lock.unlock() }
        if isBound && boundEpoch == epoch && boundTableCount == tableCount && boundRevision == revision { return }
        for i in 0..<Self.maxSlots { slots[i] = nil }
        maskLo = 0; maskHi = 0
        for component in entries {
            let key = component.tableKey
            for ti in 0..<tableCount {
                let raw = scene.tables[ti]
                guard Key64(lo: raw.key_lo, hi: raw.key_hi) == key else { continue }
                let slot = Int(raw.slot)
                guard slot >= 0 && slot < Self.maxSlots else { break }
                slots[slot] = (component, ti)
                if slot < 64 { maskLo |= UInt64(1) &<< slot } else { maskHi |= UInt64(1) &<< (slot - 64) }
                break
            }
        }
        isBound = true; boundEpoch = epoch; boundTableCount = tableCount; boundRevision = revision
    }

    @inline(__always)
    public func hasSlot(_ primarySlot: UInt8) -> Bool {
        if primarySlot < 64 { return (maskLo & (UInt64(1) &<< primarySlot)) != 0 }
        return primarySlot < 128 && (maskHi & (UInt64(1) &<< (primarySlot - 64))) != 0
    }

    @inline(__always)
    public func entry(forSlot primarySlot: UInt8) -> (component: any NveSwiftUIPaintComponent, tableIndex: Int)? {
        primarySlot < UInt8(Self.maxSlots) ? slots[Int(primarySlot)] : nil
    }
}
