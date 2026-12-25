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
}
