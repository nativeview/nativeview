#if canImport(SwiftUI) && canImport(CoreGraphics)
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewSvgApple
import NativeViewSvgDirect
import SwiftUI
import XCTest

private final class MockSvgTransport: NvServiceTransport, @unchecked Sendable {
    private let lock = NSLock()
    private let compiledBytes: [UInt8]
    private var _parseCount = 0

    var parseCount: Int {
        lock.lock()
        defer { lock.unlock() }
        return _parseCount
    }

    init(compiledBytes: [UInt8]) {
        self.compiledBytes = compiledBytes
    }

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == SvgDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        if methodId == SvgDirectConstants.methodParseMarkup || methodId == SvgDirectConstants.methodParseMarkupBytes {
            lock.lock()
            _parseCount += 1
            lock.unlock()
            let str = String(decoding: request, as: UTF8.self)
            guard str.contains("<svg") else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            return compiledBytes
        }
        if methodId == SvgDirectConstants.methodValidatePicture {
            let ok = compiledBytes.withUnsafeBytes { NvSvgPicture.validate($0) == nil } && request == compiledBytes
            return [ok ? 1 : 0]
        }
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

final class NvSvgViewTests: XCTestCase {
    private static let fixtures = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent() // NativeViewSvgAppleTests
        .deletingLastPathComponent() // Tests
        .deletingLastPathComponent() // apple
        .deletingLastPathComponent() // svg
        .appendingPathComponent("tests/fixtures")

    private func fixtureData() throws -> Data {
        try Data(contentsOf: Self.fixtures.appendingPathComponent("native_paint.svgpic"))
    }

    func testPictureCacheCompilesOnceAndEvictsBounded() throws {
        let data = try fixtureData()
        let transport = MockSvgTransport(compiledBytes: [UInt8](data))
        let client = SvgClient(transport: transport)
        let cache = NvSvgPictureCache(maxEntries: 2)

        let a1 = cache.pictureData(forMarkup: "<svg id=\"a\"/>", client: client)
        let a2 = cache.pictureData(forMarkup: "<svg id=\"a\"/>", client: client)
        XCTAssertEqual(a1, data)
        XCTAssertEqual(a2, data)
        XCTAssertEqual(transport.parseCount, 1)
        XCTAssertEqual(cache.count, 1)

        // Invalid markup is not cached.
        XCTAssertNil(cache.pictureData(forMarkup: "<invalid/>", client: client))
        XCTAssertEqual(cache.count, 1)

        _ = cache.pictureData(forMarkup: "<svg id=\"b\"/>", client: client)
        _ = cache.pictureData(forMarkup: "<svg id=\"c\"/>", client: client)
        XCTAssertEqual(cache.count, 2)

        cache.clear()
        XCTAssertEqual(cache.count, 0)
    }

    @MainActor
    func testNvSvgRendersPrecompiledAndMarkupViews() throws {
        let data = try fixtureData()
        let transport = MockSvgTransport(compiledBytes: [UInt8](data))
        let client = SvgClient(transport: transport)
        let cache = NvSvgPictureCache(maxEntries: 8)

        let precompiled = NvSvg(
            pictureData: data,
            fit: .contain,
            tintRgba: 0xFF22C55E,
            opacity: 0.9,
            mirrorDirectional: false
        ).frame(width: 64, height: 64)

        let renderer1 = ImageRenderer(content: precompiled)
        renderer1.scale = 1
        let img1 = try XCTUnwrap(renderer1.cgImage)
        XCTAssertEqual(img1.width, 64)
        XCTAssertEqual(img1.height, 64)

        let fromMarkup = NvSvg(
            markup: "<svg viewBox=\"0 0 24 24\"/>",
            fit: .cover,
            tint: .green,
            opacity: 1.0,
            cache: cache,
            client: client
        ).frame(width: 48, height: 48)

        let renderer2 = ImageRenderer(content: fromMarkup)
        renderer2.scale = 1
        let img2 = try XCTUnwrap(renderer2.cgImage)
        XCTAssertEqual(img2.width, 48)
        XCTAssertEqual(img2.height, 48)
        XCTAssertEqual(transport.parseCount, 1)
    }
}
#endif
