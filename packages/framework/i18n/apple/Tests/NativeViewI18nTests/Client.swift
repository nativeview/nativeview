import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewI18nDirect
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

private func runScopedTranslator(_ client: I18nClient) throws {
    let tr = try client.createTranslator(defaultLocale: "en-US", activeLocale: "en-US")
    XCTAssertEqual(try client.liveTranslatorCount(), 1)
    try client.insertMessages(handle: tr, locale: "en-US", entries: [
        MessageEntry(key: "items", template: "Hi {user}, {count, plural, one {# item} other {# items}} ({ratio})"),
    ])
    let out = try client.translate(handle: tr, key: "items", args: [
        .text(name: "user", value: "Ada"),
        .integer(name: "count", value: 3),
        .fixedDecimal(name: "ratio", value: 1.5, fractionDigits: 2),
    ])
    XCTAssertEqual(out, "Hi Ada, 3 items (1.50)")
    _ = try client.translate(handle: tr, key: "missing.key", args: [])
    let diags = try client.takeMissingDiagnostics(tr)
    XCTAssertEqual(diags.count, 1)
    XCTAssertEqual(diags.first?.key, "missing.key")
}

final class I18nClientTests: XCTestCase {
    func testI18nClientOverLiveLibNvRuntimeAndRustModule() throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_I18N_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_i18n.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build i18n` to run live libnv_runtime I18nClient test")
        }

        guard let rtLib = dlopen(runtimePath, RTLD_NOW | RTLD_GLOBAL) else {
            XCTFail("dlopen(\(runtimePath)) failed")
            return
        }
        let mod = try I18nModule.load(path: modulePath)

        guard let getApiSym = dlsym(rtLib, "nv_runtime_get_interface") else {
            XCTFail("nv_runtime_get_interface missing")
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
            XCTFail("nv_runtime create failed")
            return
        }
        defer { api.pointee.destroy(runtimeHandle) }

        let router = NvRuntimeRouterTransport(api: api, handle: runtimeHandle)
        defer {
            router.shutdown()
            mod.unregister()
        }
        let client = I18nClient(transport: router)

        let info = try client.parseLocale("ar_EG")
        XCTAssertEqual(info.canonicalTag, "ar-EG")
        XCTAssertEqual(info.direction, .rtl)
        XCTAssertTrue(info.isRtl)
        XCTAssertEqual(try client.fallbackChain(tag: "zh-Hans-CN", defaultTag: "en"), ["zh-Hans-CN", "zh-Hans", "zh", "en"])
        XCTAssertEqual(try client.bestMatch(requested: "de-AT", available: ["en-US", "de-DE"]), "de-DE")
        XCTAssertTrue(try client.shouldMirrorIcon(direction: .rtl, policy: .directional))

        try runScopedTranslator(client)
        XCTAssertEqual(try client.liveTranslatorCount(), 0)

        let opts = NumberFormatOptions(style: .decimal, roundingMode: .halfAwayFromZero, minFractionDigits: 2, maxFractionDigits: 2, useGrouping: true)
        XCTAssertEqual(try client.formatNumber(locale: "en-US", value: 1234.5, opts: opts), "1,234.50")
        XCTAssertTrue(try client.formatCurrency(locale: "en-US", amount: 12.5, currency: "USD").contains("12.50"))
        XCTAssertFalse(try client.formatDate(locale: "en-US", date: CalendarDate(year: 2026, month: 3, day: 15), style: .short).isEmpty)
        XCTAssertTrue(try client.formatTime(locale: "de-DE", time: CalendarTime(hour: 14, minute: 30, second: 5), style: .short).contains("14:30"))
        XCTAssertTrue(try client.formatRelativeTime(locale: "en-US", value: -2, unit: .hour).contains("2"))
        XCTAssertEqual(try client.pluralCategoryInt(locale: "pl-PL", kind: .cardinal, value: 3), .few)
        XCTAssertEqual(try client.firstDayOfWeek("de-DE"), .monday)
        XCTAssertEqual(try client.localeMetadata("en-US").decimalSeparator, ".")
        XCTAssertTrue(try client.pseudoLocalize("Hello {name}").contains("{name}"))
        XCTAssertThrowsError(try client.parseLocale(""))
    }
}
