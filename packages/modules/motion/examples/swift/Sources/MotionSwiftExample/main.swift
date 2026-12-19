import Foundation
import NativeViewHost
import NativeViewMotionDirect

private final class LocalMotionTransport: NvServiceTransport, @unchecked Sendable {
    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        var w = WireWriter()
        switch methodId {
        case MotionDirectConstants.methodSpringFromDurationBounce:
            try SpringSpec(stiffness: 157.91, damping: 18.85, mass: 1.0, restDisplacement: 0.01, restVelocity: 0.01)
                .encodeWire(into: &w)
            return w.bytes
        case MotionDirectConstants.methodEvalEasing:
            var r = WireReader(request)
            _ = try EasingCurve.decodeWire(from: &r)
            let t = try r.readF32(); try r.requireEnd()
            w.putF32(t)
            return w.bytes
        case MotionDirectConstants.methodComputeStagger:
            var r = WireReader(request)
            let count = try r.readU32(); let delay = try r.readU32(); let start = try r.readU32()
            _ = try StaggerFrom.decodeWire(from: &r); try r.requireEnd()
            let origin = Double(count > 0 ? count - 1 : 0) / 2.0
            w.putU32(count)
            for i in 0..<count {
                w.putU32(start + UInt32((abs(Double(i) - origin) * Double(delay)).rounded()))
            }
            return w.bytes
        case MotionDirectConstants.methodEvalRubberBand:
            var r = WireReader(request)
            let rb = try RubberBandSpec.decodeWire(from: &r)
            let raw = try r.readF32(); let vp = try r.readF32(); try r.requireEnd()
            let d = max(vp, rb.minViewport)
            let cAbs = rb.c * abs(raw)
            let mag = (cAbs * d) / (d + cAbs)
            w.putF32(raw < 0 ? -mag : mag)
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

NvServiceRegistry.shared.setDefaultTransport(LocalMotionTransport())

// #region quickstart
let motion = MotionClient()

let spring = try motion.springFromDurationBounce(durationS: 0.5, bounce: 0.25)
precondition(spring.stiffness > 0)

let eased = try motion.evalEasing(easing: .easeInOut, t: 0.5)
precondition(abs(eased - 0.5) < 1e-3)

let delays = try motion.computeStagger(count: 5, delayMs: 40, startDelayMs: 0, from: .center)
precondition(delays == [80, 40, 0, 40, 80])

let resisted = try motion.evalRubberBand(
    spec: RubberBandSpec(c: 0.55, minViewport: 200),
    raw: 100,
    viewport: 400
)
precondition(resisted > 0 && resisted < 100)
// #endregion quickstart

print("Swift MotionClient example passed: resisted=\(resisted)")
