import Foundation
import NativeViewHost
import NativeViewMediaFit
import NativeViewMediaFitDirect

/// Minimal wire `NvServiceTransport` for standalone execution without linking `libnv_runtime`.
/// In a NativeView app, load `MediaFitModule` and pass `NvRuntimeRouterTransport`.
private final class LocalMediaFitTransport: NvServiceTransport, @unchecked Sendable {
    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == MediaFitDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var w = WireWriter()
        switch methodId {
        case MediaFitDirectConstants.methodComputePlacement:
            var r = WireReader(request)
            let dx = try r.readF32(), dy = try r.readF32(), dw = try r.readF32(), dh = try r.readF32()
            let iw = try r.readF32(), ih = try r.readF32()
            let framing = try Framing.decodeWire(from: &r)
            try r.requireEnd()
            let fit = NvImageFit(rawValue: framing.fit.rawValue) ?? .cover
            let f = NvFraming(
                fit: fit,
                position: NvObjectPosition(x: framing.position.x, y: framing.position.y),
                viewBox: NvViewBox(x: framing.viewBox.x, y: framing.viewBox.y, w: framing.viewBox.w, h: framing.viewBox.h)
            )
            if let p = NvImagePlacement.compute(dstX: dx, dstY: dy, dstW: dw, dstH: dh, imgW: iw, imgH: ih, framing: f) {
                w.putBool(true)
                try ImagePlacement(
                    srcX: p.srcX, srcY: p.srcY, srcW: p.srcW, srcH: p.srcH,
                    dstX: p.dstX, dstY: p.dstY, dstW: p.dstW, dstH: p.dstH,
                    imageX: p.imageX, imageY: p.imageY, imageW: p.imageW, imageH: p.imageH
                ).encodeWire(into: &w)
            } else {
                w.putBool(false)
            }
            return w.bytes
        case MediaFitDirectConstants.methodComputeScaledDimensions:
            var r = WireReader(request)
            let nw = try r.readU32(), nh = try r.readU32(), maxEdge = try r.readU32()
            try r.requireEnd()
            let dims = NativeViewMediaFit.computeScaledDimensions(natW: nw, natH: nh, maxEdge: maxEdge)
            try ScaledDimensions(width: dims.width, height: dims.height).encodeWire(into: &w)
            return w.bytes
        case MediaFitDirectConstants.methodResolveSamplingMode:
            var r = WireReader(request)
            let raw = try r.readU32()
            let isExact = try r.readBool(), isMinifying = try r.readBool()
            try r.requireEnd()
            let s = NvImageSampling(rawValue: raw) ?? .auto
            let resolved = NativeViewMediaFit.resolveSamplingMode(s, isExact: isExact, isMinifying: isMinifying)
            let out: ResolvedSampling = switch resolved {
            case .nearest: .nearest
            case .linear: .linear
            case .trilinear: .trilinear
            case .cubic: .cubic
            }
            w.putU32(out.rawValue)
            return w.bytes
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
struct MediaFitSwiftExample {
    static func main() throws {
        NvServiceRegistry.shared.setDefaultTransport(LocalMediaFitTransport())

        // #region quickstart
        let mediaFit = MediaFitClient()

        let framing = Framing(
            fit: .cover,
            position: ObjectPosition(x: 0.5, y: 0.5),
            viewBox: ViewBox(x: 0.0, y: 0.0, w: 1.0, h: 1.0)
        )
        let placement = try mediaFit.computePlacement(
            dstX: 0, dstY: 0, dstW: 100, dstH: 100,
            imgW: 200, imgH: 100, framing: framing
        )
        precondition(placement?.srcX == 50 && placement?.srcW == 100)

        let scaled = try mediaFit.computeScaledDimensions(natW: 4000, natH: 2000, maxEdge: 512)
        precondition(scaled == ScaledDimensions(width: 512, height: 256))

        let sampling = try mediaFit.resolveSamplingMode(
            sampling: .auto, isExact: false, isMinifying: true
        )
        precondition(sampling == .trilinear)
        // #endregion quickstart

        print("Swift MediaFitClient example passed: \(scaled.width)x\(scaled.height)")
    }
}
