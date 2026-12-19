import Foundation
import NativeViewHost
import NativeViewMathDirect

/// Minimal wire `NvServiceTransport` for standalone execution without linking `libnv_runtime`.
/// In a NativeView app, load `MathModule` and pass `NvRuntimeRouterTransport`.
private final class LocalMathTransport: NvServiceTransport, @unchecked Sendable {
    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == MathDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var w = WireWriter()
        switch methodId {
        case MathDirectConstants.methodTexToSvg:
            var r = WireReader(request)
            _ = try r.readStr()
            let cfg = try MathSvgConfig.decodeWire(from: &r)
            try r.requireEnd()
            try RenderedMathSvg(
                svg: "<svg xmlns=\"http://www.w3.org/2000/svg\"><title>quadratic</title></svg>",
                width: cfg.fontSize * 6 + cfg.padding * 2,
                height: cfg.fontSize * 2 + cfg.padding * 2,
                baseline: cfg.fontSize * 1.2 + cfg.padding,
                spoken: "x equals fraction minus b plus or minus square root of b squared minus 4 a c over 2 a",
                diagnostics: []
            ).encodeWire(into: &w)
            return w.bytes
        case MathDirectConstants.methodTexToSpokenText:
            return Array("x equals fraction minus b plus or minus square root of b squared minus 4 a c over 2 a".utf8)
        case MathDirectConstants.methodValidateTex:
            try w.putLen(0)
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

NvServiceRegistry.shared.setDefaultTransport(LocalMathTransport())

// #region quickstart
let math = MathClient()

let tex = #"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}"#
let diagnostics = try math.validateTex(tex)
precondition(diagnostics.isEmpty)

let config = MathSvgConfig(
    display: .display,
    fontSize: 20.0,
    color: "#1e293b",
    padding: 4.0
)
let rendered = try math.texToSvg(tex: tex, config: config)
precondition(rendered.svg.hasPrefix("<svg "))
precondition(rendered.width > 0 && rendered.height > 0)

let spoken = try math.texToSpokenText(tex)
precondition(spoken.contains("square root of"))
// #endregion quickstart

print("Swift MathClient example passed: \(rendered.width)x\(rendered.height)")
