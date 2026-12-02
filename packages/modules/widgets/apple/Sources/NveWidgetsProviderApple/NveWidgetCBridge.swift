import CNveAbi
import CNveWidgetsScene
import Foundation
import NveHost
#if canImport(Darwin)
import Darwin
#endif

// Retroactive conformances binding generated C ABI scene structs to `NveHost`'s generic `SceneReader`.
extension CNveAbi.NveNodeRow: @retroactive NodeRowABI {}
extension CNveAbi.NveLayoutRect: @retroactive LayoutRectABI {}
extension CNveAbi.NveScrollOffset: @retroactive ScrollOffsetABI {}
extension CNveAbi.NveTextRun: @retroactive TextRunABI {}
extension CNveAbi.NveParagraphSpan: @retroactive ParagraphSpanABI {}
extension CNveAbi.NveTableCommand: @retroactive TableCommandABI {}
extension CNveAbi.NveOverlayItem: @retroactive OverlayItemABI {}
extension CNveAbi.NveSceneFact: @retroactive SceneFactABI {}
extension CNveAbi.NveTableView: @retroactive TableViewABI {}
extension CNveAbi.NveSceneView: @retroactive SceneViewABI {}

/// Errors raised by `NveWidgetCBridge` when crossing `include/nve_widgets_scene.h`.
public enum NveWidgetBridgeError: Error, Equatable, Sendable {
    case runtimeUnavailable
    case status(NveWidgetRuntimeStatus)
    case wireCodec(WireCodecError)
    case scene(SceneError)
    case nullSceneView
}

/// Injectable C function table matching all 10 `extern "C"` functions in `include/nve_widgets_scene.h`.
///
/// Extensions statically linking a widget Rust staticlib can pass the direct C symbols at startup,
/// or resolve them dynamically from the process image via `resolveFromProcess()` (so unit tests run
/// cleanly under `swift test` without unresolved link symbols).
public struct NveWidgetCFunctions: Sendable {
    public typealias ConfigureContainerFn = @convention(c) (UnsafePointer<CChar>?) -> Int32
    public typealias GetTimelineFn = @convention(c) (
        UnsafePointer<CChar>?,
        UInt8,
        UnsafePointer<UInt8>?,
        UInt32,
        UnsafeMutablePointer<NveBufferSlice>?
    ) -> Int32
    public typealias DispatchActionFn = @convention(c) (
        UnsafePointer<UInt8>?,
        UInt32,
        UnsafeMutablePointer<NveBufferSlice>?
    ) -> Int32
    public typealias CompleteHttpActionFn = @convention(c) (
        UnsafePointer<UInt8>?,
        UInt32,
        UnsafeMutablePointer<NveBufferSlice>?
    ) -> Int32
    public typealias ListConfigOptionsFn = @convention(c) (
        UnsafePointer<CChar>?,
        UnsafePointer<CChar>?,
        UnsafeMutablePointer<NveBufferSlice>?
    ) -> Int32
    public typealias FreeBufferFn = @convention(c) (NveBufferSlice) -> Void
    public typealias BatchBeginFn = @convention(c) (
        UnsafePointer<CChar>?,
        UInt8,
        UnsafePointer<UInt8>?,
        UInt32,
        UnsafeMutablePointer<Int32>?
    ) -> OpaquePointer?
    public typealias BatchRenderFn = @convention(c) (
        OpaquePointer?,
        Int64,
        UnsafePointer<UInt8>?,
        UInt32,
        UnsafeMutablePointer<Int32>?
    ) -> UnsafePointer<NveSceneView>?
    public typealias BatchResourcePayloadFn = @convention(c) (
        OpaquePointer?,
        UInt32,
        UnsafeMutablePointer<UInt64>?,
        UnsafeMutablePointer<NveBufferSlice>?
    ) -> Int32
    public typealias BatchEndFn = @convention(c) (OpaquePointer?) -> Void

    public let configureContainer: ConfigureContainerFn
    public let getTimeline: GetTimelineFn
    public let dispatchAction: DispatchActionFn
    public let completeHttpAction: CompleteHttpActionFn
    public let listConfigOptions: ListConfigOptionsFn
    public let freeBuffer: FreeBufferFn
    public let batchBegin: BatchBeginFn
    public let batchRender: BatchRenderFn
    public let batchResourcePayload: BatchResourcePayloadFn
    public let batchEnd: BatchEndFn

    public init(
        configureContainer: ConfigureContainerFn,
        getTimeline: GetTimelineFn,
        dispatchAction: DispatchActionFn,
        completeHttpAction: CompleteHttpActionFn,
        listConfigOptions: ListConfigOptionsFn,
        freeBuffer: FreeBufferFn,
        batchBegin: BatchBeginFn,
        batchRender: BatchRenderFn,
        batchResourcePayload: BatchResourcePayloadFn,
        batchEnd: BatchEndFn
    ) {
        self.configureContainer = configureContainer
        self.getTimeline = getTimeline
        self.dispatchAction = dispatchAction
        self.completeHttpAction = completeHttpAction
        self.listConfigOptions = listConfigOptions
        self.freeBuffer = freeBuffer
        self.batchBegin = batchBegin
        self.batchRender = batchRender
        self.batchResourcePayload = batchResourcePayload
        self.batchEnd = batchEnd
    }

    /// Resolves all 10 `nve_widget_*` symbols from the current process image (`RTLD_DEFAULT`).
    /// Returns `nil` when no widget staticlib/dylib exporting them is linked into the process.
    public static func resolveFromProcess() -> NveWidgetCFunctions? {
        #if canImport(Darwin)
        let rtldDefault = UnsafeMutableRawPointer(bitPattern: -2)
        guard let pConfigure = dlsym(rtldDefault, "nve_widget_configure_container"),
              let pTimeline = dlsym(rtldDefault, "nve_widget_get_timeline"),
              let pDispatch = dlsym(rtldDefault, "nve_widget_dispatch_action"),
              let pComplete = dlsym(rtldDefault, "nve_widget_complete_http_action"),
              let pOptions = dlsym(rtldDefault, "nve_widget_list_config_options"),
              let pFree = dlsym(rtldDefault, "nve_widget_free_buffer"),
              let pBegin = dlsym(rtldDefault, "nve_widget_batch_begin"),
              let pRender = dlsym(rtldDefault, "nve_widget_batch_render"),
              let pResource = dlsym(rtldDefault, "nve_widget_batch_resource_payload"),
              let pEnd = dlsym(rtldDefault, "nve_widget_batch_end")
        else {
            return nil
        }
        return NveWidgetCFunctions(
            configureContainer: unsafeBitCast(pConfigure, to: ConfigureContainerFn.self),
            getTimeline: unsafeBitCast(pTimeline, to: GetTimelineFn.self),
            dispatchAction: unsafeBitCast(pDispatch, to: DispatchActionFn.self),
            completeHttpAction: unsafeBitCast(pComplete, to: CompleteHttpActionFn.self),
            listConfigOptions: unsafeBitCast(pOptions, to: ListConfigOptionsFn.self),
            freeBuffer: unsafeBitCast(pFree, to: FreeBufferFn.self),
            batchBegin: unsafeBitCast(pBegin, to: BatchBeginFn.self),
            batchRender: unsafeBitCast(pRender, to: BatchRenderFn.self),
            batchResourcePayload: unsafeBitCast(pResource, to: BatchResourcePayloadFn.self),
            batchEnd: unsafeBitCast(pEnd, to: BatchEndFn.self)
        )
        #else
        return nil
        #endif
    }
}

/// Zero-copy borrowed flat-resource lookup valid strictly during one `batchRender` callback.
///
/// Intentionally non-`Sendable`: borrowed `NveBufferSlice` payloads point directly into Rust's
/// `ResourceStore` slab and MUST NEVER be retained past the callback or passed to `nve_widget_free_buffer`.
public struct NveWidgetResourceLookup {
    private let lookup: (UInt32, Key64?, (Key64, UnsafeRawBufferPointer) -> Void) -> Bool

    public init(lookup: @escaping (UInt32, Key64?, (Key64, UnsafeRawBufferPointer) -> Void) -> Bool) {
        self.lookup = lookup
    }

    /// Empty lookup returning `nil` for all resource IDs (useful in unit tests without resources).
    public static var empty: NveWidgetResourceLookup {
        NveWidgetResourceLookup { _, _, _ in false }
    }

    /// Borrows the raw payload bytes of `resourceId` without copying. Returns `nil` if absent or if
    /// `expectedKind` does not match the resource's recorded `Key64`.
    public func withPayload<R>(
        resourceId: UInt32,
        expectedKind: Key64? = nil,
        _ consume: (Key64, UnsafeRawBufferPointer) -> R?
    ) -> R? {
        guard resourceId != 0 else { return nil }
        var output: R?
        let ok = lookup(resourceId, expectedKind) { kind, raw in
            output = consume(kind, raw)
        }
        return ok ? output : nil
    }
}

/// Scoped, thread-confined handle over one `NveWidgetBatch*` session (non-`Sendable` by design).
///
/// Created and destroyed on the same thread by `NveWidgetCBridge.withBatch(...)`.
public final class NveWidgetBatchScope {
    private let functions: NveWidgetCFunctions
    private var activeHandle: OpaquePointer?
    private let expectedSchema: Key64
    private var isRendering: Bool = false
    private var renderEpoch: UInt64 = 0

    internal init(functions: NveWidgetCFunctions, handle: OpaquePointer, expectedSchema: Key64) {
        self.functions = functions
        self.activeHandle = handle
        self.expectedSchema = expectedSchema
    }

    internal func invalidate() {
        activeHandle = nil
        isRendering = false
        renderEpoch &+= 1
    }

    /// Renders one timeline entry and invokes `consume` with a validated `SceneReader<NveSceneView>`
    /// and a zero-copy `NveWidgetResourceLookup`.
    ///
    /// Both the `SceneReader` and every borrowed resource buffer stay valid strictly until `consume`
    /// returns. Callers MUST eagerly lower into a `Sendable` `NveWidgetScene` inside `consume`.
    public func renderEntry<R>(
        effectiveEpochS: Int64,
        stateBytes: [UInt8] = [],
        _ consume: (SceneReader<NveSceneView>, NveWidgetResourceLookup) throws -> R
    ) throws -> R {
        guard let handle = activeHandle else {
            throw NveWidgetBridgeError.status(.invalidArg)
        }
        guard !isRendering else {
            throw NveWidgetBridgeError.status(.busy)
        }
        guard let stateLen = UInt32(exactly: stateBytes.count) else {
            throw NveWidgetBridgeError.status(.invalidArg)
        }
        isRendering = true
        renderEpoch &+= 1
        let activeEpoch = renderEpoch
        defer {
            isRendering = false
            renderEpoch &+= 1
        }

        var rawStatus: Int32 = 0
        let viewPtr: UnsafePointer<NveSceneView>? = stateBytes.withUnsafeBufferPointer { buf in
            let ptr = buf.isEmpty ? nil : buf.baseAddress
            return functions.batchRender(
                handle,
                effectiveEpochS,
                ptr,
                stateLen,
                &rawStatus
            )
        }
        let status = NveWidgetRuntimeStatus.fromRaw(rawStatus)
        guard status == .ok else {
            throw NveWidgetBridgeError.status(status)
        }
        guard let viewPtr else {
            throw NveWidgetBridgeError.nullSceneView
        }
        let reader: SceneReader<NveSceneView>
        do {
            reader = try SceneReader<NveSceneView>.open(viewPtr, expectedSchema: expectedSchema)
        } catch {
            throw NveWidgetBridgeError.scene(error)
        }

        let fns = functions
        let resourceLookup = NveWidgetResourceLookup { [weak self] resourceId, expectedKind, visitor in
            guard let self,
                  let batchHandle = self.activeHandle,
                  self.isRendering,
                  self.renderEpoch == activeEpoch
            else {
                return false
            }
            var rawKind: UInt64 = 0
            var slice = NveBufferSlice(ptr: nil, len: 0)
            let rc = fns.batchResourcePayload(batchHandle, resourceId, &rawKind, &slice)
            guard NveWidgetRuntimeStatus.fromRaw(rc) == .ok else {
                return false
            }
            // BORROWED slice: NEVER pass `slice` to `fns.freeBuffer`!
            let kind = Key64(rawKind)
            if let expectedKind, kind != expectedKind {
                return false
            }
            let rawBuf: UnsafeRawBufferPointer
            if slice.len == 0 {
                rawBuf = UnsafeRawBufferPointer(start: nil, count: 0)
            } else if let ptr = slice.ptr {
                rawBuf = UnsafeRawBufferPointer(start: UnsafeRawPointer(ptr), count: slice.len)
            } else {
                return false
            }
            visitor(kind, rawBuf)
            return true
        }
        return try consume(reader, resourceLookup)
    }
}

/// Safe Swift 6 wrapper over all 10 `include/nve_widgets_scene.h` provider C ABI entry points.
public struct NveWidgetCBridge: Sendable {
    public let functions: NveWidgetCFunctions
    public let expectedSchema: Key64

    public init(
        functions: NveWidgetCFunctions,
        expectedSchema: Key64 = Key64(NVE_RUNTIME_SCHEMA_HASH)
    ) {
        self.functions = functions
        self.expectedSchema = expectedSchema
    }

    /// Resolves a live bridge from the current process image (`RTLD_DEFAULT`), if linked.
    public static func liveFromProcess(
        expectedSchema: Key64 = Key64(NVE_RUNTIME_SCHEMA_HASH)
    ) -> NveWidgetCBridge? {
        NveWidgetCFunctions.resolveFromProcess().map {
            NveWidgetCBridge(functions: $0, expectedSchema: expectedSchema)
        }
    }

    public func configureContainer(_ containerDir: String) throws(NveWidgetBridgeError) {
        let rc = containerDir.withCString { cStr in
            functions.configureContainer(cStr)
        }
        let status = NveWidgetRuntimeStatus.fromRaw(rc)
        guard status == .ok else { throw .status(status) }
    }

    public func getTimeline(
        kind: String,
        family: NveWidgetFamily,
        config: [UInt8] = []
    ) throws(NveWidgetBridgeError) -> NveWidgetTimelineMeta {
        guard let cfgLen = UInt32(exactly: config.count) else { throw .status(.invalidArg) }
        var outSlice = NveBufferSlice(ptr: nil, len: 0)
        let rc: Int32 = kind.withCString { cKind in
            config.withUnsafeBufferPointer { cfgBuf in
                functions.getTimeline(
                    cKind,
                    family.rawValue,
                    cfgBuf.isEmpty ? nil : cfgBuf.baseAddress,
                    cfgLen,
                    &outSlice
                )
            }
        }
        defer { functions.freeBuffer(outSlice) }
        let status = NveWidgetRuntimeStatus.fromRaw(rc)
        guard status == .ok else { throw .status(status) }
        return try decodeOwnedSlice(outSlice) { r throws(WireCodecError) in
            try NveWidgetTimelineMeta.decodeWire(from: &r)
        }
    }

    public func dispatchAction(
        _ request: NveWidgetActionRequest
    ) throws(NveWidgetBridgeError) -> NveWidgetActionResult {
        var writer = WireWriter()
        do {
            try request.encodeWire(into: &writer)
        } catch {
            throw .wireCodec(error)
        }
        guard let reqLen = UInt32(exactly: writer.bytes.count) else { throw .status(.invalidArg) }
        var outSlice = NveBufferSlice(ptr: nil, len: 0)
        let rc: Int32 = writer.bytes.withUnsafeBufferPointer { reqBuf in
            functions.dispatchAction(
                reqBuf.isEmpty ? nil : reqBuf.baseAddress,
                reqLen,
                &outSlice
            )
        }
        defer { functions.freeBuffer(outSlice) }
        let status = NveWidgetRuntimeStatus.fromRaw(rc)
        guard status == .ok else { throw .status(status) }
        return try decodeOwnedSlice(outSlice) { r throws(WireCodecError) in
            try NveWidgetActionResult.decodeWire(from: &r)
        }
    }

    public func completeHttpAction(
        _ completion: NveHttpActionCompletion
    ) throws(NveWidgetBridgeError) -> NveWidgetActionResult {
        var writer = WireWriter()
        do {
            try completion.encodeWire(into: &writer)
        } catch {
            throw .wireCodec(error)
        }
        guard let respLen = UInt32(exactly: writer.bytes.count) else { throw .status(.invalidArg) }
        var outSlice = NveBufferSlice(ptr: nil, len: 0)
        let rc: Int32 = writer.bytes.withUnsafeBufferPointer { respBuf in
            functions.completeHttpAction(
                respBuf.isEmpty ? nil : respBuf.baseAddress,
                respLen,
                &outSlice
            )
        }
        defer { functions.freeBuffer(outSlice) }
        let status = NveWidgetRuntimeStatus.fromRaw(rc)
        guard status == .ok else { throw .status(status) }
        return try decodeOwnedSlice(outSlice) { r throws(WireCodecError) in
            try NveWidgetActionResult.decodeWire(from: &r)
        }
    }

    public func listConfigOptions(
        kind: String,
        query: String? = nil
    ) throws(NveWidgetBridgeError) -> [NveWidgetConfigOption] {
        var outSlice = NveBufferSlice(ptr: nil, len: 0)
        let rc: Int32 = kind.withCString { cKind in
            if let query {
                return query.withCString { cQuery in
                    functions.listConfigOptions(cKind, cQuery, &outSlice)
                }
            }
            return functions.listConfigOptions(cKind, nil, &outSlice)
        }
        defer { functions.freeBuffer(outSlice) }
        let status = NveWidgetRuntimeStatus.fromRaw(rc)
        guard status == .ok else { throw .status(status) }
        return try decodeOwnedSlice(outSlice) { r throws(WireCodecError) in
            try NveWidgetConfigOption.decodeListWire(from: &r)
        }
    }

    /// Runs `body` inside a scoped, single-thread `NveWidgetBatch*` lifecycle, always calling
    /// `nve_widget_batch_end` on the same thread before returning (0 idle RSS).
    public func withBatch<R>(
        kind: String,
        family: NveWidgetFamily,
        config: [UInt8] = [],
        _ body: (NveWidgetBatchScope) throws -> R
    ) throws -> R {
        guard let cfgLen = UInt32(exactly: config.count) else {
            throw NveWidgetBridgeError.status(.invalidArg)
        }
        var rawStatus: Int32 = 0
        let batchPtr: OpaquePointer? = kind.withCString { cKind in
            config.withUnsafeBufferPointer { cfgBuf in
                functions.batchBegin(
                    cKind,
                    family.rawValue,
                    cfgBuf.isEmpty ? nil : cfgBuf.baseAddress,
                    cfgLen,
                    &rawStatus
                )
            }
        }
        let status = NveWidgetRuntimeStatus.fromRaw(rawStatus)
        guard status == .ok, let batchPtr else {
            throw NveWidgetBridgeError.status(status == .ok ? .error : status)
        }
        let scope = NveWidgetBatchScope(
            functions: functions,
            handle: batchPtr,
            expectedSchema: expectedSchema
        )
        defer {
            scope.invalidate()
            functions.batchEnd(batchPtr)
        }
        return try body(scope)
    }

    private func decodeOwnedSlice<T>(
        _ slice: NveBufferSlice,
        _ decode: (inout WireReader) throws(WireCodecError) -> T
    ) throws(NveWidgetBridgeError) -> T {
        let bytes: [UInt8]
        if slice.len == 0 {
            bytes = []
        } else if let ptr = slice.ptr {
            bytes = Array(UnsafeBufferPointer(start: ptr, count: slice.len))
        } else {
            throw .wireCodec(.truncated)
        }
        var reader = WireReader(bytes)
        do {
            let value = try decode(&reader)
            try reader.requireEnd()
            return value
        } catch {
            throw .wireCodec(error)
        }
    }
}
