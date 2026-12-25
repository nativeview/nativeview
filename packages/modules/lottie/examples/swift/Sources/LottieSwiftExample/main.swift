import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewLottieApple
import NativeViewLottieDirect
import NativeViewLottieSwiftUI
import SwiftUI

private func makeMinimalCompiledLottieBytes() -> [UInt8] {
    let words: [UInt32] = [
        0x4E56_4C54, // NVLT magic
        2,           // version
        0x1234_5678, // hash_lo
        0x9ABC_DEF0, // hash_hi
        Float(120.0).bitPattern,
        Float(80.0).bitPattern,
        Float(60.0).bitPattern,
        Float(0.0).bitPattern,
        Float(60.0).bitPattern,
        0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0,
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

private final class LocalLottieTransport: NvServiceTransport, @unchecked Sendable {
    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == LottieDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var w = WireWriter()
        switch methodId {
        case LottieDirectConstants.methodParseJson, LottieDirectConstants.methodParseJsonBytes:
            return makeMinimalCompiledLottieBytes()
        case LottieDirectConstants.methodInspectAsset:
            let info = LottieAssetInfo(
                hashLo: 0x1234_5678,
                hashHi: 0x9ABC_DEF0,
                width: 120.0,
                height: 80.0,
                fps: 60.0,
                inFrame: 0.0,
                outFrame: 60.0,
                durationSecs: 1.0,
                layerCount: 0,
                shapeCount: 0,
                compCount: 1,
                wordCount: 22
            )
            try info.encodeWire(into: &w)
            return w.bytes
        case LottieDirectConstants.methodValidateAsset:
            return [request.count >= 80 ? 1 : 0]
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

@main
@MainActor
struct LottieSwiftExample {
    static func main() throws {
        NvServiceRegistry.shared.setDefaultTransport(LocalLottieTransport())

        // #region quickstart
        let lottie = LottieClient()
        let json = """
        {"v":"5.9.0","fr":60,"ip":0,"op":60,"w":120,"h":80,"layers":[]}
        """

        // Compile Lottie JSON into canonical validated `nv.res.lottie` bytes once.
        let compiled = try lottie.parseJson(json)
        let isValid = try lottie.validateAsset(compiled)
        precondition(isValid)

        let info = try lottie.inspectAsset(compiled)
        precondition(info.width == 120.0 && info.height == 80.0 && info.fps == 60.0)

        // Render directly in SwiftUI from precompiled bytes (zero runtime FFI):
        let precompiledView = NvLottie(
            assetData: Data(compiled),
            playing: true,
            loopMode: .once,
            fit: .contain,
            onComplete: {
                print("Lottie playback completed")
            }
        )
        precondition(precompiledView.props.loopMode == .once)

        // Or pass Lottie JSON directly (compiled once via LottieClient & cached):
        let cachedView = NvLottie(json: json, loopMode: .loop, speed: 1.5)
        precondition(cachedView.assetData == Data(compiled))
        // #endregion quickstart

        print("Swift LottieClient + NvLottie example passed (\(compiled.count) B asset)")
    }
}
