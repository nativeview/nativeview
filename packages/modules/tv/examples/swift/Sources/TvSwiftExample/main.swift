import Foundation
import NativeViewHost
import NativeViewTvDirect

private final class LocalTvTransport: NvServiceTransport, @unchecked Sendable {
    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        var w = WireWriter()
        switch methodId {
        case TvDirectConstants.methodRegisterNodes:
            return []
        case TvDirectConstants.methodSetFocus:
            w.putBool(true)
            return w.bytes
        case TvDirectConstants.methodHandleInput:
            var r = WireReader(request)
            let inp = try RemoteInput.decodeWire(from: &r)
            try r.requireEnd()
            let out: FocusOutcome = (inp.action == .moveRight) ? .moved(2) : .action(inp.action)
            try out.encodeWire(into: &w)
            return w.bytes
        case TvDirectConstants.methodOverscanForViewport:
            var r = WireReader(request)
            let width = try r.readF32(); let height = try r.readF32(); let ratio = try r.readF32()
            try r.requireEnd()
            try TvOverscanInsets(top: height * ratio, right: width * ratio, bottom: height * ratio, left: width * ratio)
                .encodeWire(into: &w)
            return w.bytes
        case TvDirectConstants.methodOverscanSafeRect:
            var r = WireReader(request)
            let ins = try TvOverscanInsets.decodeWire(from: &r)
            let width = try r.readF32(); let height = try r.readF32()
            try r.requireEnd()
            try SpatialRect(x: ins.left, y: ins.top, width: width - ins.left - ins.right, height: height - ins.top - ins.bottom)
                .encodeWire(into: &w)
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

NvServiceRegistry.shared.setDefaultTransport(LocalTvTransport())

// #region quickstart
let tv = TvClient()

try tv.registerNodes([
    SpatialFocusNode(
        id: 1, rect: SpatialRect(x: 0, y: 0, width: 200, height: 120),
        groupId: 0, disabled: false, trapsFocus: false, nextUp: 0, nextDown: 0, nextLeft: 0, nextRight: 0
    ),
    SpatialFocusNode(
        id: 2, rect: SpatialRect(x: 240, y: 0, width: 200, height: 120),
        groupId: 0, disabled: false, trapsFocus: false, nextUp: 0, nextDown: 0, nextLeft: 0, nextRight: 0
    ),
])
let focused = try tv.setFocus(1)
precondition(focused)

let outcome = try tv.handleInput(RemoteInput(action: .moveRight, timestampUs: 1_000_000, repeat: false))
precondition(outcome == .moved(2))

let insets = try tv.overscanForViewport(width: 960, height: 540, ratio: 0.05)
let safe = try tv.overscanSafeRect(insets: insets, width: 960, height: 540)
precondition(abs(safe.width - 864) < 1e-3 && abs(safe.height - 486) < 1e-3)
// #endregion quickstart

print("Swift TvClient example passed: safe=\(safe.width)x\(safe.height)")
