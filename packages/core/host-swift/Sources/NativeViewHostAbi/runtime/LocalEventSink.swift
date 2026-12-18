/// Bridges `NvLocalEventHub` to a C `NvDirectEventSink` so Apple Direct-FFI hosts
/// (`AppleSystemEnvHost`, etc.) can push events directly into the in-process hub without a runtime.

import CNvAbi
import Foundation
import NativeViewHost

private final class _LocalSinkRegistry: Sendable {
    static let shared = _LocalSinkRegistry()

    private struct WeakHub: @unchecked Sendable {
        weak var hub: NvLocalEventHub?
    }

    private struct State {
        var nextId: UInt = 1
        var hubs: [UInt: WeakHub] = [:]
        var byObject: [ObjectIdentifier: UInt] = [:]
    }

    private let state = NvLockedState(State())

    func token(for hub: NvLocalEventHub) -> UInt {
        let oid = ObjectIdentifier(hub)
        return state.withLock { s in
            if let existing = s.byObject[oid], s.hubs[existing]?.hub === hub {
                return existing
            }
            var id = s.nextId
            s.nextId &+= 1
            if id == 0 { id = 1; s.nextId = 2 }
            s.hubs[id] = WeakHub(hub: hub)
            s.byObject[oid] = id
            return id
        }
    }

    func lookup(_ raw: UnsafeMutableRawPointer?) -> NvLocalEventHub? {
        guard let raw else { return nil }
        let id = UInt(bitPattern: raw)
        return state.withLock { s in
            guard let entry = s.hubs[id] else { return nil }
            guard let hub = entry.hub else {
                s.hubs.removeValue(forKey: id)
                return nil
            }
            return hub
        }
    }
}

private func _nvLocalEventSinkEmit(
    _ ctx: UnsafeMutableRawPointer?,
    _ target: NvSurfaceToken,
    _ serviceId: UInt32,
    _ eventId: UInt32,
    _ flags: UInt32,
    _ ptr: UnsafePointer<UInt8>?,
    _ len: Int
) -> Int32 {
    _ = target
    guard let hub = _LocalSinkRegistry.shared.lookup(ctx) else {
        return ModStatus.ok.rawValue
    }
    let bytes: [UInt8] = (len > 0 && ptr != nil)
        ? Array(UnsafeBufferPointer(start: ptr!, count: len))
        : []
    hub.emit(serviceId: serviceId, eventId: eventId, flags: flags, payload: bytes)
    return ModStatus.ok.rawValue
}

public extension NvLocalEventHub {
    /// Returns a C `NvDirectEventSink` that delivers emitted events directly into `self`.
    var directEventSink: NvDirectEventSink {
        let id = _LocalSinkRegistry.shared.token(for: self)
        return NvDirectEventSink(
            sink_ctx: UnsafeMutableRawPointer(bitPattern: id),
            emit_fn: _nvLocalEventSinkEmit
        )
    }
}
