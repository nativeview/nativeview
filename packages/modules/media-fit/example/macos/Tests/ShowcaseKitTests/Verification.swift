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

        // Unclipped dest rect matches Contain, Fill, and None across non-default containers.
        model.fit = .contain
        let containUnclipped = try XCTUnwrap(model.report.unclipped)
        XCTAssertEqual(containUnclipped.h, 192, accuracy: 0.01)
        XCTAssertEqual(containUnclipped.w, 108, accuracy: 0.01)

        model.container = .square
        model.fit = .fill
        let fillRect = try XCTUnwrap(model.report.placement)
        XCTAssertEqual(fillRect.dstW, 220, accuracy: 0.01)
        XCTAssertEqual(fillRect.dstH, 220, accuracy: 0.01)
        let fillUnclipped = try XCTUnwrap(model.report.unclipped)
        XCTAssertEqual(fillUnclipped.w, 220, accuracy: 0.01)
        XCTAssertEqual(fillUnclipped.h, 220, accuracy: 0.01)

        model.container = .tall
        model.source = .landscape16x9
        model.maxEdge = 0
        model.fit = .none_
        let noneRect = try XCTUnwrap(model.report.placement)
        XCTAssertEqual(noneRect.dstW, 180, accuracy: 0.01)
        XCTAssertEqual(noneRect.dstH, 260, accuracy: 0.01)
        XCTAssertEqual(noneRect.srcX, (640 - 180) * 0.5, accuracy: 0.01)
        XCTAssertEqual(noneRect.srcY, (360 - 260) * 0.5, accuracy: 0.01)
    }

    @MainActor
    func testLiveAppKitHostingViewRendersDistinctStates() throws {
        let model = ShowcaseModel()
        let host = NSHostingView(rootView: StageView(model: model))
        host.frame = NSRect(x: 0, y: 0, width: 780, height: 480)
        host.layoutSubtreeIfNeeded()
        XCTAssertGreaterThanOrEqual(host.fittingSize.width, 740)
        XCTAssertGreaterThanOrEqual(host.fittingSize.height, 420)

        let bytesA = try renderRgba(StageView(model: model))
        model.fit = .contain
        model.source = .portrait9x16
        model.container = .tall
        model.maxEdge = 128
        let bytesB = try renderRgba(StageView(model: model))

        XCTAssertTrue(hasNonUniformPixels(bytesA))
        XCTAssertTrue(hasNonUniformPixels(bytesB))
        XCTAssertNotEqual(bytesA, bytesB)
    }

    @MainActor
    private func renderRgba(_ view: StageView) throws -> [UInt8] {
        let renderer = ImageRenderer(content: view)
        renderer.scale = 1.0
        let cg = try XCTUnwrap(renderer.cgImage)
        let w = cg.width
        let h = cg.height
        var buf = [UInt8](repeating: 0, count: w * h * 4)
        let cs = CGColorSpaceCreateDeviceRGB()
        let ctx = try XCTUnwrap(
            CGContext(
                data: &buf,
                width: w,
                height: h,
                bitsPerComponent: 8,
                bytesPerRow: w * 4,
                space: cs,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            )
        )
        ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
        return buf
    }

    private func hasNonUniformPixels(_ rgba: [UInt8]) -> Bool {
        guard rgba.count >= 8 else { return false }
        let r0 = rgba[0], g0 = rgba[1], b0 = rgba[2], a0 = rgba[3]
        var i = 4
        while i + 3 < rgba.count {
            if rgba[i] != r0 || rgba[i + 1] != g0 || rgba[i + 2] != b0 || rgba[i + 3] != a0 {
                return true
            }
            i += 4
        }
        return false
    }
}
