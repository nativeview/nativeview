import CoreGraphics
import Foundation
import NativeViewHost
import SwiftUI
import XCTest
@testable import NativeViewSwiftUI

private func noApp(_ id: UInt32) -> UnsafeRawPointer? { nil }

/// `NvSceneRenderer` paints `Visual.filter` stage chains (`nv.res.filter_list`) as
/// `GraphicsContext` filters over the node and its subtree: a blur spills past the box and a
/// color matrix recolors it, rendered offscreen.
final class NvFilterPaintTests: XCTestCase {
    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    private func pixel(_ image: CGImage, _ x: Int, _ y: Int) -> (r: UInt8, g: UInt8, b: UInt8) {
        var px = [UInt8](repeating: 0, count: 4)
        let ctx = CGContext(data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                            space: CGColorSpaceCreateDeviceRGB(),
                            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue)!
        ctx.draw(image, in: CGRect(x: -CGFloat(x), y: -CGFloat(image.height - 1 - y), width: CGFloat(image.width), height: CGFloat(image.height)))
        return (px[0], px[1], px[2])
    }

    /// An `nv.res.filter_list` payload holding only lowered stages (no typed functions).
    private func stagesPayload(_ stages: [(kind: UInt32, f: [Float])]) -> [UInt8] {
        var words: [UInt32] = [0, UInt32(stages.count), nvFilterHeaderWords, 0]
        for s in stages {
            words.append(s.kind)
            for k in 0..<20 { words.append((k < s.f.count ? s.f[k] : 0).bitPattern) }
            words.append(0)
        }
        return words.flatMap { w in (0..<4).map { UInt8((w >> (8 * $0)) & 0xFF) } }
    }

    @MainActor
    func testBlurSpillsAndColorMatrixRecolors() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 240, height: 120))
        let blurred = s.node(parent: root, rect: CGRect(x: 40, y: 40, width: 40, height: 40))
        let inverted = s.node(parent: root, rect: CGRect(x: 160, y: 40, width: 40, height: 40))
        s.setChildren(root, [blurred, inverted])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        s.visual(blurred) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(220, 0, 0))
            SceneBuilder.put(&$0, NvTables.Visual.filter, UInt32(40))
        }
        s.visual(inverted) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(0, 200, 0))
            SceneBuilder.put(&$0, NvTables.Visual.filter, UInt32(41))
        }
        let mock = MockRuntime.shared
        mock.resources[40] = stagesPayload([(nvFilterStageBlur, [6])])
        mock.resourceKinds[40] = NvFilterStagesView.resourceKind.value
        let invert: [Float] = [-1, 0, 0, 0, 1, 0, -1, 0, 0, 1, 0, 0, -1, 0, 1, 0, 0, 0, 1, 0]
        mock.resources[41] = stagesPayload([(nvFilterStageMatrix, invert)])
        mock.resourceKinds[41] = NvFilterStagesView.resourceKind.value
        mock.scenesBySurface[71] = s
        let c = try NvSurfaceController(surfaceId: 71, getInterface: noApp, runtimeApi: MockRuntime.api)
        c.store.sync()
        let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: 240, height: 120)
        let r = ImageRenderer(content: v); r.scale = 1
        let img = try XCTUnwrap(r.cgImage)

        let outside = pixel(img, 34, 60), edge = pixel(img, 41, 60), center = pixel(img, 60, 60)
        XCTAssertTrue(outside.g < 250 && outside.r > outside.g, "blur spills 6 px past the box: \(outside)")
        XCTAssertTrue(edge.g > 40, "the box edge is soft, not solid red: \(edge)")
        XCTAssertTrue(center.r > 180 && center.g < 60, "the center stays red: \(center)")
        let inv = pixel(img, 180, 60)
        XCTAssertTrue(inv.r > 230 && inv.g < 80 && inv.b > 230, "invert turns green magenta: \(inv)")
        XCTAssertEqual(pixel(img, 150, 60).g, 255, "no spill around the matrix-only box")
    }
}
