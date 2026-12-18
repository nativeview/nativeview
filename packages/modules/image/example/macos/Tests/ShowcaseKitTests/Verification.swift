import CoreGraphics
import NativeViewHostAbi
import NativeViewImageApple
import NativeViewImageSwiftUI
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import XCTest
@testable import ShowcaseKit

private func diffPixels(_ a: CGImage, _ b: CGImage, file: StaticString = #filePath, line: UInt = #line) -> Int {
    guard a.width == b.width, a.height == b.height else {
        XCTFail("Image dimensions differ: \(a.width)x\(a.height) vs \(b.width)x\(b.height)", file: file, line: line)
        return Int.max
    }
    var diff = 0
    for y in 0..<a.height {
        for x in 0..<a.width {
            let pa = nvPixelAt(a, x: x, y: y)
            let pb = nvPixelAt(b, x: x, y: y)
            if abs(Int(pa.0) - Int(pb.0)) > 3 || abs(Int(pa.1) - Int(pb.1)) > 3 || abs(Int(pa.2) - Int(pb.2)) > 3 {
                diff += 1
            }
        }
    }
    return diff
}

@MainActor
final class ImageShowcaseMacTests: XCTestCase {
    func testPresetsFitsSamplingTintsRoundedClipAndDataUriCaching() throws {
        let cache = NvImageCache(maxEntries: 32, maxBytes: 16 * 1024 * 1024, observeSystemPressure: false)
        let bridge = try ImageShowcaseSceneBridge(
            initialConfig: ImageShowcaseConfig(),
            stageSize: CGSize(width: 180, height: 180),
            imageCache: cache
        )

        func render(_ config: ImageShowcaseConfig, size: CGSize = CGSize(width: 180, height: 180), useDataUri: Bool = false) throws -> CGImage {
            bridge.update(config: config, stageSize: size, useDataUri: useDataUri)
            return try XCTUnwrap(nvRenderScene(bridge.controller.store, width: size.width, height: size.height))
        }

        // 1. All 4 presets render pairwise-distinct images (and data URI decoding works).
        var presetImages: [CGImage] = []
        for preset in ImagePreset.allCases {
            let img = try render(ImageShowcaseConfig(preset: preset, fit: .contain))
            presetImages.append(img)
        }
        for i in 0..<presetImages.count {
            for j in (i + 1)..<presetImages.count {
                XCTAssertGreaterThan(diffPixels(presetImages[i], presetImages[j]), 64)
            }
        }
        let uriImg = try render(ImageShowcaseConfig(preset: .landscapeBands, fit: .contain), useDataUri: true)
        XCTAssertEqual(diffPixels(presetImages[0], uriImg), 0, "data:image/png;base64 URI must render identically to inline bytes")

        // 2. All 5 fits diverge cleanly: Cover vs Contain vs Fill vs None on 180x180, None vs ScaleDown on 48x48.
        let cover = try render(ImageShowcaseConfig(fit: .cover))
        let contain = try render(ImageShowcaseConfig(fit: .contain))
        let fill = try render(ImageShowcaseConfig(fit: .fill))
        let none_ = try render(ImageShowcaseConfig(fit: .none_))
        XCTAssertGreaterThan(diffPixels(cover, contain), 500)
        XCTAssertGreaterThan(diffPixels(contain, fill), 500)
        XCTAssertGreaterThan(diffPixels(cover, fill), 500)
        XCTAssertGreaterThan(diffPixels(contain, none_), 500)

        let cTop = nvPixelAt(contain, x: 90, y: 6)
        let vTop = nvPixelAt(cover, x: 90, y: 6)
        XCTAssertTrue(cTop.0 < 20 && cTop.1 < 26 && cTop.2 < 42, "Contain must leave dark backdrop letterbox")
        XCTAssertFalse(vTop.0 < 20 && vTop.1 < 26 && vTop.2 < 42, "Cover must fill top center")

        let cNone = try render(ImageShowcaseConfig(fit: .none_, stage: .compact), size: CGSize(width: 48, height: 48))
        let cScale = try render(ImageShowcaseConfig(fit: .scaleDown, stage: .compact), size: CGSize(width: 48, height: 48))
        XCTAssertGreaterThan(diffPixels(cNone, cScale), 128)

        // 3. PixelSprite Nearest vs Linear sampling diverge.
        let nearImg = try render(ImageShowcaseConfig(preset: .pixelSprite, fit: .fill, sampling: .nearest))
        let linImg = try render(ImageShowcaseConfig(preset: .pixelSprite, fit: .fill, sampling: .linear))
        XCTAssertGreaterThan(diffPixels(nearImg, linImg), 100)

        // 4. AlphaBadge preserves transparent corners while Cyan and Rose tint only the opaque center.
        let cyanImg = try render(ImageShowcaseConfig(preset: .alphaBadge, fit: .contain, tint: .cyan))
        let roseImg = try render(ImageShowcaseConfig(preset: .alphaBadge, fit: .contain, tint: .rose))
        XCTAssertGreaterThan(diffPixels(cyanImg, roseImg), 200)
        let cornerCyan = nvPixelAt(cyanImg, x: 4, y: 4)
        XCTAssertTrue(cornerCyan.0 < 20 && cornerCyan.1 < 26 && cornerCyan.2 < 42)
        let centerCyan = nvPixelAt(cyanImg, x: 90, y: 90)
        let centerRose = nvPixelAt(roseImg, x: 90, y: 90)
        XCTAssertGreaterThan(centerCyan.2, centerCyan.0)
        XCTAssertGreaterThan(centerRose.0, centerRose.2)

        // 5. Rounded 18px clip masks corner pixel (1,1) back to dark stage backdrop.
        let sharpImg = try render(ImageShowcaseConfig(fit: .fill, rounded: false))
        let roundImg = try render(ImageShowcaseConfig(fit: .fill, rounded: true))
        XCTAssertGreaterThan(diffPixels(sharpImg, roundImg), 40)
        let roundCorner = nvPixelAt(roundImg, x: 1, y: 1)
        XCTAssertTrue(roundCorner.0 < 20 && roundCorner.1 < 26 && roundCorner.2 < 42)

        // 6. Scene borrow accounting stays balanced at 0 after sync/render.
        XCTAssertEqual(bridge.state.activeBorrowCount, 0)
    }
}
