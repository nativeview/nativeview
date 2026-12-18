import Foundation
import NativeViewHost
import NativeViewStorageApple
import NativeViewStorageDirect

/// Adapts `AppleStorageHost` as an `NvServiceTransport` so `StorageClient` runs standalone
/// without linking the Rust static archive (in a full app, pass `NvRuntimeRouterTransport`).
private final class LocalStorageTransport: NvServiceTransport, @unchecked Sendable {
    private let host: AppleFileStorageHost
    init(dir: URL) { self.host = AppleFileStorageHost(rootDirectory: dir) }

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == StorageDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var r = WireReader(request)
        let ns = try r.readStr()
        let key = try r.readBytes()
        switch methodId {
        case StorageDirectConstants.method_get:
            try r.requireEnd()
            guard let found = try host.get(namespace: ns, key: key) else { return [0] }
            return [1] + found
        case StorageDirectConstants.method_put:
            let val = try r.readBytes()
            try r.requireEnd()
            try host.put(namespace: ns, key: key, value: val)
            return []
        case StorageDirectConstants.method_delete:
            try r.requireEnd()
            let removed = try host.delete(namespace: ns, key: key)
            var w = WireWriter()
            w.putBool(removed)
            return w.bytes
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

@main
struct StorageSwiftExample {
    static func main() throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-swift-storage-ex-\(ProcessInfo.processInfo.processIdentifier)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        // #region quickstart
        // Pass `NvRuntimeRouterTransport(api:handle:)` in a NativeView host surface,
        // or a custom `NvServiceTransport` backed by `FileStorageHost`.
        let transport = LocalStorageTransport(dir: dir)
        let storage = StorageClient(transport: transport)

        let key = Array("session:theme".utf8)
        let value = Array("dark".utf8)

        try storage.put(namespace: "prefs", key: key, value: value)
        let loaded = try storage.get(namespace: "prefs", key: key)
        precondition(loaded == value, "expected round-tripped storage value")

        let deleted = try storage.delete(namespace: "prefs", key: key)
        precondition(deleted, "expected key to be deleted")
        let afterDelete = try storage.get(namespace: "prefs", key: key)
        precondition(afterDelete == nil)
        // #endregion quickstart
        print("Swift StorageClient example passed: \(String(decoding: loaded ?? [], as: UTF8.self))")
    }
}
