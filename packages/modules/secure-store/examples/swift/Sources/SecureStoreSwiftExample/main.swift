import CNvAbi
import Foundation
import NativeViewHost
import NativeViewSecureStoreApple

final class DemoSecureStoreProvider: SecureStoreProvider, @unchecked Sendable {
    private let state = NvLockedState<[String: [UInt8]]>([:])
    func get(surface _: NvSurfaceToken, service: String, account: String) throws -> [UInt8]? {
        state.withLock { $0["\(service):\(account)"] }
    }
    func set(surface _: NvSurfaceToken, service: String, account: String, secret: [UInt8]) throws {
        state.withLock { $0["\(service):\(account)"] = secret }
    }
    func delete(surface _: NvSurfaceToken, service: String, account: String) throws -> Bool {
        state.withLock { $0.removeValue(forKey: "\(service):\(account)") != nil }
    }
}

func runQuickstart() throws -> [UInt8]? {
    // #region quickstart
    let store = SecureStoreClient()
    try store.set(service: "com.example.myapp", account: "api-token", secret: Array("sk_demo".utf8))
    let secret = try store.get(service: "com.example.myapp", account: "api-token")
    _ = try store.delete(service: "com.example.myapp", account: "api-token")
    // #endregion quickstart
    return secret
}

let provider = DemoSecureStoreProvider()
NvServiceRegistry.shared.registerProvider(provider, for: SecureStoreDirectConstants.serviceId)
defer { NvServiceRegistry.shared.unregisterProvider(for: SecureStoreDirectConstants.serviceId) }

let secret = try runQuickstart()
precondition(secret == Array("sk_demo".utf8))
print("Swift SecureStoreClient example passed")
