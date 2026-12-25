import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewLottieApple
import NativeViewLottieAppleCore
import NativeViewLottieDirect
import NativeViewLottieSwiftUI
import XCTest

private func makeSampleAssetBytes(hash: UInt64 = 0xCAFE_BABE_0000_0001) -> [UInt8] {
    let words: [UInt32] = [
        0x4E56_4C54,
        2,
        UInt32(truncatingIfNeeded: hash),
        UInt32(truncatingIfNeeded: hash >> 32),
        Float(120.0).bitPattern,
        Float(80.0).bitPattern,
        Float(60.0).bitPattern,
        Float(0.0).bitPattern,
        Float(60.0).bitPattern,
        0, 0, 0, 0, 0, 0, 1,
        0, 0, 0, 0,
        0, 0,
    ]
    var bytes: [UInt8] = []
    bytes.reserveCapacity(words.count * 4)
    for w in words {
        var le = w.littleEndian
        withUnsafeBytes(of: &le) { bytes.append(contentsOf: $0) }
    }
    return bytes
}

private final class CountingLottieTransport: NvServiceTransport, @unchecked Sendable {
    private let lock = NSLock()
    private var _parseCount = 0
    var failParsing = false

    var parseCount: Int {
        lock.lock()
        defer { lock.unlock() }
        return _parseCount
    }

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == LottieDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        switch methodId {
        case LottieDirectConstants.methodParseJson:
            lock.lock()
            _parseCount += 1
            let shouldFail = failParsing
            let n = _parseCount
            lock.unlock()
            if shouldFail {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            return makeSampleAssetBytes(hash: UInt64(0x1000 + n))
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

@MainActor
final class NvLottieViewTests: XCTestCase {
    func testAssetDataInitDefaultsMatchNvLottieProps() {
        let data = Data(makeSampleAssetBytes())
        let view = NvLottie(assetData: data)
        let expected = NvLottieProps()

        XCTAssertEqual(view.assetData, data)
        XCTAssertEqual(view.props, expected)
        XCTAssertNil(view.slotsData)
        XCTAssertNil(view.inheritedTextColor)
        XCTAssertFalse(view.isRtl)
        XCTAssertEqual(view.baseOpacity, 1.0)
        XCTAssertNil(view.onComplete)
    }

    func testAssetDataInitWithTypedV2ParamsAndFlags() {
        let data = Data(makeSampleAssetBytes())
        let slots = Data([0x53, 0x4C, 0x56, 0x4E])
        let tint = Rgba(packed: 0xFF33_6699)
        let view = NvLottie(
            assetData: data,
            playing: false,
            loopMode: .pingPong,
            fit: .cover,
            speed: 2.5,
            progress: 0.4,
            startFrame: 5.0,
            endFrame: 50.0,
            reducedMotionFrame: 12.0,
            playSeq: 3,
            reducedMotion: true,
            mirrorDirectional: true,
            inheritTextColor: true,
            tint: tint,
            slotsData: slots,
            isRtl: true,
            baseOpacity: 0.75
        )

        XCTAssertEqual(view.assetData, data)
        XCTAssertEqual(view.slotsData, slots)
        XCTAssertTrue(view.isRtl)
        XCTAssertFalse(view.props.playing)
        XCTAssertEqual(view.props.loopMode, .pingPong)
        XCTAssertEqual(view.props.fit, .cover)
        XCTAssertEqual(view.props.speed, 2.5)
        XCTAssertEqual(view.props.progress, 0.4)
        XCTAssertEqual(view.props.startFrame, 5.0)
        XCTAssertEqual(view.props.endFrame, 50.0)
        XCTAssertEqual(view.props.reducedMotionFrame, 12.0)
        XCTAssertEqual(view.props.playSeq, 3)
        XCTAssertTrue(view.props.isReducedMotion)
        XCTAssertTrue(view.props.mirrorDirectional)
        XCTAssertTrue(view.props.inheritTextColor)
        XCTAssertEqual(view.props.tint, tint)
        XCTAssertEqual(view.baseOpacity, 0.75)
    }

    func testPropsOverloadPreservesAllFields() {
        let data = Data(makeSampleAssetBytes())
        let props = NvLottieProps(
            playing: true,
            loopMode: .once,
            fit: .fill,
            flags: UInt32(NvLottiePolicy.lottieFlagReducedMotion),
            speed: -1.5,
            progress: -1.0,
            startFrame: 2.0,
            endFrame: 30.0,
            reducedMotionFrame: 10.0,
            playSeq: 7,
            tint: Rgba(packed: 0xFF11_2233),
            slotsId: 9
        )
        let view = NvLottie(assetData: data, props: props, baseOpacity: 2.0)

        XCTAssertEqual(view.props, props)
        XCTAssertEqual(view.baseOpacity, 1.0)
    }

    func testJsonCompilationCachedAcrossRerenders() {
        let transport = CountingLottieTransport()
        let client = LottieClient(transport: transport)
        let cache = NvLottieAssetCache(maxEntries: 2)

        let jsonA = #"{"v":"5.9.0","fr":60,"ip":0,"op":60,"w":120,"h":80,"layers":[]}"#
        let jsonB = #"{"v":"5.9.0","fr":30,"ip":0,"op":30,"w":64,"h":64,"layers":[]}"#

        let first = NvLottie(json: jsonA, cache: cache, client: client)
        let second = NvLottie(json: jsonA, playing: false, cache: cache, client: client)
        let third = NvLottie(json: jsonA, props: NvLottieProps(loopMode: .once), cache: cache, client: client)

        XCTAssertNotNil(first.assetData)
        XCTAssertEqual(first.assetData, second.assetData)
        XCTAssertEqual(first.assetData, third.assetData)
        XCTAssertEqual(transport.parseCount, 1)
        XCTAssertEqual(cache.count, 1)

        let other = NvLottie(json: jsonB, cache: cache, client: client)
        XCTAssertNotNil(other.assetData)
        XCTAssertNotEqual(first.assetData, other.assetData)
        XCTAssertEqual(transport.parseCount, 2)
        XCTAssertEqual(cache.count, 2)

        let jsonC = #"{"v":"5.9.0","fr":24,"ip":0,"op":24,"w":32,"h":32,"layers":[]}"#
        _ = NvLottie(json: jsonC, cache: cache, client: client)
        XCTAssertEqual(cache.count, 2)
        XCTAssertEqual(transport.parseCount, 3)

        transport.failParsing = true
        let bad = NvLottie(json: "{bad", cache: cache, client: client)
        XCTAssertNil(bad.assetData)
        XCTAssertEqual(cache.count, 2)

        cache.clear()
        XCTAssertEqual(cache.count, 0)
    }
}
