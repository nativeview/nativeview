import CNvAbi
import Darwin
import Foundation
import NativeViewAssetsDirect
import NativeViewHost
import NativeViewHostAbi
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

final class AssetsClientTests: XCTestCase {
    func testAssetsClientOverLiveLibNvRuntimeAndRustModule() async throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_ASSETS_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_assets.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build assets` to run live libnv_runtime AssetsClient test")
        }

        guard let rtLib = dlopen(runtimePath, RTLD_NOW | RTLD_GLOBAL) else {
            XCTFail("dlopen(\(runtimePath)) failed: \(dlerror().map { String(cString: $0) } ?? "unknown")")
            return
        }
        let assetsMod = try AssetsModule.load(path: modulePath)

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
            assetsMod.unregister()
        }
        let client = AssetsClient(transport: router)

        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv_assets_swift_client_\(getpid())_\(UUID().uuidString)")
        try FileManager.default.createDirectory(
            at: tmpDir.appendingPathComponent("icons"),
            withIntermediateDirectories: true
        )
        defer { try? FileManager.default.removeItem(at: tmpDir) }
        try Data("hello-assets-swift".utf8).write(to: tmpDir.appendingPathComponent("icons/hello.txt"))

        try client.validateRelPath("icons/hello.txt")
        XCTAssertThrowsError(try client.validateRelPath("../secret.txt"))
        XCTAssertEqual(try client.assetWebUrl(uri: "asset://icons/a b.png", base: nil), "assets/icons/a%20b.png")
        XCTAssertNil(try client.assetWebUrl(uri: "https://example.com/a.png", base: nil))

        let src = try client.openSource(
            AssetSourceConfig(
                rootDir: tmpDir.path,
                cacheDir: nil,
                cacheMaxBytes: 0,
                maxAssetBytes: 1024,
                allowLoopback: false
            )
        )

        let loaded = try client.load(source: src, uri: "asset://icons/hello.txt", maxBytes: 0)
        XCTAssertEqual(loaded.mimeHint, "text/plain")
        XCTAssertEqual(String(decoding: loaded.bytes, as: UTF8.self), "hello-assets-swift")

        let asyncLoaded = try await client.loadAsync(source: src, uri: "asset://icons/hello.txt", maxBytes: 0)
        XCTAssertEqual(String(decoding: asyncLoaded.bytes, as: UTF8.self), "hello-assets-swift")

        XCTAssertThrowsError(try client.load(source: src, uri: "asset://icons/hello.txt", maxBytes: 4))
        XCTAssertThrowsError(try client.load(source: src, uri: "asset://../secret.txt", maxBytes: 0))
        XCTAssertNil(try client.lookupManifest(source: src, relPath: "icons/hello.txt"))

        try src.close()
        XCTAssertThrowsError(try src.close())
        XCTAssertThrowsError(try client.load(source: src, uri: "asset://icons/hello.txt", maxBytes: 0))
        XCTAssertThrowsError(try client.decodeManifest([1, 2, 3, 4]))
    }
}
