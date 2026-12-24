import CameraHybridAbi
import ClipboardHybridAbi
import CNvAbi
import Darwin
import FilesystemHybridAbi
import Foundation
import HapticsHybridAbi
import LinkingHybridAbi
import NativeViewCameraApple
import NativeViewClipboardApple
import NativeViewFilesystemApple
import NativeViewHapticsApple
import NativeViewHost
import NativeViewHostAbi
import NativeViewLinkingApple
import NativeViewNotificationsApple
import NativeViewSecureStoreApple
import NativeViewStandardSwift
import NativeViewWatchOS
import NativeViewSystemEnvApple
import NotificationsHybridAbi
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

private func locateStandardSwiftRuntimeDylib() -> String? {
    if let env = ProcessInfo.processInfo.environment["NV_RUNTIME_LIB"],
       !env.isEmpty,
       FileManager.default.fileExists(atPath: env)
    {
        return env
    }
    var dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    for _ in 0..<8 {
        for profile in ["debug", "release"] {
            let candidate = dir.appendingPathComponent("target/\(profile)/libnv_runtime.dylib").path
            if FileManager.default.fileExists(atPath: candidate) {
                return candidate
            }
        }
        dir.deleteLastPathComponent()
    }
    return nil
}

final class NvDirectOsModulesTests: XCTestCase {
    private let emptySurface = NvSurfaceToken(surface_id: 0, reload_gen: 0)

    override func setUpWithError() throws {
        try super.setUpWithError()
        if !AppleLinkingHost.isRuntimeBound, let path = locateStandardSwiftRuntimeDylib() {
            XCTAssertTrue(AppleLinkingHost.bindRuntime(libraryPath: path))
        }
    }

    func testAllSixAppleSwiftLeavesRealOsApis() throws {
        // 1. Clipboard (real isolated NSPasteboard on macOS, >20 KiB UTF-8 + async + cancel)
        let pbName = "io.github.nativeview.test.swift.\(getpid()).\(UUID().uuidString)"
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

        // Tombstone cancel path must suppress subsequent readTextAsync / writeTextAsync for that requestId.
        final class FlagBox: @unchecked Sendable { var called = false }
        let cancelFlag = FlagBox()
        clip.cancel(surface: emptySurface, requestId: 99)
        clip.readTextAsync(surface: emptySurface, requestId: 99) { _ in
            cancelFlag.called = true
        }
        XCTAssertFalse(cancelFlag.called, "cancelled clipboard readTextAsync must not fire completion")

        let writeAsyncDone = expectation(description: "clipboard writeTextAsync")
        final class WriteResultBox: @unchecked Sendable { var value: Result<Void, DirectError>? }
        let writeAsyncResult = WriteResultBox()
        clip.writeTextAsync(surface: emptySurface, requestId: 8, text: "swiftui-async-write") { res in
            writeAsyncResult.value = res
            writeAsyncDone.fulfill()
        }
        wait(for: [writeAsyncDone], timeout: 2.0)
        if case .success = writeAsyncResult.value {
            XCTAssertEqual(try clip.readText(surface: emptySurface), "swiftui-async-write")
        } else {
            XCTFail("Expected clipboard writeTextAsync success, got \(String(describing: writeAsyncResult.value))")
        }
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
        let service = "io.github.nativeview.test.swift.\(getpid()).\(UUID().uuidString)"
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

        // 4. Linking (real NSWorkspace URL resolution + validation + incoming URL queue)
        let linking = AppleLinkingHost()
        #if os(macOS)
        XCTAssertTrue(try linking.canOpenUrl(surface: emptySurface, url: "  https://example.com  "))
        XCTAssertFalse(try linking.canOpenUrl(surface: emptySurface, url: "nv-bogus-scheme-swift-999://x"))
        #endif
        XCTAssertThrowsError(try linking.canOpenUrl(surface: emptySurface, url: "not a valid url"))
        XCTAssertThrowsError(try linking.canOpenUrl(surface: emptySurface, url: "https:"))
        if AppleLinkingHost.isRuntimeBound {
            XCTAssertNil(try linking.takePendingUrl(surface: emptySurface))
            _ = linking.handleIncomingUrl("nv://swift/open?k=1")
            XCTAssertEqual(try linking.takePendingUrl(surface: emptySurface), "nv://swift/open?k=1")
            XCTAssertNil(try linking.takePendingUrl(surface: emptySurface))
        }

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

        // 7. Notifications (safe unbundled UNUserNotificationCenter guard)
        let notifications = AppleNotificationsHost()
        XCTAssertFalse(AppleNotificationsHost.isBundled)
        XCTAssertEqual(try notifications.checkPermission(surface: emptySurface), .notDetermined)
        XCTAssertTrue(try notifications.pollEvents(surface: emptySurface).isEmpty)
        XCTAssertThrowsError(try notifications.cancelAll(surface: emptySurface))
        let notifModules = NvDirectOsModules(applyMenuToNSApp: false)
        XCTAssertEqual(try notifModules.notifications.checkPermission(surface: emptySurface), .notDetermined)
        XCTAssertTrue(try notifModules.notifications.pollEvents(surface: emptySurface).isEmpty)
    }

    /// `NvDirectOsModules.handleIncomingUrl` (SwiftUI `.onOpenURL`) feeds the one Linking queue;
    /// queue semantics themselves are checked by the linking package's contract tests.
    func testOnOpenUrlForwardsIntoLinkingQueue() throws {
        try XCTSkipUnless(
            AppleLinkingHost.isRuntimeBound,
            "libnv_runtime.dylib not found; set NV_RUNTIME_LIB or run `cargo build -p nativeview-runtime-cdylib`"
        )
        let modules = NvDirectOsModules(applyMenuToNSApp: false)
        let surface = NvSurfaceToken(surface_id: 4, reload_gen: 0)
        XCTAssertEqual(modules.handleIncomingUrl(URL(string: "nv://swiftui/route?x=1")!, target: surface), 0)
        XCTAssertNil(try modules.linking.takePendingUrl(surface: NvSurfaceToken(surface_id: 5, reload_gen: 0)))
        XCTAssertEqual(try modules.linking.takePendingUrl(surface: surface), "nv://swiftui/route?x=1")
        XCTAssertNil(try modules.linking.takePendingUrl(surface: surface))
    }

    func testLiveRuntimeRegistrationAndCAbiRoundTrip() throws {
        guard let path = ProcessInfo.processInfo.environment["NV_RUNTIME_LIB"], !path.isEmpty else {
            throw XCTSkip("NV_RUNTIME_LIB unset: `cargo build -p nativeview-runtime-cdylib` and export it")
        }
        guard let lib = dlopen(path, RTLD_NOW | RTLD_LOCAL),
              let sym = dlsym(lib, "nv_runtime_get_interface")
        else {
            XCTFail("Failed to load NV_RUNTIME_LIB at \(path)")
            return
        }
        typealias GetIface = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?
        let api = try XCTUnwrap(unsafeBitCast(sym, to: GetIface.self)(NV_RUNTIME_ABI_VERSION))
        let wireRegSym = try XCTUnwrap(dlsym(lib, "nv_runtime_register_wire_bridge"))
        let wireRegFn = unsafeBitCast(wireRegSym, to: NvDirectRegisterWireBridgeFn.self)
        let session = try NvRuntimeSession(api: api, surfaceId: 77)

        let pbName = "io.github.nativeview.test.swift.live.\(getpid()).\(UUID().uuidString)"
        let modules = NvDirectOsModules(pasteboardName: pbName)
        XCTAssertEqual(modules.registerAll(on: session, wireRegisterFn: wireRegFn), ModStatus.ok.rawValue)

        // Resolve C ops directly back out of `libnv_runtime` v8 registry and invoke across C ABI!
        let rawClip = try XCTUnwrap(session.getHostOps(
            interfaceId: ClipboardDirectConstants.serviceId,
            schemaHash: ClipboardDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NvModClipboardHostOps>.stride
        ))
        let clipOps = rawClip.assumingMemoryBound(to: NvModClipboardHostOps.self).pointee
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

        // Verify Swift 6 generated `ClipboardHostRegistration.wireToDirect` round-trip (`nv pair` path).
        final class WireReplyBox: @unchecked Sendable {
            var status: Int32 = -999
            var bytes: [UInt8] = []
        }
        let wireTramp: NvAsyncBytesDone = { ctx, _, st, ptr, len in
            guard let ctx else { return }
            let box = Unmanaged<WireReplyBox>.fromOpaque(ctx).takeUnretainedValue()
            box.status = st
            box.bytes = (len > 0 && ptr != nil) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
        }
        let wireWriteBox = WireReplyBox()
        let wireProbe = Array("swift-wire-bridge-ok".utf8)
        let wireWriteRc = wireProbe.withUnsafeBufferPointer { buf in
            ClipboardHostRegistration.wireToDirect(
                rawClip, emptySurface, 1, ClipboardDirectConstants.methodWriteText,
                buf.baseAddress, buf.count, wireTramp, Unmanaged.passUnretained(wireWriteBox).toOpaque()
            )
        }
        XCTAssertEqual(wireWriteRc, ModStatus.ok.rawValue)
        XCTAssertEqual(wireWriteBox.status, ModStatus.ok.rawValue)

        let wireReadBox = WireReplyBox()
        let wireReadRc = ClipboardHostRegistration.wireToDirect(
            rawClip, emptySurface, 2, ClipboardDirectConstants.methodReadText,
            nil, 0, wireTramp, Unmanaged.passUnretained(wireReadBox).toOpaque()
        )
        XCTAssertEqual(wireReadRc, ModStatus.ok.rawValue)
        XCTAssertEqual(wireReadBox.status, ModStatus.ok.rawValue)
        XCTAssertEqual(wireReadBox.bytes.first, 1) // Option::Some framing byte
        XCTAssertEqual(String(decoding: wireReadBox.bytes.dropFirst(), as: UTF8.self), "swift-wire-bridge-ok")
        XCTAssertEqual(clipOps.clear(clipOps.host_ctx, emptySurface), ModStatus.ok.rawValue)

        // Verify all other 5 ops tables resolve from `libnv_runtime` v8.
        XCTAssertNotNil(session.getHostOps(
            interfaceId: FilesystemDirectConstants.serviceId,
            schemaHash: FilesystemDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NvModFilesystemHostOps>.stride
        ))
        XCTAssertNotNil(session.getHostOps(
            interfaceId: SecureStoreDirectConstants.serviceId,
            schemaHash: SecureStoreDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NvModSecureStoreHostOps>.stride
        ))
        XCTAssertNotNil(session.getHostOps(
            interfaceId: LinkingDirectConstants.serviceId,
            schemaHash: LinkingDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NvModLinkingHostOps>.stride
        ))
        XCTAssertNotNil(session.getHostOps(
            interfaceId: SystemEnvDirectConstants.serviceId,
            schemaHash: SystemEnvDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NvModSystemEnvHostOps>.stride
        ))
        XCTAssertNotNil(session.getHostOps(
            interfaceId: HapticsDirectConstants.serviceId,
            schemaHash: HapticsDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NvModHapticsHostOps>.stride
        ))
        let rawNotif = try XCTUnwrap(session.getHostOps(
            interfaceId: NotificationsDirectConstants.serviceId,
            schemaHash: NotificationsDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NvModNotificationsHostOps>.stride
        ))
        let notifOps = rawNotif.assumingMemoryBound(to: NvModNotificationsHostOps.self).pointee
        var notifPerm: UInt8 = 99
        XCTAssertEqual(notifOps.check_permission!(notifOps.host_ctx, emptySurface, &notifPerm), ModStatus.ok.rawValue)
        XCTAssertEqual(notifPerm, NotificationPermission.notDetermined.rawValue)
        XCTAssertEqual(notifOps.cancel_all!(notifOps.host_ctx, emptySurface), ModStatus.unsupported.rawValue)
        let rawCam = try XCTUnwrap(session.getHostOps(
            interfaceId: CameraDirectConstants.serviceId,
            schemaHash: CameraDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NvModCameraHostOps>.stride
        ))
        let camOps = rawCam.assumingMemoryBound(to: NvModCameraHostOps.self).pointee
        var camCaps = NvHybridCameraCapabilities()
        XCTAssertEqual(camOps.capabilities(camOps.host_ctx, emptySurface, &camCaps), ModStatus.ok.rawValue)
        XCTAssertEqual(camCaps.supports_photo, camCaps.has_camera)
        XCTAssertEqual(camCaps.supports_video_recording, camCaps.has_camera)
        XCTAssertEqual(camCaps.max_concurrent_sessions >= 1, camCaps.has_camera)

        // Emit retained theme & deep-link push events directly into `libnv_runtime` v8 DirectEventHub.
        XCTAssertTrue(AppleLinkingHost.isRuntimeBound)
        XCTAssertGreaterThanOrEqual(modules.notifyThemeChanged(), 0)
        XCTAssertGreaterThanOrEqual(modules.handleIncomingUrl(URL(string: "nv://swift-live/test")!), 0)
        XCTAssertEqual(try modules.linking.takePendingUrl(surface: emptySurface), "nv://swift-live/test")

        // Clean teardown unregisters every ops table from the runtime.
        modules.unregisterAll()
        XCTAssertNil(session.getHostOps(
            interfaceId: ClipboardDirectConstants.serviceId,
            schemaHash: ClipboardDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NvModClipboardHostOps>.stride
        ))
        XCTAssertNil(session.getHostOps(
            interfaceId: HapticsDirectConstants.serviceId,
            schemaHash: HapticsDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NvModHapticsHostOps>.stride
        ))
        XCTAssertNil(session.getHostOps(
            interfaceId: NotificationsDirectConstants.serviceId,
            schemaHash: NotificationsDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NvModNotificationsHostOps>.stride
        ))
        XCTAssertNil(session.getHostOps(
            interfaceId: CameraDirectConstants.serviceId,
            schemaHash: CameraDirectConstants.schemaHash,
            expectedSize: MemoryLayout<NvModCameraHostOps>.stride
        ))
    }
}
