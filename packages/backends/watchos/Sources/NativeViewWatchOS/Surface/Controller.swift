import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import SwiftUI
#if os(macOS)
import AppKit
#endif

/// Weak controller reference handed to runtime callbacks (`wake`, `intrinsic_size_invalidated`);
/// only dereferenced on the main queue.
private final class WeakController: @unchecked Sendable {
    weak var value: NvSurfaceController?
    init(_ value: NvSurfaceController) { self.value = value }
}

/// Measured surface dimensions and optional text baselines returned by ABI v6 `measure_surface`.
public struct NvSurfaceMeasurement: Equatable, Sendable {
    public let size: CGSize
    public let firstBaseline: CGFloat?
    public let lastBaseline: CGFloat?

    public init(size: CGSize, firstBaseline: CGFloat? = nil, lastBaseline: CGFloat? = nil) {
        self.size = size
        self.firstBaseline = firstBaseline
        self.lastBaseline = lastBaseline
    }
}

// MARK: - Surface Controller (`libnv_runtime` surface + attached `nv_get_interface` app)

/// One NV surface hosted by `libnv_runtime`: attaches an app (static, explicit, process image,
/// or a `.dylib` the runtime loads and hot-reloads with state carried over), pairs with a remote
/// dev server, forwards props / input / hot patches / state snapshots, drives frames from the
/// runtime wake callback, negotiates Model A intrinsic sizing/baselines via ABI v6
/// `measure_surface`, and publishes the zero-copy scene through ``store``.
public final class NvSurfaceController: ObservableObject {
    private static var nextSurfaceId: UInt32 = 1
    private static let idLock = NSLock()

    public let surfaceId: UInt32
    public let session: NvRuntimeSession
    public let store: NvSceneStore
    public private(set) var resolutionSource: NvInterfaceResolutionSource?
    @Published public internal(set) var isPaired = false
    /// Monotonically increments whenever the runtime fires `intrinsic_size_invalidated_callback`.
    @Published public private(set) var intrinsicSizeRevision: UInt64 = 0

    /// Receives every event the app emits, in order, on the owner thread.
    public var onEvent: ((BatchEvent) -> Void)?

    /// `true` when `dispatchBatch` runs synchronously against an in-process / dylib app.
    public var dispatchesSynchronously: Bool { !isPaired }

    private var lastPropsValue: DynamicValue?
    private var lastDirectPropsEqual: ((Any) -> Bool)?
    private var lastDisplayCorners: DisplayCornerRadii?
    private var lastTextScale: Float?
    #if os(macOS)
    internal weak var macWindowProbeView: NSView?
    #endif
    var inboundBatch = EventBatchBuilder()
    var lastTick: CFTimeInterval = 0
    var pumpScheduled = false
    var tickTimer: DispatchSourceTimer?
    private var memoryPressureObserver: NvMemoryPressureObserver?
    private var componentsObserverId: UInt64 = 0
    private var registeredLeafMeasurers: [Key64: ObjectIdentifier] = [:]
    internal var onTickSchedule: ((_ demand: UInt32, _ delayMs: UInt32) -> Void)?
    private let intrinsicLock = NSLock()
    private var intrinsicInvalidationScheduled = false

    /// Creates a runtime surface and attaches the app: `getInterface` when given, else the
    /// `dylibPath` module (loaded by the runtime), else `vtableSymbol` from the static table or the
    /// process image.
    public init(
        surfaceId: UInt32? = nil,
        vtableSymbol: String = "nv_get_interface",
        getInterface: NvGetInterfaceFn? = nil,
        dylibPath: String? = nil,
        staticTable: NvStaticInterfaceTable = .shared,
        runtimeApi: UnsafePointer<NvRuntimeApi>? = NvRuntimeSession.linkedApi(),
        textMeasurer: NvTextMeasuring? = NvCoreTextMeasurer(),
        components: NvSwiftUIComponentRegistry = NvSwiftUIComponentRegistry()
    ) throws {
        if let surfaceId {
            self.surfaceId = surfaceId
        } else {
            Self.idLock.lock()
            self.surfaceId = Self.nextSurfaceId
            Self.nextSurfaceId &+= 1
            Self.idLock.unlock()
        }
        session = try NvRuntimeSession(api: runtimeApi, surfaceId: self.surfaceId)
        store = NvSceneStore(session: session, components: components)
        try session.setParagraphMeasurer(textMeasurer)
        let weakSelf = WeakController(self)
        try session.setWakeHandler { DispatchQueue.main.async { weakSelf.value?.schedulePump() } }
        try installIntrinsicSizeInvalidationCallback()
        memoryPressureObserver = NvMemoryPressureObserver { level in _ = weakSelf.value?.notifyMemoryPressure(level) }
        componentsChanged()
        syncDisplayCorners(surfaceFrame: nil)
        componentsObserverId = components.addObserver {
            if Thread.isMainThread {
                weakSelf.value?.componentsChanged()
            } else {
                DispatchQueue.main.async {
                    weakSelf.value?.componentsChanged()
                    weakSelf.value?.schedulePump()
                }
            }
        }
        if getInterface == nil, let dylibPath, !dylibPath.isEmpty {
            try load(dylibPath: dylibPath)
        } else if let resolved = NvInterfaceResolver.resolve(
            symbol: vtableSymbol, getInterface: getInterface, staticTable: staticTable)
        {
            try attach(resolved)
        }
    }

    deinit {
        memoryPressureObserver?.stop()
        if componentsObserverId != 0 { store.components.removeObserver(componentsObserverId) }
        scrollPaging.reset()
        cancelTickTimer()
        // Explicitly unregister and drain runtime callbacks before `session` tears down.
        _ = try? session.setIntrinsicSizeInvalidatedHandler(nil)
        _ = try? session.setWakeHandler(nil)
        session.clearAllLeafMeasurers()
    }

    /// Follows a change of the registered components: leaf measurers and the host environment.
    private func componentsChanged() {
        syncLeafMeasurers()
        pushHostEnvironment()
    }

    /// Reports toolkit and realized tables (`NV_EVENT_WINDOW_HOST_ENVIRONMENT`).
    public func pushHostEnvironment() {
        var presenter: [Key64] = []
        if NvZoomTransitionSupport.isAvailable { presenter.append(Key64(nvHostCapNativeZoomTransition)) }
        let payload = NvHostEnvironment.encode(toolkit: nvHostToolkitSwiftui, tableKeys: store.components.realizedTableKeys + presenter)
        pushHostEvent(serviceId: nvServiceWindow, eventId: nvEventWindowHostEnvironment, payload: Data(payload))
    }

    /// Pushes deduplicated hardware display corner radii (`NV_EVENT_WINDOW_DISPLAY_CORNERS`).
    @discardableResult
    public func pushDisplayCorners(_ corners: DisplayCornerRadii) -> Bool {
        let clean = corners.sanitized()
        if lastDisplayCorners == clean { return false }
        let payload = Data(NvDisplayCorners.encode(clean))
        do {
            try session.pushHostEvent(serviceId: nvServiceWindow, eventId: nvEventWindowDisplayCorners, payload: payload)
            lastDisplayCorners = clean
            return true
        } catch {
            return false
        }
    }

    /// C-ABI `NvDisplayCornerRadii` convenience overload for `pushDisplayCorners(_:)`.
    @discardableResult
    public func pushDisplayCorners(_ corners: NvDisplayCornerRadii) -> Bool {
        pushDisplayCorners(DisplayCornerRadii(
            topLeft: corners.top_left, topRight: corners.top_right,
            bottomRight: corners.bottom_right, bottomLeft: corners.bottom_left,
            continuous: corners.continuous != 0
        ))
    }

    /// Synchronizes host intrinsic leaf measurers from `store.components` onto `session`.
    public func syncLeafMeasurers() {
        let overlays = store.components.overlayComponentsSnapshot()
        var desired: [Key64: any NvSwiftUIOverlayComponent] = [:]
        for overlay in overlays where overlay.hasLeafMeasurer {
            desired[overlay.tableKey] = overlay
        }
        for key in Array(registeredLeafMeasurers.keys) where desired[key] == nil {
            if (try? session.clearLeafMeasurer(tableKey: key)) != nil {
                registeredLeafMeasurers.removeValue(forKey: key)
            }
        }
        for (key, overlay) in desired {
            let oid = ObjectIdentifier(overlay)
            guard registeredLeafMeasurers[key] != oid else { continue }
            if (try? session.setLeafMeasurer(tableKey: key) { input, textMeasurer in
                overlay.measureLeaf(input, textMeasurer: textMeasurer)
            }) != nil {
                registeredLeafMeasurers[key] = oid
            }
        }
    }

    /// Forwards live OS `prefers-reduced-motion` (`true` = reduce) into the runtime session.
    public func setReducedMotion(_ reduced: Bool) {
        try? session.setReducedMotion(reduced)
    }

    /// Pushes deduplicated live OS dynamic text scale (`NV_EVENT_WINDOW_TEXT_SCALE`, clamped to `[0.5, 3.5]`).
    @discardableResult
    public func pushTextScale(_ scale: Float) -> Bool {
        guard scale.isFinite, scale > 0 else { return false }
        let clamped = min(max(scale, 0.5), 3.5)
        if lastTextScale == clamped { return false }
        var bits = clamped.bitPattern.littleEndian
        let payload = withUnsafeBytes(of: &bits) { Data($0) }
        do {
            try session.pushHostEvent(serviceId: nvServiceWindow, eventId: nvEventWindowTextScale, payload: payload)
            lastTextScale = clamped
            return true
        } catch {
            return false
        }
    }

    private func installIntrinsicSizeInvalidationCallback() throws {
        let weakSelf = WeakController(self)
        try session.setIntrinsicSizeInvalidatedHandler {
            weakSelf.value?.scheduleIntrinsicSizeInvalidation()
        }
    }

    private func scheduleIntrinsicSizeInvalidation() {
        intrinsicLock.lock()
        if intrinsicInvalidationScheduled {
            intrinsicLock.unlock()
            return
        }
        intrinsicInvalidationScheduled = true
        intrinsicLock.unlock()
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.intrinsicLock.lock()
            self.intrinsicInvalidationScheduled = false
            self.intrinsicLock.unlock()
            self.intrinsicSizeRevision &+= 1
        }
    }

    // MARK: App lifecycle

    /// Attaches an in-process app (explicit, static, or process image), replacing any previous one.
    public func attach(_ resolved: NvResolvedInterface) throws {
        try session.attachApp(resolved.getInterface)
        adopt(resolved.source)
    }

    /// Loads and attaches the app `.dylib` at `dylibPath`, replacing any previous app.
    public func load(dylibPath: String) throws {
        try session.loadAppModule(path: dylibPath, carryState: false)
        adopt(.dynamicLibrary)
    }

    /// Tier-2 hot swap: the runtime loads the rebuilt `.dylib` and carries the running app's state
    /// into it before its first frame.
    public func reload(dylibPath: String) throws {
        try session.loadAppModule(path: dylibPath, carryState: true)
        adopt(.dynamicLibrary)
    }

    public func detach() throws {
        try session.attachApp(nil)
        _ = try? session.setIntrinsicSizeInvalidatedHandler(nil)
        releaseLocalApp()
    }

    private func adopt(_ source: NvInterfaceResolutionSource) {
        releaseLocalApp()
        resolutionSource = source
        _ = try? installIntrinsicSizeInvalidationCallback()
        pump()
    }

    private func releaseLocalApp() {
        scrollPaging.reset()
        resolutionSource = nil
        lastPropsValue = nil
        lastDirectPropsEqual = nil
    }

    public var isMounted: Bool { resolutionSource != nil }

    // MARK: Pairing

    public func pair(uri: String, token: String = "") throws {
        try session.pairConnect(uri: uri, token: token)
        releaseLocalApp()
        _ = try? installIntrinsicSizeInvalidationCallback()
        isPaired = session.isPaired
    }

    public func unpair() throws {
        try session.pairDisconnect()
        scrollPaging.reset()
        isPaired = false
    }

    // MARK: Props, input, dev loop

    /// Typed props (`NvDirectEncodable & Equatable`): skipped when equal to the last push.
    @discardableResult
    public func setDirectProps<P: NvDirectEncodable & Equatable>(_ props: P) -> Bool {
        if let eq = lastDirectPropsEqual, eq(props) { return false }
        guard let changed = push({ try session.setProps(props) }) else { return false }
        lastPropsValue = nil
        lastDirectPropsEqual = { ($0 as? P) == props }
        return changed
    }

    /// Typed props without equality dedup.
    @discardableResult
    public func setDirectProps<P: NvDirectEncodable>(_ props: P) -> Bool {
        lastPropsValue = nil
        lastDirectPropsEqual = nil
        return push { try session.setProps(props) } ?? false
    }

    /// Dynamic props, a map: skipped when equal to the last push.
    @discardableResult
    public func setProps(_ props: DynamicValue) -> Bool {
        guard lastPropsValue != props, let changed = push({ try session.setProps(props) }) else { return false }
        lastPropsValue = props
        lastDirectPropsEqual = nil
        return changed
    }

    @discardableResult
    public func setProps(_ props: [String: Any]) -> Bool {
        guard let value = try? DynamicValue(any: props) else { return false }
        return setProps(value)
    }

    private func push(_ setProps: () throws -> Bool) -> Bool? {
        guard let changed = try? setProps() else { return nil }
        pump()
        return changed
    }

    /// Swaps `inboundBatch` into a local buffer before dispatching so re-entrant calls inside
    /// `session.dispatch` never alias or clobber the active batch, reusing capacity in steady state.
    @discardableResult
    private func sendInboundBatch(_ fill: (inout EventBatchBuilder) -> Bool) -> Bool {
        var batch = EventBatchBuilder()
        swap(&batch, &inboundBatch)
        batch.clear()
        let ok = fill(&batch) && !batch.isEmpty
        let changed = ok ? ((try? batch.withRawBatch { try session.dispatch($0) }) ?? false) : false
        batch.clear()
        if inboundBatch.isEmpty { swap(&inboundBatch, &batch) }
        if ok { pump() }
        return changed
    }

    /// The scene canvas's raw pointer forwarder (one per surface, so active contacts survive view
    /// updates).
    lazy var scenePointers = NvScenePointerForwarder(self)

    /// Dispatches the events `build` pushes as one batch and pumps the runtime; returns whether the
    /// app requested a re-render. Pushed `focus` / `blur` events move ``focusedNodeId``.
    @discardableResult
    public func dispatchBatch(_ build: (inout EventBatchBuilder) -> Void) -> Bool {
        sendInboundBatch { batch in
            build(&batch)
            guard !batch.isEmpty else { return false }
            batch.withValidated { reader in
                reader.forEach { _, record in trackFocus(record) }
            }
            return true
        }
    }

    /// Dispatches one word event of the module table `table` on `node`, stamped now.
    @discardableResult
    public func dispatchTableEvent(_ table: Key64, _ event: UInt32, node: NodeId, p0: UInt32 = 0) -> Bool {
        dispatchBatch {
            $0.pushTableEvent(table: table, surface: surfaceId, node: node.raw, timestamp: EventRecord.nowUs(), event: event, p0: p0)
        }
    }

    /// Dispatches the custom event `name` with `value` as its data.
    public func dispatchCommand(name: String, value: DynamicValue, nodeId: UInt32 = NodeId.root.raw) {
        dispatchBatch {
            $0.pushCustom(surface: surfaceId, node: nodeId, timestamp: EventRecord.nowUs(), name: name, data: value.bytes)
        }
    }

    public func dispatchCommand(name: String, args: [String: Any] = [:]) {
        if let value = try? DynamicValue(any: args) { dispatchCommand(name: name, value: value) }
    }

    @discardableResult
    public func dispatchClose(_ ids: [NodeId], timestampUs: UInt64? = nil) -> Bool {
        guard !ids.isEmpty else { return false }
        let ts = timestampUs ?? EventRecord.nowUs()
        return dispatchBatch { batch in
            for id in ids {
                batch.pushCustom(surface: surfaceId, node: id.raw, timestamp: ts, name: "close", data: EmptyCollection<UInt8>(), flags: .noBubble)
            }
        }
    }

    /// The focused node (raw `NodeId`, `0`: none), tracked from the `focus` / `blur` events this
    /// surface dispatches (its native controls report them, primary presses and Tab move it, and
    /// `OverlayFocusRestore` traps/restores it across modals) and validated against every frame's
    /// `focusable` fact.
    public internal(set) var focusedNodeId: UInt32 = 0
    var closeKeyPress = CloseKeyPress()
    var overlayFocus = OverlayFocusRestore()
    var settlingFocus = false
    var focusSyncedAgain = false
    let scrollPaging = NvScrollPagingState()

    @discardableResult
    public func applyHotPatch(_ patch: Data) -> Bool {
        let changed = (try? session.applyHotPatch(patch)) ?? false
        pump()
        return changed
    }

    /// Pushes an unsolicited host event (e.g. `NV_SERVICE_WINDOW` insets) directly to
    /// `libnv_runtime` without mutating any `@Published` SwiftUI property.
    public func pushHostEvent(serviceId: UInt32, eventId: UInt32, payload: Data) {
        _ = try? session.pushHostEvent(serviceId: serviceId, eventId: eventId, payload: payload)
    }

    // MARK: Model A Layout Measurement & Baselines (ABI v6)

    /// Fallback intrinsic size used only when `measure_surface` fails or no scene is laid out yet.
    public var fallbackIntrinsicSize = CGSize(width: 240, height: 120)
}
