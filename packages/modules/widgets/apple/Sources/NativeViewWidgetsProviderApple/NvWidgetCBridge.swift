import CNvAbi
import CNvWidgetsScene
import Foundation
import NativeViewHost
#if canImport(Darwin)
import Darwin
#endif

// Retroactive conformances binding generated C ABI scene structs to `NativeViewHost`'s generic `SceneReader`.
extension CNvAbi.NvNodeRow: @retroactive NodeRowABI {}
extension CNvAbi.NvLayoutRect: @retroactive LayoutRectABI {}
extension CNvAbi.NvScrollOffset: @retroactive ScrollOffsetABI {}
extension CNvAbi.NvTextRun: @retroactive TextRunABI {}
extension CNvAbi.NvParagraphSpan: @retroactive ParagraphSpanABI {}
extension CNvAbi.NvOverlayItem: @retroactive OverlayItemABI {}
extension CNvAbi.NvSceneFact: @retroactive SceneFactABI {}
extension CNvAbi.NvTableView: @retroactive TableViewABI {}
extension CNvAbi.NvSceneView: @retroactive SceneViewABI {}

/// Errors raised by `NvWidgetCBridge` when crossing `include/nv_widgets_scene.h`.
public enum NvWidgetBridgeError: Error, Equatable, Sendable {
    case runtimeUnavailable
    case status(NvWidgetRuntimeStatus)
    case wireCodec(WireCodecError)
    case scene(SceneError)
    case nullSceneView
}

/// Injectable C function table matching all 10 `extern "C"` functions in `include/nv_widgets_scene.h`.
///
/// Extensions statically linking a widget Rust staticlib can pass the direct C symbols at startup,
/// or resolve them dynamically from the process image via `resolveFromProcess()` (so unit tests run
/// cleanly under `swift test` without unresolved link symbols).
public struct NvWidgetCFunctions: Sendable {
    public typealias ConfigureContainerFn = @convention(c) (UnsafePointer<CChar>?) -> Int32
    public typealias GetTimelineFn = @convention(c) (
        UnsafePointer<CChar>?,
        UInt8,
        UnsafePointer<UInt8>?,
        UInt32,
        UnsafeMutablePointer<NvBufferSlice>?
    ) -> Int32
    public typealias DispatchActionFn = @convention(c) (
        UnsafePointer<UInt8>?,
        UInt32,
        UnsafeMutablePointer<NvBufferSlice>?
    ) -> Int32
    public typealias CompleteHttpActionFn = @convention(c) (
        UnsafePointer<UInt8>?,
        UInt32,
        UnsafeMutablePointer<NvBufferSlice>?
    ) -> Int32
    public typealias ListConfigOptionsFn = @convention(c) (
        UnsafePointer<CChar>?,
        UnsafePointer<CChar>?,
        UnsafeMutablePointer<NvBufferSlice>?
    ) -> Int32
    public typealias FreeBufferFn = @convention(c) (NvBufferSlice) -> Void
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
    ) -> UnsafePointer<NvSceneView>?
    public typealias BatchResourcePayloadFn = @convention(c) (
        OpaquePointer?,
        UInt32,
        UnsafeMutablePointer<UInt64>?,
        UnsafeMutablePointer<NvBufferSlice>?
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

    /// Resolves all 10 `nv_widget_*` symbols from the current process image (`RTLD_DEFAULT`).
    /// Returns `nil` when no widget staticlib/dylib exporting them is linked into the process.
    public static func resolveFromProcess() -> NvWidgetCFunctions? {
        #if canImport(Darwin)
        let rtldDefault = UnsafeMutableRawPointer(bitPattern: -2)
        guard let pConfigure = dlsym(rtldDefault, "nv_widget_configure_container"),
              let pTimeline = dlsym(rtldDefault, "nv_widget_get_timeline"),
              let pDispatch = dlsym(rtldDefault, "nv_widget_dispatch_action"),
              let pComplete = dlsym(rtldDefault, "nv_widget_complete_http_action"),
              let pOptions = dlsym(rtldDefault, "nv_widget_list_config_options"),
              let pFree = dlsym(rtldDefault, "nv_widget_free_buffer"),
              let pBegin = dlsym(rtldDefault, "nv_widget_batch_begin"),
              let pRender = dlsym(rtldDefault, "nv_widget_batch_render"),
              let pResource = dlsym(rtldDefault, "nv_widget_batch_resource_payload"),
              let pEnd = dlsym(rtldDefault, "nv_widget_batch_end")
        else {
            return nil
        }
        return NvWidgetCFunctions(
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
/// Intentionally non-`Sendable`: borrowed `NvBufferSlice` payloads point directly into Rust's
/// `ResourceStore` slab and MUST NEVER be retained past the callback or passed to `nv_widget_free_buffer`.
public struct NvWidgetResourceLookup {
    private let lookup: (UInt32, Key64?, (Key64, UnsafeRawBufferPointer) -> Void) -> Bool

    public init(lookup: @escaping (UInt32, Key64?, (Key64, UnsafeRawBufferPointer) -> Void) -> Bool) {
        self.lookup = lookup
    }

    /// Empty lookup returning `nil` for all resource IDs (useful in unit tests without resources).
    public static var empty: NvWidgetResourceLookup {
        NvWidgetResourceLookup { _, _, _ in false }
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

/// Scoped, thread-confined handle over one `NvWidgetBatch*` session (non-`Sendable` by design).
///
/// Created and destroyed on the same thread by `NvWidgetCBridge.withBatch(...)`.
public final class NvWidgetBatchScope {
    private let functions: NvWidgetCFunctions
    private var activeHandle: OpaquePointer?
    private let expectedSchema: Key64
    private var isRendering: Bool = false
    private var renderEpoch: UInt64 = 0

    internal init(functions: NvWidgetCFunctions, handle: OpaquePointer, expectedSchema: Key64) {
        self.functions = functions
        self.activeHandle = handle
        self.expectedSchema = expectedSchema
    }

    internal func invalidate() {
        activeHandle = nil
        isRendering = false
        renderEpoch &+= 1
    }

    /// Renders one timeline entry and invokes `consume` with a validated `SceneReader<NvSceneView>`
    /// and a zero-copy `NvWidgetResourceLookup`.
    ///
    /// Both the `SceneReader` and every borrowed resource buffer stay valid strictly until `consume`
    /// returns. Callers MUST eagerly lower into a `Sendable` `NvWidgetScene` inside `consume`.
    public func renderEntry<R>(
        effectiveEpochS: Int64,
        stateBytes: [UInt8] = [],
        _ consume: (SceneReader<NvSceneView>, NvWidgetResourceLookup) throws -> R
    ) throws -> R {
        guard let handle = activeHandle else {
            throw NvWidgetBridgeError.status(.invalidArg)
        }
        guard !isRendering else {
            throw NvWidgetBridgeError.status(.busy)
        }
        guard let stateLen = UInt32(exactly: stateBytes.count) else {
            throw NvWidgetBridgeError.status(.invalidArg)
        }
        isRendering = true
        renderEpoch &+= 1
        let activeEpoch = renderEpoch
        defer {
            isRendering = false
            renderEpoch &+= 1
        }

        var rawStatus: Int32 = 0
        let viewPtr: UnsafePointer<NvSceneView>? = stateBytes.withUnsafeBufferPointer { buf in
            let ptr = buf.isEmpty ? nil : buf.baseAddress
            return functions.batchRender(
                handle,
                effectiveEpochS,
                ptr,
                stateLen,
                &rawStatus
            )
        }
        let status = NvWidgetRuntimeStatus.fromRaw(rawStatus)
        guard status == .ok else {
            throw NvWidgetBridgeError.status(status)
        }
        guard let viewPtr else {
            throw NvWidgetBridgeError.nullSceneView
        }
        let reader: SceneReader<NvSceneView>
        do {
            reader = try SceneReader<NvSceneView>.open(viewPtr, expectedSchema: expectedSchema)
        } catch {
            throw NvWidgetBridgeError.scene(error)
        }

        let fns = functions
        let resourceLookup = NvWidgetResourceLookup { [weak self] resourceId, expectedKind, visitor in
            guard let self,
                  let batchHandle = self.activeHandle,
                  self.isRendering,
                  self.renderEpoch == activeEpoch
            else {
                return false
            }
            var rawKind: UInt64 = 0
            var slice = NvBufferSlice(ptr: nil, len: 0)
            let rc = fns.batchResourcePayload(batchHandle, resourceId, &rawKind, &slice)
            guard NvWidgetRuntimeStatus.fromRaw(rc) == .ok else {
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

/// Safe Swift 6 wrapper over all 10 `include/nv_widgets_scene.h` provider C ABI entry points.
public struct NvWidgetCBridge: Sendable {
    public let functions: NvWidgetCFunctions
    public let expectedSchema: Key64

    public init(
        functions: NvWidgetCFunctions,
        expectedSchema: Key64 = Key64(NV_RUNTIME_SCHEMA_HASH)
    ) {
        self.functions = functions
        self.expectedSchema = expectedSchema
    }

    /// Resolves a live bridge from the current process image (`RTLD_DEFAULT`), if linked.
    public static func liveFromProcess(
        expectedSchema: Key64 = Key64(NV_RUNTIME_SCHEMA_HASH)
    ) -> NvWidgetCBridge? {
        NvWidgetCFunctions.resolveFromProcess().map {
            NvWidgetCBridge(functions: $0, expectedSchema: expectedSchema)
        }
    }

    public func configureContainer(_ containerDir: String) throws(NvWidgetBridgeError) {
        let rc = containerDir.withCString { cStr in
            functions.configureContainer(cStr)
        }
        let status = NvWidgetRuntimeStatus.fromRaw(rc)
        guard status == .ok else { throw .status(status) }
    }

    public func getTimeline(
        kind: String,
        family: NvWidgetFamily,
        config: [UInt8] = []
    ) throws(NvWidgetBridgeError) -> NvWidgetTimelineMeta {
        guard let cfgLen = UInt32(exactly: config.count) else { throw .status(.invalidArg) }
        var outSlice = NvBufferSlice(ptr: nil, len: 0)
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
        let status = NvWidgetRuntimeStatus.fromRaw(rc)
        guard status == .ok else { throw .status(status) }
        return try decodeOwnedSlice(outSlice) { r throws(WireCodecError) in
            try NvWidgetTimelineMeta.decodeWire(from: &r)
        }
    }

    public func dispatchAction(
        _ request: NvWidgetActionRequest
    ) throws(NvWidgetBridgeError) -> NvWidgetActionResult {
        var writer = WireWriter()
        do {
            try request.encodeWire(into: &writer)
        } catch {
            throw .wireCodec(error)
        }
        guard let reqLen = UInt32(exactly: writer.bytes.count) else { throw .status(.invalidArg) }
        var outSlice = NvBufferSlice(ptr: nil, len: 0)
        let rc: Int32 = writer.bytes.withUnsafeBufferPointer { reqBuf in
            functions.dispatchAction(
                reqBuf.isEmpty ? nil : reqBuf.baseAddress,
                reqLen,
                &outSlice
            )
        }
        defer { functions.freeBuffer(outSlice) }
        let status = NvWidgetRuntimeStatus.fromRaw(rc)
        guard status == .ok else { throw .status(status) }
        return try decodeOwnedSlice(outSlice) { r throws(WireCodecError) in
            try NvWidgetActionResult.decodeWire(from: &r)
        }
    }

    public func completeHttpAction(
        _ completion: NvHttpActionCompletion
    ) throws(NvWidgetBridgeError) -> NvWidgetActionResult {
        var writer = WireWriter()
        do {
            try completion.encodeWire(into: &writer)
        } catch {
            throw .wireCodec(error)
        }
        guard let respLen = UInt32(exactly: writer.bytes.count) else { throw .status(.invalidArg) }
        var outSlice = NvBufferSlice(ptr: nil, len: 0)
        let rc: Int32 = writer.bytes.withUnsafeBufferPointer { respBuf in
            functions.completeHttpAction(
                respBuf.isEmpty ? nil : respBuf.baseAddress,
                respLen,
                &outSlice
            )
        }
        defer { functions.freeBuffer(outSlice) }
        let status = NvWidgetRuntimeStatus.fromRaw(rc)
        guard status == .ok else { throw .status(status) }
        return try decodeOwnedSlice(outSlice) { r throws(WireCodecError) in
            try NvWidgetActionResult.decodeWire(from: &r)
        }
    }

    public func listConfigOptions(
        kind: String,
        query: String? = nil
    ) throws(NvWidgetBridgeError) -> [NvWidgetConfigOption] {
        var outSlice = NvBufferSlice(ptr: nil, len: 0)
        let rc: Int32 = kind.withCString { cKind in
            if let query {
                return query.withCString { cQuery in
                    functions.listConfigOptions(cKind, cQuery, &outSlice)
                }
            }
            return functions.listConfigOptions(cKind, nil, &outSlice)
        }
        defer { functions.freeBuffer(outSlice) }
        let status = NvWidgetRuntimeStatus.fromRaw(rc)
        guard status == .ok else { throw .status(status) }
        return try decodeOwnedSlice(outSlice) { r throws(WireCodecError) in
            try NvWidgetConfigOption.decodeListWire(from: &r)
        }
    }

    /// Runs `body` inside a scoped, single-thread `NvWidgetBatch*` lifecycle, always calling
    /// `nv_widget_batch_end` on the same thread before returning (0 idle RSS).
    public func withBatch<R>(
        kind: String,
        family: NvWidgetFamily,
        config: [UInt8] = [],
        _ body: (NvWidgetBatchScope) throws -> R
    ) throws -> R {
        guard let cfgLen = UInt32(exactly: config.count) else {
            throw NvWidgetBridgeError.status(.invalidArg)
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
        let status = NvWidgetRuntimeStatus.fromRaw(rawStatus)
        guard status == .ok, let batchPtr else {
            throw NvWidgetBridgeError.status(status == .ok ? .error : status)
        }
        let scope = NvWidgetBatchScope(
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
        _ slice: NvBufferSlice,
        _ decode: (inout WireReader) throws(WireCodecError) -> T
    ) throws(NvWidgetBridgeError) -> T {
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
