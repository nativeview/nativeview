import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewVaultDirect
import XCTest

private typealias NvRuntimeGetInterfaceFn = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?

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

final class VaultClientTests: XCTestCase {
    func testVaultClientOverLiveLibNvRuntimeAndRustModule() async throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_VAULT_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_vault.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build vault` to run live libnv_runtime VaultClient test")
        }

        guard let rtLib = dlopen(runtimePath, RTLD_NOW | RTLD_GLOBAL) else {
            XCTFail("dlopen(\(runtimePath)) failed: \(dlerror().map { String(cString: $0) } ?? "unknown")")
            return
        }
        let vaultMod = try VaultModule.load(path: modulePath)

        guard let getApiSym = dlsym(rtLib, "nv_runtime_get_interface") else {
            XCTFail("nv_runtime_get_interface missing from libnv_runtime")
            return
        }
        let getApi = unsafeBitCast(getApiSym, to: NvRuntimeGetInterfaceFn.self)
        guard let api = getApi(NV_RUNTIME_ABI_VERSION) else {
            XCTFail("nv_runtime_get_interface returned nil")
            return
        }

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

        let router = NvRuntimeRouterTransport(api: api, handle: runtimeHandle)
        defer {
            router.shutdown()
            vaultMod.unregister()
        }
        let client = VaultClient(transport: router)

        let fastParams = try client.kdfParams(.fastForTests)
        XCTAssertEqual(fastParams, KdfParams(memKib: 256, iterations: 1, parallelism: 1))

        let aad = Array("record:42".utf8)
        let secret = Array("swift-vault-secret".utf8)

        let key = try client.generateKey()
        let recovery = try client.exportRecoveryKey(key)
        XCTAssertTrue(recovery.hasPrefix("NVVK-"))

        let envelope = try client.sealWithKey(key: key, domain: "notes", aad: aad, plaintext: secret)
        let opened = try client.openWithKey(key: key, domain: "notes", aad: aad, envelope: envelope)
        XCTAssertEqual(opened, secret)
        XCTAssertThrowsError(try client.openWithKey(key: key, domain: "wrong", aad: aad, envelope: envelope))

        let imported = try client.importRecoveryKey(recovery)
        defer { try? imported.close() }
        XCTAssertEqual(
            try client.openWithKey(key: imported, domain: "notes", aad: aad, envelope: envelope),
            secret
        )

        var badRecovery = recovery
        let last = badRecovery.removeLast()
        badRecovery.append(last == "A" ? "B" : "A")
        XCTAssertThrowsError(try client.importRecoveryKey(badRecovery))

        try key.close()
        XCTAssertThrowsError(try key.close())
        XCTAssertThrowsError(try client.exportRecoveryKey(key))

        // Async Argon2id portable bundle round-trip off the calling thread.
        let bundle = try await client.sealPortable(
            passphrase: "correct horse battery staple",
            preset: .fastForTests,
            aad: aad,
            plaintext: secret
        )
        let unwrapped = try await client.openPortable(
            passphrase: "correct horse battery staple",
            aad: aad,
            bundle: bundle
        )
        XCTAssertEqual(unwrapped, secret)

        do {
            _ = try await client.openPortable(passphrase: "wrong", aad: aad, bundle: bundle)
            XCTFail("expected wrong passphrase to fail")
        } catch {
            // expected authentication failure
        }

        XCTAssertThrowsError(try client.openOrCreateKeychainVault(service: "com.example.test", account: "primary"))
    }
}
