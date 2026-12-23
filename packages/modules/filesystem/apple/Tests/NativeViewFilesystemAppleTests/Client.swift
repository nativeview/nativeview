import CNvAbi
import Darwin
import Foundation
import NativeViewFilesystemApple
import NativeViewHost
import NativeViewHostAbi
import XCTest

private final class StubFilesystemProvider: FilesystemProvider, @unchecked Sendable {
    struct State {
        var cancelledIds: [UInt64] = []
        var dismissSave = false
        var files: [String: [UInt8]] = [:]
        var grants: [String: String] = [:]
    }
    let state = NvLockedState(State())

    func capabilities(surface _: NvSurfaceToken) throws -> FilesystemCapabilities {
        FilesystemCapabilities(
            supportsAppStorage: true,
            supportsUserDirs: true,
            supportsPickFiles: true,
            supportsPickDirectories: true,
            supportsSaveInPlace: true,
            supportsFileIo: true,
            supportsPersistableGrants: true,
            supportsRawPaths: true
        )
    }

    func standardPath(surface _: NvSurfaceToken, kind: StandardPathKind) throws -> String {
        switch kind {
        case .data: return "/mem/data"
        case .cache: return "/mem/cache"
        case .config: return "/mem/config"
        case .temp: return "/mem/tmp"
        case .documents: return "/mem/documents"
        case .downloads: throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func pickFiles(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        opts: FilePickerOptions,
        completion: @escaping @Sendable (Result<[String], DirectError>) -> Void
    ) {
        if opts.pickDirectories {
            completion(.success([opts.initialDir ?? "/mem/workspace"]))
        } else {
            completion(.success(["/mem/documents/a.txt"]))
        }
    }

    func saveFile(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        opts: SaveFileOptions,
        completion: @escaping @Sendable (Result<String?, DirectError>) -> Void
    ) {
        if state.withLock({ $0.dismissSave }) {
            completion(.success(nil))
            return
        }
        let dir = opts.initialDir ?? "/mem/documents"
        let name = opts.defaultName ?? "export.txt"
        completion(.success("\(dir)/\(name)"))
    }

    func readFile(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        uri: String,
        completion: @escaping @Sendable (Result<[UInt8], DirectError>) -> Void
    ) {
        if let bytes = state.withLock({ $0.files[uri] }) {
            completion(.success(bytes))
        } else {
            completion(.failure(.status(ModStatus.notFound.rawValue)))
        }
    }

    func writeFile(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        uri: String,
        data: [UInt8],
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        state.withLock { $0.files[uri] = data }
        completion(.success(()))
    }

    func deleteFile(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        uri: String,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        let removed = state.withLock { $0.files.removeValue(forKey: uri) != nil }
        completion(removed ? .success(()) : .failure(.status(ModStatus.notFound.rawValue)))
    }

    func persistGrant(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        uri: String,
        mode _: AccessMode,
        completion: @escaping @Sendable (Result<String, DirectError>) -> Void
    ) {
        let token = "stub-grant-\(uri)"
        state.withLock { $0.grants[token] = uri }
        completion(.success(token))
    }

    func resolveGrant(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        token: String,
        completion: @escaping @Sendable (Result<String, DirectError>) -> Void
    ) {
        if let uri = state.withLock({ $0.grants[token] }) {
            completion(.success(uri))
        } else {
            completion(.failure(.status(ModStatus.notFound.rawValue)))
        }
    }

    func checkGrant(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        uri: String,
        mode _: AccessMode,
        completion: @escaping @Sendable (Result<GrantState, DirectError>) -> Void
    ) {
        let has = state.withLock { $0.grants.values.contains(uri) }
        completion(.success(has ? .granted : .prompt))
    }

    func requestGrant(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        uri: String,
        mode _: AccessMode,
        completion: @escaping @Sendable (Result<GrantState, DirectError>) -> Void
    ) {
        state.withLock { $0.grants["req-\(uri)"] = uri }
        completion(.success(.granted))
    }

    func releaseGrant(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        token: String,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        let removed = state.withLock { $0.grants.removeValue(forKey: token) != nil }
        completion(removed ? .success(()) : .failure(.status(ModStatus.notFound.rawValue)))
    }

    func cancel(surface _: NvSurfaceToken, requestId: UInt64) {
        state.withLock { $0.cancelledIds.append(requestId) }
    }
}

private final class MockFilesystemTransport: NvServiceTransport, @unchecked Sendable {
    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == FilesystemDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        switch methodId {
        case FilesystemDirectConstants.methodCapabilities:
            var w = WireWriter()
            try FilesystemCapabilities(
                supportsAppStorage: true,
                supportsUserDirs: true,
                supportsPickFiles: true,
                supportsPickDirectories: true,
                supportsSaveInPlace: true,
                supportsFileIo: true,
                supportsPersistableGrants: true,
                supportsRawPaths: true
            ).encodeWire(into: &w)
            return w.bytes
        case FilesystemDirectConstants.methodStandardPath:
            var r = WireReader(request)
            let raw = try r.readU8()
            try r.requireEnd()
            if raw == StandardPathKind.downloads.rawValue {
                throw DirectError.status(ModStatus.unsupported.rawValue)
            }
            return Array("/mock/documents".utf8)
        case FilesystemDirectConstants.methodPickFiles:
            var r = WireReader(request)
            let opts = try FilePickerOptions.decodeWire(from: &r)
            try r.requireEnd()
            var w = WireWriter()
            w.putU32(1)
            try w.putStr("\(opts.initialDir ?? "/mock")/picked.txt")
            return w.bytes
        case FilesystemDirectConstants.methodSaveFile:
            var r = WireReader(request)
            let opts = try SaveFileOptions.decodeWire(from: &r)
            try r.requireEnd()
            guard let name = opts.defaultName else { return [0] }
            return [1] + Array("/mock/\(name)".utf8)
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try Task.checkCancellation()
        return try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId _: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

final class FilesystemClientTests: XCTestCase {
    func testAppleHostStandardPathAndDefaultRegistryAsyncClient() async throws {
        // Real OS AppleFilesystemHost resolves standard directories cleanly.
        let appleClient = FilesystemClient(provider: AppleFilesystemHost())
        let tempDir = try appleClient.standardPath(.temp)
        XCTAssertFalse(tempDir.isEmpty)

        let stub = StubFilesystemProvider()
        NvServiceRegistry.shared.registerProvider(stub, for: FilesystemDirectConstants.serviceId)
        defer { NvServiceRegistry.shared.unregisterProvider(for: FilesystemDirectConstants.serviceId) }

        let client = FilesystemClient()
        XCTAssertEqual(try client.standardPath(.documents), "/mem/documents")
        XCTAssertThrowsError(try client.standardPath(.downloads)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.unsupported.rawValue))
        }

        let picked = try await client.pickFiles(FilePickerOptions(title: "Open", initialDir: nil, filters: [], allowMultiple: false, pickDirectories: false))
        XCTAssertEqual(picked, ["/mem/documents/a.txt"])

        let saved = try await client.saveFile(SaveFileOptions(title: "Save", defaultName: "note.txt", initialDir: "/mem/out", filters: []))
        XCTAssertEqual(saved, "/mem/out/note.txt")

        // Pre-cancelled task throws Cancelled without invoking provider.
        let preCancelled = Task { () -> Bool in
            withUnsafeCurrentTask { $0?.cancel() }
            do {
                _ = try await client.pickFiles(FilePickerOptions())
                return false
            } catch DirectError.status(let code) {
                return code == ModStatus.cancelled.rawValue
            } catch {
                return false
            }
        }
        let sawCancelled = await preCancelled.value
        XCTAssertTrue(sawCancelled)
    }

    func testMockTransportClientRoundTripsAndOptionNone() async throws {
        let client = FilesystemClient(transport: MockFilesystemTransport())
        XCTAssertEqual(try client.standardPath(.documents), "/mock/documents")
        let picked = try await client.pickFiles(FilePickerOptions(title: nil, initialDir: "/mock/dir", filters: [], allowMultiple: false, pickDirectories: false))
        XCTAssertEqual(picked, ["/mock/dir/picked.txt"])
        let none = try await client.saveFile(SaveFileOptions(title: nil, defaultName: nil, initialDir: nil, filters: []))
        XCTAssertNil(none)
    }

    func testLiveRuntimeRouterClientRoundTripsAcrossLibNvRuntime() async throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset")
        }
        guard let handle = rt.createSession() else {
            XCTFail("nv_runtime createSession returned nil")
            return
        }
        defer { rt.destroySession(handle) }

        let provider = StubFilesystemProvider()
        let reg = FilesystemHostRegistration(provider)
        XCTAssertGreaterThanOrEqual(
            reg.register(with: rt.api.pointee.register_host_ops!, unregister: rt.api.pointee.unregister_host_ops),
            0
        )
        defer { reg.unregister() }

        final class ReplyBox {
            var status: Int32 = ModStatus.internalError.rawValue
            var bytes: [UInt8] = []
        }
        var hcb = NvHostCallbacks()
        hcb.host_ctx = UnsafeMutableRawPointer(mutating: reg.opsPointer)
        hcb.invoke = { ctx, serviceId, methodId, requestId, req, outBuf, outCap, outLen in
            guard serviceId == FilesystemDirectConstants.serviceId else { return NV_HOST_UNSUPPORTED.rawValue }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 { box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len)) }
            }
            let st = FilesystemHostRegistration.wireToDirect(
                ctx,
                NvSurfaceToken(surface_id: 0, reload_gen: 0),
                requestId,
                methodId,
                req.ptr,
                req.len,
                done,
                Unmanaged.passUnretained(reply).toOpaque()
            )
            if st < 0 { return st }
            if reply.status < 0 { return reply.status }
            outLen?.pointee = reply.bytes.count
            if reply.bytes.count > outCap { return NV_HOST_BUFFER_TOO_SMALL.rawValue }
            if !reply.bytes.isEmpty, let outBuf {
                reply.bytes.withUnsafeBytes { raw in _ = memcpy(outBuf, raw.baseAddress!, reply.bytes.count) }
            }
            return NV_HOST_OK.rawValue
        }
        XCTAssertEqual(rt.api.pointee.set_host_callbacks(handle, &hcb), 0)
        defer { _ = rt.api.pointee.set_host_callbacks(handle, nil) }

        let router = NvRuntimeRouterTransport(api: rt.api, handle: handle)
        defer { router.shutdown() }
        let client = FilesystemClient(transport: router)

        XCTAssertEqual(try client.standardPath(.cache), "/mem/cache")
        let picked = try await client.pickFiles(FilePickerOptions(title: nil, initialDir: "/mem/proj", filters: [], allowMultiple: false, pickDirectories: true))
        XCTAssertEqual(picked, ["/mem/proj"])
        let saved = try await client.saveFile(SaveFileOptions(title: nil, defaultName: "live.txt", initialDir: "/mem/out", filters: []))
        XCTAssertEqual(saved, "/mem/out/live.txt")
    }
}
