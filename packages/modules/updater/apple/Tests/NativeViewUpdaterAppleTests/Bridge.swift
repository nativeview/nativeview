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

    func testStoreURLFormatting() {
        XCTAssertEqual(
            AppleUpdaterHost.storeURL(appStoreId: "123456789", isIOS: true)?.absoluteString,
            "itms-apps://itunes.apple.com/app/id123456789"
        )
        XCTAssertEqual(
            AppleUpdaterHost.storeURL(appStoreId: "123456789", isIOS: false)?.absoluteString,
            "macappstore://itunes.apple.com/app/id123456789"
        )
        XCTAssertNil(AppleUpdaterHost.storeURL(appStoreId: "", isIOS: true))
    }
}
