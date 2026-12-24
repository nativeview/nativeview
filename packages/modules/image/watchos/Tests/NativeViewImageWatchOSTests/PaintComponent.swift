import CNvAbi
import CoreGraphics
import Foundation
import ImageIO
import NativeViewHost
import NativeViewImageApple
import NativeViewImageWatchOS
import NativeViewMediaFit
import NativeViewWatchOS
import NativeViewWatchOSTestSupport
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

final class NvImagePaintComponentTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    func testImageCacheDecodesPngRgbaFileUrisEnforcesLruAndComputesAll4ResizeModes() throws {
        let cache = NvImageCache(maxEntries: 2, maxBytes: 1024 * 1024)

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
            .appendingPathComponent("nv_swift_img_test_\(UUID().uuidString)")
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
        XCTAssertNil(cache.image(for: "file:///nonexistent/nv_missing_image.png"))
        XCTAssertNil(NvImageCache().image(encoded: [0x89, 0x50, 0x4E, 0x47], key: "png-header-only"))

        let dst = CGRect(x: 10, y: 20, width: 100, height: 50)
        let stretch = try XCTUnwrap(
            NvImageDrawRect.compute(destination: dst, imageSize: CGSize(width: 200, height: 200), framing: NvFraming(fit: .fill))
        )
        XCTAssertEqual(stretch.destRect, dst)
        XCTAssertEqual(stretch.drawRect, dst)

        let contain = try XCTUnwrap(
            NvImageDrawRect.compute(destination: dst, imageSize: CGSize(width: 200, height: 200), framing: NvFraming(fit: .contain))
        )
        XCTAssertEqual(contain.destRect.minX, 35, accuracy: 0.01)
        XCTAssertEqual(contain.destRect.width, 50, accuracy: 0.01)
        XCTAssertEqual(contain.destRect.height, 50, accuracy: 0.01)

        let cover = try XCTUnwrap(
            NvImageDrawRect.compute(destination: dst, imageSize: CGSize(width: 200, height: 200), framing: NvFraming(fit: .cover))
        )
        XCTAssertEqual(cover.destRect, dst)
        XCTAssertEqual(cover.sourceRect.minY, 50, accuracy: 0.01)
        XCTAssertEqual(cover.sourceRect.height, 100, accuracy: 0.01)
        XCTAssertEqual(cover.drawRect.width, 100, accuracy: 0.01)
        XCTAssertEqual(cover.drawRect.height, 100, accuracy: 0.01)

        let center = try XCTUnwrap(
            NvImageDrawRect.compute(destination: dst, imageSize: CGSize(width: 40, height: 20), framing: NvFraming(fit: .none_))
        )
        XCTAssertEqual(center.destRect, CGRect(x: 40, y: 35, width: 40, height: 20))

        // View box (bottom-right quarter) aligned top-left: the whole image is drawn up-left of the box.
        let crop = try XCTUnwrap(NvImageDrawRect.compute(
            destination: dst, imageSize: CGSize(width: 200, height: 200),
            framing: NvFraming(fit: .cover, position: NvObjectPosition(x: 0, y: 0),
                               viewBox: NvViewBox(x: 0.5, y: 0.5, w: 0.5, h: 0.5))
        ))
        XCTAssertEqual(crop.destRect, dst)
        XCTAssertEqual(crop.sourceRect, CGRect(x: 100, y: 100, width: 100, height: 50))
        XCTAssertEqual(crop.drawRect, CGRect(x: -90, y: -80, width: 200, height: 200))
    }

    @MainActor
    func testImagePaintComponentAllFitModesRoundedClipSamplingAndCacheHitZeroRehash() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 360, height: 40))
        var nodes: [NodeId] = []
        for i in 0..<9 {
            nodes.append(d.addNode(parent: root, rect: CGRect(x: CGFloat(i * 40), y: 0, width: 40, height: 40)))
        }
        d.setChildren(root, nodes)
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(20, 40, 230))
        }
        // Node 6 has rounded clip radius 16.
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, nodes[6]) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(16).bitPattern)
        }

        let bandBytes = [UInt8](makeBandPngData())
        let smallBytes = [UInt8](makeSolidPngData(r: 240, g: 230, b: 20, width: 16, height: 16))
        let redBytes = [UInt8](makeSolidPngData(r: 235, g: 20, b: 20, width: 40, height: 40))
        let bwBytes = [UInt8](encodeRgbaPng(width: 2, height: 1, pixels: [0, 0, 0, 255, 255, 255, 255, 255]))

        d.resources[1] = (NvImageSource.kind.value, NvImageSource.encoded(bandBytes).encode())
        d.resources[2] = (NvImageSource.kind.value, NvImageSource.encoded(smallBytes).encode())
        d.resources[3] = (NvImageSource.kind.value, NvImageSource.encoded(redBytes).encode())
        d.resources[4] = (NvImageSource.kind.value, NvImageSource.encoded(bwBytes).encode())

        let specs: [(src: UInt32, fit: NativeViewMediaFit.NvImageFit, sampling: NativeViewMediaFit.NvImageSampling)] = [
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
            d.edit(NvImageTables.Image.key, words: NvImageTables.Image.words, sparse: true, defaults: NvImageTables.Image.defaults, nodes[idx], primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvImageTables.Image.src, spec.src)
                NvSwiftUISceneDouble.put(&$0, NvImageTables.Image.fit, spec.fit.rawValue)
                NvSwiftUISceneDouble.put(&$0, NvImageTables.Image.sampling, spec.sampling.rawValue)
            }
        }

        let cache = NvImageCache(maxEntries: 16, maxBytes: 16 * 1024 * 1024, observeSystemPressure: false)
        let component = NvImagePaintComponent(imageCache: cache)
        let controller = try d.makeController(surfaceId: 70, components: NvSwiftUIComponentRegistry([component]))
        controller.store.sync()

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 360, height: 40))
        // 0: Cover crops red sides, leaving green across [0..40).
        XCTAssertGreaterThan(nvPixelAt(cg, x: 4, y: 20).1, 180)
        XCTAssertLessThan(nvPixelAt(cg, x: 4, y: 20).0, 60)
        // 1: Contain letterboxes 40x20: top blue, side red, center green.
        XCTAssertGreaterThan(nvPixelAt(cg, x: 60, y: 4).2, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 44, y: 20).0, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 60, y: 20).1, 180)
        // 2: Fill stretches full height: top-left red, top-center green.
        XCTAssertGreaterThan(nvPixelAt(cg, x: 84, y: 4).0, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 100, y: 4).1, 180)
        // 3: None (16x16 yellow centered in 40x40).
        XCTAssertGreaterThan(nvPixelAt(cg, x: 124, y: 4).2, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 140, y: 20).0, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 140, y: 20).1, 180)
        // 4: ScaleDown (small 16x16 stays centered unscaled).
        XCTAssertGreaterThan(nvPixelAt(cg, x: 164, y: 4).2, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 180, y: 20).1, 180)
        // 5: ScaleDown (large 80x40 shrinks like Contain).
        XCTAssertGreaterThan(nvPixelAt(cg, x: 220, y: 4).2, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 204, y: 20).0, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 220, y: 20).1, 180)
        // 6: Rounded clip clips corner (241, 1) to blue while center (260, 20) is red.
        XCTAssertGreaterThan(nvPixelAt(cg, x: 241, y: 1).2, 180)
        XCTAssertGreaterThan(nvPixelAt(cg, x: 260, y: 20).0, 180)
        // 7 vs 8: Nearest vs Linear sampling on 2x1 black|white stretched to 40x40.
        var nearestGray = 0, linearGray = 0
        for x in 0..<40 {
            let np = nvPixelAt(cg, x: 280 + x, y: 20)
            if np.0 > 30 && np.0 < 225 { nearestGray += 1 }
            let lp = nvPixelAt(cg, x: 320 + x, y: 20)
            if lp.0 > 30 && lp.0 < 225 { linearGray += 1 }
        }
        XCTAssertEqual(nearestGray, 0, "Nearest sampling must produce zero blended mid-gray pixels")
        XCTAssertGreaterThan(linearGray, 4, "Linear sampling must produce interpolated seam pixels")

        // Cache-hit zero-rehash across repeated renders & clean frame advances.
        let missesAfterFirst = component.sourceDecodeCount
        XCTAssertEqual(missesAfterFirst, 4, "4 unique resources decoded once each")
        _ = nvRenderScene(controller.store, width: 360, height: 40)
        d.dirtyResources = []
        d.frameId += 1
        controller.store.sync()
        _ = nvRenderScene(controller.store, width: 360, height: 40)
        XCTAssertEqual(component.sourceDecodeCount, missesAfterFirst, "cache hits must not re-decode or re-hash")

        // Dirtying resource 3 invalidates only resource 3.
        d.dirtyResources = [3]
        d.frameId += 1
        controller.store.sync()
        _ = nvRenderScene(controller.store, width: 360, height: 40)
        XCTAssertEqual(component.sourceDecodeCount, missesAfterFirst + 1)
    }

    @MainActor
    func testImagePaintComponentAccessibilityFallbackAndPaintOnlyAsyncWake() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 120, height: 60))
        let plainNode = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 60, height: 60))
        let tintedNode = d.addNode(parent: root, rect: CGRect(x: 60, y: 0, width: 60, height: 60))
        let hiddenNode = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 20, height: 20))
        d.setChildren(root, [plainNode, tintedNode, hiddenNode])

        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, Rgba.pack(0, 0, 0))
        }
        let alt1 = d.intern("Brand mark")
        let altHidden = d.intern("Decorative hidden")
        d.edit(NvImageTables.Image.key, words: NvImageTables.Image.words, sparse: true, defaults: NvImageTables.Image.defaults, plainNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvImageTables.Image.src, 11)
            NvSwiftUISceneDouble.putStr(&$0, NvImageTables.Image.alt, alt1)
            NvSwiftUISceneDouble.put(&$0, NvImageTables.Image.fit, NativeViewMediaFit.NvImageFit.fill.rawValue)
        }
        d.edit(NvImageTables.Image.key, words: NvImageTables.Image.words, sparse: true, defaults: NvImageTables.Image.defaults, tintedNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvImageTables.Image.src, 12)
            NvSwiftUISceneDouble.put(&$0, NvImageTables.Image.fit, NativeViewMediaFit.NvImageFit.fill.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvImageTables.Image.tint, Rgba.pack(20, 220, 40))
        }
        d.edit(NvImageTables.Image.key, words: NvImageTables.Image.words, sparse: true, defaults: NvImageTables.Image.defaults, hiddenNode, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvImageTables.Image.src, 12)
            NvSwiftUISceneDouble.putStr(&$0, NvImageTables.Image.alt, altHidden)
        }
        d.edit(NvTables.Accessibility.key, words: NvTables.Accessibility.words, sparse: true, defaults: NvTables.Accessibility.defaults, hiddenNode) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Accessibility.hidden, 1)
        }

        let redPng = [UInt8](makeSolidPngData(r: 240, g: 30, b: 30, width: 8, height: 8))
        let whitePng = [UInt8](makeSolidPngData(r: 255, g: 255, b: 255, width: 8, height: 8))
        d.resources[11] = (NvImageSource.kind.value, NvImageSource.encoded(redPng).encode())
        d.resources[12] = (NvImageSource.kind.value, NvImageSource.encoded(whitePng).encode())

        let cache = NvImageCache(maxEntries: 8, maxBytes: 16 * 1024 * 1024, observeSystemPressure: false)
        let registry = NvSwiftUIComponentRegistry([NvImagePaintComponent(imageCache: cache)])
        let controller = try d.makeController(surfaceId: 71, components: registry)
        controller.store.sync()

        // VoiceOver accessibility fallback exposes `.image` role + `alt` label, omits empty alt & aria-hidden.
        let a11y = controller.store.accessibilityElements()
        XCTAssertEqual(a11y.count, 1)
        XCTAssertEqual(a11y.first?.id, plainNode)
        XCTAssertEqual(a11y.first?.role, .image)
        XCTAssertEqual(a11y.first?.label, "Brand mark")

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 120, height: 60))
        let leftPx = nvPixelAt(cg, x: 30, y: 30)
        XCTAssertGreaterThan(leftPx.0, 200)
        XCTAssertLessThan(leftPx.1, 60)

        let rightPx = nvPixelAt(cg, x: 90, y: 30)
        XCTAssertGreaterThan(rightPx.1, 180)
        XCTAssertLessThan(rightPx.0, 60)

        // Async large file decode wakes via paint-only `paintRevision` (does NOT bump `componentRevision`).
        let tmpFile = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv_async_comp_\(UUID().uuidString).png")
        try makeSolidPngData(r: 30, g: 80, b: 240, width: 512, height: 512).write(to: tmpFile)
        defer { try? FileManager.default.removeItem(at: tmpFile) }
        d.resources[11] = (NvImageSource.kind.value, NvImageSource.url(tmpFile.absoluteString).encode())
        d.dirtyResources = [11]
        d.frameId += 1
        controller.store.sync()

        // Prime layered overlays cache before async wake.
        _ = controller.store.layeredSceneOverlays(includeSelectableText: false)
        let compRevBefore = controller.store.componentRevision
        let paintRevBefore = controller.store.paintRevision

        let asyncView = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: controller.store, into: &ctx, displayScale: 1, asyncAllowed: true)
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
        let postWake = try XCTUnwrap(nvRenderScene(controller.store, width: 120, height: 60))
        let bluePx = nvPixelAt(postWake, x: 30, y: 30)
        XCTAssertGreaterThan(bluePx.2, 200, "post-wake render must paint decoded blue pixels")
        XCTAssertLessThan(bluePx.0, 60)
    }
}
