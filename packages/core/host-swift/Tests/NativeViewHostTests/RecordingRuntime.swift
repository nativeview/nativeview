import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi

/// `SceneRuntime.api` with recording slots, for tests of `NvRuntimeSession`. C function pointers cannot
/// capture, so there is one global instance; `reset()` it in `setUp`.
final class RecordingRuntime: @unchecked Sendable {
    static let shared = RecordingRuntime()
    static let ok = Int32(NV_RUNTIME_OK.rawValue)

    struct Log {
        var creates = 0, destroys = 0, acquires = 0, releases = 0
        var tickChanged = true
        /// Status the next fallible slot returns instead of OK.
        var failNext: Int32?
        /// Status every callback clear returns, as after a wrong-thread teardown.
        var failClears: Int32?
        var lastError = ""
        var schema = NV_RUNTIME_SCHEMA_HASH
        var tickOutcome = NvTickOutcome()
        var ticks: [(dt: Float, nowMs: UInt64)] = []
        var dispatchChanged: UInt32 = 0, disposition: UInt32 = 0
        var gestureSettings: [NvGestureSettings?] = []
        var props: [DynamicValue] = []
        var loads: [(path: String, carry: UInt32)] = []
        var paired: (uri: String, token: String)?
        var state: [UInt8] = [], restored: [UInt8] = [], patches: [[UInt8]] = []
        var resources: [UInt32: (kind: UInt64, bytes: UnsafeBufferPointer<UInt8>)] = [:]
        var wake: (fn: NvRuntimeWakeFn?, ctx: UnsafeMutableRawPointer?) = (nil, nil)
        var intrinsic: (fn: NvRuntimeIntrinsicSizeInvalidatedFn?, ctx: UnsafeMutableRawPointer?) = (nil, nil)
        var measurer: (fn: NvRuntimeMeasureParagraphFn?, hit: NvRuntimeHitTestParagraphFn?, ctx: UnsafeMutableRawPointer?) = (nil, nil, nil)
        var leaves: [UInt64: (fn: NvRuntimeMeasureLeafFn, ctx: UnsafeMutableRawPointer?)] = [:]
        var measured: [(constraints: NvSizeConstraints, flags: UInt32)] = []
        var frame0Status = Int32(NV_RUNTIME_NOT_FOUND.rawValue)
        var frame0: [(path: String, build: UInt64, env: UInt64)] = []
        var hostCallbacks: [Bool] = []
        var completed: [(id: UInt64, status: Int32, bytes: [UInt8])] = []
        var pushed: [(service: UInt32, event: UInt32, bytes: [UInt8])] = []
        var channels: [(id: UInt32, flags: UInt32, bytes: [UInt8])] = []

        mutating func status() -> Int32 {
            defer { failNext = nil }
            return failNext ?? ok
        }

        mutating func swapStatus(clearing: Bool) -> Int32 { (clearing ? failClears : nil) ?? status() }
    }

    var log = Log()

    func reset() { log = Log() }

    static func text(_ s: NvStrSlice) -> String {
        String(decoding: UnsafeBufferPointer(start: s.ptr, count: s.len), as: UTF8.self)
    }

    static func bytes(_ s: NvBufferSlice) -> [UInt8] { Array(UnsafeBufferPointer(start: s.ptr, count: s.len)) }

    /// `edit` on a copy of `api` that lives for `body`.
    static func withApi(_ edit: (inout NvRuntimeApi) -> Void, _ body: (UnsafePointer<NvRuntimeApi>) throws -> Void) rethrows {
        var copy = api.pointee
        edit(&copy)
        try withUnsafePointer(to: copy, body)
    }

    nonisolated(unsafe) static let api: UnsafePointer<NvRuntimeApi> = {
        var a = SceneRuntime.api.pointee
        a.create = { _ in
            shared.log.creates += 1
            return UnsafeMutableRawPointer(bitPattern: 0x1000)
        }
        a.destroy = { _ in shared.log.destroys += 1 }
        a.last_error = { out, cap in
            let message = Array(shared.log.lastError.utf8)
            if let out, cap > 0 {
                let n = min(cap - 1, message.count)
                for i in 0..<n { out[i] = message[i] }
                out[n] = 0
            }
            return message.count
        }
        a.tick = { _, _, changed in
            changed?.pointee = shared.log.tickChanged ? 1 : 0
            return shared.log.status()
        }
        a.tick_ex = { _, dt, now, out in
            shared.log.ticks.append((dt, now))
            out?.pointee = shared.log.tickOutcome
            return shared.log.status()
        }
        a.dispatch_events_ex = { _, _, changed, disposition in
            changed?.pointee = shared.log.dispatchChanged
            disposition?.pointee = shared.log.disposition
            return shared.log.status()
        }
        a.set_gesture_settings = { _, settings in
            shared.log.gestureSettings.append(settings?.pointee)
            return shared.log.status()
        }
        a.set_props = { _, entries, count, changed in
            let map = NvValueTree().map(UnsafeBufferPointer(start: entries, count: Int(count)))
            if let bytes = try? reencoded(map), let value = try? DynamicValue(bytes: bytes) { shared.log.props.append(value) }
            changed?.pointee = 1
            return shared.log.status()
        }
        a.load_app_module = { _, path, carry in
            shared.log.loads.append((text(path), carry))
            return shared.log.status()
        }
        a.pair_connect = { _, uri, token in
            shared.log.paired = (text(uri), text(token))
            return shared.log.status()
        }
        a.pair_disconnect = { _ in shared.log.paired = nil; return ok }
        a.pair_is_connected = { _ in shared.log.paired == nil ? 0 : 1 }
        a.apply_hot_patch = { _, patch, changed in
            shared.log.patches.append(bytes(patch))
            changed?.pointee = 1
            return ok
        }
        a.snapshot_state = { _, out in
            out?.pointee = shared.log.state.withUnsafeBufferPointer { NvBufferSlice(ptr: $0.baseAddress, len: $0.count) }
            return ok
        }
        a.restore_state = { _, state in shared.log.restored = bytes(state); return ok }
        a.scene_acquire = { _, out in
            shared.log.acquires += 1
            let writer = SceneWriter()
            writer.addNode(rect: CGRect(x: 0, y: 0, width: 10, height: 10))
            published = writer.publish()
            out?.pointee = published!.view
            out?.pointee.schema_hash = shared.log.schema
            return ok
        }
        a.scene_release = { _ in shared.log.releases += 1; return ok }
        a.resource_payload = { _, id, kind, out in
            guard shared.log.acquires > shared.log.releases else { return Int32(NV_RUNTIME_INVALID_ARG.rawValue) }
            guard let resource = shared.log.resources[id] else { return Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
            kind?.pointee = resource.kind
            out?.pointee = NvBufferSlice(ptr: resource.bytes.baseAddress, len: resource.bytes.count)
            return ok
        }
        a.set_wake_callback = { _, fn, ctx in
            let status = shared.log.swapStatus(clearing: fn == nil)
            if status == ok { shared.log.wake = (fn, ctx) }
            return status
        }
        a.set_intrinsic_size_invalidated_callback = { _, fn, ctx in
            let status = shared.log.swapStatus(clearing: fn == nil)
            if status == ok { shared.log.intrinsic = (fn, ctx) }
            return status
        }
        a.set_paragraph_measurer = { _, fn, hit, ctx in
            let status = shared.log.swapStatus(clearing: fn == nil)
            if status == ok { shared.log.measurer = (fn, hit, ctx) }
            return status
        }
        a.set_leaf_measurer = { _, key, fn, ctx in
            let status = shared.log.swapStatus(clearing: fn == nil)
            if status == ok { shared.log.leaves[key] = fn.map { ($0, ctx) } }
            return status
        }
        a.measure_surface = { _, constraints, flags, out in
            if let constraints { shared.log.measured.append((constraints.pointee, flags)) }
            out?.pointee = NvSurfaceMeasure(width: 120, height: 40, first_baseline: 28, last_baseline: 36)
            return shared.log.status()
        }
        a.save_frame0_file = { _, path, build, env in
            shared.log.frame0.append((text(path), build, env))
            return shared.log.status()
        }
        a.boot_frame0_file = { _, path, build, env in
            shared.log.frame0.append((text(path), build, env))
            return shared.log.failNext == nil ? shared.log.frame0Status : shared.log.status()
        }
        a.boot_frame0_bytes = { _, envelope, build, env in
            shared.log.frame0.append(("\(envelope.len) bytes", build, env))
            return shared.log.failNext == nil ? shared.log.frame0Status : shared.log.status()
        }
        a.set_host_callbacks = { _, callbacks in shared.log.hostCallbacks.append(callbacks != nil); return ok }
        a.complete_host_request = { _, id, status, payload in shared.log.completed.append((id, status, bytes(payload))); return ok }
        a.push_host_event = { _, service, event, payload in shared.log.pushed.append((service, event, bytes(payload))); return ok }
        a.publish_host_channel = { _, id, flags, payload in shared.log.channels.append((id, flags, bytes(payload))); return ok }
        let p = UnsafeMutablePointer<NvRuntimeApi>.allocate(capacity: 1)
        p.initialize(to: a)
        return UnsafePointer(p)
    }()

    /// The scene lent by the last `scene_acquire`.
    nonisolated(unsafe) private static var published: PublishedScene?
}
