import CNvAbi
import Foundation
import NativeViewHost
import NativeViewWidgetsProviderApple
import XCTest

// MARK: - Mock C Provider Backend (Thread-Safe, Lock-Protected)

private final class MockCProviderState: @unchecked Sendable {
    static let shared = MockCProviderState()

    private let lock = NSLock()
    var configuredDir: String?
    var timelineMeta = NvWidgetTimelineMeta()
    var configOptions: [NvWidgetConfigOption] = []
    var dispatchHandler: (@Sendable (NvWidgetActionRequest) -> NvWidgetActionResult)?
    var completeHttpHandler: (@Sendable (NvHttpActionCompletion) -> NvWidgetActionResult)?

    var ownedAllocations: Set<UInt> = []
    var freedPointers: [UInt] = []
    var borrowedResourcePtr: UInt = 0
    var batchBeginCount = 0
    var batchRenderCount = 0
    var batchEndCount = 0
    var receivedCompletions: [NvHttpActionCompletion] = []

    // Persistent backing storage for a tiny valid NvSceneView returned by mock `batchRender`.
    private var sceneRows: UnsafeMutablePointer<NvNodeRow>?
    private var sceneRects: UnsafeMutablePointer<NvLayoutRect>?
    private var sceneText: UnsafeMutablePointer<UInt8>?
    private var sceneTableWords: UnsafeMutablePointer<UInt32>?
    private var sceneTableOwners: UnsafeMutablePointer<UInt32>?
    private var sceneTableDir: UnsafeMutablePointer<UInt32>?
    private var sceneTablePages: UnsafeMutablePointer<UInt32>?
    private var sceneTableView: UnsafeMutablePointer<NvTableView>?
    private var sceneFactsTable: SceneFactsTable<NvSceneFact>?
    private var sceneViewPtr: UnsafeMutablePointer<NvSceneView>?
    private var resourceBytesPtr: UnsafeMutablePointer<UInt8>?
    private var resourceBytesLen: Int = 0

    func reset() {
        lock.lock()
        configuredDir = nil; timelineMeta = NvWidgetTimelineMeta(); configOptions = []
        dispatchHandler = nil; completeHttpHandler = nil; ownedAllocations.removeAll()
        freedPointers.removeAll(); borrowedResourcePtr = 0; batchBeginCount = 0
        batchRenderCount = 0; batchEndCount = 0; receivedCompletions.removeAll()
        lock.unlock()
    }

    func allocOwned(_ bytes: [UInt8]) -> NvBufferSlice {
        guard !bytes.isEmpty else { return NvBufferSlice(ptr: nil, len: 0) }
        let buf = UnsafeMutablePointer<UInt8>.allocate(capacity: bytes.count)
        for i in 0..<bytes.count { buf[i] = bytes[i] }
        lock.lock()
        ownedAllocations.insert(UInt(bitPattern: buf))
        lock.unlock()
        return NvBufferSlice(ptr: UnsafePointer(buf), len: bytes.count)
    }

    func freeOwned(_ slice: NvBufferSlice) {
        guard let ptr = slice.ptr, slice.len > 0 else { return }
        let addr = UInt(bitPattern: ptr)
        lock.lock()
        freedPointers.append(addr)
        let wasOwned = ownedAllocations.remove(addr) != nil
        lock.unlock()
        if wasOwned {
            UnsafeMutablePointer(mutating: ptr).deallocate()
        }
    }

    func ensureSceneFixture() -> UnsafePointer<NvSceneView> {
        lock.lock()
        defer { lock.unlock() }
        if let existing = sceneViewPtr {
            return UnsafePointer(existing)
        }
        let rows = UnsafeMutablePointer<NvNodeRow>.allocate(capacity: 2)
        rows.initialize(repeating: NvNodeRow(), count: 2)
        rows[1].flags = nodeRowFlagLive
        rows[1].primary_slot = primarySlotNone
        rows[1].table_set.0 = 1 // slot 0 = nv.text
        sceneRows = rows

        let rects = UnsafeMutablePointer<NvLayoutRect>.allocate(capacity: 2)
        rects.initialize(repeating: NvLayoutRect(), count: 2)
        sceneRects = rects

        let hello = Array("Hello Widget".utf8)
        let textBuf = UnsafeMutablePointer<UInt8>.allocate(capacity: hello.count)
        for i in 0..<hello.count { textBuf[i] = hello[i] }
        sceneText = textBuf

        let words = UnsafeMutablePointer<UInt32>.allocate(capacity: 2)
        words[0] = 0
        words[1] = UInt32(hello.count)
        sceneTableWords = words

        let owners = UnsafeMutablePointer<UInt32>.allocate(capacity: 1)
        owners[0] = NodeId.root.raw
        sceneTableOwners = owners

        let dir = UnsafeMutablePointer<UInt32>.allocate(capacity: 1)
        dir[0] = 0
        sceneTableDir = dir

        let pageLen = Int(nvRowIndexPageLen)
        let pages = UnsafeMutablePointer<UInt32>.allocate(capacity: pageLen)
        pages.initialize(repeating: 0, count: pageLen)
        pages[1] = 1
        sceneTablePages = pages

        let tv = UnsafeMutablePointer<NvTableView>.allocate(capacity: 1)
        tv.initialize(to: NvTableView(
            key_lo: NvTables.Text.key.lo, key_hi: NvTables.Text.key.hi, slot: 0,
            words: UInt32(NvTables.Text.words), row_count: 1, dirty_count: 0, detached_count: 0,
            row_index_dir_len: 1, row_index_page_count: 1, _pad0: 0, rows: UnsafePointer(words),
            owners: UnsafePointer(owners), dirty_owners: nil, detached_owners: nil,
            row_index_dir: UnsafePointer(dir), row_index_pages: UnsafePointer(pages)
        ))
        sceneTableView = tv

        let facts = SceneFactsTable<NvSceneFact>(nodeCapacity: 2) {
            NvSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }
        sceneFactsTable = facts

        let resPayload = NvWidgetActionPayloadCodec.encodeCanonicalBytes([1, 2, 3])!
        let rBuf = UnsafeMutablePointer<UInt8>.allocate(capacity: resPayload.count)
        for i in 0..<resPayload.count { rBuf[i] = resPayload[i] }
        resourceBytesPtr = rBuf
        resourceBytesLen = resPayload.count
        borrowedResourcePtr = UInt(bitPattern: rBuf)

        let view = UnsafeMutablePointer<NvSceneView>.allocate(capacity: 1)
        var v = NvSceneView()
        v.schema_hash = NV_RUNTIME_SCHEMA_HASH
        v.frame_id = 1
        v.node_capacity = 2
        v.text_slab_len = UInt32(hello.count)
        v.table_count = 1
        v.scene_epoch = 1
        v.rows = UnsafePointer(rows)
        v.rects = UnsafePointer(rects)
        v.text_slab = UnsafePointer(textBuf)
        v.tables = UnsafePointer(tv)
        v.facts = UnsafePointer(facts.entries.baseAddress)
        v.fact_count = facts.count
        view.initialize(to: v)
        sceneViewPtr = view
        return UnsafePointer(view)
    }

    func borrowedResource() -> (UInt64, NvBufferSlice) {
        _ = ensureSceneFixture()
        lock.lock()
        let ptr = resourceBytesPtr
        let len = resourceBytesLen
        lock.unlock()
        return (NvWidgetsTables.WidgetAction.payloadResourceKind.value, NvBufferSlice(ptr: UnsafePointer(ptr), len: len))
    }

    func recordBegin() -> OpaquePointer {
        lock.lock()
        batchBeginCount += 1
        lock.unlock()
        return OpaquePointer(bitPattern: 0x1000)!
    }

    func recordRender() -> UnsafePointer<NvSceneView> {
        lock.lock()
        batchRenderCount += 1
        lock.unlock()
        return ensureSceneFixture()
    }

    func recordEnd() {
        lock.lock()
        batchEndCount += 1
        lock.unlock()
    }

    func snapshotCounts() -> (begin: Int, render: Int, end: Int, leaks: Int, freedBorrowed: Bool) {
        lock.lock()
        defer { lock.unlock() }
        let freedBorrowed = borrowedResourcePtr != 0 && freedPointers.contains(borrowedResourcePtr)
        return (batchBeginCount, batchRenderCount, batchEndCount, ownedAllocations.count, freedBorrowed)
    }

    func withLock<R>(_ body: (MockCProviderState) -> R) -> R {
        lock.lock()
        defer { lock.unlock() }
        return body(self)
    }

    static func makeFunctions() -> NvWidgetCFunctions {
        NvWidgetCFunctions(
            configureContainer: { cStr in
                guard let cStr else { return NvWidgetRuntimeStatus.invalidArg.rawValue }
                let s = String(cString: cStr)
                MockCProviderState.shared.withLock { $0.configuredDir = s }
                return NvWidgetRuntimeStatus.ok.rawValue
            },
            getTimeline: { _, _, _, _, outMeta in
                guard let outMeta else { return NvWidgetRuntimeStatus.invalidArg.rawValue }
                let meta = MockCProviderState.shared.withLock { $0.timelineMeta }
                var w = WireWriter()
                do { try meta.encodeWire(into: &w) } catch { return NvWidgetRuntimeStatus.error.rawValue }
                outMeta.pointee = MockCProviderState.shared.allocOwned(w.bytes)
                return NvWidgetRuntimeStatus.ok.rawValue
            },
            dispatchAction: { reqPtr, reqLen, outResult in
                guard let outResult else { return NvWidgetRuntimeStatus.invalidArg.rawValue }
                let bytes = (reqLen > 0 && reqPtr != nil) ? Array(UnsafeBufferPointer(start: reqPtr!, count: Int(reqLen))) : []
                var r = WireReader(bytes)
                guard let req = try? NvWidgetActionRequest.decodeWire(from: &r),
                      (try? r.requireEnd()) != nil,
                      let handler = MockCProviderState.shared.withLock({ $0.dispatchHandler })
                else { return NvWidgetRuntimeStatus.invalidArg.rawValue }
                let res = handler(req)
                var w = WireWriter()
                do { try res.encodeWire(into: &w) } catch { return NvWidgetRuntimeStatus.error.rawValue }
                outResult.pointee = MockCProviderState.shared.allocOwned(w.bytes)
                return NvWidgetRuntimeStatus.ok.rawValue
            },
            completeHttpAction: { respPtr, respLen, outResult in
                guard let outResult else { return NvWidgetRuntimeStatus.invalidArg.rawValue }
                let bytes = (respLen > 0 && respPtr != nil) ? Array(UnsafeBufferPointer(start: respPtr!, count: Int(respLen))) : []
                var r = WireReader(bytes)
                guard let completion = try? NvHttpActionCompletion.decodeWire(from: &r),
                      (try? r.requireEnd()) != nil
                else {
                    return NvWidgetRuntimeStatus.invalidArg.rawValue
                }
                let handler = MockCProviderState.shared.withLock { s -> (@Sendable (NvHttpActionCompletion) -> NvWidgetActionResult)? in
                    s.receivedCompletions.append(completion)
                    return s.completeHttpHandler
                }
                let res = handler?(completion) ?? .completed(reloadKind: completion.reloadKind)
                var w = WireWriter()
                do { try res.encodeWire(into: &w) } catch { return NvWidgetRuntimeStatus.error.rawValue }
                outResult.pointee = MockCProviderState.shared.allocOwned(w.bytes)
                return NvWidgetRuntimeStatus.ok.rawValue
            },
            listConfigOptions: { kindPtr, queryPtr, outOptions in
                guard let outOptions else { return NvWidgetRuntimeStatus.invalidArg.rawValue }
                let kind = kindPtr.map { String(cString: $0) } ?? ""
                let q = queryPtr.map { String(cString: $0) } ?? ""
                let all = MockCProviderState.shared.withLock { s -> [NvWidgetConfigOption] in
                    if kind == "calendar" {
                        return [NvWidgetConfigOption(id: "cal-1", title: "Team Calendar", subtitle: nil)]
                    }
                    return s.configOptions
                }
                let filtered = q.isEmpty ? all : all.filter { $0.title.localizedCaseInsensitiveContains(q) }
                var w = WireWriter()
                do { try NvWidgetConfigOption.encodeListWire(filtered, into: &w) } catch { return NvWidgetRuntimeStatus.error.rawValue }
                outOptions.pointee = MockCProviderState.shared.allocOwned(w.bytes)
                return NvWidgetRuntimeStatus.ok.rawValue
            },
            freeBuffer: { slice in
                MockCProviderState.shared.freeOwned(slice)
            },
            batchBegin: { _, _, _, _, outStatus in
                outStatus?.pointee = NvWidgetRuntimeStatus.ok.rawValue
                return MockCProviderState.shared.recordBegin()
            },
            batchRender: { _, _, _, _, outStatus in
                outStatus?.pointee = NvWidgetRuntimeStatus.ok.rawValue
                return MockCProviderState.shared.recordRender()
            },
            batchResourcePayload: { _, rid, outKind, outPayload in
                guard rid == 7, let outKind, let outPayload else {
                    return NvWidgetRuntimeStatus.notFound.rawValue
                }
                let (kind, slice) = MockCProviderState.shared.borrowedResource()
                outKind.pointee = kind
                outPayload.pointee = slice
                return NvWidgetRuntimeStatus.ok.rawValue
            },
            batchEnd: { _ in
                MockCProviderState.shared.recordEnd()
            }
        )
    }
}

// MARK: - Stub URLProtocol for Real `URLSession` HTTP Tests

private final class StubURLProtocolStore: @unchecked Sendable {
    static let shared = StubURLProtocolStore()
    private let lock = NSLock()
    var handler: (@Sendable (URLRequest) throws -> (HTTPURLResponse, Data))?

    func set(_ h: (@Sendable (URLRequest) throws -> (HTTPURLResponse, Data))?) {
        lock.lock()
        handler = h
        lock.unlock()
    }

    func get() -> (@Sendable (URLRequest) throws -> (HTTPURLResponse, Data))? {
        lock.lock()
        let h = handler
        lock.unlock()
        return h
    }
}

private final class StubURLProtocol: URLProtocol {
    override class func canInit(with _: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        guard let handler = StubURLProtocolStore.shared.get() else {
            client?.urlProtocol(self, didFailWithError: URLError(.badServerResponse))
            return
        }
        do {
            let (resp, data) = try handler(request)
            client?.urlProtocol(self, didReceive: resp, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: data)
            client?.urlProtocolDidFinishLoading(self)
        } catch {
            client?.urlProtocol(self, didFailWithError: error)
        }
    }

    override func stopLoading() {}
}

// MARK: - Mock WidgetCenter & Reload Recorder

private final class ReloadRecorder: @unchecked Sendable {
    private let lock = NSLock()
    private var calls: [String?] = []

    func record(_ kind: String?) {
        lock.lock()
        calls.append(kind)
        lock.unlock()
    }

    func snapshot() -> [String?] {
        lock.lock()
        let copy = calls
        lock.unlock()
        return copy
    }
}

// MARK: - Test Suite

final class NvWidgetsBridgeAndIntentTests: XCTestCase {
    override func setUp() {
        super.setUp()
        MockCProviderState.shared.reset()
        StubURLProtocolStore.shared.set(nil)
    }

    func testWireCodecsAndCanonicalActionPayloadValidation() throws {
        // TimelineMeta round-trip across all reload policies.
        for policy in [NvWidgetReloadPolicy.atEnd, .afterEpochS(1_800_000_000), .never] {
            let meta = NvWidgetTimelineMeta(
                entries: [NvWidgetTimelineEntryMeta(effectiveEpochS: 1_700_000_000, relevanceScore: 0.85, stateBytes: [1, 2, 3])],
                reloadPolicy: policy
            )
            var w = WireWriter()
            try meta.encodeWire(into: &w)
            var r = WireReader(w.bytes)
            let decoded = try NvWidgetTimelineMeta.decodeWire(from: &r)
            try r.requireEnd()
            XCTAssertEqual(decoded, meta)
        }

        // ActionPayload rejects non-zero pad bytes and > 4096 bytes.
        let valid = try XCTUnwrap(NvWidgetActionPayloadCodec.encodeCanonicalBytes([0x11, 0x22, 0x33]))
        XCTAssertEqual(valid.count, 8)
        let decoded = valid.withUnsafeBytes { NvWidgetActionPayloadCodec.decodeCanonicalBytes($0) }
        XCTAssertEqual(decoded, [0x11, 0x22, 0x33])

        var dirtyPad = valid
        dirtyPad[7] = 0xFF
        XCTAssertNil(dirtyPad.withUnsafeBytes { NvWidgetActionPayloadCodec.decodeCanonicalBytes($0) })
        XCTAssertNil(NvWidgetActionPayloadCodec.encodeCanonicalBytes([UInt8](repeating: 0, count: 4_097)))
    }

    func testCBridgeBatchReuseAndBorrowedResourceNeverFreed() throws {
        MockCProviderState.shared.withLock { s in
            s.timelineMeta = NvWidgetTimelineMeta(
                entries: [
                    NvWidgetTimelineEntryMeta(effectiveEpochS: 1_700_000_000, relevanceScore: 1.0),
                    NvWidgetTimelineEntryMeta(effectiveEpochS: 1_700_003_600, relevanceScore: 0.5),
                ],
                reloadPolicy: .atEnd
            )
        }
        let bridge = NvWidgetCBridge(functions: MockCProviderState.makeFunctions())
        try bridge.configureContainer("/tmp/nv-widget-group")
        XCTAssertEqual(MockCProviderState.shared.withLock { $0.configuredDir }, "/tmp/nv-widget-group")

        // Run multi-entry batch timeline build.
        let builder = NvWidgetTimelineBatchBuilder(bridge: bridge)
        let timeline = try builder.buildTimeline(kind: "todos", family: .systemMedium)
        XCTAssertEqual(timeline.entries.count, 2)
        if case let .text(label, _, _) = timeline.entries[0].scene.root {
            XCTAssertEqual(label, "Hello Widget")
        } else {
            XCTFail("expected .text root, got \(timeline.entries[0].scene.root)")
        }

        // Also explicitly borrow resource payload #7 inside `withBatch` and confirm `freeBuffer` is NEVER called on it.
        let resPayload = try bridge.withBatch(kind: "todos", family: .systemMedium) { scope in
            try scope.renderEntry(effectiveEpochS: 1_700_000_000) { _, lookup in
                lookup.withPayload(resourceId: 7, expectedKind: NvWidgetsTables.WidgetAction.payloadResourceKind) { _, raw in
                    NvWidgetActionPayloadCodec.decodeCanonicalBytes(raw)
                }
            }
        }
        XCTAssertEqual(resPayload, [1, 2, 3])

        let counts = MockCProviderState.shared.snapshotCounts()
        XCTAssertEqual(counts.begin, 2)
        XCTAssertEqual(counts.render, 3)
        XCTAssertEqual(counts.end, 2)
        XCTAssertEqual(counts.leaks, 0, "all owned FFI buffers must be freed")
        XCTAssertFalse(counts.freedBorrowed, "borrowed resource slice must NEVER be passed to nv_widget_free_buffer")
    }

    func testPerformHttpSuccessErrorAndTimeoutRollbackViaURLProtocol() async throws {
        let config = URLSessionConfiguration.ephemeral
        config.protocolClasses = [StubURLProtocol.self]
        let session = URLSession(configuration: config)
        let executor = URLSessionWidgetHttpExecutor(
            session: session,
            baseURL: URL(string: "https://api.nv.test")!,
            authHeadersProvider: { ["Authorization": "Bearer widget-token"] }
        )
        let reloads = ReloadRecorder()
        let bridge = NvWidgetCBridge(functions: MockCProviderState.makeFunctions())
        let runtime = NvWidgetProviderRuntime(
            bridge: bridge,
            httpExecutor: executor,
            reloadTimeline: { reloads.record($0) }
        )
        let runner = NvWidgetActionRunner(runtime: runtime)
        let opId = NvWidgetOpId(hlcNs: 1_700_000_000_000_000_000, logicalSeq: 1, writerNonce: 0xABCD)

        MockCProviderState.shared.withLock { s in
            s.dispatchHandler = { req in
                XCTAssertEqual(req.actionId, 77)
                XCTAssertEqual(req.schemaHash, 88)
                XCTAssertEqual(req.toggleValue, true)
                return .performHttp(
                    opId: opId,
                    reloadKind: "todos",
                    method: "POST",
                    path: "/rpc/CompleteTask",
                    contentType: "application/cbor",
                    body: [0xA1, 0x01, 0x02],
                    reloadOptimistic: true
                )
            }
        }

        // 1. 200 OK commit path.
        StubURLProtocolStore.shared.set { req in
            XCTAssertEqual(req.url?.absoluteString, "https://api.nv.test/rpc/CompleteTask")
            XCTAssertEqual(req.httpMethod, "POST")
            XCTAssertEqual(req.value(forHTTPHeaderField: "Content-Type"), "application/cbor")
            XCTAssertEqual(req.value(forHTTPHeaderField: "Authorization"), "Bearer widget-token")
            let resp = HTTPURLResponse(url: req.url!, statusCode: 200, httpVersion: nil, headerFields: nil)!
            return (resp, Data([0xF5]))
        }
        let okResult = try await runner.execute(
            actionIdString: "77",
            schemaHashString: "88",
            payloadB64: Data([9, 8]).base64EncodedString(),
            toggleValue: true
        )
        XCTAssertEqual(okResult, .completed(reloadKind: "todos"))
        let firstCompletion = try XCTUnwrap(MockCProviderState.shared.withLock { $0.receivedCompletions.last })
        XCTAssertEqual(firstCompletion.opId, opId)
        XCTAssertEqual(firstCompletion.httpStatus, 200)
        XCTAssertEqual(firstCompletion.errKind, .none)
        XCTAssertEqual(firstCompletion.body, [0xF5])
        // Optimistic reload + final commit reload.
        XCTAssertEqual(reloads.snapshot(), ["todos", "todos"])

        // 2. HTTP 500 server error -> rollback completion delivered cleanly.
        StubURLProtocolStore.shared.set { req in
            let resp = HTTPURLResponse(url: req.url!, statusCode: 500, httpVersion: nil, headerFields: nil)!
            return (resp, Data())
        }
        _ = try await runner.execute(actionIdString: "77", schemaHashString: "88", payloadB64: "", toggleValue: true)
        let errCompletion = try XCTUnwrap(MockCProviderState.shared.withLock { $0.receivedCompletions.last })
        XCTAssertEqual(errCompletion.httpStatus, 500)
        XCTAssertEqual(errCompletion.errKind, .none)

        // 3. Timeout error -> `errKind == .timeout` rollback completion delivered cleanly.
        StubURLProtocolStore.shared.set { _ in
            throw URLError(.timedOut)
        }
        _ = try await runner.execute(actionIdString: "77", schemaHashString: "88", payloadB64: "", toggleValue: true)
        let timeoutCompletion = try XCTUnwrap(MockCProviderState.shared.withLock { $0.receivedCompletions.last })
        XCTAssertEqual(timeoutCompletion.httpStatus, 0)
        XCTAssertEqual(timeoutCompletion.errKind, .timeout)

        // 4. SchemaMismatch triggers immediate timeline reload.
        MockCProviderState.shared.withLock { s in
            s.dispatchHandler = { _ in .schemaMismatch(reloadKind: "todos") }
        }
        let mismatch = try await runner.execute(actionIdString: "77", schemaHashString: "1", payloadB64: "", toggleValue: nil)
        XCTAssertEqual(mismatch, .schemaMismatch(reloadKind: "todos"))
    }

    #if canImport(AppIntents)
    func testAppIntentsPrimitiveParametersOpenAppAndMultiKindConfigQuery() async throws {
        let intent = NvWidgetActionIntent(actionId: 123, schemaHash: 456, payloadB64: "AQID", toggleValue: true)
        XCTAssertFalse(NvWidgetActionIntent.openAppWhenRun)
        XCTAssertEqual(intent.actionId, "123")
        XCTAssertEqual(intent.schemaHash, "456")
        XCTAssertEqual(intent.payloadB64, "AQID")
        XCTAssertTrue(intent.hasToggleValue)
        XCTAssertTrue(intent.toggleValue)

        let openAppIntent = NvWidgetOpenAppActionIntent(actionId: 9, schemaHash: 10, payloadB64: "AQ==")
        XCTAssertTrue(NvWidgetOpenAppActionIntent.openAppWhenRun)
        XCTAssertEqual(openAppIntent.actionId, "9")

        // Multi-kind entity query backed by `listConfigOptions`.
        MockCProviderState.shared.withLock { s in
            s.configOptions = [
                NvWidgetConfigOption(id: "inbox", title: "Inbox", subtitle: "4 items"),
                NvWidgetConfigOption(id: "work", title: "Work", subtitle: nil),
            ]
        }
        let bridge = NvWidgetCBridge(functions: MockCProviderState.makeFunctions())
        NvWidgetProviderRuntime.shared.configure(bridge: bridge, defaultConfigKind: "todos")
        defer { NvWidgetProviderRuntime.shared.configure(bridge: nil, defaultConfigKind: "") }

        let query = NvWidgetOptionQuery()
        let suggested = try await query.suggestedEntities()
        XCTAssertEqual(suggested.map(\.id), ["inbox", "work"])
        let matched = try await query.entities(matching: "inb")
        XCTAssertEqual(matched.map(\.id), ["inbox"])
        let byIds = try await query.entities(for: ["work"])
        XCTAssertEqual(byIds.map(\.id), ["work"])

        let calQuery = NvWidgetOptionQuery(widgetKind: "calendar")
        let calSuggested = try await calQuery.suggestedEntities()
        XCTAssertEqual(calSuggested.map(\.id), ["cal-1"])

        #if canImport(WidgetKit)
        let cfg = NvWidgetEntityConfigIntent(widgetKind: "todos", option: byIds.first)
        XCTAssertEqual(cfg.widgetKind, "todos")
        XCTAssertEqual(cfg.encodedConfigBytes, Array("work".utf8))
        #endif
    }
    #endif

    func testBatchScopeLifecycleSafetyAndBridgeAndRunnerErrorPaths() async throws {
        // 1. Zero-copy Base64 payload codec parity + dirty pad rejection.
        let encoded = try XCTUnwrap(NvWidgetActionPayloadCodec.encodeCanonicalBytes([0xDE, 0xAD, 0xBE]))
        let b64 = encoded.withUnsafeBytes { NvWidgetActionPayloadCodec.decodeCanonicalBase64($0) }
        XCTAssertEqual(b64, Data([0xDE, 0xAD, 0xBE]).base64EncodedString())
        var badPad = encoded
        badPad[7] = 1
        XCTAssertNil(badPad.withUnsafeBytes { NvWidgetActionPayloadCodec.decodeCanonicalBase64($0) })

        // 2. Escaped `NvWidgetBatchScope`, escaped `NvWidgetResourceLookup`, and re-entrant `renderEntry`.
        let bridge = NvWidgetCBridge(functions: MockCProviderState.makeFunctions())
        var escapedScope: NvWidgetBatchScope?
        var escapedLookup: NvWidgetResourceLookup?
        try bridge.withBatch(kind: "todos", family: .systemMedium) { scope in
            escapedScope = scope
            try scope.renderEntry(effectiveEpochS: 1_700_000_000) { _, lookup in
                escapedLookup = lookup
                // Re-entrant renderEntry must fail with `.status(.busy)`.
                XCTAssertThrowsError(try scope.renderEntry(effectiveEpochS: 1_700_000_000) { _, _ in }) { err in
                    XCTAssertEqual(err as? NvWidgetBridgeError, .status(.busy))
                }
            }
            // Lookup used after `renderEntry` returned must return nil.
            let stale: [UInt8]? = escapedLookup?.withPayload(resourceId: 7) { _, raw in
                NvWidgetActionPayloadCodec.decodeCanonicalBytes(raw)
            }
            XCTAssertNil(stale)
        }
        // Scope used after `withBatch` ended must fail with `.status(.invalidArg)`.
        XCTAssertThrowsError(try escapedScope?.renderEntry(effectiveEpochS: 1_700_000_000) { _, _ in }) { err in
            XCTAssertEqual(err as? NvWidgetBridgeError, .status(.invalidArg))
        }

        // 3. Schema mismatch throws `.scene`, and `batchBegin == nil` throws `.status(.error)`.
        let wrongSchemaBridge = NvWidgetCBridge(
            functions: MockCProviderState.makeFunctions(),
            expectedSchema: Key64(0xDEAD_BEEF_CAFE_BABE)
        )
        XCTAssertThrowsError(try wrongSchemaBridge.withBatch(kind: "todos", family: .systemMedium) { scope in
            try scope.renderEntry(effectiveEpochS: 1_700_000_000) { _, _ in }
        }) { err in
            guard case NvWidgetBridgeError.scene = err else {
                XCTFail("expected .scene error, got \(err)")
                return
            }
        }
        let baseFns = MockCProviderState.makeFunctions()
        let nilBeginFns = NvWidgetCFunctions(
            configureContainer: baseFns.configureContainer, getTimeline: baseFns.getTimeline,
            dispatchAction: baseFns.dispatchAction, completeHttpAction: baseFns.completeHttpAction,
            listConfigOptions: baseFns.listConfigOptions, freeBuffer: baseFns.freeBuffer,
            batchBegin: { _, _, _, _, s in s?.pointee = NvWidgetRuntimeStatus.ok.rawValue; return nil },
            batchRender: baseFns.batchRender, batchResourcePayload: baseFns.batchResourcePayload,
            batchEnd: baseFns.batchEnd
        )
        XCTAssertThrowsError(try NvWidgetCBridge(functions: nilBeginFns).withBatch(kind: "todos", family: .systemMedium) { _ in }) { err in
            XCTAssertEqual(err as? NvWidgetBridgeError, .status(.error))
        }

        // 4. `NvWidgetActionRunner` negative error paths.
        let unavailRunner = NvWidgetActionRunner(runtime: NvWidgetProviderRuntime(bridge: nil))
        let badCases: [(String, String, String, NvWidgetActionExecutionError)] = [
            ("not-a-u64", "1", "", .invalidActionId("not-a-u64")),
            ("1", "bad", "", .invalidSchemaHash("bad")),
            ("1", "2", "%%%invalid%%%", .invalidPayloadBase64),
            ("1", "2", "", .bridge(.runtimeUnavailable)),
        ]
        for (aid, sh, b64, expected) in badCases {
            do {
                _ = try await unavailRunner.execute(actionIdString: aid, schemaHashString: sh, payloadB64: b64, toggleValue: nil)
                XCTFail("expected \(expected)")
            } catch let err {
                XCTAssertEqual(err, expected)
            }
        }
        let errRunner = NvWidgetActionRunner(runtime: NvWidgetProviderRuntime(bridge: bridge))
        do {
            _ = try await errRunner.execute(actionIdString: "1", schemaHashString: "2", payloadB64: "", toggleValue: nil)
            XCTFail("expected bridge status invalidArg")
        } catch let err {
            XCTAssertEqual(err, .bridge(.status(.invalidArg)))
        }
    }
}
