import Foundation
import NativeViewGesturesDirect
import NativeViewHost
import NativeViewHostAbi

private final class LocalGesturesTransport: NvServiceTransport, @unchecked Sendable {
    private let lock = NSLock()
    private var nextArena: UInt64 = 1
    private var nextTarget: UInt32 = 1
    private var arenas: Set<UInt64> = []

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == GesturesDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var w = WireWriter()
        switch methodId {
        case GesturesDirectConstants.methodCreateArena:
            var r = WireReader(request)
            _ = try r.readF32(); _ = try r.readF32(); try r.requireEnd()
            let id = lock.withLock { () -> UInt64 in
                let cur = nextArena; nextArena += 1; arenas.insert(cur); return cur
            }
            w.putU64(id)
            return w.bytes
        case GesturesDirectConstants.methodDestroyArena:
            var r = WireReader(request)
            let id = try r.readU64(); try r.requireEnd()
            let removed = lock.withLock { arenas.remove(id) != nil }
            guard removed else { throw DirectError.status(ModStatus.nullHandle.rawValue) }
            return []
        case GesturesDirectConstants.methodAddTarget:
            var r = WireReader(request)
            let id = try r.readU64()
            if try r.readBool() { _ = try r.readU32() }
            _ = try r.readU32()
            _ = try GestureSpecNode.decodeWire(from: &r)
            try r.requireEnd()
            let tid: UInt32? = lock.withLock {
                guard arenas.contains(id) else { return nil }
                let cur = nextTarget; nextTarget += 1; return cur
            }
            guard let tid else { throw DirectError.status(ModStatus.nullHandle.rawValue) }
            w.putU32(tid)
            return w.bytes
        case GesturesDirectConstants.methodOnPointer:
            var r = WireReader(request)
            let id = try r.readU64()
            let sample = try PointerInput.decodeWire(from: &r)
            try r.requireEnd()
            guard lock.withLock({ arenas.contains(id) }) else {
                throw DirectError.status(ModStatus.nullHandle.rawValue)
            }
            var outcomes: [GestureOutcome] = []
            if sample.phase == .up, let target = sample.hitTarget {
                outcomes.append(.tap(
                    target: target, slot: 0, phase: .end, x: sample.x, y: sample.y,
                    pointerCount: 1, timestampUs: sample.timestampUs, tapCount: 1,
                    pointerKind: sample.pointerKind, button: sample.button
                ))
            }
            try GestureStepResult(
                outcomes: outcomes, nextDemand: .idle,
                cancelledScroll: false, cancelledContextMenu: false, takenOverPointers: []
            ).encodeWire(into: &w)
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
struct GesturesSwiftExample {
    static func main() throws {
        NvServiceRegistry.shared.setDefaultTransport(LocalGesturesTransport())

        // #region quickstart
        let gestures = GesturesClient()

        let arena = try gestures.createArena(viewportW: 800, viewportH: 600)
        let filter = PointerFilter(pointerKindsMask: 7, buttonMask: 1, minPointers: 1, maxPointers: 10)
        let tap = GestureSpecNode.tap(
            config: TapConfig(count: 1, maxDurationMs: 0, maxDelayMs: 0, maxDistanceDp: 0, maxSpacingDp: 0, filter: filter),
            handleId: 0,
            relations: []
        )
        let target = try gestures.addTarget(arena: arena, parentTarget: nil, priority: .default, spec: tap)

        _ = try gestures.onPointer(
            arena: arena,
            sample: PointerInput(
                pointerKind: .touch, pointerId: 1, phase: .down, button: 0, buttons: 1,
                x: 120, y: 120, primary: true, modifiersMask: 0, timestampUs: 10_000,
                hitTarget: target, scrollPending: false
            )
        )
        let up = try gestures.onPointer(
            arena: arena,
            sample: PointerInput(
                pointerKind: .touch, pointerId: 1, phase: .up, button: 0, buttons: 0,
                x: 120, y: 120, primary: true, modifiersMask: 0, timestampUs: 40_000,
                hitTarget: target, scrollPending: false
            )
        )

        guard case .tap(_, _, .end, _, _, _, _, 1, _, _) = up.outcomes.first else {
            preconditionFailure("expected tap End outcome")
        }
        // #endregion quickstart

        print("Swift GesturesClient example passed")
    }
}
