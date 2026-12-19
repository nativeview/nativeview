import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewIconsDirect
import XCTest

private typealias NvRuntimeGetInterfaceFn = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?

private let kSearchSvg =
    #"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/></svg>"#
private let kArrowSvg =
    #"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M5 12h14"/><path d="m12 5 7 7-7 7"/></svg>"#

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

final class IconsClientTests: XCTestCase {
    func testIconsClientOverLiveLibNvRuntimeAndRustModule() throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_ICONS_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_icons.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build icons` to run live libnv_runtime IconsClient test")
        }

        guard let rtLib = dlopen(runtimePath, RTLD_NOW | RTLD_GLOBAL) else {
            XCTFail("dlopen(\(runtimePath)) failed: \(dlerror().map { String(cString: $0) } ?? "unknown")")
            return
        }
        let iconsMod = try IconsModule.load(path: modulePath)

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
            iconsMod.unregister()
        }
        let client = IconsClient(transport: router)

        let pack = try client.buildPack(
            IconPackBuildInput(
                prefix: "lucide",
                licenseSpdx: "ISC",
                author: "Lucide Contributors",
                version: "0.460.0",
                includeNames: true,
                icons: [
                    IconSourceEntry(name: "search", svgMarkup: kSearchSvg, flags: 0),
                    IconSourceEntry(name: "arrow-right", svgMarkup: kArrowSvg, flags: 1),
                ]
            )
        )
        XCTAssertGreaterThan(pack.count, 56)

        let info = try client.inspectPack(pack)
        XCTAssertEqual(info.prefix, "lucide")
        XCTAssertEqual(info.iconCount, 2)
        XCTAssertTrue(info.hasNames)

        let reg = try client.createRegistry()
        let mounted = try client.mountPack(registry: reg, bytes: pack)
        XCTAssertEqual(mounted.prefix, "lucide")

        let names = try client.listPackNames(registry: reg, prefix: "lucide").sorted()
        XCTAssertEqual(names, ["arrow-right", "search"])
        XCTAssertEqual(try client.suggest(registry: reg, prefix: "lucide", query: "serch", limit: 3), ["search"])

        let resolved = try client.resolve(
            registry: reg, fullId: "lucide:arrow-right", width: 24, height: 24, tintRgba: 0x38BD_F8FF
        )
        XCTAssertNotNil(resolved)
        XCTAssertEqual(resolved?.mirrorRtl, true)
        XCTAssertFalse(resolved?.svgWords.isEmpty ?? true)
        XCTAssertTrue(resolved?.inlineSvg.contains("#38bdf8") ?? false)

        XCTAssertNil(try client.resolve(registry: reg, fullId: "lucide:missing", width: 24, height: 24, tintRgba: nil))
        XCTAssertTrue(try client.isDirectionalName("chevron-right"))
        XCTAssertFalse(try client.isDirectionalName("search"))
        XCTAssertEqual(try client.splitId("lucide:search"), IconIdParts(prefix: "lucide", name: "search"))
        XCTAssertNil(try client.splitId("../bad:id"))

        XCTAssertEqual(try client.trimMemory(registry: reg, level: .moderate), 0)
        XCTAssertEqual(try client.trimMemory(registry: reg, level: .critical), 1)
        XCTAssertFalse(try client.unmountPack(registry: reg, prefix: "lucide"))

        try reg.close()
        XCTAssertThrowsError(try reg.close())
        XCTAssertThrowsError(try client.listPackNames(registry: reg, prefix: "lucide"))
        XCTAssertThrowsError(try client.inspectPack([1, 2, 3, 4]))
    }
}
