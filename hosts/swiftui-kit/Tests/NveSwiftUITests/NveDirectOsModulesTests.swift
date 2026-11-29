import ClipboardHybridAbi
import CNveAbi
import Darwin
import FilesystemHybridAbi
import Foundation
import HapticsHybridAbi
import LinkingHybridAbi
import NveClipboardApple
import NveFilesystemApple
import NveHapticsApple
import NveHost
import NveLinkingApple
import NveSecureStoreApple
import NveSystemEnvApple
@testable import NveSwiftUI
import SecureStoreHybridAbi
import SystemEnvHybridAbi
import XCTest

private final class BytesCollector: @unchecked Sendable {
    var data = Data()
    var calls = 0
}

private func collectBytesCallback(
    ctx: UnsafeMutableRawPointer?,
    ptr: UnsafePointer<UInt8>?,
    len: Int
) {
    guard let ctx else { return }
    let box = Unmanaged<BytesCollector>.fromOpaque(ctx).takeUnretainedValue()
    box.calls += 1
    if let ptr, len > 0 {
        box.data.append(ptr, count: len)
    }
}

final class NveDirectOsModulesTests: XCTestCase {
    private let emptySurface = NveSurfaceToken(surface_id: 0, reload_gen: 0)

    func testAllSixAppleSwiftLeavesRealOsApis() throws {
        // 1. Clipboard (real isolated NSPasteboard on macOS, >20 KiB UTF-8 + async + cancel)
        let pbName = "dev.nve.test.swift.\(getpid()).\(UUID().uuidString)"
        let clip = AppleClipboardHost(pasteboardName: pbName)
        let largeText = String(repeating: "B", count: 20_480) + "-swift6-🚀"
        try clip.writeText(surface: emptySurface, text: largeText)
        XCTAssertTrue(try clip.hasText(surface: emptySurface))
        XCTAssertEqual(try clip.readText(surface: emptySurface), largeText)

        let asyncDone = expectation(description: "clipboard readTextAsync")
        final class ResultBox: @unchecked Sendable {
            var value: Result<String?, DirectError>?
        }
        let asyncResult = ResultBox()
        clip.readTextAsync(surface: emptySurface, requestId: 7) { result in
            asyncResult.value = result
            asyncDone.fulfill()
        }
        wait(for: [asyncDone], timeout: 2.0)
        if case .success(let got) = asyncResult.value {
            XCTAssertEqual(got, largeText)
        } else {
            XCTFail("Expected clipboard async success, got \(String(describing: asyncResult.value))")
        }

        // Tombstone cancel path must suppress subsequent readTextAsync for that requestId.
        final class FlagBox: @unchecked Sendable { var called = false }
        let cancelFlag = FlagBox()
        clip.cancel(surface: emptySurface, requestId: 99)
        clip.readTextAsync(surface: emptySurface, requestId: 99) { _ in
            cancelFlag.called = true
        }
        XCTAssertFalse(cancelFlag.called, "cancelled clipboard readTextAsync must not fire completion")
        try clip.clear(surface: emptySurface)
        XCTAssertFalse(try clip.hasText(surface: emptySurface))

        // 2. Filesystem (real FileManager standard paths)
        let fs = AppleFilesystemHost()
        for kind in [StandardPathKind.data, .cache, .config, .temp, .documents, .downloads] {
            #if os(macOS)
            let path = try fs.standardPath(surface: emptySurface, kind: kind)
            XCTAssertTrue(path.hasPrefix("/"), "Expected absolute path for \(kind), got \(path)")
            #else
            if kind == .downloads {
                XCTAssertThrowsError(try fs.standardPath(surface: emptySurface, kind: kind))
            } else {
                let path = try fs.standardPath(surface: emptySurface, kind: kind)
                XCTAssertTrue(path.hasPrefix("/"))
            }
            #endif
        }

        // Filesystem cancel must resolve pending callback with ModStatus.cancelled.
        final class FsCancelBox: @unchecked Sendable {
            var count = 0
            var status: Int32 = 0
        }
        let fsCancel = FsCancelBox()
        fs.pickFiles(
            surface: emptySurface,
            requestId: 505,
            opts: FilePickerOptions(filters: [FileFilter(name: "Images", extensions: ["*.png", ".jpg"])])
        ) { res in
            fsCancel.count += 1
            if case .failure(.status(let code)) = res { fsCancel.status = code }
        }
        fs.cancel(surface: emptySurface, requestId: 505)
        XCTAssertEqual(fsCancel.count, 1)
        XCTAssertEqual(fsCancel.status, ModStatus.cancelled.rawValue)

        // 3. SecureStore (real SecItem* Keychain with isolated test service + >18 KiB binary payload)
        let sec = AppleSecureStoreHost()
        let service = "dev.nve.test.swift.\(getpid()).\(UUID().uuidString)"
        let account = "session-key"
        XCTAssertThrowsError(try sec.set(surface: emptySurface, service: "", account: account, secret: [1]))
        XCTAssertThrowsError(try sec.set(surface: emptySurface, service: "svc\0bad", account: account, secret: [1]))
        let payload = (0 ..< 18_432).map { UInt8(($0 &* 29 &+ 13) & 0xFF) }
        defer { _ = try? sec.delete(surface: emptySurface, service: service, account: account) }

        try sec.set(surface: emptySurface, service: service, account: account, secret: payload)
        XCTAssertEqual(try sec.get(surface: emptySurface, service: service, account: account), payload)
        let updated: [UInt8] = [0xDE, 0xAD, 0xBE, 0xEF]
        try sec.set(surface: emptySurface, service: service, account: account, secret: updated)
        XCTAssertEqual(try sec.get(surface: emptySurface, service: service, account: account), updated)
        XCTAssertTrue(try sec.delete(surface: emptySurface, service: service, account: account))
        XCTAssertFalse(try sec.delete(surface: emptySurface, service: service, account: account))
        XCTAssertNil(try sec.get(surface: emptySurface, service: service, account: account))

        // 4. Linking (real NSWorkspace URL resolution + validation + incoming URL storage)
        let linking = AppleLinkingHost()
        #if os(macOS)
        XCTAssertTrue(try linking.canOpenUrl(surface: emptySurface, url: "  https://example.com  "))
        XCTAssertFalse(try linking.canOpenUrl(surface: emptySurface, url: "nve-bogus-scheme-swift-999://x"))
        #endif
        XCTAssertThrowsError(try linking.canOpenUrl(surface: emptySurface, url: "not a valid url"))
        XCTAssertThrowsError(try linking.canOpenUrl(surface: emptySurface, url: "https:"))
        XCTAssertNil(try linking.initialUrl(surface: emptySurface))
        _ = linking.handleIncomingUrl("nve://swift/open?k=1")
        XCTAssertEqual(try linking.initialUrl(surface: emptySurface), "nve://swift/open?k=1")

        // 5. SystemEnv (real NSAppearance/Locale snapshot)
        let sysEnv = AppleSystemEnvHost()
        let theme = try sysEnv.getTheme(surface: emptySurface)
        XCTAssertGreaterThan(theme.fontScaleX1000, 0)
        XCTAssertGreaterThan(theme.scaleFactorX100, 0)
        let locale = try sysEnv.getLocale(surface: emptySurface)
        XCTAssertFalse(locale.language.isEmpty)
        XCTAssertFalse(locale.timezone.isEmpty)
        XCTAssertFalse(locale.tag.contains("@"), "locale.tag must strip ICU @keywords: \(locale.tag)")

        // 6. Haptics (real NSHapticFeedbackManager on macOS)
        let haptics = AppleHapticsHost()
        #if os(macOS) || os(iOS) || os(watchOS)
        try haptics.impact(surface: emptySurface, style: .light)
        try haptics.notification(surface: emptySurface, kind: .success)
        try haptics.selection(surface: emptySurface)
        #endif
    }

    func testLinkingPendingUrlQueueIsLossFreeBoundedAndSurfaceScoped() throws {
        let any = NveSurfaceToken(surface_id: 0, reload_gen: 0)
        let s1 = NveSurfaceToken(surface_id: 1, reload_gen: 0)
        let s2 = NveSurfaceToken(surface_id: 2, reload_gen: 3)

        // Cold start: the launch URL is queued before any surface exists and delivered exactly once.
        let linking = AppleLinkingHost(initialUrl: "  nve://launch/1 ")
        XCTAssertEqual(try linking.takePendingUrl(surface: s1), "nve://launch/1")
        XCTAssertNil(try linking.takePendingUrl(surface: s1))
        XCTAssertEqual(try linking.initialUrl(surface: s1), "nve://launch/1")

        // URLs received while unbound (no sink) are kept in FIFO order; targeted entries only
        // reach their surface, broadcast (surface 0) entries reach any surface.
        XCTAssertEqual(linking.handleIncomingUrl("nve://a", target: s2), ModStatus.ok.rawValue)
        XCTAssertEqual(linking.handleIncomingUrl("nve://b"), ModStatus.ok.rawValue)
        XCTAssertEqual(linking.handleIncomingUrl("nve://c", target: s1), ModStatus.ok.rawValue)
        XCTAssertEqual(try linking.takePendingUrl(surface: s1), "nve://b")
        XCTAssertEqual(try linking.takePendingUrl(surface: s1), "nve://c")
        XCTAssertNil(try linking.takePendingUrl(surface: s1))
        XCTAssertEqual(try linking.takePendingUrl(surface: s2), "nve://a")
        XCTAssertNil(try linking.takePendingUrl(surface: any))

        // Invalid URLs are rejected and never queued.
        XCTAssertEqual(linking.handleIncomingUrl("not a url"), ModStatus.invalidArg.rawValue)
        XCTAssertEqual(linking.handleIncomingUrl(""), ModStatus.invalidArg.rawValue)
        linking.setInitialUrl("bad\nurl")
        XCTAssertNil(try linking.takePendingUrl(surface: s1))

        // Overflow evicts the oldest; a bounded drain returns exactly the newest `maxPendingUrls`.
        let total = AppleLinkingHost.maxPendingUrls + 4
        for i in 0 ..< total {
            _ = linking.handleIncomingUrl("nve://burst/\(i)")
        }
        var drained: [String] = []
        for _ in 0 ... AppleLinkingHost.maxPendingUrls {
            guard let url = try linking.takePendingUrl(surface: s1) else { break }
            drained.append(url)
        }
        XCTAssertEqual(drained, (total - AppleLinkingHost.maxPendingUrls ..< total).map { "nve://burst/\($0)" })
    }

    func testLiveRuntimeRegistrationAndCAbiRoundTrip() throws {
        guard let path = ProcessInfo.processInfo.environment["NVE_RUNTIME_LIB"], !path.isEmpty else {
            throw XCTSkip("NVE_RUNTIME_LIB unset: `cargo build -p nve-runtime` and export it")
        }
        guard let lib = dlopen(path, RTLD_NOW | RTLD_LOCAL),
              let sym = dlsym(lib, "nve_runtime_get_interface")
        else {
            XCTFail("Failed to load NVE_RUNTIME_LIB at \(path)")
            return
        }
        typealias GetIface = @convention(c) (UInt32) -> UnsafePointer<NveRuntimeApi>?
        let api = try XCTUnwrap(unsafeBitCast(sym, to: GetIface.self)(NVE_RUNTIME_ABI_VERSION))
        let wireRegSym = try XCTUnwrap(dlsym(lib, "nve_runtime_register_wire_bridge"))
        let wireRegFn = unsafeBitCast(wireRegSym, to: NveDirectRegisterWireBridgeFn.self)
        let session = try NveRuntimeSession(api: api, surfaceId: 77)

        let pbName = "dev.nve.test.swift.live.\(getpid()).\(UUID().uuidString)"
        let modules = NveDirectOsModules(pasteboardName: pbName)
        XCTAssertEqual(modules.registerAll(on: session, wireRegisterFn: wireRegFn), ModStatus.ok.rawValue)

        // Resolve C ops directly back out of `libnve_runtime` v8 registry and invoke across C ABI!
        let rawClip = try XCTUnwrap(session.getHostOps(
            interfaceId: ClipboardDirectConstants.serviceId,
            schemaHash: ClipboardDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NveModClipboardHostOps>.stride
        ))
        let clipOps = rawClip.assumingMemoryBound(to: NveModClipboardHostOps.self).pointee
        let probe = "swift6-c-abi-roundtrip-🎉"
        let writeRc = probe.utf8CString.withUnsafeBytes { raw -> Int32 in
            let len = probe.utf8.count
            return clipOps.write_text(
                clipOps.host_ctx,
                emptySurface,
                raw.baseAddress?.assumingMemoryBound(to: UInt8.self),
                len
            )
        }
        XCTAssertEqual(writeRc, ModStatus.ok.rawValue)

        let collector = BytesCollector()
        let collectorPtr = Unmanaged.passUnretained(collector).toOpaque()
        let readRc = clipOps.read_text(clipOps.host_ctx, emptySurface, collectBytesCallback, collectorPtr)
        XCTAssertEqual(readRc, ModStatus.ok.rawValue)
        XCTAssertEqual(String(decoding: collector.data, as: UTF8.self), probe)
        XCTAssertEqual(clipOps.clear(clipOps.host_ctx, emptySurface), ModStatus.ok.rawValue)

        // Verify Swift 6 generated `ClipboardHostRegistration.wireToDirect` round-trip (`nve pair` path).
        final class WireReplyBox: @unchecked Sendable {
            var status: Int32 = -999
            var bytes: [UInt8] = []
        }
        let wireTramp: NveAsyncBytesDone = { ctx, _, st, ptr, len in
            guard let ctx else { return }
            let box = Unmanaged<WireReplyBox>.fromOpaque(ctx).takeUnretainedValue()
            box.status = st
            box.bytes = (len > 0 && ptr != nil) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
        }
        let wireWriteBox = WireReplyBox()
        let wireProbe = Array("swift-wire-bridge-ok".utf8)
        let wireWriteRc = wireProbe.withUnsafeBufferPointer { buf in
            ClipboardHostRegistration.wireToDirect(
                rawClip, emptySurface, 1, ClipboardDirectConstants.method_writeText,
                buf.baseAddress, buf.count, wireTramp, Unmanaged.passUnretained(wireWriteBox).toOpaque()
            )
        }
        XCTAssertEqual(wireWriteRc, ModStatus.ok.rawValue)
        XCTAssertEqual(wireWriteBox.status, ModStatus.ok.rawValue)

        let wireReadBox = WireReplyBox()
        let wireReadRc = ClipboardHostRegistration.wireToDirect(
            rawClip, emptySurface, 2, ClipboardDirectConstants.method_readText,
            nil, 0, wireTramp, Unmanaged.passUnretained(wireReadBox).toOpaque()
        )
        XCTAssertEqual(wireReadRc, ModStatus.ok.rawValue)
        XCTAssertEqual(wireReadBox.status, ModStatus.ok.rawValue)
        XCTAssertEqual(wireReadBox.bytes.first, 1) // Option::Some framing byte
        XCTAssertEqual(String(decoding: wireReadBox.bytes.dropFirst(), as: UTF8.self), "swift-wire-bridge-ok")
        XCTAssertEqual(clipOps.clear(clipOps.host_ctx, emptySurface), ModStatus.ok.rawValue)

        // Verify all other 5 ops tables resolve from `libnve_runtime` v8.
        XCTAssertNotNil(session.getHostOps(
            interfaceId: FilesystemDirectConstants.serviceId,
            schemaHash: FilesystemDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NveModFilesystemHostOps>.stride
        ))
        XCTAssertNotNil(session.getHostOps(
            interfaceId: SecureStoreDirectConstants.serviceId,
            schemaHash: SecureStoreDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NveModSecureStoreHostOps>.stride
        ))
        XCTAssertNotNil(session.getHostOps(
            interfaceId: LinkingDirectConstants.serviceId,
            schemaHash: LinkingDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NveModLinkingHostOps>.stride
        ))
        XCTAssertNotNil(session.getHostOps(
            interfaceId: SystemEnvDirectConstants.serviceId,
            schemaHash: SystemEnvDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NveModSystemEnvHostOps>.stride
        ))
        XCTAssertNotNil(session.getHostOps(
            interfaceId: HapticsDirectConstants.serviceId,
            schemaHash: HapticsDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NveModHapticsHostOps>.stride
        ))

        // Emit retained theme & deep-link push events directly into `libnve_runtime` v8 DirectEventHub.
        XCTAssertGreaterThanOrEqual(modules.notifyThemeChanged(), 0)
        XCTAssertGreaterThanOrEqual(modules.handleIncomingUrl(URL(string: "nve://swift-live/test")!), 0)

        // Clean teardown unregisters every ops table from the runtime.
        modules.unregisterAll()
        XCTAssertNil(session.getHostOps(
            interfaceId: ClipboardDirectConstants.serviceId,
            schemaHash: ClipboardDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NveModClipboardHostOps>.stride
        ))
        XCTAssertNil(session.getHostOps(
            interfaceId: HapticsDirectConstants.serviceId,
            schemaHash: HapticsDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NveModHapticsHostOps>.stride
        ))
    }
}
