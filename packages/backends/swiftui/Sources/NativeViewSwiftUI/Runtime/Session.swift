import CNvAbi
import CoreGraphics
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi

// The generated C structs satisfy the zero-dependency `NativeViewHost` reader protocols unchanged.
extension NvTableView: @retroactive TableViewABI {}
extension NvNodeRow: @retroactive NodeRowABI {}
extension NvLayoutRect: @retroactive LayoutRectABI {}
extension NvScrollOffset: @retroactive ScrollOffsetABI {}
extension NvTextRun: @retroactive TextRunABI {}
extension NvParagraphSpan: @retroactive ParagraphSpanABI {}
extension NvOverlayItem: @retroactive OverlayItemABI {}
extension NvSceneView: @retroactive SceneViewABI {}
extension NvSceneFact: @retroactive SceneFactABI {}

/// Validated zero-copy reader over the scene borrowed from `scene_acquire`.
public typealias NvScene = SceneReader<NvSceneView>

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

/// Host paragraph measurement & hit-testing used by runtime layout (`set_paragraph_measurer`).
/// Runs on the owner thread during `tick` / `hit_test`; `maxWidth` is non-finite when unconstrained.
public protocol NvTextMeasuring: AnyObject {
    /// Measures `paragraph`'s attributed runs (pointers are borrowed for the call); `maxWidth` is
    /// `.infinity` when unconstrained.
    func measure(paragraph: NvTextParagraphView, maxWidth: CGFloat) -> CGSize

    /// Hit-tests `paragraph` at paragraph-local `point` inside `boxWidth`, returning the owning
    /// run's raw `NodeId` or `0` on miss / trailing whitespace / `HIDDEN` run.
    func hitTest(paragraph: NvTextParagraphView, boxWidth: CGFloat, point: CGPoint) -> UInt32
}

public extension NvTextMeasuring {
    func hitTest(paragraph: NvTextParagraphView, boxWidth: CGFloat, point: CGPoint) -> UInt32 { 0 }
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
/// Owner-thread affinity: create and drive it from one thread (the main thread for SwiftUI);
/// `withScene`, `resource(_:in:)`, `metrics`, and `isPaired` are safe from any thread.
public final class NvRuntimeSession {
    public let api: UnsafePointer<NvRuntimeApi>
    public let handle: NvRuntimeHandle
    private var wakeBox: Unmanaged<WakeBox>?
    private var intrinsicSizeBox: Unmanaged<WakeBox>?
    private var measurerBox: Unmanaged<MeasurerBox>?
    internal var leafMeasurerBoxes: [Key64: Unmanaged<LeafMeasurerBox>] = [:]
    private let validationCacheLock = NSLock()
    private var validationCache = SceneValidationCache()
    private var defaultRouterTransport: NvRuntimeRouterTransport?

    /// The `NvRuntimeApi` of the `libnv_runtime` linked into this process, if any.
    public static func linkedApi() -> UnsafePointer<NvRuntimeApi>? {
        guard let sym = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "nv_runtime_get_interface") else {
            return nil
        }
        typealias GetInterface = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?
        return unsafeBitCast(sym, to: GetInterface.self)(NV_RUNTIME_ABI_VERSION)
    }

    /// The exported `nv_runtime_register_wire_bridge` symbol of a linked `libnv_runtime`, if any.
    public static func linkedWireBridgeRegisterFn() -> NvDirectRegisterWireBridgeFn? {
        guard let sym = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "nv_runtime_register_wire_bridge") else {
            return nil
        }
        return unsafeBitCast(sym, to: NvDirectRegisterWireBridgeFn.self)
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
        let router = NvRuntimeRouterTransport(api: api, handle: handle)
        self.defaultRouterTransport = router
        NvServiceRegistry.shared.setDefaultTransport(router)
    }

    deinit {
        if let router = defaultRouterTransport {
            NvServiceRegistry.shared.clearDefaultTransportIf(router)
            router.shutdown()
            defaultRouterTransport = nil
        }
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
        var path = path
        try path.withUTF8 { p in
            try check(api.pointee.load_app_module(handle, NvStrSlice(ptr: p.baseAddress, len: p.count), carryState ? 1 : 0))
        }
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

    /// Scrolls `node` by a delta (zero queries) and returns the clamped absolute offset.
    @discardableResult public func scroll(_ node: NodeId, by delta: CGVector) throws -> CGPoint {
        var x: Float = 0, y: Float = 0
        try check(api.pointee.scroll_by(handle, node.raw, Float(delta.dx), Float(delta.dy), &x, &y))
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
        var uri = uri
        var token = token
        try uri.withUTF8 { u in
            try token.withUTF8 { t in
                try check(api.pointee.pair_connect(
                    handle, NvStrSlice(ptr: u.baseAddress, len: u.count), NvStrSlice(ptr: t.baseAddress, len: t.count)))
            }
        }
    }

    public func pairDisconnect() throws { try check(api.pointee.pair_disconnect(handle)) }
    public var isPaired: Bool { api.pointee.pair_is_connected(handle) != 0 }

    // MARK: Embedded component, dev loop, resources

    /// Pushes props into the attached app; `true` when it requested a re-render.
    @discardableResult
    public func setProps(_ entries: UnsafeBufferPointer<NvMapEntry>) throws -> Bool {
        var changed: UInt32 = 0
        try check(api.pointee.set_props(handle, entries.baseAddress, UInt32(entries.count), &changed))
        return changed != 0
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
        try patch.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            try check(api.pointee.apply_hot_patch(handle, NvBufferSlice(ptr: bytes.baseAddress, len: bytes.count), &changed))
        }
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
        try state.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            try check(api.pointee.restore_state(handle, NvBufferSlice(ptr: bytes.baseAddress, len: bytes.count)))
        }
    }

    /// Borrows resource `id` from `scene` without copying (`nil` on kind mismatch).
    public func withResource<R>(_ id: UInt32, kind expectedKind: Key64? = nil, in scene: NvScene, _ body: (Key64, UnsafeRawBufferPointer) throws -> R) throws -> R? {
        _ = scene
        var kind: UInt64 = 0, payload = NvBufferSlice(ptr: nil, len: 0)
        try check(api.pointee.resource_payload(handle, id, &kind, &payload))
        let k = Key64(kind)
        if let expectedKind, k != expectedKind { return nil }
        return try body(k, UnsafeRawBufferPointer(start: payload.len > 0 ? UnsafeRawPointer(payload.ptr) : nil, count: payload.len))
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
        let status = next == nil
            ? api.pointee.set_wake_callback(handle, nil, nil)
            : api.pointee.set_wake_callback(handle, { ctx in
                guard let ctx else { return }
                Unmanaged<WakeBox>.fromOpaque(ctx).takeUnretainedValue().handler()
            }, next?.toOpaque())
        try swapBox(&wakeBox, next, status)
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
        try swapBox(&measurerBox, next, status)
    }

    // MARK: Surface sizing, Frame-0 boot & host services (ABI v6)

    /// Measures the surface under `constraints` and `NV_MEASURE_FLAG_*` bits without mutating
    /// committed viewport, rects, or published scene state.
    public func measureSurface(
        constraints: NvSizeConstraints,
        flags: UInt32 = NV_MEASURE_FLAG_DRY_RUN
    ) throws -> NvSurfaceMeasure {
        var c = constraints
        var out = NvSurfaceMeasure()
        try check(api.pointee.measure_surface(handle, &c, flags, &out))
        return out
    }

    /// Registers a handler invoked outside internal locks when layout-affecting dirties
    /// invalidate cached intrinsic surface dimensions (`nil` unregisters and drains in-flight calls).
    public func setIntrinsicSizeInvalidatedHandler(_ handler: (@Sendable () -> Void)?) throws {
        let next = handler.map { Unmanaged.passRetained(WakeBox($0)) }
        let status = next == nil
            ? api.pointee.set_intrinsic_size_invalidated_callback(handle, nil, nil)
            : api.pointee.set_intrinsic_size_invalidated_callback(handle, { ctx in
                guard let ctx else { return }
                Unmanaged<WakeBox>.fromOpaque(ctx).takeUnretainedValue().handler()
            }, next?.toOpaque())
        try swapBox(&intrinsicSizeBox, next, status)
    }

    /// Atomically persists the active scene as a Frame-0 `frame0.nv02` file on disk.
    /// Returns `false` when the surface has no committed frame or live nodes (`NV_RUNTIME_NOT_FOUND`).
    @discardableResult
    public func saveFrame0File(path: String, appBuildId: UInt64 = 0, envHash: UInt64 = 0) throws -> Bool {
        var path = path
        return try path.withUTF8 { p in
            try checkFound(api.pointee.save_frame0_file(handle, NvStrSlice(ptr: p.baseAddress, len: p.count), appBuildId, envHash))
        }
    }

    /// Validates and boots a persisted `frame0.nv02` file immediately.
    /// Returns `false` on cold-start miss, corrupt file, or metadata mismatch (`NV_RUNTIME_NOT_FOUND`).
    @discardableResult
    public func bootFrame0File(path: String, appBuildId: UInt64 = 0, envHash: UInt64 = 0) throws -> Bool {
        var path = path
        return try path.withUTF8 { p in
            try checkFound(api.pointee.boot_frame0_file(handle, NvStrSlice(ptr: p.baseAddress, len: p.count), appBuildId, envHash))
        }
    }

    /// Validates and boots an in-memory `frame0.nv02` envelope buffer (`NSData` / bundled asset).
    /// Returns `false` on corrupt envelope or metadata mismatch (`NV_RUNTIME_NOT_FOUND`).
    @discardableResult
    public func bootFrame0Bytes(_ envelope: Data, appBuildId: UInt64 = 0, envHash: UInt64 = 0) throws -> Bool {
        try envelope.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            return try checkFound(api.pointee.boot_frame0_bytes(handle, NvBufferSlice(ptr: bytes.baseAddress, len: bytes.count), appBuildId, envHash))
        }
    }

    /// Installs or clears (`nil`) the host's `NV_IFACE_HOST = 5` callback table.
    public func setHostCallbacks(_ callbacks: NvHostCallbacks?) throws {
        if var cb = callbacks {
            try check(api.pointee.set_host_callbacks(handle, &cb))
        } else {
            try check(api.pointee.set_host_callbacks(handle, nil))
        }
    }

    /// Completes an asynchronous `Pending` host request from ANY thread and wakes the runtime.
    public func completeHostRequest(requestId: UInt64, status: Int32, payload: Data = Data()) throws {
        try payload.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            try check(api.pointee.complete_host_request(handle, requestId, status, NvBufferSlice(ptr: bytes.baseAddress, len: bytes.count)))
        }
    }

    /// Enqueues an unsolicited host push event from ANY thread and wakes the runtime.
    public func pushHostEvent(serviceId: UInt32, eventId: UInt32, payload: Data = Data()) throws {
        try payload.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            try check(api.pointee.push_host_event(handle, serviceId, eventId, NvBufferSlice(ptr: bytes.baseAddress, len: bytes.count)))
        }
    }

    /// Enqueues an inbound host channel message from ANY thread and wakes the runtime.
    public func publishHostChannel(channelId: UInt32, flags: UInt32 = 0, payload: Data = Data()) throws {
        try payload.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            try check(api.pointee.publish_host_channel(handle, channelId, flags, NvBufferSlice(ptr: bytes.baseAddress, len: bytes.count)))
        }
    }

    // MARK: Direct-First Hybrid FFI (ABI v8)

    /// Registers a `NvMod<Name>HostOps` table in the non-reloaded global direct host registry.
    @discardableResult
    public func registerHostOps(
        interfaceId: NvInterfaceId,
        schemaHash: UInt64,
        ops: UnsafeRawPointer,
        opsSize: Int
    ) -> Int32 {
        api.pointee.register_host_ops(interfaceId, schemaHash, ops, opsSize)
    }

    /// Unregisters a previously registered `NvMod<Name>HostOps` table (drains active leases).
    @discardableResult
    public func unregisterHostOps(
        interfaceId: NvInterfaceId,
        schemaHash: UInt64,
        ops: UnsafeRawPointer
    ) -> Bool {
        api.pointee.unregister_host_ops(interfaceId, schemaHash, ops) != 0
    }

    /// Looks up a registered `NvMod<Name>HostOps` table pointer (`nil` when absent).
    public func getHostOps(
        interfaceId: NvInterfaceId,
        schemaHash: UInt64,
        expectedSize: Int
    ) -> UnsafeRawPointer? {
        api.pointee.get_host_ops(interfaceId, schemaHash, expectedSize)
    }

    /// Function pointer registering `NvMod<Name>HostOps` tables in `libnv_runtime` v8.
    public var directRegisterOpsFn: NvDirectRegisterOpsFn {
        api.pointee.register_host_ops
    }

    /// Function pointer unregistering `NvMod<Name>HostOps` tables in `libnv_runtime` v8.
    public var directUnregisterOpsFn: NvDirectUnregisterOpsFn {
        api.pointee.unregister_host_ops
    }

    /// Optional `nv_runtime_register_wire_bridge` pointer when `libnv_runtime` is linked globally.
    public var directRegisterWireBridgeFn: NvDirectRegisterWireBridgeFn? {
        Self.linkedWireBridgeRegisterFn()
    }

    /// Non-reloaded direct-FFI push-event sink backed by `api.pointee.direct_event_emit`.
    public var directEventSink: NvDirectEventSink {
        NvDirectEventSink(sink_ctx: nil, emit_fn: api.pointee.direct_event_emit)
    }

    /// Active attached app's `(surface_id, reload_gen)` token (`{0, 0}` when detached).
    public func directSurfaceToken() throws -> NvSurfaceToken {
        var token = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        try check(api.pointee.direct_surface_token(handle, &token))
        return token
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

    func check(_ status: Int32) throws {
        guard status != Int32(NV_RUNTIME_OK.rawValue) else { return }
        throw NvRuntimeError.status(code: status, message: lastError)
    }

    private func checkFound(_ status: Int32) throws -> Bool {
        if status == Int32(NV_RUNTIME_NOT_FOUND.rawValue) { return false }
        try check(status)
        return true
    }
}

private final class WakeBox {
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
}
