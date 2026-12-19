import CoreGraphics
import Foundation
import ImageIO
import NativeViewAppleImageCore
import NativeViewHost
import NativeViewImageApple
import NativeViewImageSwiftUI
import NativeViewMediaFit
import UniformTypeIdentifiers
import XCTest

/// Encodes a solid `width×height` image as `type` (PNG/JPEG), optionally tagging EXIF orientation.
private func makeImageData(width: Int, height: Int, type: UTType = .png, orientation: Int? = nil) -> Data {
    let ctx = CGContext(
        data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    )!
    ctx.setFillColor(CGColor(red: 0.2, green: 0.5, blue: 0.8, alpha: 1))
    ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))
    let out = NSMutableData()
    let dest = CGImageDestinationCreateWithData(out, type.identifier as CFString, 1, nil)!
    let props: [CFString: Any] = orientation.map { [kCGImagePropertyOrientation: $0] } ?? [:]
    CGImageDestinationAddImage(dest, ctx.makeImage()!, props as CFDictionary)
    CGImageDestinationFinalize(dest)
    return out as Data
}

/// Valid all-black 1-bit grayscale PNG: a `4000×3000` image compresses to `< 4 KiB`, so only its
/// declared dimensions can keep it off the synchronous paint-thread decode path.
private func makePngHeaderBomb(width: UInt32, height: UInt32) throws -> Data {
    func crc32(_ bytes: [UInt8]) -> UInt32 {
        var crc: UInt32 = 0xFFFF_FFFF
        for b in bytes {
            crc ^= UInt32(b)
            for _ in 0 ..< 8 { crc = crc & 1 != 0 ? 0xEDB8_8320 ^ (crc >> 1) : crc >> 1 }
        }
        return ~crc
    }
    func be(_ v: UInt32) -> [UInt8] { [24, 16, 8, 0].map { UInt8(truncatingIfNeeded: v >> $0) } }
    func chunk(_ tag: String, _ payload: [UInt8]) -> [UInt8] {
        let body = Array(tag.utf8) + payload
        return be(UInt32(payload.count)) + body + be(crc32(body))
    }
    let raw = [UInt8](repeating: 0, count: Int(height) * (1 + Int(width + 7) / 8))
    let deflated = try (Data(raw) as NSData).compressed(using: .zlib) as Data
    var a: UInt32 = 1
    var b: UInt32 = 0
    for byte in raw { a = (a + UInt32(byte)) % 65521; b = (b + a) % 65521 }
    let zlib = [0x78, 0x01] + [UInt8](deflated) + be(b << 16 | a)
    let ihdr = be(width) + be(height) + [1, 0, 0, 0, 0]
    return Data([137, 80, 78, 71, 13, 10, 26, 10] + chunk("IHDR", ihdr) + chunk("IDAT", zlib) + chunk("IEND", []))
}

final class Counter: @unchecked Sendable {
    private let lock = NSLock()
    private var value = 0
    func increment() { lock.lock(); value += 1; lock.unlock() }
    var count: Int { lock.lock(); defer { lock.unlock() }; return value }
}

private func writeTemp(_ data: Data, tag: String) throws -> URL {
    let url = FileManager.default.temporaryDirectory.appendingPathComponent("nv_\(tag)_\(UUID().uuidString).png")
    try data.write(to: url)
    return url
}

final class NvImageCacheRegressionTests: XCTestCase {
    func testAspectMismatchedContainDecodesOnceWithoutRepaintSpin() throws {
        let cache = NvImageCache(maxEntries: 16, maxBytes: 64 * 1024 * 1024, observeSystemPressure: false)
        let url = try writeTemp(makeImageData(width: 1600, height: 900), tag: "aspect")
        defer { try? FileManager.default.removeItem(at: url) }
        let wakes = Counter()
        for fit in [NativeViewMediaFit.NvImageFit.contain, .scaleDown] {
            cache.clear()
            let before = cache.decodeCount
            for _ in 0 ..< 6 {
                _ = cache.decodedImage(for: url.absoluteString, targetSizePx: CGSize(width: 200, height: 400), fit: fit) {
                    wakes.increment()
                }
                cache.drain()
            }
            XCTAssertEqual(cache.decodeCount - before, 1, "fit \(fit) must decode exactly once")
            let hit = try XCTUnwrap(cache.decodedImage(
                for: url.absoluteString, targetSizePx: CGSize(width: 200, height: 400), fit: fit, asyncAllowed: false
            ))
            XCTAssertEqual(hit.bucketPx, 256)
        }
        XCTAssertEqual(wakes.count, 2, "one wake per fit, never a spin")
    }

    func testOverBudgetDecodeWakesOnceThenConvergesOnABucketThatFits() throws {
        let cache = NvImageCache(maxEntries: 8, maxBytes: 64 * 1024, observeSystemPressure: false)
        let url = try writeTemp(makeImageData(width: 1024, height: 768), tag: "budget")
        defer { try? FileManager.default.removeItem(at: url) }
        let wakes = Counter()
        let target = CGSize(width: 512, height: 384)
        _ = cache.decodedImage(for: url.absoluteString, targetSizePx: target, fit: .contain) { wakes.increment() }
        cache.drain()
        XCTAssertEqual(wakes.count, 1, "one repaint to request a bucket that fits")
        XCTAssertEqual(cache.count, 0)
        _ = cache.decodedImage(for: url.absoluteString, targetSizePx: target, fit: .contain) { wakes.increment() }
        cache.drain()
        let hit = try XCTUnwrap(cache.decodedImage(for: url.absoluteString, targetSizePx: target, fit: .contain, asyncAllowed: false))
        XCTAssertEqual(hit.bucketPx, 128)
        XCTAssertEqual(cache.decodeCount, 2, "no decode loop")
    }

    func testFailedSourceWakesThenIsRetriedByTheWakeAtTheEndOfItsBackoff() throws {
        let clock = ManualClock()
        let cache = NvImageCache(maxEntries: 8, maxBytes: 1 << 24, observeSystemPressure: false, clock: clock)
        let retry = TimeInterval(NvImageCachePolicy.failedDecodeRetryMs) / 1000
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("nv_late_\(UUID().uuidString).png")
        try Data("not an image yet".utf8).write(to: url)
        defer { try? FileManager.default.removeItem(at: url) }
        let wakes = Counter()
        let target = CGSize(width: 300, height: 300)
        let request = { _ = cache.decodedImage(for: url.absoluteString, targetSizePx: target, fit: .contain) { wakes.increment() } }
        request()
        cache.drain()
        XCTAssertEqual(wakes.count, 1, "the failure repaints the pending placeholder")
        try makeImageData(width: 600, height: 600).write(to: url)
        request()
        request()
        cache.drain()
        XCTAssertEqual(cache.decodeCount, 0)
        clock.advance(retry * 0.999)
        XCTAssertEqual(wakes.count, 1, "no wake inside the backoff")
        clock.advance(retry * 0.001)
        XCTAssertEqual(wakes.count, 2, "the backoff end repaints without any other redraw")
        request()
        cache.drain()
        XCTAssertEqual(cache.decodeCount, 1, "retried after the backoff")
        XCTAssertEqual(wakes.count, 3)
        XCTAssertNotNil(cache.decodedImage(for: url.absoluteString, targetSizePx: target, fit: .contain, asyncAllowed: false))
    }

    func testRequestTurnedAwayByAFullQueueIsWokenWhenCapacityFrees() throws {
        let cache = NvImageCache(maxEntries: 8, maxBytes: 1 << 26, observeSystemPressure: false)
        var urls: [URL] = []
        defer { urls.forEach { try? FileManager.default.removeItem(at: $0) } }
        cache.holdDecodes(true)
        for i in 0 ..< NvImageCachePolicy.maxPendingDecodeJobs {
            let url = FileManager.default.temporaryDirectory.appendingPathComponent("nv_bad_\(i)_\(UUID().uuidString).png")
            try Data("corrupt".utf8).write(to: url)
            urls.append(url)
            _ = cache.decodedImage(for: url.absoluteString, targetSizePx: CGSize(width: 64, height: 64), fit: .contain) {}
        }
        let good = try writeTemp(makeImageData(width: 600, height: 400), tag: "parked")
        urls.append(good)
        let woken = Counter()
        let target = CGSize(width: 300, height: 200)
        _ = cache.decodedImage(for: good.absoluteString, targetSizePx: target, fit: .contain) { woken.increment() }
        XCTAssertEqual(woken.count, 0)
        cache.holdDecodes(false)
        cache.drain()
        XCTAssertEqual(woken.count, 1, "the parked request is repainted once the queue has room")
        _ = cache.decodedImage(for: good.absoluteString, targetSizePx: target, fit: .contain) { woken.increment() }
        cache.drain()
        XCTAssertNotNil(cache.decodedImage(for: good.absoluteString, targetSizePx: target, fit: .contain, asyncAllowed: false))
        XCTAssertEqual(cache.decodeCount, 1)
    }

    func testCriticalTrimDuringDecodeNeverSwallowsPostTrimRequest() throws {
        let cache = NvImageCache(maxEntries: 16, maxBytes: 64 * 1024 * 1024, observeSystemPressure: false)
        let url = try writeTemp(makeImageData(width: 2048, height: 1536), tag: "gen")
        defer { try? FileManager.default.removeItem(at: url) }
        let wakes = Counter()
        let target = CGSize(width: 300, height: 225)
        cache.holdDecodes(true)
        _ = cache.decodedImage(for: url.absoluteString, targetSizePx: target, fit: .contain) { wakes.increment() }
        cache.trimMemory(.critical)
        _ = cache.decodedImage(for: url.absoluteString, targetSizePx: target, fit: .contain) { wakes.increment() }
        cache.holdDecodes(false)
        cache.drain()
        XCTAssertEqual(wakes.count, 2, "the fenced job asks for a repaint; the post-trim one delivers")
        XCTAssertEqual(cache.decodeCount, 1, "the fenced job never decodes")
        XCTAssertNotNil(cache.decodedImage(for: url.absoluteString, targetSizePx: target, fit: .contain, asyncAllowed: false))
    }

    func testDeallocatingCacheWithQueuedWorkDoesNotCrash() throws {
        let url = try writeTemp(makeImageData(width: 1024, height: 1024), tag: "dealloc")
        defer { try? FileManager.default.removeItem(at: url) }
        for i in 0 ..< 8 {
            var cache: NvImageCache? = NvImageCache(maxEntries: 8, observeSystemPressure: true)
            cache?.holdDecodes(i.isMultiple(of: 2))
            for edge in stride(from: 300, through: 1000, by: 100) {
                _ = cache?.decodedImage(
                    for: url.absoluteString, targetSizePx: CGSize(width: edge + i, height: edge), fit: .contain
                ) {}
            }
            weak let probe = cache
            cache = nil
            let deadline = Date().addingTimeInterval(2)
            while !i.isMultiple(of: 2), probe != nil, Date() < deadline { usleep(1000) }
            XCTAssertNil(probe, "round \(i): decodes capture the cache weakly")
        }
    }

    func testFullResolutionFallbackAppliesExifOrientation() throws {
        let jpeg = makeImageData(width: 400, height: 200, type: .jpeg, orientation: 6)
        let decoded = try XCTUnwrap(NvImageDecoder.decodeEncodedData(jpeg, targetSizePx: .zero, fit: .none_))
        XCTAssertEqual(decoded.naturalSize, CGSize(width: 200, height: 400))
        XCTAssertEqual(decoded.image.width, 200)
        XCTAssertEqual(decoded.image.height, 400)
        XCTAssertTrue(decoded.isNaturalSize)
    }

    func testTinyInlineGateRejectsSmallPayloadsDeclaringHugeDimensions() throws {
        let huge = try makePngHeaderBomb(width: 4000, height: 3000)
        XCTAssertLessThanOrEqual(huge.count, NvImageDecoder.syncInlineDecodeMaxBytes, "fixture must be a tiny bomb")
        XCTAssertFalse(NvImageDecoder.isTinyEncoded(huge))
        XCTAssertFalse(NvImageDecoder.isTinyInlineSource("data:image/png;base64,\(huge.base64EncodedString())"))
        let icon = makeImageData(width: 64, height: 64)
        XCTAssertTrue(NvImageDecoder.isTinyEncoded(icon))
        XCTAssertTrue(NvImageDecoder.isTinyInlineSource("  data:image/png;base64,\(icon.base64EncodedString())"))
        XCTAssertFalse(NvImageDecoder.isTinyInlineSource("  file:///tmp/a.png"))
    }

    func testDecodeFencedByCriticalTrimWakesExactlyOnceAndTheRepaintReloads() throws {
        let cache = NvImageCache(maxEntries: 16, maxBytes: 64 * 1024 * 1024, observeSystemPressure: false)
        let url = try writeTemp(makeImageData(width: 2048, height: 1536), tag: "fence")
        defer { try? FileManager.default.removeItem(at: url) }
        let wakes = Counter()
        let target = CGSize(width: 300, height: 225)
        _ = cache.decodedImage(for: url.absoluteString, targetSizePx: target, fit: .contain) { wakes.increment() }
        cache.trimMemory(.critical)
        cache.drain()
        XCTAssertEqual(wakes.count, 1)
        _ = cache.decodedImage(for: url.absoluteString, targetSizePx: target, fit: .contain) { wakes.increment() }
        cache.drain()
        XCTAssertNotNil(cache.decodedImage(for: url.absoluteString, targetSizePx: target, fit: .contain, asyncAllowed: false))
    }

    func testRequestsBeforeDimensionsAreKnownShareOneDecode() throws {
        let cache = NvImageCache(maxEntries: 16, maxBytes: 64 * 1024 * 1024, observeSystemPressure: false)
        let url = try writeTemp(makeImageData(width: 3000, height: 2000), tag: "dims")
        defer { try? FileManager.default.removeItem(at: url) }
        _ = cache.decodedImage(for: url.absoluteString, targetSizePx: CGSize(width: 200, height: 400), fit: .contain) {}
        _ = cache.decodedImage(for: url.absoluteString, targetSizePx: CGSize(width: 600, height: 300), fit: .contain) {}
        cache.drain()
        XCTAssertEqual(cache.decodeCount, 1)
    }

    func testEncodedBytesUseTheAspectAwareBucketOnTheFirstRequest() throws {
        let cache = NvImageCache(maxEntries: 16, maxBytes: 64 * 1024 * 1024, observeSystemPressure: false)
        let bytes = [UInt8](makeImageData(width: 1600, height: 900))
        _ = cache.decodedImage(encoded: bytes, key: "enc", targetSizePx: CGSize(width: 200, height: 400), fit: .contain) {}
        cache.drain()
        let hit = try XCTUnwrap(cache.decodedImage(
            encoded: bytes, key: "enc", targetSizePx: CGSize(width: 200, height: 400), fit: .contain, asyncAllowed: false
        ))
        XCTAssertEqual(hit.bucketPx, 256)
        XCTAssertEqual(cache.decodeCount, 1)
    }

    func testOversizedBucketIsAPlaceholderWhileTheRightSizeDecodes() throws {
        let cache = NvImageCache(maxEntries: 16, maxBytes: 64 * 1024 * 1024, observeSystemPressure: false)
        let url = try writeTemp(makeImageData(width: 2000, height: 1500), tag: "oversized")
        defer { try? FileManager.default.removeItem(at: url) }
        let big = try XCTUnwrap(cache.decodedImage(
            for: url.absoluteString, targetSizePx: CGSize(width: 1024, height: 768), fit: .contain, asyncAllowed: false
        ))
        XCTAssertEqual(big.bucketPx, 1024)
        let wakes = Counter()
        let small = CGSize(width: 64, height: 48)
        let placeholder = try XCTUnwrap(cache.decodedImage(for: url.absoluteString, targetSizePx: small, fit: .contain) {
            wakes.increment()
        })
        XCTAssertEqual(placeholder.bucketPx, 1024, "the oversized bucket draws now")
        cache.drain()
        XCTAssertEqual(wakes.count, 1, "a right-sized decode was scheduled")
        let right = try XCTUnwrap(cache.decodedImage(for: url.absoluteString, targetSizePx: small, fit: .contain, asyncAllowed: false))
        XCTAssertEqual(right.bucketPx, 64)
    }

    func testDecodeDataZeroCopySafeAfterSourceBufferFreedAndCfDataAsyncRetain() throws {
        // 1. Poison-buffer safety guard: `nv_apple_image_decode_data` uses `dataWithBytesNoCopy:NO`
        //    and decodes synchronously (`kCGImageSourceShouldCacheImmediately`); poisoning + freeing
        //    the source buffer immediately after return must never corrupt or UAF the CGImage.
        for imgType in [UTType.png, UTType.jpeg] {
            let encoded = makeImageData(width: 128, height: 128, type: imgType)
            let buf = UnsafeMutablePointer<UInt8>.allocate(capacity: encoded.count)
            encoded.copyBytes(to: buf, count: encoded.count)
            var out = NvAppleDecodedImage()
            let ok = nv_apple_image_decode_data(buf, encoded.count, .zero, NV_APPLE_IMAGE_FIT_NONE, -1, &out)
            XCTAssertTrue(ok)
            let cg = try XCTUnwrap(out.image?.takeRetainedValue())
            buf.initialize(repeating: 0xDE, count: encoded.count)
            buf.deallocate()

            var pixel = [UInt8](repeating: 0, count: 4)
            pixel.withUnsafeMutableBytes { raw in
                let ctx = CGContext(
                    data: raw.baseAddress, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                    space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
                )!
                ctx.draw(cg, in: CGRect(x: 0, y: 0, width: 1, height: 1))
            }
            XCTAssertEqual(pixel[3], 255, "alpha for \(imgType.identifier)")
            XCTAssertGreaterThan(pixel[2], pixel[0], "decoded blue channel for \(imgType.identifier) must survive source buffer free")
        }

        // 2. `nv_apple_image_cache_lookup_or_load_encoded_cfdata` decodes asynchronously retaining CFData.
        let png = makeImageData(width: 128, height: 128)
        let core = nv_apple_image_cache_create(nil)
        defer { nv_apple_image_cache_destroy(core) }
        let nsData = png as NSData
        let key = "cfdata-zero-copy-test"
        var imm = NvAppleDecodedImage()
        let hit = key.utf8CString.withUnsafeBufferPointer { kbuf in
            nv_apple_image_cache_lookup_or_load_encoded_cfdata(
                core, kbuf.baseAddress, key.utf8.count, nsData as CFData,
                CGSize(width: 64, height: 64), NV_APPLE_IMAGE_FIT_CONTAIN,
                false, nil, nil, nil, &imm
            )
        }
        XCTAssertTrue(hit)
        let decoded = try XCTUnwrap(imm.image?.takeRetainedValue())
        XCTAssertGreaterThan(decoded.width, 0)
        XCTAssertTrue(key.utf8CString.withUnsafeBufferPointer { kbuf in
            nv_apple_image_cache_contains(core, kbuf.baseAddress, key.utf8.count)
        })
    }
}

/// Cache clock that moves only when a test advances it; due wakes fire inside `advance`.
private final class ManualClock: NvImageCacheClock, @unchecked Sendable {
    private let lock = NSLock()
    private var t: TimeInterval = 0
    private var scheduled: [(at: TimeInterval, fire: @Sendable () -> Void)] = []

    func now() -> TimeInterval { lock.lock(); defer { lock.unlock() }; return t }

    func schedule(at deadline: TimeInterval, _ fire: @escaping @Sendable () -> Void) {
        lock.lock(); scheduled.append((deadline, fire)); lock.unlock()
    }

    func advance(_ by: TimeInterval) {
        lock.lock()
        t += by
        let now = t
        let due = scheduled.filter { $0.at <= now }
        scheduled.removeAll { $0.at <= now }
        lock.unlock()
        due.forEach { $0.fire() }
    }
}
