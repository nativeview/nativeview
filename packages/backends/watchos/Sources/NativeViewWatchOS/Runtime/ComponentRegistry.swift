import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import SwiftUI

/// Paint order of a SwiftUI `PaintComponent` relative to node borders and child nodes.
public enum NvSwiftUIPaintPhase: UInt8, Sendable {
    /// Drawn after the node's background fill and before its border stroke and children.
    case beforeBorders = 0
    /// Drawn after the node's children.
    case foreground = 1
}

/// Borrowed per-node context handed to `NvSwiftUIPaintComponent.paint(_:into:)`.
public struct NvSwiftUIPaintContext {
    public let tables: NvRuntimeTables
    public let table: TableReader
    public let rowIndex: Int
    public let nodeIndex: Int
    public let nodeId: NodeId
    public let rect: CGRect
    public let cornerRadius: CGFloat
    public let store: NvSceneStore
    public let phase: NvSwiftUIPaintPhase
    public let displayScale: CGFloat
    public let asyncAllowed: Bool

    public init(
        tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int,
        nodeId: NodeId, rect: CGRect, cornerRadius: CGFloat, store: NvSceneStore, phase: NvSwiftUIPaintPhase,
        displayScale: CGFloat = 1, asyncAllowed: Bool = false
    ) {
        self.tables = tables; self.table = table; self.rowIndex = rowIndex; self.nodeIndex = nodeIndex
        self.nodeId = nodeId; self.rect = rect; self.cornerRadius = cornerRadius; self.store = store; self.phase = phase
        self.displayScale = displayScale; self.asyncAllowed = asyncAllowed
    }
}

/// Zero-coupling SwiftUI canvas painter for an opt-in capability module (`nv.svg`, `nv.canvas`, etc.).
public protocol NvSwiftUIPaintComponent: AnyObject, Sendable {
    var tableKey: Key64 { get }
    var phase: NvSwiftUIPaintPhase { get }
    func paint(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext)
    /// Returns `true` when `nodeIndex` renders live time-varying output requiring a 1 Hz redraw tick.
    func isTimeVarying(tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> Bool
    /// Optional fallback VoiceOver role and label when `nv.accessibility` omits them (e.g. `nv.image` `alt`).
    func accessibilityFallback(tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> (role: NvAccessibilityRole, label: String)?
    /// Applies changes even when the scene has no dirty rows.
    func setReducedMotion(_ reduced: Bool)
    /// Responds to OS memory pressure.
    func onMemoryPressure(_ level: NvMemoryPressureLevel)
}

public extension NvSwiftUIPaintComponent {
    var phase: NvSwiftUIPaintPhase { .beforeBorders }
    func isTimeVarying(tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> Bool { false }
    func accessibilityFallback(tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> (role: NvAccessibilityRole, label: String)? { nil }
    func setReducedMotion(_ reduced: Bool) {}
    func onMemoryPressure(_ level: NvMemoryPressureLevel) {}
}

/// Accessibility metadata exposed by an `NvSwiftUIOverlayComponent` when `nv.accessibility` omits explicit values.
public struct NvOverlayAccessibilityInfo: Equatable, Sendable {
    public let role: NvAccessibilityRole
    public let label: String
    public let value: String?
    public let hint: String?
    public let isSecure: Bool

    public init(role: NvAccessibilityRole, label: String, value: String? = nil, hint: String? = nil, isSecure: Bool = false) {
        self.role = role; self.label = label; self.value = value; self.hint = hint; self.isSecure = isSecure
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
public struct NvAnyOverlayDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let tableKey: Key64
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let opacity: Double
    /// Local-space 4×4 transform (`T(-frame.origin) * surfaceMat * T(frame.origin)`) applied to
    /// non-text overlays when this node or an ancestor has a non-translation `nv.transform`.
    public let transform: NvMat4?
    private let box: any AnyOverlayPayloadBox

    public init<T: Equatable & Sendable>(
        id: NodeId, tableKey: Key64, frame: CGRect, visibleClip: CGRect?, opacity: Double,
        transform: NvMat4? = nil, payload: T
    ) {
        self.id = id; self.tableKey = tableKey; self.frame = frame; self.visibleClip = visibleClip
        self.opacity = opacity; self.transform = transform
        self.box = TypedOverlayPayloadBox(value: payload)
    }

    private init(
        id: NodeId, tableKey: Key64, frame: CGRect, visibleClip: CGRect?, opacity: Double,
        transform: NvMat4?, box: any AnyOverlayPayloadBox
    ) {
        self.id = id; self.tableKey = tableKey; self.frame = frame; self.visibleClip = visibleClip
        self.opacity = opacity; self.transform = transform; self.box = box
    }

    public func withTransform(_ transform: NvMat4?) -> NvAnyOverlayDescriptor {
        NvAnyOverlayDescriptor(
            id: id, tableKey: tableKey, frame: frame, visibleClip: visibleClip,
            opacity: opacity, transform: transform, box: box
        )
    }

    public func payload<T>(as type: T.Type = T.self) -> T? { box.rawValue as? T }

    public static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.id == rhs.id && lhs.tableKey == rhs.tableKey && lhs.frame == rhs.frame &&
            lhs.visibleClip == rhs.visibleClip && lhs.opacity == rhs.opacity &&
            lhs.transform == rhs.transform && lhs.box.isEqual(to: rhs.box)
    }
}

/// Zero-coupling SwiftUI interactive overlay component for an opt-in capability module.
public protocol NvSwiftUIOverlayComponent: AnyObject, Sendable {
    var tableKey: Key64 { get }
    /// Whether this platform mounts interactive overlay views for matching nodes (otherwise passive canvas fallback draws).
    var mountsNativeOverlays: Bool { get }
    /// Whether this overlay paints its own border and children above the native overlay view (e.g. backdrop blur).
    var rendersChildrenInOverlay: Bool { get }
    /// Whether this overlay owns its `Visual` background and border chrome (skipping canvas bg/border in mounted and fallback paths).
    var paintsOwnChrome: Bool { get }
    /// Whether this overlay provides a host-side intrinsic leaf measurer (`NvRuntimeApi.set_leaf_measurer`).
    var hasLeafMeasurer: Bool { get }
    /// Measures intrinsic content-box dimensions for a standalone leaf node during runtime layout;
    /// return `nil` to defer (always return `nil` when `input.hasVisualChildren` is `true`).
    func measureLeaf(_ input: NvLeafMeasureInput, textMeasurer: NvLeafTextMeasurer) -> CGSize?
    /// Whether this overlay's native control owns pointer down/drag gestures directly (suppressing
    /// fallback raw `pointerDown` dispatch so native controls never race Skia fallback handlers).
    var ownsNativePointer: Bool { get }
    /// Per-node check whether `nodeIndex` currently owns native pointer handling.
    func ownsNativePointer(tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> Bool
    func makeDescriptor(
        tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int,
        nodeId: NodeId, borderBox: CGRect, visibleClip: CGRect?, opacity: Double
    ) -> NvAnyOverlayDescriptor?
    /// Passive canvas fallback drawn when the node is not mounted as a native overlay.
    func paintFallback(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext)
    /// VoiceOver metadata exposed when the node is rendered passively or collected for accessibility.
    func accessibilityInfo(
        tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int
    ) -> NvOverlayAccessibilityInfo?
    /// Returns `true` when `nodeIndex` renders live time-varying fallback output requiring a 1 Hz redraw tick.
    func isTimeVarying(in tables: NvRuntimeTables, nodeIndex: Int) -> Bool
    /// Builds the interactive SwiftUI overlay view for `descriptor`.
    @MainActor func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView
    /// Responds to OS memory pressure (`NV_MEMORY_PRESSURE_*`).
    func onMemoryPressure(_ level: NvMemoryPressureLevel)
}

public extension NvSwiftUIOverlayComponent {
    var mountsNativeOverlays: Bool { true }
    var rendersChildrenInOverlay: Bool { false }
    var paintsOwnChrome: Bool { false }
    var hasLeafMeasurer: Bool { false }
    func measureLeaf(_ input: NvLeafMeasureInput, textMeasurer: NvLeafTextMeasurer) -> CGSize? { nil }
    var ownsNativePointer: Bool { false }
    func ownsNativePointer(tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> Bool {
        ownsNativePointer && mountsNativeOverlays && !tables.hasVisualChildren(nodeIndex) && !tables.isSubtreeDisabled(nodeIndex)
    }
    func paintFallback(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {}
    func onMemoryPressure(_ level: NvMemoryPressureLevel) {}
    func accessibilityInfo(tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> NvOverlayAccessibilityInfo? { nil }
    func isTimeVarying(in tables: NvRuntimeTables, nodeIndex: Int) -> Bool { false }
}

public extension View {
    /// Applies explicit `Visual` background fill (or wide-gamut `backgroundColor`), corner-radius clip, and border stroke onto a native SwiftUI overlay.
    @ViewBuilder
    func nvOverlayChrome(background: NvColor? = nil, backgroundColor: Color? = nil, borderColor: NvColor?, borderWidth: CGFloat, cornerRadius: CGFloat) -> some View {
        let withBg = self.background(backgroundColor ?? NvSceneRenderer.color(background) ?? .clear)
        let clipped: AnyView = cornerRadius > 0 ? AnyView(withBg.clipShape(RoundedRectangle(cornerRadius: cornerRadius))) : AnyView(withBg)
        if borderWidth > 0, let stroke = NvSceneRenderer.color(borderColor) {
            clipped.overlay(RoundedRectangle(cornerRadius: cornerRadius).strokeBorder(stroke, lineWidth: borderWidth))
        } else { clipped }
    }

    /// Applies conditional non-empty accessibility label and hint metadata to a native SwiftUI overlay.
    @ViewBuilder
    func nvOverlayAccessibility(label: String, hint: String?) -> some View {
        let labeled: AnyView = label.isEmpty ? AnyView(self) : AnyView(self.accessibilityLabel(Text(label)))
        if let hint, !hint.isEmpty { labeled.accessibilityHint(Text(hint)) } else { labeled }
    }

    /// Absorbs pointer/tap hits over a disabled native SwiftUI control so taps never fall through to underlying nodes.
    @ViewBuilder
    func nvAbsorbDisabledHits(width: CGFloat, height: CGFloat) -> some View {
        #if os(tvOS)
        self.frame(width: width, height: height).contentShape(Rectangle()).onTapGesture {}.accessibilityHidden(true)
        #else
        self.frame(width: width, height: height).contentShape(Rectangle()).highPriorityGesture(DragGesture(minimumDistance: 0)).accessibilityHidden(true)
        #endif
    }
}

public extension NvSurfaceController {
    /// Dispatches a synthetic `.press` event centered on `frame` when `enabled` is true.
    @MainActor
    func dispatchOverlayPress(nodeId: NodeId, frame: CGRect, enabled: Bool) {
        guard enabled else { return }
        dispatchBatch {
            $0.pushPress(surface: surfaceId, node: nodeId.raw, timestamp: EventRecord.nowUs(),
                         x: Float(frame.midX), y: Float(frame.midY))
        }
    }
}

/// Immutable per-scene snapshot of bound 128-slot paint & overlay component entries and bitmasks,
/// cached per-surface on `NvSceneStore` so shared registries never race or cross-corrupt.
public struct BoundComponentSlots: @unchecked Sendable {
    public let sceneEpoch: UInt32, tableCount: Int, registryRevision: UInt64
    fileprivate let slots: [(component: any NvSwiftUIPaintComponent, tableIndex: Int)?]
    fileprivate let maskLo: UInt64, maskHi: UInt64
    fileprivate let overlaySlots: [(component: any NvSwiftUIOverlayComponent, tableIndex: Int)?]
    fileprivate let overlayMaskLo: UInt64, overlayMaskHi: UInt64

    @inline(__always)
    public func matches(scene: NvScene, revision: UInt64) -> Bool {
        sceneEpoch == scene.sceneEpoch && tableCount == scene.tables.count && registryRevision == revision
    }
    @inline(__always)
    public func hasSlot(_ primarySlot: UInt8) -> Bool {
        primarySlot < 64 ? (maskLo & (UInt64(1) &<< primarySlot)) != 0
                         : primarySlot < 128 && (maskHi & (UInt64(1) &<< (primarySlot - 64))) != 0
    }
    @inline(__always)
    public func entry(forSlot primarySlot: UInt8) -> (component: any NvSwiftUIPaintComponent, tableIndex: Int)? {
        let i = Int(primarySlot); return i < slots.count ? slots[i] : nil
    }
    @inline(__always) public var hasOverlaySlots: Bool { overlayMaskLo != 0 || overlayMaskHi != 0 }
    @inline(__always)
    public func hasOverlaySlot(_ primarySlot: UInt8) -> Bool {
        primarySlot < 64 ? (overlayMaskLo & (UInt64(1) &<< primarySlot)) != 0
                         : primarySlot < 128 && (overlayMaskHi & (UInt64(1) &<< (primarySlot - 64))) != 0
    }
    /// The overlay component realizing a node with `primarySlot` and table bitset `tableSet`: its
    /// primary table's, else the lowest-slot registered table attached to it (a modifier table
    /// such as `nv.context_menu`, which never becomes primary), like the Apple host's view-bitset match.
    @inline(__always)
    public func overlaySlot(primarySlot: UInt8, tableSet: (UInt32, UInt32, UInt32, UInt32)) -> UInt8? {
        if hasOverlaySlot(primarySlot) { return primarySlot }
        let lo = (UInt64(tableSet.0) | UInt64(tableSet.1) << 32) & overlayMaskLo
        if lo != 0 { return UInt8(lo.trailingZeroBitCount) }
        let hi = (UInt64(tableSet.2) | UInt64(tableSet.3) << 32) & overlayMaskHi
        return hi != 0 ? UInt8(64 + hi.trailingZeroBitCount) : nil
    }
    @inline(__always)
    public func overlayEntry(forSlot primarySlot: UInt8) -> (component: any NvSwiftUIOverlayComponent, tableIndex: Int)? {
        let i = Int(primarySlot); return i < overlaySlots.count ? overlaySlots[i] : nil
    }
    /// `true` iff at least one active, non-`display: none` bound paint or overlay node is time-varying.
    public func hasTimeVaryingNodes(in tables: NvRuntimeTables) -> Bool {
        guard maskLo != 0 || maskHi != 0 || overlayMaskLo != 0 || overlayMaskHi != 0 else { return false }
        let scene = tables.scene
        for s in 0..<slots.count {
            guard let entry = slots[s], let table = scene.table(entry.tableIndex), table.rowCount > 0 else { continue }
            for r in 0..<table.rowCount {
                let idx = table.isSparse ? (table.owner(r).flatMap { scene.index(of: NodeId(raw: $0)) } ?? -1) : r
                guard idx >= 0, let row = scene.row(idx), row.primary_slot == UInt8(s), !tables.isDisplayNone(idx) else { continue }
                if entry.component.isTimeVarying(tables: tables, table: table, rowIndex: r, nodeIndex: idx) { return true }
            }
        }
        for s in 0..<overlaySlots.count {
            guard let entry = overlaySlots[s], let table = scene.table(entry.tableIndex), table.rowCount > 0 else { continue }
            for r in 0..<table.rowCount {
                let idx = table.isSparse ? (table.owner(r).flatMap { scene.index(of: NodeId(raw: $0)) } ?? -1) : r
                guard idx >= 0, let row = scene.row(idx), row.primary_slot == UInt8(s), !tables.isDisplayNone(idx) else { continue }
                if entry.component.isTimeVarying(in: tables, nodeIndex: idx) { return true }
            }
        }
        return false
    }
}

/// Thread-safe registry of SwiftUI paint & interactive overlay components snapshotting immutable `BoundComponentSlots`.
public final class NvSwiftUIComponentRegistry: @unchecked Sendable {
    public static let maxSlots = 128
    private let lock = NSLock()
    private var reducedMotion = false

    @MainActor
    func setReducedMotion(_ reduced: Bool) {
        lock.lock()
        guard reducedMotion != reduced else { lock.unlock(); return }
        reducedMotion = reduced
        _revision &+= 1
        let snapshot = entries
        lock.unlock()
        for component in snapshot { component.setReducedMotion(reduced) }
    }

    private var entries: [any NvSwiftUIPaintComponent] = []
    private var overlayEntries: [any NvSwiftUIOverlayComponent] = []
    private var _revision: UInt64 = 0, nextObserverId: UInt64 = 1
    private var observers: [UInt64: @Sendable () -> Void] = [:]

    public init(
        _ components: [any NvSwiftUIPaintComponent] = [],
        overlays: [any NvSwiftUIOverlayComponent] = []
    ) {
        if !components.isEmpty { register(components) }
        if !overlays.isEmpty { registerOverlays(overlays) }
    }

    public var revision: UInt64 { lock.lock(); defer { lock.unlock() }; return _revision }
    public var paintCount: Int { lock.lock(); defer { lock.unlock() }; return entries.count }
    public var overlayCount: Int { lock.lock(); defer { lock.unlock() }; return overlayEntries.count }
    public var count: Int { lock.lock(); defer { lock.unlock() }; return entries.count + overlayEntries.count }

    public func register(_ component: any NvSwiftUIPaintComponent) { register([component]) }

    public func register(_ components: [any NvSwiftUIPaintComponent]) {
        guard !components.isEmpty else { return }
        lock.lock()
        for c in components { entries.removeAll { $0.tableKey == c.tableKey }; entries.append(c) }
        _revision &+= 1
        let cbs = Array(observers.values)
        let reduced = reducedMotion
        lock.unlock()
        for component in components { component.setReducedMotion(reduced) }
        for cb in cbs { cb() }
    }

    public func register(_ overlay: any NvSwiftUIOverlayComponent) { registerOverlays([overlay]) }

    public func registerOverlays(_ overlays: [any NvSwiftUIOverlayComponent]) {
        guard !overlays.isEmpty else { return }
        lock.lock()
        for o in overlays { overlayEntries.removeAll { $0.tableKey == o.tableKey }; overlayEntries.append(o) }
        _revision &+= 1
        let cbs = Array(observers.values)
        lock.unlock()
        for cb in cbs { cb() }
    }

    public func overlayComponent(for tableKey: Key64) -> (any NvSwiftUIOverlayComponent)? {
        lock.lock(); defer { lock.unlock() }
        return overlayEntries.first { $0.tableKey == tableKey }
    }

    public func overlayComponentsSnapshot() -> [any NvSwiftUIOverlayComponent] {
        lock.lock(); defer { lock.unlock() }
        return overlayEntries
    }

    /// The table key of every registered paint component and of every overlay that mounts its
    /// native view on this platform, ascending and unique: what this host realizes, as reported in
    /// `NV_EVENT_WINDOW_HOST_ENVIRONMENT`. An overlay that only paints a passive fallback here is
    /// left out, so the control draws its own interactive UI instead.
    public var realizedTableKeys: [Key64] {
        lock.lock(); let paintSnap = entries; let overlaySnap = overlayEntries; lock.unlock()
        let keys = paintSnap.map(\.tableKey) + overlaySnap.lazy.filter(\.mountsNativeOverlays).map(\.tableKey)
        return Set(keys).sorted { $0.value < $1.value }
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

    /// Broadcasts OS memory pressure `level` to all registered paint and overlay components
    /// strictly outside the registry lock.
    public func notifyMemoryPressure(_ level: NvMemoryPressureLevel) {
        lock.lock()
        let paintSnap = entries
        let overlaySnap = overlayEntries
        lock.unlock()
        for component in paintSnap { component.onMemoryPressure(level) }
        for overlay in overlaySnap { overlay.onMemoryPressure(level) }
    }

    /// Snapshots an immutable `BoundComponentSlots` binding registered paint & overlay components to `scene`.
    public func bind(scene: NvScene) -> BoundComponentSlots {
        lock.lock(); let paintSnap = entries; let overlaySnap = overlayEntries; let rev = _revision; lock.unlock()
        let epoch = scene.sceneEpoch, tableCount = scene.tables.count
        guard (!paintSnap.isEmpty || !overlaySnap.isEmpty), tableCount > 0 else {
            return BoundComponentSlots(
                sceneEpoch: epoch, tableCount: tableCount, registryRevision: rev,
                slots: [], maskLo: 0, maskHi: 0, overlaySlots: [], overlayMaskLo: 0, overlayMaskHi: 0
            )
        }
        func bindEntries<C>(_ items: [C], key: (C) -> Key64) -> ([(component: C, tableIndex: Int)?], UInt64, UInt64) {
            var arr: [(component: C, tableIndex: Int)?] = items.isEmpty ? [] : Array(repeating: nil, count: Self.maxSlots)
            var lo: UInt64 = 0, hi: UInt64 = 0
            for c in items {
                let k = key(c)
                for ti in 0..<tableCount {
                    let raw = scene.tables[ti]
                    guard Key64(lo: raw.key_lo, hi: raw.key_hi) == k else { continue }
                    let s = Int(raw.slot)
                    if s >= 0 && s < Self.maxSlots { arr[s] = (c, ti); if s < 64 { lo |= UInt64(1) &<< s } else { hi |= UInt64(1) &<< (s - 64) } }
                    break
                }
            }
            return (arr, lo, hi)
        }
        let (slots, maskLo, maskHi) = bindEntries(paintSnap) { $0.tableKey }
        let (overlaySlots, overlayMaskLo, overlayMaskHi) = bindEntries(overlaySnap) { $0.tableKey }
        return BoundComponentSlots(sceneEpoch: epoch, tableCount: tableCount, registryRevision: rev,
                                   slots: slots, maskLo: maskLo, maskHi: maskHi,
                                   overlaySlots: overlaySlots, overlayMaskLo: overlayMaskLo, overlayMaskHi: overlayMaskHi)
    }
}
