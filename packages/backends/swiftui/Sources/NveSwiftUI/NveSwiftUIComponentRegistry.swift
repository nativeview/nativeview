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
    public let displayScale: CGFloat
    public let asyncAllowed: Bool

    public init(
        tables: NveRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int,
        nodeId: NodeId, rect: CGRect, cornerRadius: CGFloat, store: NveSceneStore, phase: NveSwiftUIPaintPhase,
        displayScale: CGFloat = 1, asyncAllowed: Bool = false
    ) {
        self.tables = tables; self.table = table; self.rowIndex = rowIndex; self.nodeIndex = nodeIndex
        self.nodeId = nodeId; self.rect = rect; self.cornerRadius = cornerRadius; self.store = store; self.phase = phase
        self.displayScale = displayScale; self.asyncAllowed = asyncAllowed
    }
}

/// Zero-coupling SwiftUI canvas painter for an opt-in capability module (`nve.svg`, `nve.canvas`, etc.).
public protocol NveSwiftUIPaintComponent: AnyObject, Sendable {
    var tableKey: Key64 { get }
    var phase: NveSwiftUIPaintPhase { get }
    func paint(_ paintContext: NveSwiftUIPaintContext, into context: inout GraphicsContext)
    /// Returns `true` when `nodeIndex` renders live time-varying output requiring a 1 Hz redraw tick.
    func isTimeVarying(tables: NveRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> Bool
    /// Optional fallback VoiceOver role and label when `nve.accessibility` omits them (e.g. `nve.image` `alt`).
    func accessibilityFallback(tables: NveRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> (role: NveAccessibilityRole, label: String)?
}

public extension NveSwiftUIPaintComponent {
    var phase: NveSwiftUIPaintPhase { .beforeBorders }
    func isTimeVarying(tables: NveRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> Bool { false }
    func accessibilityFallback(tables: NveRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> (role: NveAccessibilityRole, label: String)? { nil }
}

/// Accessibility metadata exposed by an `NveSwiftUIOverlayComponent` when `nve.accessibility` omits explicit values.
public struct NveOverlayAccessibilityInfo: Equatable, Sendable {
    public let role: NveAccessibilityRole
    public let label: String
    public let value: String?
    public let hint: String?
    public let isSecure: Bool

    public init(
        role: NveAccessibilityRole,
        label: String,
        value: String? = nil,
        hint: String? = nil,
        isSecure: Bool = false
    ) {
        self.role = role
        self.label = label
        self.value = value
        self.hint = hint
        self.isSecure = isSecure
    }
}

private protocol AnyOverlayPayloadBox: Sendable {
    func isEqual(to other: any AnyOverlayPayloadBox) -> Bool
    var rawValue: Any { get }
}

private struct TypedOverlayPayloadBox<T: Equatable & Sendable>: AnyOverlayPayloadBox {
    let value: T
    var rawValue: Any { value }
    func isEqual(to other: any AnyOverlayPayloadBox) -> Bool {
        (other as? TypedOverlayPayloadBox<T>)?.value == value
    }
}

/// Type-erased, `Equatable` + `Sendable` descriptor for one mounted interactive SwiftUI overlay node.
public struct NveAnyOverlayDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let tableKey: Key64
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let opacity: Double
    private let box: any AnyOverlayPayloadBox

    public init<T: Equatable & Sendable>(
        id: NodeId,
        tableKey: Key64,
        frame: CGRect,
        visibleClip: CGRect?,
        opacity: Double,
        payload: T
    ) {
        self.id = id
        self.tableKey = tableKey
        self.frame = frame
        self.visibleClip = visibleClip
        self.opacity = opacity
        self.box = TypedOverlayPayloadBox(value: payload)
    }

    public func payload<T>(as type: T.Type = T.self) -> T? { box.rawValue as? T }

    public static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.id == rhs.id && lhs.tableKey == rhs.tableKey && lhs.frame == rhs.frame &&
            lhs.visibleClip == rhs.visibleClip && lhs.opacity == rhs.opacity &&
            lhs.box.isEqual(to: rhs.box)
    }
}

/// Zero-coupling SwiftUI interactive overlay component for an opt-in capability module.
public protocol NveSwiftUIOverlayComponent: AnyObject, Sendable {
    var tableKey: Key64 { get }
    /// Whether this platform mounts interactive overlay views for matching nodes (otherwise passive canvas fallback draws).
    var mountsNativeOverlays: Bool { get }
    func makeDescriptor(
        tables: NveRuntimeTables,
        table: TableReader,
        rowIndex: Int,
        nodeIndex: Int,
        nodeId: NodeId,
        borderBox: CGRect,
        visibleClip: CGRect?,
        opacity: Double
    ) -> NveAnyOverlayDescriptor?
    /// Passive canvas fallback drawn when the node is not mounted as a native overlay.
    func paintFallback(_ paintContext: NveSwiftUIPaintContext, into context: inout GraphicsContext)
    /// VoiceOver metadata exposed when the node is rendered passively or collected for accessibility.
    func accessibilityInfo(
        tables: NveRuntimeTables,
        table: TableReader,
        rowIndex: Int,
        nodeIndex: Int
    ) -> NveOverlayAccessibilityInfo?
    /// Builds the interactive SwiftUI overlay view for `descriptor`.
    @MainActor
    func makeView(descriptor: NveAnyOverlayDescriptor, controller: NveSurfaceController) -> AnyView
}

public extension NveSwiftUIOverlayComponent {
    var mountsNativeOverlays: Bool { true }
    func paintFallback(_ paintContext: NveSwiftUIPaintContext, into context: inout GraphicsContext) {}
    func accessibilityInfo(
        tables: NveRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int
    ) -> NveOverlayAccessibilityInfo? { nil }
}

/// Immutable per-scene snapshot of bound 128-slot paint & overlay component entries and bitmasks,
/// cached per-surface on `NveSceneStore` so shared registries never race or cross-corrupt.
public struct BoundComponentSlots: @unchecked Sendable {
    public let sceneEpoch: UInt32, tableCount: Int, registryRevision: UInt64
    fileprivate let slots: [(component: any NveSwiftUIPaintComponent, tableIndex: Int)?]
    fileprivate let maskLo: UInt64, maskHi: UInt64
    fileprivate let overlaySlots: [(component: any NveSwiftUIOverlayComponent, tableIndex: Int)?]
    fileprivate let overlayMaskLo: UInt64, overlayMaskHi: UInt64

    @inline(__always)
    public func matches(scene: NveScene, revision: UInt64) -> Bool {
        sceneEpoch == scene.sceneEpoch && tableCount == scene.tables.count && registryRevision == revision
    }
    @inline(__always)
    public func hasSlot(_ primarySlot: UInt8) -> Bool {
        primarySlot < 64 ? (maskLo & (UInt64(1) &<< primarySlot)) != 0
                         : primarySlot < 128 && (maskHi & (UInt64(1) &<< (primarySlot - 64))) != 0
    }
    @inline(__always)
    public func entry(forSlot primarySlot: UInt8) -> (component: any NveSwiftUIPaintComponent, tableIndex: Int)? {
        let i = Int(primarySlot); return i < slots.count ? slots[i] : nil
    }
    @inline(__always) public var hasOverlaySlots: Bool { overlayMaskLo != 0 || overlayMaskHi != 0 }
    @inline(__always)
    public func hasOverlaySlot(_ primarySlot: UInt8) -> Bool {
        primarySlot < 64 ? (overlayMaskLo & (UInt64(1) &<< primarySlot)) != 0
                         : primarySlot < 128 && (overlayMaskHi & (UInt64(1) &<< (primarySlot - 64))) != 0
    }
    @inline(__always)
    public func overlayEntry(forSlot primarySlot: UInt8) -> (component: any NveSwiftUIOverlayComponent, tableIndex: Int)? {
        let i = Int(primarySlot); return i < overlaySlots.count ? overlaySlots[i] : nil
    }
    /// `true` iff at least one active, non-`display: none` bound paint node is time-varying.
    public func hasTimeVaryingNodes(in tables: NveRuntimeTables) -> Bool {
        guard maskLo != 0 || maskHi != 0 else { return false }
        let scene = tables.scene
        for s in 0..<slots.count {
            guard let entry = slots[s], let table = scene.table(entry.tableIndex), table.rowCount > 0 else { continue }
            for r in 0..<table.rowCount {
                let idx: Int
                if table.isSparse {
                    guard let raw = table.owner(r), let resolved = scene.index(of: NodeId(raw: raw)) else { continue }
                    idx = resolved
                } else {
                    idx = r
                }
                guard let row = scene.row(idx), row.primary_slot == UInt8(s), !tables.isDisplayNone(idx) else { continue }
                if entry.component.isTimeVarying(tables: tables, table: table, rowIndex: r, nodeIndex: idx) { return true }
            }
        }
        return false
    }
}

/// Thread-safe registry of SwiftUI paint & interactive overlay components snapshotting immutable `BoundComponentSlots`.
public final class NveSwiftUIComponentRegistry: @unchecked Sendable {
    public static let maxSlots = 128
    private let lock = NSLock()
    private var entries: [any NveSwiftUIPaintComponent] = []
    private var overlayEntries: [any NveSwiftUIOverlayComponent] = []
    private var _revision: UInt64 = 0, nextObserverId: UInt64 = 1
    private var observers: [UInt64: @Sendable () -> Void] = [:]

    public init(
        _ components: [any NveSwiftUIPaintComponent] = [],
        overlays: [any NveSwiftUIOverlayComponent] = []
    ) {
        if !components.isEmpty { register(components) }
        if !overlays.isEmpty { registerOverlays(overlays) }
    }

    public var revision: UInt64 { lock.lock(); defer { lock.unlock() }; return _revision }
    public var paintCount: Int { lock.lock(); defer { lock.unlock() }; return entries.count }
    public var overlayCount: Int { lock.lock(); defer { lock.unlock() }; return overlayEntries.count }
    public var count: Int { lock.lock(); defer { lock.unlock() }; return entries.count + overlayEntries.count }

    public func register(_ component: any NveSwiftUIPaintComponent) { register([component]) }

    public func register(_ components: [any NveSwiftUIPaintComponent]) {
        guard !components.isEmpty else { return }
        lock.lock()
        for c in components { entries.removeAll { $0.tableKey == c.tableKey }; entries.append(c) }
        _revision &+= 1
        let cbs = Array(observers.values)
        lock.unlock()
        for cb in cbs { cb() }
    }

    public func register(_ overlay: any NveSwiftUIOverlayComponent) { registerOverlays([overlay]) }

    public func registerOverlays(_ overlays: [any NveSwiftUIOverlayComponent]) {
        guard !overlays.isEmpty else { return }
        lock.lock()
        for o in overlays { overlayEntries.removeAll { $0.tableKey == o.tableKey }; overlayEntries.append(o) }
        _revision &+= 1
        let cbs = Array(observers.values)
        lock.unlock()
        for cb in cbs { cb() }
    }

    public func overlayComponent(for tableKey: Key64) -> (any NveSwiftUIOverlayComponent)? {
        lock.lock(); defer { lock.unlock() }
        return overlayEntries.first { $0.tableKey == tableKey }
    }

    public func unregister(tableKey: Key64) {
        lock.lock()
        let before = entries.count + overlayEntries.count
        entries.removeAll { $0.tableKey == tableKey }
        overlayEntries.removeAll { $0.tableKey == tableKey }
        let cbs: [@Sendable () -> Void] = (entries.count + overlayEntries.count) != before
            ? { _revision &+= 1; return Array(observers.values) }()
            : []
        lock.unlock()
        for cb in cbs { cb() }
    }

    internal func addObserver(_ handler: @escaping @Sendable () -> Void) -> UInt64 {
        lock.lock(); defer { lock.unlock() }
        let id = nextObserverId; nextObserverId &+= 1; observers[id] = handler; return id
    }
    internal func removeObserver(_ id: UInt64) { lock.lock(); defer { lock.unlock() }; observers.removeValue(forKey: id) }

    /// Snapshots an immutable `BoundComponentSlots` binding registered paint & overlay components to `scene`.
    public func bind(scene: NveScene) -> BoundComponentSlots {
        lock.lock(); let paintSnap = entries; let overlaySnap = overlayEntries; let rev = _revision; lock.unlock()
        let epoch = scene.sceneEpoch, tableCount = scene.tables.count
        guard (!paintSnap.isEmpty || !overlaySnap.isEmpty), tableCount > 0 else {
            return BoundComponentSlots(
                sceneEpoch: epoch, tableCount: tableCount, registryRevision: rev,
                slots: [], maskLo: 0, maskHi: 0, overlaySlots: [], overlayMaskLo: 0, overlayMaskHi: 0
            )
        }
        var slots: [(component: any NveSwiftUIPaintComponent, tableIndex: Int)?] =
            paintSnap.isEmpty ? [] : Array(repeating: nil, count: Self.maxSlots)
        var maskLo: UInt64 = 0, maskHi: UInt64 = 0
        for component in paintSnap {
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
        var overlaySlots: [(component: any NveSwiftUIOverlayComponent, tableIndex: Int)?] =
            overlaySnap.isEmpty ? [] : Array(repeating: nil, count: Self.maxSlots)
        var overlayMaskLo: UInt64 = 0, overlayMaskHi: UInt64 = 0
        for overlay in overlaySnap {
            let key = overlay.tableKey
            for ti in 0..<tableCount {
                let raw = scene.tables[ti]
                guard Key64(lo: raw.key_lo, hi: raw.key_hi) == key else { continue }
                let slot = Int(raw.slot)
                guard slot >= 0 && slot < Self.maxSlots else { break }
                overlaySlots[slot] = (overlay, ti)
                if slot < 64 { overlayMaskLo |= UInt64(1) &<< slot } else { overlayMaskHi |= UInt64(1) &<< (slot - 64) }
                break
            }
        }
        return BoundComponentSlots(
            sceneEpoch: epoch, tableCount: tableCount, registryRevision: rev,
            slots: slots, maskLo: maskLo, maskHi: maskHi,
            overlaySlots: overlaySlots, overlayMaskLo: overlayMaskLo, overlayMaskHi: overlayMaskHi
        )
    }
}
