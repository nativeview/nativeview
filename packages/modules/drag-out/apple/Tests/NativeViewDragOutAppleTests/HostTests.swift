import CNvAbi
import Foundation
import NativeViewDragOutApple
import NativeViewHost
import XCTest

@MainActor
final class AppleDragOutHostTests: XCTestCase {
    func testCapabilitiesAndPreviewBuilders() throws {
        let host = AppleDragOutHost()
        let token = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        let caps = try host.capabilities(surface: token)
        XCTAssertTrue(caps.supportsDragOut)
        XCTAssertTrue(caps.supportsFiles)
        XCTAssertTrue(caps.supportsImages)
        XCTAssertTrue(caps.supportsCustomPreview)
        XCTAssertFalse(try host.cancelDrag(surface: token))

        let cancelled = expectation(description: "pre-cancelled startDrag settles")
        host.cancel(surface: token, requestId: 42)
        host.startDrag(surface: token, requestId: 42, request: DragOutRequest(items: [], allowedOperations: 1, originX: 0, originY: 0, preview: nil), completion: { result in
            if case .failure(let err) = result, err == .status(ModStatus.cancelled.rawValue) { cancelled.fulfill() }
        })
        wait(for: [cancelled], timeout: 1)

        #if os(macOS)
        let rgba = DragPreview(
            kind: .rgbaImage,
            label: nil,
            mimeType: nil,
            bytes: [UInt8](repeating: 200, count: 16),
            width: 2,
            height: 2,
            scaleFactor: 2.0,
            hotspotX: 1,
            hotspotY: 1,
            badgeCount: 0
        )
        let img = AppleDragOutHost.buildMacPreviewImage(preview: rgba, itemCount: 1)
        XCTAssertNotNil(img)
        XCTAssertEqual(img?.size.width, 1.0)
        XCTAssertEqual(img?.size.height, 1.0)

        let badge = DragPreview(
            kind: .labelBadge,
            label: "report.pdf",
            mimeType: nil,
            bytes: [],
            width: 0,
            height: 0,
            scaleFactor: 1.0,
            hotspotX: 8,
            hotspotY: 8,
            badgeCount: 3
        )
        let badgeImg = AppleDragOutHost.buildMacPreviewImage(preview: badge, itemCount: 3)
        XCTAssertNotNil(badgeImg)
        XCTAssertGreaterThan(badgeImg?.size.width ?? 0, 24)
        #endif
    }
}
