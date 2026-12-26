import CNvUpdaterPolicy
import Foundation
import XCTest
@testable import NativeViewUpdaterApple

private final class MockSparkleAdapter: NvSparkleAdapter, @unchecked Sendable {
    var checked = 0
    var presented = 0
    var updateAvailable = true

    func checkForUpdates() -> Bool {
        checked += 1
        return updateAvailable
    }

    func presentUpdateSheet() -> Bool {
        presented += 1
        return true
    }
}

final class UpdaterAppleBridgeTests: XCTestCase {
    func testMacOriginClassification() {
        XCTAssertEqual(
            AppleUpdaterHost.classifyOrigin(
                isIOS: false,
                bundlePath: "/private/var/folders/xx/AppTranslocation/ABC/App.app",
                receiptLastComponent: nil,
                hasMasReceipt: false,
                hasEmbeddedProvision: false
            ),
            .appTranslocation
        )
        XCTAssertEqual(
            AppleUpdaterHost.classifyOrigin(
                isIOS: false,
                bundlePath: "/Applications/App.app",
                receiptLastComponent: "receipt",
                hasMasReceipt: true,
                hasEmbeddedProvision: false
            ),
            .macAppStore
        )
        XCTAssertEqual(
            AppleUpdaterHost.classifyOrigin(
                isIOS: false,
                bundlePath: "/opt/homebrew/Caskroom/app/1.0/App.app",
                receiptLastComponent: nil,
                hasMasReceipt: false,
                hasEmbeddedProvision: false
            ),
            .homebrew
        )
        XCTAssertEqual(
            AppleUpdaterHost.classifyOrigin(
                isIOS: false,
                bundlePath: "/Applications/App.app",
                receiptLastComponent: nil,
                hasMasReceipt: false,
                hasEmbeddedProvision: false
            ),
            .standalone
        )
    }

    func testIOSOriginClassification() {
        XCTAssertEqual(
            AppleUpdaterHost.classifyOrigin(
                isIOS: true,
                bundlePath: "/var/containers/Bundle/App.app",
                receiptLastComponent: "sandboxReceipt",
                hasMasReceipt: false,
                hasEmbeddedProvision: false
            ),
            .testFlight
        )
        XCTAssertEqual(
            AppleUpdaterHost.classifyOrigin(
                isIOS: true,
                bundlePath: "/var/containers/Bundle/App.app",
                receiptLastComponent: "receipt",
                hasMasReceipt: false,
                hasEmbeddedProvision: true
            ),
            .enterprise
        )
        XCTAssertEqual(
            AppleUpdaterHost.classifyOrigin(
                isIOS: true,
                bundlePath: "/var/containers/Bundle/App.app",
                receiptLastComponent: "receipt",
                hasMasReceipt: false,
                hasEmbeddedProvision: false
            ),
            .iosAppStore
        )
    }

    func testSparkleSpiAdapterDelegation() {
        let host = AppleUpdaterHost()
        let sparkle = MockSparkleAdapter()
        XCTAssertFalse(host.checkStoreUpdate())
        host.registerSparkleBridge(sparkle)
        XCTAssertTrue(host.checkStoreUpdate())
        XCTAssertTrue(host.presentStoreSheet())
        XCTAssertEqual(sparkle.checked, 1)
        XCTAssertEqual(sparkle.presented, 1)
        host.registerSparkleBridge(nil)
        XCTAssertFalse(host.checkStoreUpdate())
    }

    func testStoreURLFormattingAndNumericAppStoreIdValidation() {
        XCTAssertEqual(
            AppleUpdaterHost.storeURL(appStoreId: "123456789", isIOS: true)?.absoluteString,
            "itms-apps://itunes.apple.com/app/id123456789"
        )
        XCTAssertEqual(
            AppleUpdaterHost.storeURL(appStoreId: "123456789", isIOS: false)?.absoluteString,
            "macappstore://itunes.apple.com/app/id123456789"
        )
        XCTAssertNil(AppleUpdaterHost.storeURL(appStoreId: "", isIOS: true))
        XCTAssertNil(AppleUpdaterHost.storeURL(appStoreId: "12345/evil?x=1", isIOS: true))
        XCTAssertNil(AppleUpdaterHost.storeURL(appStoreId: "abc", isIOS: false))
        XCTAssertNil(AppleUpdaterHost.storeURL(appStoreId: "123 456", isIOS: true))
    }

    func testLookupURLProperlyEncodesQueryCharacters() {
        let url = AppleUpdaterHost.lookupURL(bundleId: "com.acme.app&country=evil#frag")
        XCTAssertNotNil(url)
        XCTAssertEqual(url?.scheme, "https")
        XCTAssertEqual(url?.host, "itunes.apple.com")
        XCTAssertEqual(url?.path, "/lookup")
        let comps = URLComponents(url: url!, resolvingAgainstBaseURL: false)
        XCTAssertEqual(comps?.queryItems?.count, 1)
        XCTAssertEqual(comps?.queryItems?.first?.name, "bundleId")
        XCTAssertEqual(comps?.queryItems?.first?.value, "com.acme.app&country=evil#frag")
        XCTAssertNil(AppleUpdaterHost.lookupURL(bundleId: ""))
    }

    func testSemVerComparisonHandlesPrereleases() {
        XCTAssertTrue(AppleUpdaterHost.isNewerSemVer("1.0.0", than: "1.0.0-beta.1"))
        XCTAssertFalse(AppleUpdaterHost.isNewerSemVer("1.0.0-beta.1", than: "1.0.0"))
        XCTAssertTrue(AppleUpdaterHost.isNewerSemVer("1.0.0-beta.11", than: "1.0.0-beta.2"))
        XCTAssertTrue(AppleUpdaterHost.isNewerSemVer("1.0.0-rc.1", than: "1.0.0-beta.9"))
        XCTAssertFalse(AppleUpdaterHost.isNewerSemVer("1.2.3+build2", than: "1.2.3+build1"))
        XCTAssertTrue(AppleUpdaterHost.isNewerSemVer("2.0", than: "1.9.9"))
        XCTAssertFalse(AppleUpdaterHost.isNewerSemVer("1.0.0", than: "1.0.0"))
    }

    func testCPlatformBridgeImportedFromPolicyHeader() {
        let bridge = NvUpdatePlatformBridge(
            ctx: nil,
            check_store_update: nil,
            present_store_sheet: nil,
            verify_os_signature: nil
        )
        XCTAssertEqual(MemoryLayout<NvUpdatePlatformBridge>.size, MemoryLayout<UnsafeMutableRawPointer?>.size * 4)
        XCTAssertNil(bridge.ctx)
    }

    func testOutOfOrderBridgeRegistrationsUseGenerationHandlesAndDestroyCtxWithoutLeaks() {
        FakeRegistry.reset()
        weak var weakA: AppleUpdaterHost?
        weak var weakB: AppleUpdaterHost?

        do {
            let hostA = AppleUpdaterHost()
            let hostB = AppleUpdaterHost()
            weakA = hostA
            weakB = hostB
            hostA.registerBridgeOverride = fakeRegisterWithDestructor
            hostA.unregisterBridgeGenOverride = fakeUnregisterGen
            hostB.registerBridgeOverride = fakeRegisterWithDestructor
            hostB.unregisterBridgeGenOverride = fakeUnregisterGen

            XCTAssertTrue(hostA.registerPlatformBridge())
            XCTAssertEqual(FakeRegistry.activeGen, 1)
            XCTAssertEqual(FakeRegistry.destroyCount, 0)

            // Registering hostB replaces hostA and triggers hostA's destroy_ctx exactly once.
            XCTAssertTrue(hostB.registerPlatformBridge())
            XCTAssertEqual(FakeRegistry.activeGen, 2)
            XCTAssertEqual(FakeRegistry.destroyCount, 1)

            // Out-of-order unregister by older hostA MUST NOT clobber hostB or double-free!
            XCTAssertFalse(hostA.unregisterPlatformBridge())
            XCTAssertEqual(FakeRegistry.activeGen, 2)
            XCTAssertEqual(FakeRegistry.destroyCount, 1)

            // Unregistering hostB removes gen 2 and triggers hostB's destroy_ctx once.
            XCTAssertTrue(hostB.unregisterPlatformBridge())
            XCTAssertEqual(FakeRegistry.activeGen, 0)
            XCTAssertEqual(FakeRegistry.destroyCount, 2)

            // Second unregister on hostB is a safe no-op.
            XCTAssertFalse(hostB.unregisterPlatformBridge())
            XCTAssertEqual(FakeRegistry.destroyCount, 2)
        }

        XCTAssertNil(weakA, "hostA must not leak after destroy_ctx runs")
        XCTAssertNil(weakB, "hostB must not leak after destroy_ctx runs")
    }

    func testLookupAppStoreVersionAndSyncStoreCheckUseConfiguredSession() async throws {
        let cfg = URLSessionConfiguration.ephemeral
        cfg.protocolClasses = [MockLookupURLProtocol.self]
        let session = URLSession(configuration: cfg)

        MockLookupURLProtocol.payload = #"{"resultCount":1,"results":[{"version":"2.1.0"}]}"#.data(using: .utf8)!
        let host = AppleUpdaterHost()
        host.configure(appStoreId: "123456789", bundleId: "com.acme.app", currentVersion: "2.0.0", session: session)

        // Async discovery caches discovered version.
        let found = try await host.lookupAppStoreVersion(bundleId: "com.acme.app", currentVersion: "2.0.0", session: session)
        XCTAssertEqual(found, "2.1.0")
        XCTAssertEqual(host.latestStoreVersion, "2.1.0")
        XCTAssertTrue(host.checkStoreUpdate())

        // Background synchronous checkStoreUpdate performs live lookup when uncached.
        host.configure(appStoreId: "123456789", bundleId: "com.acme.app", currentVersion: "2.0.0", session: session)
        XCTAssertNil(host.latestStoreVersion)
        let bgAvailable = await Task.detached { host.checkStoreUpdate() }.value
        XCTAssertTrue(bgAvailable)
        XCTAssertEqual(host.latestStoreVersion, "2.1.0")

        // When store version is not newer, returns false.
        host.configure(appStoreId: "123456789", bundleId: "com.acme.app", currentVersion: "2.1.0", session: session)
        let upToDate = await Task.detached { host.checkStoreUpdate() }.value
        XCTAssertFalse(upToDate)
    }

    func testSyncStoreCheckTimeoutDoesNotRaceWithLateCompletion() async {
        let cfg = URLSessionConfiguration.ephemeral
        cfg.protocolClasses = [DelayedLookupURLProtocol.self]
        let session = URLSession(configuration: cfg)

        DelayedLookupURLProtocol.delaySeconds = 0.25
        DelayedLookupURLProtocol.payload = #"{"resultCount":1,"results":[{"version":"9.9.9"}]}"#.data(using: .utf8)!
        let host = AppleUpdaterHost()
        host.lookupTimeoutSeconds = 0.05
        host.configure(appStoreId: "123456789", bundleId: "com.acme.timeout", currentVersion: "1.0.0", session: session)

        let timedOutResult = await Task.detached { host.checkStoreUpdate() }.value
        XCTAssertFalse(timedOutResult)
        XCTAssertNil(host.latestStoreVersion)

        // Wait past the delayed completion so the late callback executes and verifies no race/mutation.
        try? await Task.sleep(nanoseconds: 350_000_000)
        XCTAssertNil(host.latestStoreVersion)
    }
}

private final class DelayedLookupURLProtocol: URLProtocol, @unchecked Sendable {
    nonisolated(unsafe) static var delaySeconds: TimeInterval = 0.2
    nonisolated(unsafe) static var payload = Data()
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        let reqUrl = request.url!
        let body = Self.payload
        DispatchQueue.global().asyncAfter(deadline: .now() + Self.delaySeconds) { [weak self] in
            guard let self else { return }
            let resp = HTTPURLResponse(url: reqUrl, statusCode: 200, httpVersion: nil, headerFields: nil)!
            self.client?.urlProtocol(self, didReceive: resp, cacheStoragePolicy: .notAllowed)
            self.client?.urlProtocol(self, didLoad: body)
            self.client?.urlProtocolDidFinishLoading(self)
        }
    }
    override func stopLoading() {}
}

private enum FakeRegistry {
    static let lock = NSLock()
    nonisolated(unsafe) static var nextGen: UInt64 = 1
    nonisolated(unsafe) static var activeGen: UInt64 = 0
    nonisolated(unsafe) static var activeCtx: UnsafeMutableRawPointer?
    nonisolated(unsafe) static var activeDestroy: NvUpdaterDestroyCtxFn?
    nonisolated(unsafe) static var destroyCount: Int = 0

    static func reset() {
        lock.withLock {
            if let d = activeDestroy, let c = activeCtx { d(c) }
            nextGen = 1
            activeGen = 0
            activeCtx = nil
            activeDestroy = nil
            destroyCount = 0
        }
    }
}

private func fakeRegisterWithDestructor(
    _ bridge: UnsafePointer<NvUpdatePlatformBridge>,
    _ destroy: NvUpdaterDestroyCtxFn?
) -> UInt64 {
    FakeRegistry.lock.withLock {
        if let oldDestroy = FakeRegistry.activeDestroy, let oldCtx = FakeRegistry.activeCtx {
            oldDestroy(oldCtx)
            FakeRegistry.destroyCount += 1
        }
        let gen = FakeRegistry.nextGen
        FakeRegistry.nextGen += 1
        FakeRegistry.activeGen = gen
        FakeRegistry.activeCtx = bridge.pointee.ctx
        FakeRegistry.activeDestroy = destroy
        return gen
    }
}

private func fakeUnregisterGen(_ gen: UInt64) -> Bool {
    FakeRegistry.lock.withLock {
        guard FakeRegistry.activeGen == gen else { return false }
        let oldDestroy = FakeRegistry.activeDestroy
        let oldCtx = FakeRegistry.activeCtx
        FakeRegistry.activeGen = 0
        FakeRegistry.activeCtx = nil
        FakeRegistry.activeDestroy = nil
        if let oldDestroy, let oldCtx {
            oldDestroy(oldCtx)
            FakeRegistry.destroyCount += 1
        }
        return true
    }
}

private final class MockLookupURLProtocol: URLProtocol, @unchecked Sendable {
    nonisolated(unsafe) static var payload = Data()
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        let resp = HTTPURLResponse(url: request.url!, statusCode: 200, httpVersion: nil, headerFields: nil)!
        client?.urlProtocol(self, didReceive: resp, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: Self.payload)
        client?.urlProtocolDidFinishLoading(self)
    }
    override func stopLoading() {}
}
