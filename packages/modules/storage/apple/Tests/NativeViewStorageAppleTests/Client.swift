import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewStorageDirect
import XCTest

private typealias NvRuntimeGetInterfaceFn = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?
private typealias NvRegisterStorageServiceFn = @convention(c) (
    UnsafeMutableRawPointer,
    UnsafeMutableRawPointer,
    UnsafePointer<UInt8>?,
    Int
) -> UnsafeMutableRawPointer?
private typealias NvUnregisterStorageServiceFn = @convention(c) (
    UnsafeMutableRawPointer,
    UnsafeMutableRawPointer?
) -> Void

private func findRepoRoot(from file: String = #filePath) -> URL? {
    var cur = URL(fileURLWithPath: file).deletingLastPathComponent()
    while cur.path != "/" {
        if FileManager.default.fileExists(atPath: cur.appendingPathComponent("Cargo.lock").path) {
            return cur
        }
        cur.deleteLastPathComponent()
    }
    return nil
}

/// In-memory wire-level `NvServiceTransport` implementing the Storage wire contract so
/// `StorageClient(transport:)` is always exercised even when native cdylibs are not built.
private final class MemoryStorageTransport: NvServiceTransport, @unchecked Sendable {
    let store = NvLockedState<[String: [Data: [UInt8]]]>([:])

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == StorageDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        return try store.withLock { state in
            var r = WireReader(request)
            let ns = try r.readStr()
            let key = try r.readBytes()
            if ns.isEmpty || key.isEmpty {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            switch methodId {
            case StorageDirectConstants.method_get:
                try r.requireEnd()
                guard let val = state[ns]?[Data(key)] else { return [0] }
                return [1] + val
            case StorageDirectConstants.method_put:
                let val = try r.readBytes()
                try r.requireEnd()
                state[ns, default: [:]][Data(key)] = val
                return []
            case StorageDirectConstants.method_delete:
                try r.requireEnd()
                let existed = state[ns]?.removeValue(forKey: Data(key)) != nil
                var w = WireWriter()
                w.putBool(existed)
                return w.bytes
            default:
                throw DirectError.status(ModStatus.unsupported.rawValue)
            }
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

final class StorageClientTests: XCTestCase {
    func testStorageClientOverWireTransportRoundTripsBinaryPayloadsAndErrors() throws {
        let client = StorageClient(transport: MemoryStorageTransport())
        let key = Array("prefs:binary".utf8)
        let payload: [UInt8] = [0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF]

        XCTAssertNil(try client.get(namespace: "app", key: key))
        try client.put(namespace: "app", key: key, value: payload)
        XCTAssertEqual(try client.get(namespace: "app", key: key), payload)
        XCTAssertNil(try client.get(namespace: "other", key: key))
        XCTAssertTrue(try client.delete(namespace: "app", key: key))
        XCTAssertFalse(try client.delete(namespace: "app", key: key))
        XCTAssertNil(try client.get(namespace: "app", key: key))

        XCTAssertThrowsError(try client.put(namespace: "app", key: [], value: [1])) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        }
    }

    func testStorageClientOverLiveLibNvRuntimeAndRustWal() throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let storageLibPath = env["NV_STORAGE_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("packages/modules/storage/example/cxx/ffi/target/debug/libnv_storage_cxx_example.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let storageLibPath, FileManager.default.fileExists(atPath: storageLibPath)
        else {
            throw XCTSkip("Build nativeview-runtime-cdylib and storage/example/cxx/ffi to run live libnv_runtime StorageClient test")
        }

        guard let rtLib = dlopen(runtimePath, RTLD_NOW | RTLD_LOCAL) else {
            XCTFail("dlopen(\(runtimePath)) failed: \(dlerror().map { String(cString: $0) } ?? "unknown")")
            return
        }
        guard let stLib = dlopen(storageLibPath, RTLD_NOW | RTLD_LOCAL) else {
            XCTFail("dlopen(\(storageLibPath)) failed: \(dlerror().map { String(cString: $0) } ?? "unknown")")
            return
        }

        guard let getApiSym = dlsym(rtLib, "nv_runtime_get_interface"),
              let regOpsSym = dlsym(rtLib, "nv_runtime_register_host_ops"),
              let unregOpsSym = dlsym(rtLib, "nv_runtime_unregister_host_ops"),
              let regBridgeSym = dlsym(rtLib, "nv_runtime_register_wire_bridge"),
              let regStorageSym = dlsym(stLib, "nv_storage_runtime_service_register"),
              let unregStorageSym = dlsym(stLib, "nv_storage_runtime_service_unregister")
        else {
            XCTFail("Required runtime/storage symbols missing from loaded dylibs")
            return
        }

        let getApi = unsafeBitCast(getApiSym, to: NvRuntimeGetInterfaceFn.self)
        let regStorage = unsafeBitCast(regStorageSym, to: NvRegisterStorageServiceFn.self)
        let unregStorage = unsafeBitCast(unregStorageSym, to: NvUnregisterStorageServiceFn.self)

        guard let api = getApi(NV_RUNTIME_ABI_VERSION) else {
            XCTFail("nv_runtime_get_interface returned nil")
            return
        }

        let walDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-swift-storage-router-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: walDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: walDir) }

        var cfg = NvRuntimeConfig()
        cfg.surface_id = 1
        cfg.width = 390
        cfg.height = 844
        cfg.scale_factor = 2
        cfg.flags = 0
        guard let runtimeHandle = api.pointee.create(&cfg) else {
            XCTFail("nv_runtime create returned nil handle")
            return
        }
        defer { api.pointee.destroy(runtimeHandle) }

        let dirBytes = Array(walDir.path.utf8)
        let serviceHandle = dirBytes.withUnsafeBufferPointer { buf in
            regStorage(regOpsSym, regBridgeSym, buf.baseAddress, buf.count)
        }
        XCTAssertNotNil(serviceHandle, "nv_storage_runtime_service_register failed")

        let router = NvRuntimeRouterTransport(api: api, handle: runtimeHandle)
        let client = StorageClient(transport: router)

        let key = Array("swift_router_key".utf8)
        let val: [UInt8] = [0x00, 0xDE, 0xAD, 0xBE, 0xEF, 0x42]
        XCTAssertNil(try client.get(namespace: "swift_ns", key: key))
        try client.put(namespace: "swift_ns", key: key, value: val)
        XCTAssertEqual(try client.get(namespace: "swift_ns", key: key), val)

        // Error propagation through libnv_runtime -> Rust DirectStorageEngine -> Swift.
        XCTAssertThrowsError(try client.put(namespace: "../escape", key: key, value: val)) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        }

        // Unregister and re-register fresh DirectStorageEngine against the same WAL directory
        // to prove real crash-safe disk WAL durability through libnv_runtime.
        unregStorage(unregOpsSym, serviceHandle)
        let reopenedHandle = dirBytes.withUnsafeBufferPointer { buf in
            regStorage(regOpsSym, regBridgeSym, buf.baseAddress, buf.count)
        }
        XCTAssertNotNil(reopenedHandle)
        defer {
            router.shutdown()
            unregStorage(unregOpsSym, reopenedHandle)
        }

        XCTAssertEqual(try client.get(namespace: "swift_ns", key: key), val)
        XCTAssertTrue(try client.delete(namespace: "swift_ns", key: key))
        XCTAssertFalse(try client.delete(namespace: "swift_ns", key: key))
        XCTAssertNil(try client.get(namespace: "swift_ns", key: key))
    }
}
