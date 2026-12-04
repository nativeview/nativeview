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

private func makeSolidPngData(r: UInt8, g: UInt8, b: UInt8, width: Int, height: Int) -> Data {
    var pixels = [UInt8](repeating: 0, count: width * height * 4)
    for i in 0 ..< (width * height) {
        pixels[i * 4] = r
        pixels[i * 4 + 1] = g
        pixels[i * 4 + 2] = b
        pixels[i * 4 + 3] = 255
    }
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

private func encodeImageBytes(_ payload: [UInt8]) -> [UInt8] {
    let pad = (4 - (payload.count & 3)) & 3
    let len = UInt32(payload.count).littleEndian
    var out: [UInt8] = [1, 0, 0, 0, 0, 0, 0, 0]
    withUnsafeBytes(of: len) { for i in 0..<4 { out[4 + i] = $0[i] } }
    out.append(contentsOf: payload)
    out.append(contentsOf: Array(repeating: 0, count: pad))
    return out
}

private func encodeImageUrl(_ url: String) -> [UInt8] {
    let utf8 = Array(url.utf8)
    let pad = (4 - (utf8.count & 3)) & 3
    let len = UInt32(utf8.count).littleEndian
    var out: [UInt8] = [0, 0, 0, 0, 0, 0, 0, 0]
    withUnsafeBytes(of: len) { for i in 0..<4 { out[4 + i] = $0[i] } }
    out.append(contentsOf: utf8)
    out.append(contentsOf: Array(repeating: 0, count: pad))
    return out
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
    func testImagePaintComponentRendersEncodedAndTintedImagesAndWakesOnAsyncDecode() throws {
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 120, height: 60))
        let plainNode = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 60, height: 60))
        let tintedNode = d.addNode(parent: root, rect: CGRect(x: 60, y: 0, width: 60, height: 60))
        d.setChildren(root, [plainNode, tintedNode])

        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, root) {
            NveSwiftUISceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(0, 0, 0))
        }
        d.edit(NveImageTables.Image.key, words: NveImageTables.Image.words, sparse: true, defaults: NveImageTables.Image.defaults, plainNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.src, 11)
            NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.fit, NveMediaFit.NveImageFit.fill.rawValue)
        }
        d.edit(NveImageTables.Image.key, words: NveImageTables.Image.words, sparse: true, defaults: NveImageTables.Image.defaults, tintedNode, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.src, 12)
            NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.fit, NveMediaFit.NveImageFit.fill.rawValue)
            NveSwiftUISceneDouble.put(&$0, NveImageTables.Image.tint, Rgba.pack(20, 220, 40))
        }

        let redPng = [UInt8](makeSolidPngData(r: 240, g: 30, b: 30, width: 8, height: 8))
        let whitePng = [UInt8](makeSolidPngData(r: 255, g: 255, b: 255, width: 8, height: 8))
        d.resources[11] = (NveImageSource.kind.value, encodeImageBytes(redPng))
        d.resources[12] = (NveImageSource.kind.value, encodeImageBytes(whitePng))

        let cache = NveImageCache(maxEntries: 8, maxBytes: 16 * 1024 * 1024, observeSystemPressure: false)
        let registry = NveSwiftUIComponentRegistry([NveImagePaintComponent(imageCache: cache)])
        let controller = try d.makeController(surfaceId: 71, components: registry)
        controller.store.sync()

        let cg = try XCTUnwrap(nveRenderScene(controller.store, width: 120, height: 60))
        let leftPx = nvePixelAt(cg, x: 30, y: 30)
        XCTAssertGreaterThan(leftPx.0, 200)
        XCTAssertLessThan(leftPx.1, 60)

        let rightPx = nvePixelAt(cg, x: 90, y: 30)
        XCTAssertGreaterThan(rightPx.1, 180)
        XCTAssertLessThan(rightPx.0, 60)

        // Async large file decode wakes via `componentRevision` on main queue.
        let tmpFile = FileManager.default.temporaryDirectory
            .appendingPathComponent("nve_async_comp_\(UUID().uuidString).png")
        try makeSolidPngData(r: 30, g: 80, b: 240, width: 512, height: 512).write(to: tmpFile)
        defer { try? FileManager.default.removeItem(at: tmpFile) }
        d.resources[11] = (NveImageSource.kind.value, encodeImageUrl(tmpFile.absoluteString))
        d.dirtyResources = [11]
        d.frameId += 1
        controller.store.sync()

        let revBefore = controller.store.componentRevision
        let asyncView = Canvas { ctx, _ in
            NveSceneRenderer.draw(store: controller.store, into: &ctx, displayScale: 1, asyncAllowed: true)
        }.frame(width: 120, height: 60)
        _ = ImageRenderer(content: asyncView).cgImage
        cache.drain()
        let deadline = Date().addingTimeInterval(2.0)
        while controller.store.componentRevision == revBefore && Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
        }
        XCTAssertGreaterThan(controller.store.componentRevision, revBefore, "async image decode must bump componentRevision")
    }
}
