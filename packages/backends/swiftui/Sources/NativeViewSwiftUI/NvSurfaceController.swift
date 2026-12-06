import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import QuartzCore
import SwiftUI
#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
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

/// Result of `NvRuntimeSession.focusTraverse(current:direction:flags:)`.
public struct NvFocusTraverseOutcome: Equatable, Sendable {
    public let target: NodeId
    public let flags: UInt32
    public var isTrapped: Bool { (flags & UInt32(NV_FOCUS_TRAVERSE_OUT_TRAPPED)) != 0 }
    public var didScroll: Bool { (flags & UInt32(NV_FOCUS_TRAVERSE_OUT_SCROLLED)) != 0 }
    public var didWrap: Bool { (flags & UInt32(NV_FOCUS_TRAVERSE_OUT_WRAPPED)) != 0 }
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
    @Published public private(set) var isPaired = false
    /// Monotonically increments whenever the runtime fires `intrinsic_size_invalidated_callback`.
    @Published public private(set) var intrinsicSizeRevision: UInt64 = 0

    public var onEvent: ((NvEvent) -> Void)?

    /// `true` when `dispatchEvents` runs synchronously against an in-process / dylib app.
    public var dispatchesSynchronously: Bool { !isPaired }

    private var lastPropsValue: NvBinValue?
    private var lastDirectPropsEqual: ((Any) -> Bool)?
    private var inboundBatch = EventBatchBuilder()
    private var lastTick: CFTimeInterval = 0
    private var pumpScheduled = false
    private var tickTimer: DispatchSourceTimer?
    private var memoryPressureObserver: NvMemoryPressureObserver?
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
        cancelTickTimer()
        // Explicitly unregister and drain runtime callbacks before `session` tears down.
        _ = try? session.setIntrinsicSizeInvalidatedHandler(nil)
        _ = try? session.setWakeHandler(nil)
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
        isPaired = false
    }

    // MARK: Props, input, dev loop

    /// Typed props (`NvDirectEncodable & Equatable`): skipped when equal to the last push.
    @discardableResult
    public func setDirectProps<P: NvDirectEncodable & Equatable>(_ props: P) -> Bool {
        if let eq = lastDirectPropsEqual, eq(props) { return false }
        guard let changed = push({ try NvDirectPropsWriter.withEncodedProps(props, $0) }) else { return false }
        lastPropsValue = nil
        lastDirectPropsEqual = { ($0 as? P) == props }
        return changed
    }

    /// Typed props without equality dedup.
    @discardableResult
    public func setDirectProps<P: NvDirectEncodable>(_ props: P) -> Bool {
        lastPropsValue = nil
        lastDirectPropsEqual = nil
        return push({ try NvDirectPropsWriter.withEncodedProps(props, $0) }) ?? false
    }

    @discardableResult
    public func setProps(_ entries: [(String, NvBinValue)]) -> Bool {
        let canonical = NvBinValue.map(entries)
        guard lastPropsValue != canonical,
              let changed = push({ try NvDirectPropsWriter.withEntries(entries, $0) })
        else { return false }
        lastPropsValue = canonical
        lastDirectPropsEqual = nil
        return changed
    }

    @discardableResult
    public func setProps(_ props: [String: Any]) -> Bool {
        guard let entries = try? NvBinValue.canonicalEntries(from: props) else { return false }
        return setProps(entries)
    }

    private func push(
        _ encode: ((UnsafePointer<NvMapEntry>?, UInt32) throws -> Bool) throws -> Bool
    ) -> Bool? {
        guard let changed = try? encode({ ptr, count in
            try session.setProps(UnsafeBufferPointer(start: ptr, count: Int(count)))
        }) else { return nil }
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

    /// Dispatches one untargeted raw pointer sample to the core pointer stage (which runs the
    /// top-layer press, hit testing, capture, pseudo-states and the gesture arena) and pumps the
    /// runtime, returning the `NV_POINTER_OUTCOME_*` bits (`0` on failure).
    @discardableResult
    public func dispatchPointerRaw(
        _ event: InteractionEventId, x: Float, y: Float, pointerId: UInt32, button: Int = 0, buttons: UInt16 = 0,
        pointerType: UInt8, ext: PointerExt? = nil
    ) -> UInt32 {
        var batch = EventBatchBuilder()
        swap(&batch, &inboundBatch)
        batch.clear()
        batch.pushPointerRaw(surface: surfaceId, timestamp: NvEvent.nowUs(), event: event, x: x, y: y,
                             pointerId: pointerId, flags: EventFlags().withPointerButton(UInt8(button & 7)),
                             buttons: buttons, pointerType: pointerType, ext: ext)
        let outcome = (try? batch.withRawBatch { try session.dispatchEx($0) })?.pointerOutcome ?? 0
        batch.clear()
        if inboundBatch.isEmpty { swap(&inboundBatch, &batch) }
        pump()
        return outcome
    }

    @discardableResult
    public func dispatchEvents(_ events: [NvEvent]) -> Bool {
        guard !events.isEmpty else { return false }
        return sendInboundBatch { batch in for event in events { trackFocus(event); batch.push(event) }; return true }
    }

    @discardableResult
    public func dispatchEvent(_ event: NvEvent) -> Bool { dispatchEvents([event]) }

    /// Builds and dispatches one wire-ready `EventBatchBuilder` batch (for opt-in module table
    /// events such as `pushTableEvent` / `pushTableEventText`) and pumps the runtime.
    @discardableResult
    public func dispatchBatch(_ build: (inout EventBatchBuilder) -> Void) -> Bool {
        sendInboundBatch { batch in
            build(&batch)
            guard !batch.isEmpty else { return false }
            batch.withValidated { reader in
                for i in 0 ..< reader.count {
                    guard let rec = reader.record(at: i), let inter = rec.interaction else { continue }
                    if inter == .focus { focusedNodeId = rec.node }
                    else if inter == .blur, rec.node == focusedNodeId { focusedNodeId = 0 }
                }
            }
            return true
        }
    }

    public func dispatchCommand(name: String, value: NvBinValue, nodeId: UInt32 = 1) {
        _ = sendInboundBatch { (try? $0.pushCustomEvent(surfaceId: surfaceId, nodeId: nodeId, timestampUs: NvEvent.nowUs(), name: name, value: value)) != nil }
    }

    public func dispatchCommand(name: String, args: [String: Any] = [:]) {
        if let entries = try? NvBinValue.canonicalEntries(from: args) { dispatchCommand(name: name, value: .map(entries)) }
    }

    /// The focused node (raw `NodeId`, `0`: none), tracked from the `focus` / `blur` events this
    /// surface dispatches (its native controls report them) and validated against every frame's
    /// `focusable` fact: a node removed, hidden, disabled or closed without a `blur` drops it, so
    /// close keys go to the root instead of a stale target.
    public private(set) var focusedNodeId: UInt32 = 0
    private var closeKeyPress = CloseKeyPress()

    private func trackFocus(_ event: NvEvent) {
        switch event.kind {
        case .focus: focusedNodeId = event.nodeId
        case .blur where event.nodeId == focusedNodeId: focusedNodeId = 0
        default: break
        }
    }

    /// Forwards a DOWN (`down`; `isRepeat` for auto-repeat) or UP of key `key` as a plain key event
    /// to the focused node, else the root, so a focused control that handles it sees it first; the
    /// runtime closes the topmost escapable overlay when no node consumes a close-request key's
    /// first DOWN ([INV:close-request-single-path]); the host never sends `close` for it. Returns
    /// whether the event is consumed: decided on a close-request key's first DOWN from the
    /// `close_target` fact and kept for its repeats and UP (`CloseKeyPress`).
    @discardableResult
    public func forwardCloseKey(_ key: String, down: Bool, repeat isRepeat: Bool = false) -> Bool {
        let consumed: Bool
        if down {
            consumed = closeKeyPress.down(key, repeat: isRepeat, closeTarget: store.closeRequestTarget?.raw ?? 0)
        } else {
            let up = closeKeyPress.up(key)
            guard up.forward else { return false }  // an UP without a recorded DOWN is dropped
            consumed = up.consumed
        }
        let target = focusedNodeId != 0 ? focusedNodeId : NodeId.root.raw
        let modifiers = isRepeat ? UInt8(truncatingIfNeeded: EventFlags.modRepeat.rawValue) : 0
        dispatchEvent(NvEvent(
            surfaceId: surfaceId, nodeId: target, timestampUs: NvEvent.nowUs(),
            kind: down ? .keyDown : .keyUp, payload: .key(key: key, modifiers: modifiers)))
        return consumed
    }

    /// One whole press of `key` (DOWN then UP) for platform actions without key events (tvOS
    /// Menu); returns whether it is consumed.
    @discardableResult
    public func forwardCloseKeyPress(_ key: String) -> Bool {
        let consumed = forwardCloseKey(key, down: true)
        forwardCloseKey(key, down: false)
        return consumed
    }

    /// Advances focus in `direction` (`NV_FOCUS_DIR_*`) through the runtime's unified
    /// `FocusTraversalPolicy`, dispatching `Blur`/`Focus` events and pumping when scroll-into-view
    /// moved a scroll container. Defaults to `NO_WRAP | SCROLL_INTO_VIEW` so embedded surfaces
    /// yield Tab at the boundary (blurring any previously focused node on exit) while modals still
    /// trap unconditionally. Returns `true` when focus moved or an active modal trapped Tab.
    @discardableResult
    public func traverseFocus(
        direction: UInt8,
        flags: UInt32 = UInt32(NV_FOCUS_TRAVERSE_NO_WRAP | NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW)
    ) -> Bool {
        guard let outcome = try? session.focusTraverse(
            current: NodeId(raw: focusedNodeId),
            direction: direction,
            flags: flags
        ) else {
            return false
        }
        if outcome.didScroll {
            pump()
        }
        let next = outcome.target.raw
        if next == 0 {
            if !outcome.isTrapped, focusedNodeId != 0 {
                let prev = focusedNodeId
                focusedNodeId = 0
                dispatchEvent(NvEvent(surfaceId: surfaceId, nodeId: prev, timestampUs: NvEvent.nowUs(), kind: .blur))
            }
            return outcome.isTrapped
        }
        if next != focusedNodeId {
            let prev = focusedNodeId
            focusedNodeId = next
            let ts = NvEvent.nowUs()
            var evs: [NvEvent] = []
            if prev != 0 {
                evs.append(NvEvent(surfaceId: surfaceId, nodeId: prev, timestampUs: ts, kind: .blur))
            }
            evs.append(NvEvent(surfaceId: surfaceId, nodeId: next, timestampUs: ts, kind: .focus))
            dispatchEvents(evs)
        }
        return true
    }

    /// Handles a hardware `Tab` / `Shift+Tab` press via `traverseFocus` (`NO_WRAP` outside modals).
    @discardableResult
    public func handleTabKey(
        reverse: Bool,
        flags: UInt32 = UInt32(NV_FOCUS_TRAVERSE_NO_WRAP | NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW)
    ) -> Bool {
        let dir = UInt8(reverse ? NV_FOCUS_DIR_PREV : NV_FOCUS_DIR_NEXT)
        return traverseFocus(direction: dir, flags: flags)
    }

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

    /// Queries ABI v6 `measure_surface(constraints, NV_MEASURE_FLAG_DRY_RUN | (unspecified ? NV_MEASURE_FLAG_IDEAL : 0))`
    /// and converts finite `first_baseline` / `last_baseline` (`NaN` -> `nil`).
    public func measureSurface(proposal: ProposedViewSize) -> NvSurfaceMeasurement {
        let isUnspecified = proposal.width == nil && proposal.height == nil
        let maxW: Float = if let w = proposal.width, w.isFinite { Float(max(0, w)) } else { .infinity }
        let maxH: Float = if let h = proposal.height, h.isFinite { Float(max(0, h)) } else { .infinity }
        let constraints = NvSizeConstraints(min_w: 0, min_h: 0, max_w: maxW, max_h: maxH)
        let flags = UInt32(NV_MEASURE_FLAG_DRY_RUN) | (isUnspecified ? UInt32(NV_MEASURE_FLAG_IDEAL) : 0)

        if let m = try? session.measureSurface(constraints: constraints, flags: flags),
           m.width.isFinite, m.height.isFinite
        {
            let zeroRequested = maxW == 0 && maxH == 0
            if store.frameId > 0 || m.width > 0 || m.height > 0 || zeroRequested {
                let first = m.first_baseline.isFinite ? CGFloat(m.first_baseline) : nil
                let last = m.last_baseline.isFinite ? CGFloat(m.last_baseline) : nil
                return NvSurfaceMeasurement(
                    size: CGSize(width: CGFloat(max(0, m.width)), height: CGFloat(max(0, m.height))),
                    firstBaseline: first,
                    lastBaseline: last
                )
            }
        }
        return fallbackMeasurement(proposal: proposal)
    }

    /// SwiftUI `sizeThatFits` convenience over `CGSize` (non-finite axes mean unspecified).
    public func measure(proposal: CGSize) -> CGSize {
        let proposed = ProposedViewSize(
            width: proposal.width.isFinite ? proposal.width : nil,
            height: proposal.height.isFinite ? proposal.height : nil
        )
        return measureSurface(proposal: proposed).size
    }

    private func fallbackMeasurement(proposal: ProposedViewSize) -> NvSurfaceMeasurement {
        let root = (try? session.withScene { scene -> CGSize? in
            guard let i = scene.index(of: .root), let r = scene.rect(i), r.width > 0, r.height > 0 else { return nil }
            return CGSize(width: CGFloat(r.width), height: CGFloat(r.height))
        }) ?? nil
        let natural = root ?? fallbackIntrinsicSize
        let w: CGFloat = if let pw = proposal.width, pw.isFinite { max(0, pw) } else { natural.width }
        let h: CGFloat = if let ph = proposal.height, ph.isFinite { max(0, ph) } else { natural.height }
        return NvSurfaceMeasurement(size: CGSize(width: w, height: h))
    }

    /// Propagates the hosting view's size (and display scale) to the runtime viewport.
    public func resize(_ size: CGSize, scale: CGFloat = 1) {
        guard size.width > 0, size.height > 0 else { return }
        let safeScale = scale.isFinite && scale > 0 ? scale : 1
        try? session.setViewport(size, scale: safeScale)
        pump()
    }

    // MARK: Frames

    private func schedulePump() {
        guard !pumpScheduled else { return }
        pumpScheduled = true
        DispatchQueue.main.async { [weak self] in
            self?.pumpScheduled = false
            self?.pump()
        }
    }

    private func cancelTickTimer() { tickTimer?.cancel(); tickTimer = nil }

    private func armTickTimer(milliseconds delayMs: UInt32) {
        cancelTickTimer()
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now() + .milliseconds(Int(max(1, delayMs))), leeway: .milliseconds(1))
        timer.setEventHandler { [weak self] in
            guard let self, self.tickTimer === timer else { return }
            self.cancelTickTimer(); self.pump()
        }
        tickTimer = timer
        timer.resume()
    }

    private func syncTickPacing(demand: UInt32, nextTickMs: UInt32) {
        if demand == UInt32(NV_TICK_DEMAND_NEXT_FRAME) {
            #if os(macOS)
            let ms = UInt32(max(1, 1000 / max(1, NSScreen.main?.maximumFramesPerSecond ?? 60)))
            #elseif os(iOS) || os(tvOS)
            let ms = UInt32(max(1, 1000 / max(1, UIScreen.main.maximumFramesPerSecond)))
            #else
            let ms: UInt32 = 16
            #endif
            onTickSchedule?(demand, ms); armTickTimer(milliseconds: ms)
        } else if demand == UInt32(NV_TICK_DEMAND_AFTER_MS) {
            let ms = max(1, nextTickMs)
            onTickSchedule?(demand, ms); armTickTimer(milliseconds: ms)
        } else {
            cancelTickTimer(); onTickSchedule?(UInt32(NV_TICK_DEMAND_IDLE), 0)
        }
    }

    /// Ticks the runtime, absorbs a published frame, forwards outbound events, and schedules pacing.
    public func pump() {
        cancelTickTimer()
        let now = CACurrentMediaTime()
        let dt = lastTick == 0 ? 0 : Float(min(now - lastTick, 0.1))
        let outcome = (try? session.tickEx(dt: dt, nowMs: UInt64(max(0, now) * 1000)))
            ?? (changed: false, demand: UInt32(NV_TICK_DEMAND_IDLE), nextTickMs: 0)
        lastTick = outcome.demand == UInt32(NV_TICK_DEMAND_NEXT_FRAME) ? now : 0
        if outcome.changed {
            store.sync()
            if focusedNodeId != 0, !store.isFocusable(focusedNodeId) { focusedNodeId = 0 }
        }
        isPaired = session.isPaired
        syncTickPacing(demand: outcome.demand, nextTickMs: outcome.nextTickMs)
        if let batch = try? session.drainEmittedEvents(), batch.event_count > 0, let onEvent,
           let reader = try? EventBatchReader.validate(batch: batch) {
            for event in reader.decodeEvents() { onEvent(event) }
        }
    }
}
