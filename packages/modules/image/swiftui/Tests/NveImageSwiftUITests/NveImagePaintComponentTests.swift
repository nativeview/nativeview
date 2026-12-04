import CNveAbi
import CoreGraphics
import Foundation
import ImageIO
import NveHost
import NveImageApple
import NveImageSwiftUI
import NveMediaFit
import NveSwiftUI
import NveSwiftUITestSupport
import SwiftUI
import UniformTypeIdentifiers
import XCTest

private func encodeRgbaPng(width: Int, height: Int, pixels: [UInt8]) -> Data {
    let provider = CGDataProvider(data: Data(pixels) as CFData)!
    let bitmapInfo = CGBitmapInfo(
        rawValue: CGBitmapInfo.byteOrder32Big.rawValue | CGImageAlphaInfo.last.rawValue
    )
    let cg = CGImage(
        width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32,
        bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: bitmapInfo,
        provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent
    )!
    let out = NSMutableData()
    let dest = CGImageDestinationCreateWithData(out, UTType.png.identifier as CFString, 1, nil)!
    CGImageDestinationAddImage(dest, cg, nil)
    CGImageDestinationFinalize(dest)
    return out as Data
}

private func makeSolidPngData(r: UInt8, g: UInt8, b: UInt8, width: Int, height: Int) -> Data {
    var pixels = [UInt8](repeating: 0, count: width * height * 4)
    for i in 0 ..< (width * height) {
        pixels[i * 4] = r
        pixels[i * 4 + 1] = g
        pixels[i * 4 + 2] = b
        pixels[i * 4 + 3] = 255
    }
    return encodeRgbaPng(width: width, height: height, pixels: pixels)
}

/// 80x40 pattern: outer 20px bands RED, center 40px GREEN (separates Cover vs Contain vs Fill).
private func makeBandPngData(width: Int = 80, height: Int = 40) -> Data {
    var pixels = [UInt8](repeating: 0, count: width * height * 4)
    for y in 0..<height {
        for x in 0..<width {
            let center = x >= width / 4 && x < (width * 3) / 4
            let i = (y * width + x) * 4
            pixels[i] = center ? 20 : 235
            pixels[i + 1] = center ? 220 : 25
            pixels[i + 2] = 20
            pixels[i + 3] = 255
        }
    }
    return encodeRgbaPng(width: width, height: height, pixels: pixels)
}

final class NveImagePaintComponentTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NveSwiftUISceneDouble.shared.reset()
    }

    func testImageCacheDecodesPngRgbaFileUrisEnforcesLruAndComputesAll4ResizeModes() throws {
        let cache = NveImageCache(maxEntries: 2, maxBytes: 1024 * 1024)

        let redPng = makeSolidPngData(r: 255, g: 0, b: 0, width: 6, height: 4)
        let redUri = "data:image/png;base64,\(redPng.base64EncodedString())"
        let img1 = try XCTUnwrap(cache.image(for: redUri))
        XCTAssertEqual(img1.width, 6)
        XCTAssertEqual(img1.height, 4)
        XCTAssertEqual(cache.count, 1)

        let rawPixels = Data([
            0, 255, 0, 255, 0, 255, 0, 255,
            0, 255, 0, 255, 0, 255, 0, 255,
        ])
        let rgbaUri = "data:image/rgba;width=2;height=2;base64,\(rawPixels.base64EncodedString())"
        let img2 = try XCTUnwrap(cache.image(for: rgbaUri))
        XCTAssertEqual(img2.width, 2)
        XCTAssertEqual(img2.height, 2)
        XCTAssertEqual(cache.count, 2)

        // Touch redUri so rgbaUri becomes LRU.
        XCTAssertNotNil(cache.image(for: redUri))

        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nve_swift_img_test_\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }
        let fileUrl = tmpDir.appendingPathComponent("blue.png")
        try makeSolidPngData(r: 0, g: 0, b: 255, width: 5, height: 5).write(to: fileUrl)

        let img3 = try XCTUnwrap(cache.image(for: fileUrl.absoluteString))
        XCTAssertEqual(img3.width, 5)
        XCTAssertEqual(img3.height, 5)
        XCTAssertEqual(cache.count, 2)
        XCTAssertTrue(cache.contains(key: redUri))
        XCTAssertTrue(cache.contains(key: fileUrl.absoluteString))
        XCTAssertFalse(cache.contains(key: rgbaUri))

        XCTAssertNil(cache.image(for: "data:image/rgba;width=4;height=4;base64,AAAA"))
        XCTAssertNil(cache.image(for: "file:///nonexistent/nve_missing_image.png"))
        XCTAssertNil(NveImageCache().image(encoded: [0x89, 0x50, 0x4E, 0x47], key: "png-header-only"))

        let dst = CGRect(x: 10, y: 20, width: 100, height: 50)
        let stretch = try XCTUnwrap(
            NveImageDrawRect.compute(destination: dst, imageSize: CGSize(width: 200, height: 200), fit: .fill)
        )
        XCTAssertEqual(stretch.destRect, dst)
        XCTAssertEqual(stretch.drawRect, dst)

        let contain = try XCTUnwrap(
            NveImageDrawRect.compute(destination: dst, imageSize: CGSize(width: 200, height: 200), fit: .contain)
        )
        XCTAssertEqual(contain.destRect.minX, 35, accuracy: 0.01)
        XCTAssertEqual(contain.destRect.width, 50, accuracy: 0.01)
        XCTAssertEqual(contain.destRect.height, 50, accuracy: 0.01)

        let cover = try XCTUnwrap(
            NveImageDrawRect.compute(destination: dst, imageSize: CGSize(width: 200, height: 200), fit: .cover)
        )
        XCTAssertEqual(cover.destRect, dst)
        XCTAssertEqual(cover.sourceRect.minY, 50, accuracy: 0.01)
        XCTAssertEqual(cover.sourceRect.height, 100, accuracy: 0.01)
        XCTAssertEqual(cover.drawRect.width, 100, accuracy: 0.01)
        XCTAssertEqual(cover.drawRect.height, 100, accuracy: 0.01)

        let center = try XCTUnwrap(
            NveImageDrawRect.compute(destination: dst, imageSize: CGSize(width: 40, height: 20), fit: .none_)
        )
        XCTAssertEqual(center.destRect, CGRect(x: 40, y: 35, width: 40, height: 20))
    }

    @MainActor
    func testImagePaintComponentAllFitModesRoundedClipSamplingAndCacheHitZeroRehash() throws {
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 360, height: 40))
        var nodes: [NodeId] = []
        for i in 0..<9 {
            nodes.append(d.addNode(parent: root, rect: CGRect(x: CGFloat(i * 40), y: 0, width: 40, height: 40)))
        }
        d.setChildren(root, nodes)
        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, root) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(20, 40, 230))
        }
        // Node 6 has rounded clip radius 16.
        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, nodes[6]) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Visual.borderRadius, Float(16).bitPattern)
        }

        let bandBytes = [UInt8](makeBandPngData())
        let smallBytes = [UInt8](makeSolidPngData(r: 240, g: 230, b: 20, width: 16, height: 16))
        let redBytes = [UInt8](makeSolidPngData(r: 235, g: 20, b: 20, width: 40, height: 40))
        let bwBytes = [UInt8](encodeRgbaPng(width: 2, height: 1, pixels: [0, 0, 0, 255, 255, 255, 255, 255]))

        d.resources[1] = (NveImageSource.kind.value, NveImageSource.encoded(bandBytes).encode())
        d.resources[2] = (NveImageSource.kind.value, NveImageSource.encoded(smallBytes).encode())
        d.resources[3] = (NveImageSource.kind.value, NveImageSource.encoded(redBytes).encode())
        d.resources[4] = (NveImageSource.kind.value, NveImageSource.encoded(bwBytes).encode())

        let specs: [(src: UInt32, fit: NveMediaFit.NveImageFit, sampling: NveMediaFit.NveImageSampling)] = [
            (1, .cover, .auto),
            (1, .contain, .auto),
            (1, .fill, .auto),
            (2, .none_, .auto),
            (2, .scaleDown, .auto),
            (1, .scaleDown, .auto),
            (3, .fill, .auto),
            (4, .fill, .nearest),
            (4, .fill, .linear),
        ]
        for (idx, spec) in specs.enumerated() {
            d.edit(NveImageTables.Image.key, words: NveImageTables.Image.words, sparse: true, defaults: NveImageTables.Image.defaults, nodes[idx], primary: true) {
                NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.src, spec.src)
                NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.fit, spec.fit.rawValue)
                NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.sampling, spec.sampling.rawValue)
            }
        }

        let cache = NveImageCache(maxEntries: 16, maxBytes: 16 * 1024 * 1024, observeSystemPressure: false)
        let component = NveImagePaintComponent(imageCache: cache)
        let controller = try d.makeController(surfaceId: 70, components: NveSwiftUIComponentRegistry([component]))
        controller.store.sync()

        let cg = try XCTUnwrap(nveRenderScene(controller.store, width: 360, height: 40))
        // 0: Cover crops red sides, leaving green across [0..40).
        XCTAssertGreaterThan(nvePixelAt(cg, x: 4, y: 20).1, 180)
        XCTAssertLessThan(nvePixelAt(cg, x: 4, y: 20).0, 60)
        // 1: Contain letterboxes 40x20: top blue, side red, center green.
        XCTAssertGreaterThan(nvePixelAt(cg, x: 60, y: 4).2, 180)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 44, y: 20).0, 180)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 60, y: 20).1, 180)
        // 2: Fill stretches full height: top-left red, top-center green.
        XCTAssertGreaterThan(nvePixelAt(cg, x: 84, y: 4).0, 180)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 100, y: 4).1, 180)
        // 3: None (16x16 yellow centered in 40x40).
        XCTAssertGreaterThan(nvePixelAt(cg, x: 124, y: 4).2, 180)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 140, y: 20).0, 180)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 140, y: 20).1, 180)
        // 4: ScaleDown (small 16x16 stays centered unscaled).
        XCTAssertGreaterThan(nvePixelAt(cg, x: 164, y: 4).2, 180)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 180, y: 20).1, 180)
        // 5: ScaleDown (large 80x40 shrinks like Contain).
        XCTAssertGreaterThan(nvePixelAt(cg, x: 220, y: 4).2, 180)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 204, y: 20).0, 180)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 220, y: 20).1, 180)
        // 6: Rounded clip clips corner (241, 1) to blue while center (260, 20) is red.
        XCTAssertGreaterThan(nvePixelAt(cg, x: 241, y: 1).2, 180)
        XCTAssertGreaterThan(nvePixelAt(cg, x: 260, y: 20).0, 180)
        // 7 vs 8: Nearest vs Linear sampling on 2x1 black|white stretched to 40x40.
        var nearestGray = 0, linearGray = 0
        for x in 0..<40 {
            let np = nvePixelAt(cg, x: 280 + x, y: 20)
            if np.0 > 30 && np.0 < 225 { nearestGray += 1 }
            let lp = nvePixelAt(cg, x: 320 + x, y: 20)
            if lp.0 > 30 && lp.0 < 225 { linearGray += 1 }
        }
        XCTAssertEqual(nearestGray, 0, "Nearest sampling must produce zero blended mid-gray pixels")
        XCTAssertGreaterThan(linearGray, 4, "Linear sampling must produce interpolated seam pixels")

        // Cache-hit zero-rehash across repeated renders & clean frame advances.
        let missesAfterFirst = component.sourceDecodeCount
        XCTAssertEqual(missesAfterFirst, 4, "4 unique resources decoded once each")
        _ = nveRenderScene(controller.store, width: 360, height: 40)
        d.dirtyResources = []
        d.frameId += 1
        controller.store.sync()
        _ = nveRenderScene(controller.store, width: 360, height: 40)
        XCTAssertEqual(component.sourceDecodeCount, missesAfterFirst, "cache hits must not re-decode or re-hash")

        // Dirtying resource 3 invalidates only resource 3.
        d.dirtyResources = [3]
        d.frameId += 1
        controller.store.sync()
        _ = nveRenderScene(controller.store, width: 360, height: 40)
        XCTAssertEqual(component.sourceDecodeCount, missesAfterFirst + 1)
    }

    @MainActor
    func testImagePaintComponentAccessibilityFallbackAndPaintOnlyAsyncWake() throws {
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 120, height: 60))
        let plainNode = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 60, height: 60))
        let tintedNode = d.addNode(parent: root, rect: CGRect(x: 60, y: 0, width: 60, height: 60))
        let hiddenNode = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 20, height: 20))
        d.setChildren(root, [plainNode, tintedNode, hiddenNode])

        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, root) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(0, 0, 0))
        }
        let alt1 = d.intern("Brand mark")
        let altHidden = d.intern("Decorative hidden")
        d.edit(NveImageTables.Image.key, words: NveImageTables.Image.words, sparse: true, defaults: NveImageTables.Image.defaults, plainNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.src, 11)
            NveSwiftUISceneDouble.putStr(&$0, NveImageTables.Image.alt, alt1)
            NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.fit, NveMediaFit.NveImageFit.fill.rawValue)
        }
        d.edit(NveImageTables.Image.key, words: NveImageTables.Image.words, sparse: true, defaults: NveImageTables.Image.defaults, tintedNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.src, 12)
            NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.fit, NveMediaFit.NveImageFit.fill.rawValue)
            NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.tint, Rgba.pack(20, 220, 40))
        }
        d.edit(NveImageTables.Image.key, words: NveImageTables.Image.words, sparse: true, defaults: NveImageTables.Image.defaults, hiddenNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.src, 12)
            NveSwiftUISceneDouble.putStr(&$0, NveImageTables.Image.alt, altHidden)
        }
        d.edit(NveTables.Accessibility.key, words: NveTables.Accessibility.words, sparse: true, defaults: NveTables.Accessibility.defaults, hiddenNode) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Accessibility.hidden, 1)
        }

        let redPng = [UInt8](makeSolidPngData(r: 240, g: 30, b: 30, width: 8, height: 8))
        let whitePng = [UInt8](makeSolidPngData(r: 255, g: 255, b: 255, width: 8, height: 8))
        d.resources[11] = (NveImageSource.kind.value, NveImageSource.encoded(redPng).encode())
        d.resources[12] = (NveImageSource.kind.value, NveImageSource.encoded(whitePng).encode())

        let cache = NveImageCache(maxEntries: 8, maxBytes: 16 * 1024 * 1024, observeSystemPressure: false)
        let registry = NveSwiftUIComponentRegistry([NveImagePaintComponent(imageCache: cache)])
        let controller = try d.makeController(surfaceId: 71, components: registry)
        controller.store.sync()

        // VoiceOver accessibility fallback exposes `.image` role + `alt` label, omits empty alt & aria-hidden.
        let a11y = controller.store.accessibilityElements()
        XCTAssertEqual(a11y.count, 1)
        XCTAssertEqual(a11y.first?.id, plainNode)
        XCTAssertEqual(a11y.first?.role, .image)
        XCTAssertEqual(a11y.first?.label, "Brand mark")

        let cg = try XCTUnwrap(nveRenderScene(controller.store, width: 120, height: 60))
        let leftPx = nvePixelAt(cg, x: 30, y: 30)
        XCTAssertGreaterThan(leftPx.0, 200)
        XCTAssertLessThan(leftPx.1, 60)

        let rightPx = nvePixelAt(cg, x: 90, y: 30)
        XCTAssertGreaterThan(rightPx.1, 180)
        XCTAssertLessThan(rightPx.0, 60)

        // Async large file decode wakes via paint-only `paintRevision` (does NOT bump `componentRevision`).
        let tmpFile = FileManager.default.temporaryDirectory
            .appendingPathComponent("nve_async_comp_\(UUID().uuidString).png")
        try makeSolidPngData(r: 30, g: 80, b: 240, width: 512, height: 512).write(to: tmpFile)
        defer { try? FileManager.default.removeItem(at: tmpFile) }
        d.resources[11] = (NveImageSource.kind.value, NveImageSource.url(tmpFile.absoluteString).encode())
        d.dirtyResources = [11]
        d.frameId += 1
        controller.store.sync()

        // Prime layered overlays cache before async wake.
        _ = controller.store.layeredSceneOverlays(includeTextInputs: false, includeSelectableText: false)
        let compRevBefore = controller.store.componentRevision
        let paintRevBefore = controller.store.paintRevision

        let asyncView = Canvas { ctx, _ in
            NveSceneRenderer.draw(store: controller.store, into: &ctx, displayScale: 1, asyncAllowed: true)
        }.frame(width: 120, height: 60)
        _ = ImageRenderer(content: asyncView).cgImage
        cache.drain()
        let deadline = Date().addingTimeInterval(2.0)
        while controller.store.paintRevision == paintRevBefore && Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
        }
        XCTAssertGreaterThan(controller.store.paintRevision, paintRevBefore, "async decode must bump paintRevision")
        XCTAssertEqual(controller.store.componentRevision, compRevBefore, "paint-only wake must not bump componentRevision")

        // Post-wake render paints the decoded blue pixels.
        let postWake = try XCTUnwrap(nveRenderScene(controller.store, width: 120, height: 60))
        let bluePx = nvePixelAt(postWake, x: 30, y: 30)
        XCTAssertGreaterThan(bluePx.2, 200, "post-wake render must paint decoded blue pixels")
        XCTAssertLessThan(bluePx.0, 60)
    }
}
