import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewVaultDirect

private typealias NvRuntimeGetInterfaceFn = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?

private func findRepoRoot() -> URL? {
    var cur = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
    while cur.path != "/" {
        if FileManager.default.fileExists(atPath: cur.appendingPathComponent("Cargo.lock").path) {
            return cur
        }
        cur.deleteLastPathComponent()
    }
    return nil
}

@main
enum VaultSwiftExample {
    static func main() async throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let rtPath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modPath = env["NV_VAULT_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_vault.dylib").path

        guard let rtPath, FileManager.default.fileExists(atPath: rtPath),
              let modPath, FileManager.default.fileExists(atPath: modPath)
        else {
            print("SKIP: build nv_runtime and vault first")
            return
        }

        guard let rtLib = dlopen(rtPath, RTLD_NOW | RTLD_GLOBAL),
              let getApiSym = dlsym(rtLib, "nv_runtime_get_interface")
        else {
            fatalError("failed to load libnv_runtime")
        }
        let vaultMod = try VaultModule.load(path: modPath)
        defer { vaultMod.unregister() }

        let getApi = unsafeBitCast(getApiSym, to: NvRuntimeGetInterfaceFn.self)
        guard let api = getApi(NV_RUNTIME_ABI_VERSION) else { fatalError("nil NvRuntimeApi") }
        var cfg = NvRuntimeConfig()
        cfg.surface_id = 1
        cfg.width = 390
        cfg.height = 844
        cfg.scale_factor = 2
        guard let runtimeHandle = api.pointee.create(&cfg) else { fatalError("create failed") }
        defer { api.pointee.destroy(runtimeHandle) }

        let router = NvRuntimeRouterTransport(api: api, handle: runtimeHandle)
        defer { router.shutdown() }
        NvServiceRegistry.shared.setDefaultTransport(router)

        // #region quickstart
        let vault = VaultClient()

        let key = try vault.generateKey()
        defer { try? key.close() }

        let aad = Array("note:1".utf8)
        let secret = Array("encrypted note body".utf8)
        let envelope = try vault.sealWithKey(key: key, domain: "notes", aad: aad, plaintext: secret)
        let opened = try vault.openWithKey(key: key, domain: "notes", aad: aad, envelope: envelope)
        precondition(opened == secret)

        let recovery = try vault.exportRecoveryKey(key)
        precondition(recovery.hasPrefix("NVVK-"))

        let bundle = try await vault.sealPortable(
            passphrase: "correct horse battery staple",
            preset: .fastForTests,
            aad: aad,
            plaintext: secret
        )
        let unwrapped = try await vault.openPortable(
            passphrase: "correct horse battery staple",
            aad: aad,
            bundle: bundle
        )
        precondition(unwrapped == secret)
        // #endregion quickstart

        print("Swift VaultClient example passed: \(recovery.prefix(9))...")
    }
}
