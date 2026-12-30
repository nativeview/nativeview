import Foundation
import NativeViewHost
import NativeViewSyncDirect

/// Minimal local wire transport for standalone example execution.
/// In apps, load `SyncModule` against `libnv_runtime` and pass `NvRuntimeRouterTransport`.
private final class LocalSyncTransport: NvServiceTransport, @unchecked Sendable {
    private let state = NvLockedState<(UInt64, UInt64, [String: SyncValue], [String: Int64])>((0, 0, [:], [:]))

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == SyncDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var r = WireReader(request)
        var w = WireWriter()
        switch methodId {
        case SyncDirectConstants.methodCreateRoom:
            guard try !nvDecodeRawStr(request).isEmpty else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            let id = state.withLock { s -> UInt64 in s.0 += 1; return s.0 }
            w.putU64(id)
            return w.bytes
        case SyncDirectConstants.methodDestroyRoom:
            _ = try r.readU64()
            return []
        case SyncDirectConstants.methodSetLww:
            _ = try r.readU64()
            let key = try r.readStr()
            let val = try SyncValue.decodeWire(from: &r)
            _ = try r.readU64()
            let seq = state.withLock { s -> UInt64 in
                s.1 += 1
                s.2[key] = val
                return s.1
            }
            try SyncOpId(peerId: 1, seq: seq).encodeWire(into: &w)
            return w.bytes
        case SyncDirectConstants.methodGetLww:
            _ = try r.readU64()
            let key = try r.readStr()
            let val = state.withLock { $0.2[key] }
            if let val {
                w.putU8(1)
                try val.encodeWire(into: &w)
            } else {
                w.putU8(0)
            }
            return w.bytes
        case SyncDirectConstants.methodCounterIncrement:
            _ = try r.readU64()
            let key = try r.readStr()
            let delta = try r.readU64()
            let seq = state.withLock { s -> UInt64 in
                s.1 += 1
                s.3[key, default: 0] += Int64(delta)
                return s.1
            }
            try SyncOpId(peerId: 1, seq: seq).encodeWire(into: &w)
            return w.bytes
        case SyncDirectConstants.methodCounterValue:
            _ = try r.readU64()
            let key = try r.readStr()
            let total = state.withLock { $0.3[key, default: 0] }
            w.putI64(total)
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
struct SyncSwiftExampleMain {
    static func main() throws {
        NvServiceRegistry.shared.setDefaultTransport(LocalSyncTransport())

        // #region quickstart
        let sync = SyncClient()
        let room = try sync.createRoom("design-review")

        _ = try sync.setLww(room: room, key: "doc.title", value: .text("Launch Plan"), nowMs: 1_000)
        let title = try sync.getLww(room: room, key: "doc.title")
        precondition(title == .text("Launch Plan"))

        _ = try sync.counterIncrement(room: room, key: "votes", delta: 3)
        let votes = try sync.counterValue(room: room, key: "votes")
        precondition(votes == 3)
        // #endregion quickstart

        do {
            _ = try sync.createRoom("")
            print("expected InvalidArg for an empty room name")
            exit(EXIT_FAILURE)
        } catch DirectError.status(ModStatus.invalidArg.rawValue) {}

        print("Swift SyncClient example passed")
    }
}
