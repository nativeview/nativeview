import AppKit
import Foundation
import NativeViewAssetsAppleCore
import ShowcaseKit
import SwiftUI
import XCTest

final class AssetsShowcaseTests: XCTestCase {
    @MainActor
    func testAllPresetsAndStatusCodes() throws {
        let bridge = try BundleBridge()
        let model = ShowcaseModel(bridge: bridge)

        // Initial Ocean PNG loads and decodes to exact 96x64 image.
        XCTAssertTrue(model.outcome.isOk)
        XCTAssertEqual(model.outcome.statusRaw, NV_ASSET_OK.rawValue)
        XCTAssertNotNil(model.decodedImage)
        XCTAssertEqual(Int(model.decodedImage?.size.width ?? 0), 96)
        XCTAssertEqual(Int(model.decodedImage?.size.height ?? 0), 64)
        let oceanBytes = try XCTUnwrap(model.outcome.bytes)

        // Percent-encoded space loads distinct Amber Tile PNG.
        model.select(.amberTileEncoded)
        XCTAssertTrue(model.outcome.isOk)
        XCTAssertNotNil(model.decodedImage)
        XCTAssertEqual(Int(model.decodedImage?.size.width ?? 0), 96)
        XCTAssertNotEqual(model.outcome.bytes, oceanBytes)

        // Manifest JSON decodes UTF-8 payload.
        model.select(.manifestJson)
        XCTAssertTrue(model.outcome.isOk)
        XCTAssertNil(model.decodedImage)
        XCTAssertTrue(model.decodedText?.contains("nv-assets-macos-showcase") == true)

        // Path traversal rejected by C-ABI containment core.
        model.select(.traversalBlocked)
        XCTAssertEqual(model.outcome.statusRaw, NV_ASSET_PATH_TRAVERSAL.rawValue)
        XCTAssertNil(model.outcome.bytes)

        // Backslash rejected.
        model.select(.backslashBlocked)
        XCTAssertEqual(model.outcome.statusRaw, NV_ASSET_PATH_TRAVERSAL.rawValue)
        XCTAssertNil(model.outcome.bytes)

        // Non-asset scheme rejected.
        model.select(.httpSchemeRejected)
        XCTAssertEqual(model.outcome.statusRaw, NV_ASSET_NOT_HANDLED.rawValue)
        XCTAssertNil(model.outcome.bytes)

        // Oversized asset rejected with observed file size reported.
        model.select(.byteCapExceeded)
        XCTAssertEqual(model.outcome.statusRaw, NV_ASSET_TOO_LARGE.rawValue)
        XCTAssertEqual(model.outcome.observedSize, 4096)
        XCTAssertNil(model.outcome.bytes)
    }

    func testSymlinkEscapeOutsideRootIsBlocked() throws {
        let bridge = try BundleBridge()
        let outside = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv_assets_outside_\(UUID().uuidString).txt")
        try Data("secret".utf8).write(to: outside)
        defer { try? FileManager.default.removeItem(at: outside) }

        let link = bridge.rootURL.appendingPathComponent("escape.txt")
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: outside)

        let res = bridge.read(uri: "asset://escape.txt")
        XCTAssertEqual(res.statusRaw, NV_ASSET_PATH_TRAVERSAL.rawValue)
        XCTAssertNil(res.bytes)

        // Embedded NUL byte must reach C-ABI intact (not truncated by strlen) and be rejected.
        let nulRes = bridge.read(uri: "asset://ocean.png\u{0}ignored")
        XCTAssertEqual(nulRes.statusRaw, NV_ASSET_PATH_TRAVERSAL.rawValue)
        XCTAssertNil(nulRes.bytes)
    }

    @MainActor
    func testLiveAppKitHostingViewRendersStage() throws {
        let bridge = try BundleBridge()
        let model = ShowcaseModel(bridge: bridge)
        let host = NSHostingView(rootView: StageView(model: model))
        host.frame = NSRect(x: 0, y: 0, width: 800, height: 480)
        host.layoutSubtreeIfNeeded()
        XCTAssertGreaterThanOrEqual(host.fittingSize.width, 760)
        XCTAssertGreaterThanOrEqual(host.fittingSize.height, 420)
        XCTAssertNotNil(BundleBridge.defaultAppleRoot())
    }
}
