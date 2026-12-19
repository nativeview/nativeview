import CNvAbi
import Darwin
import Foundation
import NativeViewAssetsDirect
import NativeViewHost
import NativeViewHostAbi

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
enum AssetsSwiftExample {
    static func main() async throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let rtPath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modPath = env["NV_ASSETS_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_assets.dylib").path

        guard let rtPath, FileManager.default.fileExists(atPath: rtPath),
              let modPath, FileManager.default.fileExists(atPath: modPath)
        else {
            print("SKIP: build nv_runtime and assets first")
            return
        }

        guard let rtLib = dlopen(rtPath, RTLD_NOW | RTLD_GLOBAL),
              let getApiSym = dlsym(rtLib, "nv_runtime_get_interface")
        else {
            fatalError("failed to load libnv_runtime")
        }
        let assetsMod = try AssetsModule.load(path: modPath)
        defer { assetsMod.unregister() }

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

        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv_assets_swift_example_\(getpid())")
        try FileManager.default.createDirectory(
            at: tmpDir.appendingPathComponent("icons"),
            withIntermediateDirectories: true
        )
        defer { try? FileManager.default.removeItem(at: tmpDir) }
        try Data("nativeview".utf8).write(to: tmpDir.appendingPathComponent("icons/logo.txt"))
        let bundleDir = tmpDir.path

        // #region quickstart
        let assets = AssetsClient()

        let source = try assets.openSource(
            AssetSourceConfig(
                rootDir: bundleDir,
                cacheDir: nil,
                cacheMaxBytes: 0,
                maxAssetBytes: 0,
                allowLoopback: false
            )
        )
        defer { try? source.close() }

        let payload = try assets.load(source: source, uri: "asset://icons/logo.txt", maxBytes: 0)
        precondition(payload.mimeHint == "text/plain")

        let asyncPayload = try await assets.loadAsync(
            source: source,
            uri: "asset://icons/logo.txt",
            maxBytes: 0
        )
        precondition(asyncPayload.bytes == payload.bytes)

        let webUrl = try assets.assetWebUrl(uri: "asset://icons/a b.png", base: nil)
        precondition(webUrl == "assets/icons/a%20b.png")
        // #endregion quickstart

        print("Swift AssetsClient example passed: \(webUrl ?? "")")
    }
}
