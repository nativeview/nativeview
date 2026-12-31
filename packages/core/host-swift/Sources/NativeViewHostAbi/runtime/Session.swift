/// `NvRuntimeSession`: one `libnv_runtime` surface for any Swift host, over every `NvRuntimeApi` slot.

import CNvAbi
import Foundation
import NativeViewHost

#if canImport(CoreGraphics)
import CoreGraphics
#endif

public enum NvRuntimeError: Error, Equatable {
    /// `nv_runtime_get_interface` is not linked into this process.
    case runtimeUnavailable
    /// The vtable does not match this build's ABI version, size, schema, or misses a slot.
    case abiMismatch
    case createFailed
    /// A slot returned a non-`NV_RUNTIME_OK` status; `message` is `last_error`.
    case status(code: Int32, message: String)
    case scene(SceneError)

    public static let busy = NV_RUNTIME_BUSY.rawValue
    public static let unsupported = NV_RUNTIME_UNSUPPORTED.rawValue
    public static let notFound = NV_RUNTIME_NOT_FOUND.rawValue

    /// `true` for `Unsupported` / `NotFound`: the attached app lacks the optional interface.
    public var isMissingCapability: Bool {
        guard case let .status(code, _) = self else { return false }
        return code == Int32(Self.unsupported) || code == Int32(Self.notFound)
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

/// Paragraph-content-local placement of one inline embedded widget placeholder (`WidgetSpan` /
/// `Display::InlineBlock` / `Display::InlineFlex`), layout-identical to ABI `NvPlaceholderLayout`.
public struct NvPlaceholderBox: Equatable, Sendable {
    public var nodeId: UInt32
    public var x: Float
    public var y: Float
    public var width: Float
    public var height: Float
    public init(nodeId: UInt32, x: Float, y: Float, width: Float, height: Float) {
        self.nodeId = nodeId; self.x = x; self.y = y; self.width = width; self.height = height
    }
}

/// Host paragraph measurement & hit-testing used by runtime layout (`set_paragraph_measurer`).
/// Runs on the owner thread during `tick` / `hit_test`; `maxWidth` is non-finite when unconstrained.
public protocol NvTextMeasuring: AnyObject {
    /// Measures `paragraph`'s attributed runs (pointers are borrowed for the call); `maxWidth` is
    /// `.infinity` when unconstrained.
    func measure(paragraph: NvTextParagraphView, maxWidth: CGFloat) -> CGSize

    /// Hit-tests `paragraph` at paragraph-local `point` inside `boxWidth`, returning the owning
    /// run's raw `NodeId` or `0` on miss / trailing whitespace / `HIDDEN` run.
    func hitTest(paragraph: NvTextParagraphView, boxWidth: CGFloat, point: CGPoint) -> UInt32

    /// Lays out inline embedded widget placeholders (`NV_TEXT_RUN_FLAG_PLACEHOLDER`) at `maxWidth`,
    /// returning `(paragraphSize, boxes)` in paragraph-content-local points, or `nil` if unsupported.
    func layoutPlaceholders(paragraph: NvTextParagraphView, maxWidth: CGFloat) -> (size: CGSize, boxes: [NvPlaceholderBox])?
}

public extension NvTextMeasuring {
    func hitTest(paragraph: NvTextParagraphView, boxWidth: CGFloat, point: CGPoint) -> UInt32 { 0 }
    func layoutPlaceholders(paragraph: NvTextParagraphView, maxWidth: CGFloat) -> (size: CGSize, boxes: [NvPlaceholderBox])? { nil }
}

public extension NvTextRun {
    /// Default single run at `size` / CSS `weight` (system font, normal decoration).
    static func sized(
        textLen: UInt32,
        size: Float,
        weight: UInt16 = 400,
        italic: Bool = false
    ) -> NvTextRun {
        var r = NvTextRun()
        r.text_len = textLen
        r.font_size = size
        r.font_weight = weight
        r.font_style = UInt8(italic ? NV_FONT_STYLE_ITALIC : NV_FONT_STYLE_NORMAL)
        r.color = 0xFF00_0000
        return r
    }

    var isItalic: Bool { UInt32(font_style) != NV_FONT_STYLE_NORMAL }
}

/// One `libnv_runtime` surface: RAII over `NvRuntimeApi` + `NvRuntimeHandle`.
///
/// Owner-thread affinity: create and drive it from one thread (the main thread for UI hosts);
/// `withScene`, `resource(_:in:)`, `metrics`, and `isPaired` are safe from any thread.
public final class NvRuntimeSession {
    public let api: UnsafePointer<NvRuntimeApi>
    public let handle: NvRuntimeHandle
    private var wakeBox: Unmanaged<WakeBox>?
    private var intrinsicSizeBox: Unmanaged<WakeBox>?
    private var measurerBox: Unmanaged<MeasurerBox>?
    var leafMeasurerBoxes: [Key64: Unmanaged<LeafMeasurerBox>] = [:]
    private let validationCacheLock = NSLock()
    private var validationCache = SceneValidationCache()
    /// Carries module client calls over this surface; registered on the live-session stack until `deinit`.
    let routerTransport: NvRuntimeRouterTransport
    private let transportToken = NvLockedState<UInt64>(0)

    /// The `NvRuntimeApi` of the `libnv_runtime` linked into this process, if any.
    public static func linkedApi() -> UnsafePointer<NvRuntimeApi>? {
        nvProcessSymbol("nv_runtime_get_interface").flatMap(api(from:))
    }

    /// The `NvRuntimeApi` the `nv_runtime_get_interface` at `symbol` serves for this ABI version.
    static func api(from symbol: UnsafeMutableRawPointer) -> UnsafePointer<NvRuntimeApi>? {
        typealias GetInterface = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?
        return unsafeBitCast(symbol, to: GetInterface.self)(NV_RUNTIME_ABI_VERSION)
    }

    /// The exported `nv_runtime_register_wire_bridge` symbol of a linked `libnv_runtime`, if any.
    public static func linkedWireBridgeRegisterFn() -> NvDirectRegisterWireBridgeFn? {
        nvProcessSymbol("nv_runtime_register_wire_bridge").map { unsafeBitCast($0, to: NvDirectRegisterWireBridgeFn.self) }
    }

    /// `true` when `api` matches this build's ABI version, struct size, schema hash and has every slot.
    public static func isCompatible(_ api: UnsafePointer<NvRuntimeApi>) -> Bool {
        let a = api.pointee
        // Slot completeness is the generated `nv_runtime_api_slots_complete` (one list per ABI).
        return a.abi_version == NV_RUNTIME_ABI_VERSION
            && Int(a.struct_size) == MemoryLayout<NvRuntimeApi>.size
            && a.schema_hash == NV_RUNTIME_SCHEMA_HASH
            && nv_runtime_api_slots_complete(api) != 0
    }

    public init(
        api: UnsafePointer<NvRuntimeApi>? = NvRuntimeSession.linkedApi(),
        surfaceId: UInt32 = 1,
        size: CGSize = CGSize(width: 800, height: 600),
        scale: CGFloat = 1
    ) throws {
        guard let api else { throw NvRuntimeError.runtimeUnavailable }
        guard Self.isCompatible(api) else { throw NvRuntimeError.abiMismatch }
        var config = NvRuntimeConfig(
            surface_id: surfaceId, width: Float(size.width), height: Float(size.height),
            scale_factor: Float(scale), flags: 0, _reserved: 0)
        guard let handle = api.pointee.create(&config) else { throw NvRuntimeError.createFailed }
        self.api = api
        self.handle = handle
        routerTransport = NvRuntimeRouterTransport(api: api, handle: handle)
        transportToken.withLock { $0 = NvServiceRegistry.shared.pushSessionTransport(routerTransport) }
    }

    internal func registerOnSessionStack() {
        transportToken.withLock { tok in
            NvServiceRegistry.shared.removeSessionTransport(token: tok)
            tok = NvServiceRegistry.shared.pushSessionTransport(routerTransport)
        }
    }

    deinit {
        let tok = transportToken.withLock { t -> UInt64 in
            let prev = t
            t = 0
            return prev
        }
        NvServiceRegistry.shared.removeSessionTransport(token: tok)
        routerTransport.shutdown()
        // Clear callbacks via the ABI before destroying the handle: if `deinit` runs off the owner
        // thread, clearing returns `WRONG_THREAD` and `destroy` returns early without stopping
        // workers. `swapBox` releases each callback box ONLY when the runtime returned `OK`,
        // leaking any un-cleared box rather than freeing it under a live background worker
        // (matching `ComponentHost.mm`).
        _ = try? setIntrinsicSizeInvalidatedHandler(nil)
        _ = try? setWakeHandler(nil)
        _ = try? setParagraphMeasurer(nil)
        clearAllLeafMeasurers()
        api.pointee.destroy(handle)
    }

    // MARK: Lifecycle & frames

    public func setViewport(_ size: CGSize, scale: CGFloat) throws {
        try check(api.pointee.set_viewport(handle, Float(size.width), Float(size.height), Float(scale)))
    }

    /// Attaches an app module (`nv_get_interface`), or detaches with `nil`.
    public func attachApp(_ getInterface: NvGetInterfaceFn?) throws {
        try check(api.pointee.attach_app_interface(handle, getInterface))
    }

    /// Loads the app cdylib at `path` through the runtime (`load_app_module`: a private staged
    /// copy, so a rebuilt file always runs new code; the old module unloads after its app is
    /// destroyed) and attaches it, replacing the running app or pairing. `carryState` restores the
    /// running app's state into the new app before it goes live. A failure keeps the running app.
    public func loadAppModule(path: String, carryState: Bool) throws {
        try withStrSlice(path) { try check(api.pointee.load_app_module(handle, $0, carryState ? 1 : 0)) }
    }

    public func submitNv02(_ bytes: [UInt8]) throws {
        try bytes.withUnsafeBufferPointer { try check(api.pointee.submit_nv02(handle, NvBufferSlice(ptr: $0.baseAddress, len: $0.count))) }
    }

    /// Topmost interactive node at `point` (`.null` when none).
    public func hitTest(_ point: CGPoint) throws -> NodeId {
        var raw: UInt32 = 0
        try check(api.pointee.hit_test(handle, Float(point.x), Float(point.y), &raw))
        return NodeId(raw: raw)
    }

    /// Deepest painted node at `point` (`.null` when none): the press hit of the top-layer policy.
    public func hitTestPainted(_ point: CGPoint) throws -> NodeId {
        var raw: UInt32 = 0
        try check(api.pointee.hit_test_painted(handle, Float(point.x), Float(point.y), &raw))
        return NodeId(raw: raw)
    }

    /// Queries the surface's installed `FocusTraversalPolicy` for the next focus target in
    /// `direction` (`NV_FOCUS_DIR_*`) from `current` (`.null` when unfocused).
    public func focusTraverse(
        current: NodeId = .null, direction: UInt8, flags: UInt32 = UInt32(NV_FOCUS_TRAVERSE_NONE)
    ) throws -> NvFocusTraverseOutcome {
        var target: UInt32 = 0, outFlags: UInt32 = 0
        try check(api.pointee.focus_traverse(handle, current.raw, direction, flags, &target, &outFlags))
        return NvFocusTraverseOutcome(target: NodeId(raw: target), flags: outFlags)
    }

    /// A native scroller has brought `node` to `place`. Returns where the runtime has it now, which is as far as its content goes.
    @discardableResult public func scroll(_ node: NodeId, to place: CGPoint) throws -> CGPoint {
        var x: Float = 0, y: Float = 0
        try check(api.pointee.scroll_to(handle, node.raw, Float(place.x), Float(place.y), &x, &y))
        return CGPoint(x: CGFloat(x), y: CGFloat(y))
    }

    /// Scrolls `node` by a delta and returns the clamped absolute offset.
    @discardableResult public func scroll(_ node: NodeId, dx: CGFloat, dy: CGFloat) throws -> CGPoint {
        var x: Float = 0, y: Float = 0
        try check(api.pointee.scroll_by(handle, node.raw, Float(dx), Float(dy), &x, &y))
        return CGPoint(x: CGFloat(x), y: CGFloat(y))
    }

    /// Runs `body` over the validated published scene; the borrow ends when `body` returns.
    public func withScene<R>(_ body: (NvScene) throws -> R) throws -> R {
        var view = NvSceneView()
        try check(api.pointee.scene_acquire(handle, &view))
        defer { _ = api.pointee.scene_release(handle) }
        var cache = validationCacheLock.withLock { validationCache }
        let scene: NvScene
        do {
            scene = try SceneReader.open(view, expectedSchema: Key64(NV_RUNTIME_SCHEMA_HASH), cache: &cache)
        } catch {
            validationCacheLock.withLock { validationCache.reset() }
            throw NvRuntimeError.scene(error)
        }
        validationCacheLock.withLock { validationCache = cache }
        return try body(scene)
    }

    public func metrics() throws -> NvRuntimeMetrics {
        var m = NvRuntimeMetrics()
        try check(api.pointee.get_metrics(handle, &m))
        return m
    }

    // MARK: Pairing

    public func pairConnect(uri: String, token: String = "") throws {
        try withStrSlice(uri) { u in
            try withStrSlice(token) { t in try check(api.pointee.pair_connect(handle, u, t)) }
        }
    }

    public func pairDisconnect() throws { try check(api.pointee.pair_disconnect(handle)) }
    public var isPaired: Bool { api.pointee.pair_is_connected(handle) != 0 }

    // MARK: Embedded component, dev loop, resources

    /// Pushes props into the attached app; `true` when it requested a re-render.
    @discardableResult
    public func setProps(_ entries: UnsafeBufferPointer<NvMapEntry>) throws -> Bool {
        guard let count = UInt32(exactly: entries.count) else { throw BinError.tooLarge }
        var changed: UInt32 = 0
        try check(api.pointee.set_props(handle, entries.baseAddress, count, &changed))
        return changed != 0
    }

    /// Pushes typed props; `true` when the app requested a re-render.
    @discardableResult
    public func setProps<P: NvDirectEncodable>(_ props: P) throws -> Bool {
        try props.withDirectEntries { try setProps($0) }
    }

    /// Pushes the entries of a dynamic map, borrowing its bytes; `true` when the app requested a
    /// re-render. Throws `BinError.unexpectedTag` for any value but a map.
    @discardableResult
    public func setProps(_ props: DynamicValue) throws -> Bool {
        guard props.tag == .map else { throw BinError.unexpectedTag(expected: .map, actual: props.tag) }
        return try NvValueTree.withScratch { tree in
            try tree.withBorrowed(props) { root in
                let map = root.data.map_val
                return try setProps(UnsafeBufferPointer(start: map.ptr, count: map.len))
            }
        }
    }

    /// Outbound app events since the last drain, borrowed until the next owner-thread call.
    public func drainEmittedEvents() throws -> NvEventBatch {
        var batch = NvEventBatch(events: nil, bytes: nil, event_count: 0, bytes_len: 0)
        try check(api.pointee.drain_emitted_events(handle, &batch))
        return batch
    }

    @discardableResult
    public func applyHotPatch(_ patch: Data) throws -> Bool {
        var changed: UInt32 = 0
        try withBufferSlice(patch) { try check(api.pointee.apply_hot_patch(handle, $0, &changed)) }
        return changed != 0
    }

    /// Copy of the attached app's state (empty when stateless).
    public func snapshotState() throws -> Data {
        var slice = NvBufferSlice(ptr: nil, len: 0)
        try check(api.pointee.snapshot_state(handle, &slice))
        guard let ptr = slice.ptr, slice.len > 0 else { return Data() }
        return Data(bytes: ptr, count: slice.len)
    }

    public func restoreState(_ state: Data) throws {
        try withBufferSlice(state) { try check(api.pointee.restore_state(handle, $0)) }
    }

    /// Borrows resource `id` from `scene` without copying (`nil` on kind mismatch).
    public func withResource<R>(_ id: UInt32, kind expectedKind: Key64? = nil, in scene: NvScene, _ body: (Key64, UnsafeRawBufferPointer) throws -> R) throws -> R? {
        _ = scene
        var kind: UInt64 = 0, payload = NvBufferSlice(ptr: nil, len: 0)
        try check(api.pointee.resource_payload(handle, id, &kind, &payload))
        let k = Key64(kind)
        if let expectedKind, k != expectedKind { return nil }
        guard let ptr = payload.ptr, payload.len > 0 else { return try body(k, UnsafeRawBufferPointer(start: nil, count: 0)) }
        return try body(k, UnsafeRawBufferPointer(start: ptr, count: payload.len))
    }

    /// Borrows resource `id` matching `kind` from `scene` without copying (`nil` on mismatch).
    public func withResource<R>(_ id: UInt32, kind: Key64, in scene: NvScene, _ body: (UnsafeRawBufferPointer) throws -> R) throws -> R? {
        try withResource(id, kind: Optional(kind), in: scene) { _, raw in try body(raw) }
    }

    /// Copies resource `id`'s payload out of the active `scene` borrow.
    public func resource(_ id: UInt32, in scene: NvScene) throws -> (kind: Key64, bytes: [UInt8]) {
        try withResource(id, in: scene) { k, raw in (k, raw.isEmpty ? [] : Array(raw)) }!
    }

    // MARK: Callbacks

    /// Installs a wake handler, invoked on ANY thread when frames or pairing work become ready.
    /// It must only schedule work (e.g. hop to the main queue and `tick`).
    public func setWakeHandler(_ handler: (@Sendable () -> Void)?) throws {
        let next = handler.map { Unmanaged.passRetained(WakeBox($0)) }
        let status = api.pointee.set_wake_callback(handle, next == nil ? nil : WakeBox.fire, next?.toOpaque())
        try swapBox(&wakeBox, next, status)
    }

    /// Installs a handler for `intrinsic_size_invalidated`, invoked on ANY thread, like `setWakeHandler`.
    public func setIntrinsicSizeInvalidatedHandler(_ handler: (@Sendable () -> Void)?) throws {
        let next = handler.map { Unmanaged.passRetained(WakeBox($0)) }
        let status = api.pointee.set_intrinsic_size_invalidated_callback(
            handle, next == nil ? nil : WakeBox.fire, next?.toOpaque())
        try swapBox(&intrinsicSizeBox, next, status)
    }

    /// Installs a host paragraph measurer & hit-tester for layout (`nil` restores the built-in heuristic).
    public func setParagraphMeasurer(_ measurer: NvTextMeasuring?) throws {
        let next = measurer.map { Unmanaged.passRetained(MeasurerBox($0)) }
        let status = next == nil
            ? api.pointee.set_paragraph_measurer(handle, nil, nil, nil)
            : api.pointee.set_paragraph_measurer(handle, { ctx, para, maxWidth, outW, outH in
                guard let ctx, let para, let outW, let outH else { return }
                let s = Unmanaged<MeasurerBox>.fromOpaque(ctx).takeUnretainedValue().measure(para.pointee, maxWidth)
                outW.pointee = s.width
                outH.pointee = s.height
            }, { ctx, para, boxWidth, x, y in
                guard let ctx, let para else { return 0 }
                return Unmanaged<MeasurerBox>.fromOpaque(ctx).takeUnretainedValue().hitTest(para.pointee, boxWidth, x, y)
            }, next?.toOpaque())
        if status == Int32(NV_RUNTIME_OK.rawValue) {
            installPlaceholderMeasurerSlot(next?.toOpaque())
        }
        try swapBox(&measurerBox, next, status)
    }

    private func installPlaceholderMeasurerSlot(_ ctx: UnsafeMutableRawPointer?) {
        guard let setPh = api.pointee.set_paragraph_placeholder_measurer else { return }
        guard let ctx else {
            _ = setPh(handle, nil, nil)
            return
        }
        _ = setPh(handle, { rawCtx, para, maxWidth, outPlaces, outCap, outCount, outW, outH in
            // Signal unsupported (`UInt32.max`) until a host measurer returns a real layout so
            // default `NvTextMeasuring` implementations fall back to the runtime heuristic.
            outCount?.pointee = UInt32.max; outW?.pointee = 0; outH?.pointee = 0
            guard let rawCtx, let para else { return }
            let box = Unmanaged<MeasurerBox>.fromOpaque(rawCtx).takeUnretainedValue()
            guard let res = box.layoutPlaceholders(para.pointee, maxWidth) else { return }
            outW?.pointee = res.width; outH?.pointee = res.height
            guard let outPlaces, outCap > 0 else {
                outCount?.pointee = 0
                return
            }
            let n = min(res.boxes.count, Int(outCap))
            for i in 0..<n {
                let b = res.boxes[i]
                outPlaces[i] = NvPlaceholderLayout(
                    node_id: b.nodeId, x: b.x, y: b.y, width: b.width, height: b.height
                )
            }
            outCount?.pointee = UInt32(n)
        }, ctx)
    }

    /// Commits a callback-box swap. On success the runtime has drained in-flight calls of the old
    /// box, so it may die; on failure the runtime still holds the old box and never saw `next`.
    private func swapBox<Box>(_ slot: inout Unmanaged<Box>?, _ next: Unmanaged<Box>?, _ status: Int32) throws {
        guard status == Int32(NV_RUNTIME_OK.rawValue) else {
            next?.release()
            try check(status)
            return
        }
        slot?.release()
        slot = next
    }

    // MARK: Errors

    public var lastError: String {
        let needed = api.pointee.last_error(nil, 0)
        guard needed > 0 else { return "" }
        var buf = [UInt8](repeating: 0, count: needed + 1)
        let written = buf.withUnsafeMutableBufferPointer { api.pointee.last_error($0.baseAddress, $0.count) }
        return String(decoding: buf.prefix(min(written, needed)), as: UTF8.self)
    }

    func withStrSlice<R>(_ s: String, _ body: (NvStrSlice) throws -> R) rethrows -> R {
        var s = s  // `withUTF8` is mutating; native strings are already contiguous (no copy)
        return try s.withUTF8 { try body(NvStrSlice(ptr: $0.baseAddress, len: $0.count)) }
    }

    func withBufferSlice<R>(_ data: Data, _ body: (NvBufferSlice) throws -> R) rethrows -> R {
        try data.withUnsafeBytes { try body(NvBufferSlice(ptr: $0.bindMemory(to: UInt8.self).baseAddress, len: $0.count)) }
    }

    func check(_ status: Int32) throws {
        guard status != Int32(NV_RUNTIME_OK.rawValue) else { return }
        throw NvRuntimeError.status(code: status, message: lastError)
    }
}

private final class WakeBox {
    /// The C callback of a retained `WakeBox` context.
    static let fire: @convention(c) (UnsafeMutableRawPointer?) -> Void = { ctx in
        guard let ctx else { return }
        Unmanaged<WakeBox>.fromOpaque(ctx).takeUnretainedValue().handler()
    }

    let handler: @Sendable () -> Void
    init(_ handler: @escaping @Sendable () -> Void) { self.handler = handler }
}

private final class MeasurerBox {
    let measurer: NvTextMeasuring
    init(_ measurer: NvTextMeasuring) { self.measurer = measurer }

    func measure(_ para: NvTextParagraphView, _ maxWidth: Float) -> (width: Float, height: Float) {
        let size = measurer.measure(paragraph: para, maxWidth: maxWidth.isFinite ? CGFloat(maxWidth) : .infinity)
        return (Float(size.width), Float(size.height))
    }

    func hitTest(_ para: NvTextParagraphView, _ boxWidth: Float, _ x: Float, _ y: Float) -> UInt32 {
        let w: CGFloat = boxWidth.isFinite && boxWidth > 0 ? CGFloat(boxWidth) : .infinity
        return measurer.hitTest(paragraph: para, boxWidth: w, point: CGPoint(x: CGFloat(x), y: CGFloat(y)))
    }

    func layoutPlaceholders(_ para: NvTextParagraphView, _ maxWidth: Float) -> (width: Float, height: Float, boxes: [NvPlaceholderBox])? {
        guard let r = measurer.layoutPlaceholders(paragraph: para, maxWidth: maxWidth.isFinite ? CGFloat(maxWidth) : .infinity) else { return nil }
        return (Float(r.size.width), Float(r.size.height), r.boxes)
    }
}
