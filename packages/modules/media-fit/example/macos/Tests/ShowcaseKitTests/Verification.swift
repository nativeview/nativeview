import AppKit
import NativeViewMediaFit
import ShowcaseKit
import SwiftUI
import XCTest

final class MediaFitShowcaseTests: XCTestCase {
    @MainActor
    func testAllFitModesScaledDimensionsAndSampling() throws {
        let model = ShowcaseModel()

        // Default Cover 640x360 into 340x192 minifies -> Auto resolves to Trilinear.
        let cover = model.report
        XCTAssertEqual(cover.decodedWidth, 640)
        XCTAssertEqual(cover.decodedHeight, 360)
        let coverRect = try XCTUnwrap(cover.placement)
        XCTAssertEqual(coverRect.dstW, 340, accuracy: 0.01)
        XCTAssertEqual(coverRect.dstH, 192, accuracy: 0.01)
        XCTAssertEqual(cover.sampling, .trilinear)

        // Small 96x96 under ScaleDown stays 96x96 centered inside 340x192 (exact 1:1 -> Nearest).
        model.source = .smallTile
        model.fit = .scaleDown
        let sd = model.report
        let sdRect = try XCTUnwrap(sd.placement)
        XCTAssertEqual(sdRect.dstW, 96, accuracy: 0.01)
        XCTAssertEqual(sdRect.dstH, 96, accuracy: 0.01)
        XCTAssertEqual(sdRect.dstX, (340 - 96) * 0.5, accuracy: 0.01)
        XCTAssertEqual(sd.sampling, .nearest)

        // Portrait 360x640 capped to maxEdge=256 -> 144x256, Cover into 340x192 magnifies.
        model.source = .portrait9x16
        model.maxEdge = 256
        model.fit = .cover
        model.sampling = .auto
        let magAuto = model.report
        XCTAssertEqual(magAuto.decodedWidth, 144)
        XCTAssertEqual(magAuto.decodedHeight, 256)
        XCTAssertFalse(magAuto.isMinifying)
        XCTAssertEqual(magAuto.sampling, .linear)

        model.sampling = .high
        XCTAssertEqual(model.report.sampling, .cubic)

        model.sampling = .nearest
        XCTAssertEqual(model.report.sampling, .nearest)

        // Unclipped dest rect matches Fill and Contain bounds.
        model.fit = .contain
        let containUnclipped = try XCTUnwrap(model.report.unclipped)
        XCTAssertEqual(containUnclipped.h, 192, accuracy: 0.01)
        XCTAssertEqual(containUnclipped.w, 108, accuracy: 0.01)
    }

    @MainActor
    func testLiveAppKitHostingViewRendersStage() {
        let model = ShowcaseModel()
        let host = NSHostingView(rootView: StageView(model: model))
        host.frame = NSRect(x: 0, y: 0, width: 780, height: 460)
        host.layoutSubtreeIfNeeded()
        XCTAssertGreaterThanOrEqual(host.fittingSize.width, 740)
        XCTAssertGreaterThanOrEqual(host.fittingSize.height, 420)
    }
}
