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
        case StorageDirectConstants.methodGet:
            try r.requireEnd()
            guard let found = try host.get(namespace: ns, key: key) else { return [0] }
            return [1] + found
        case StorageDirectConstants.methodPut:
            let val = try r.readBytes()
            try r.requireEnd()
            try host.put(namespace: ns, key: key, value: val)
            return []
        case StorageDirectConstants.methodDelete:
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

        NvServiceRegistry.shared.setDefaultTransport(LocalStorageTransport(dir: dir))

        // #region quickstart
        let storage = StorageClient()

        try storage.put(namespace: "prefs", key: "session:theme", value: "dark")
        let loaded = try storage.get(namespace: "prefs", key: "session:theme")

        let deleted = try storage.delete(namespace: "prefs", key: "session:theme")
        let afterDelete = try storage.get(namespace: "prefs", key: "session:theme")
        // #endregion quickstart

        precondition(String(decoding: loaded ?? [], as: UTF8.self) == "dark", "expected round-tripped storage value")
        precondition(deleted, "expected key to be deleted")
        precondition(afterDelete == nil)
        print("Swift StorageClient example passed: \(String(decoding: loaded ?? [], as: UTF8.self))")
    }
}
