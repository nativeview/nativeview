import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewShortcutsDirect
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

private func makeInput(
    key: String,
    code: String = "",
    ctrl: Bool = false,
    meta: Bool = false,
    shift: Bool = false,
    alt: Bool = false,
    inTextInput: Bool = false,
    inInteractiveControl: Bool = false
) -> ShortcutInput {
    ShortcutInput(
        key: key,
        code: code,
        ctrl: ctrl,
        meta: meta,
        shift: shift,
        alt: alt,
        repeat: false,
        inTextInput: inTextInput,
        inInteractiveControl: inInteractiveControl,
        isComposing: false,
        keyCode: 0
    )
}

final class ShortcutsClientTests: XCTestCase {
    func testShortcutsClientOverLiveLibNvRuntimeAndRustModule() throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_SHORTCUTS_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_shortcuts.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build shortcuts` to run live libnv_runtime ShortcutsClient test")
        }

        guard let rtLib = dlopen(runtimePath, RTLD_NOW | RTLD_GLOBAL) else {
            XCTFail("dlopen(\(runtimePath)) failed")
            return
        }
        guard let sym = dlsym(rtLib, "nv_runtime_get_interface") else {
            XCTFail("missing nv_runtime_get_interface")
            return
        }
        let getIface = unsafeBitCast(sym, to: NvRuntimeGetInterfaceFn.self)
        guard let api = getIface(NV_RUNTIME_ABI_VERSION) else {
            XCTFail("nv_runtime_get_interface returned nil")
            return
        }

        let mod = try ShortcutsModule.load(path: modulePath)
        try mod.reregister()
        defer { mod.unregister() }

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
        defer { router.shutdown() }
        let client = ShortcutsClient(transport: router)

        let globalScope = try client.pushScope(priority: 0, active: true, blocksLowerScopes: false)
        XCTAssertGreaterThan(globalScope, 0)

        let cmdK = ShortcutSpec(
            mods: 1,
            trigger: .physical(.keyK),
            inputPolicy: .allowInTextInput,
            controlPolicy: .blockOnInteractiveControl,
            preventDefault: true,
            allowRepeat: false
        )
        let cmdKId = try client.register(scopeId: globalScope, spec: cmdK)
        XCTAssertEqual(try client.formatHint(spec: cmdK, platform: .apple), "⌘K")
        XCTAssertEqual(try client.formatHint(spec: cmdK, platform: .standard), "Ctrl+K")

        let helpQ = ShortcutSpec(
            mods: 0,
            trigger: .logicalChar(UInt32(UnicodeScalar("?").value)),
            inputPolicy: .blockInTextInput,
            controlPolicy: .blockOnInteractiveControl,
            preventDefault: true,
            allowRepeat: false
        )
        let helpId = try client.register(scopeId: globalScope, spec: helpQ)

        // Physical match inside text input
        XCTAssertEqual(
            try client.resolve(input: makeInput(key: "л", code: "KeyK", meta: true, inTextInput: true), platform: .apple),
            cmdKId
        )
        // LogicalChar blocked inside text input, fires outside
        XCTAssertNil(
            try client.resolve(input: makeInput(key: "?", code: "Slash", inTextInput: true), platform: .standard)
        )
        XCTAssertEqual(
            try client.resolve(input: makeInput(key: "?", code: "Slash", inTextInput: false), platform: .standard),
            helpId
        )

        // Modal barrier + Named trigger
        let modalScope = try client.pushScope(priority: 10, active: true, blocksLowerScopes: true)
        let escSpec = ShortcutSpec(
            mods: 0,
            trigger: .named(.escape),
            inputPolicy: .allowInTextInput,
            controlPolicy: .blockOnInteractiveControl,
            preventDefault: true,
            allowRepeat: false
        )
        let escId = try client.register(scopeId: modalScope, spec: escSpec)
        XCTAssertNil(
            try client.resolve(input: makeInput(key: "k", code: "KeyK", meta: true), platform: .apple)
        )
        XCTAssertEqual(
            try client.resolve(input: makeInput(key: "Escape", code: "Escape"), platform: .apple),
            escId
        )
        XCTAssertTrue(try client.setScopeActive(scopeId: modalScope, active: false))
        XCTAssertEqual(
            try client.resolve(input: makeInput(key: "k", code: "KeyK", meta: true), platform: .apple),
            cmdKId
        )

        // Conflicts + validation + parsers
        let dupId = try client.register(scopeId: globalScope, spec: cmdK)
        let conflicts = try client.detectConflicts()
        XCTAssertEqual(conflicts.count, 1)
        XCTAssertEqual(conflicts[0].winnerBindingId, dupId)
        XCTAssertEqual(conflicts[0].shadowedBindingId, cmdKId)

        try client.validatePortable(cmdK)
        let badAlt = ShortcutSpec(
            mods: 16,
            trigger: .logicalChar(UInt32(UnicodeScalar("a").value)),
            inputPolicy: .blockInTextInput,
            controlPolicy: .blockOnInteractiveControl,
            preventDefault: true,
            allowRepeat: false
        )
        XCTAssertThrowsError(try client.validatePortable(badAlt))
        XCTAssertEqual(try client.parsePhysicalCode("KeyK"), PhysicalKeyCode.keyK)
        XCTAssertEqual(try client.parseNamedKey("Esc"), NamedShortcutKey.escape)
        XCTAssertEqual(try client.detectPlatformFromBrowser(platform: "MacIntel", userAgent: "Mozilla/5.0"), PlatformKeyStyle.apple)
        XCTAssertThrowsError(try client.register(scopeId: 99999, spec: cmdK))
        try client.clear()
    }
}
