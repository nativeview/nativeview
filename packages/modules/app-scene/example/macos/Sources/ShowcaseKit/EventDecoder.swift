import Foundation
import NativeViewAppSceneApple
import NativeViewHost

public enum DecodedAppSceneEvent: Equatable, Sendable {
    case surfaceLifecycle(surfaceId: UInt32, kind: SurfaceLifecycleKind)
    case surfaceBoundsChanged(SurfaceBoundsUpdate)
    case surfaceStateChanged(surfaceId: UInt32, state: SceneState)
    case displaysChanged([DisplayInfo])
    case presenceChanged(AppPresence)
    case decodeError(eventId: UInt32, detail: String)
    case unknown(eventId: UInt32)

    public var summary: String {
        switch self {
        case let .surfaceLifecycle(surfaceId, kind):
            return "surfaceLifecycle(sid=\(surfaceId), kind=\(ShowcasePresets.lifecycleLabel(kind)))"
        case let .surfaceBoundsChanged(update):
            return "surfaceBoundsChanged(sid=\(update.surfaceId), "
                + "\(Int(update.x)),\(Int(update.y)) \(Int(update.width))x\(Int(update.height)) "
                + "@\(String(format: "%.1f", update.scaleFactor))x)"
        case let .surfaceStateChanged(surfaceId, state):
            return "surfaceStateChanged(sid=\(surfaceId), state=\(ShowcasePresets.sceneStateLabel(state)))"
        case let .displaysChanged(displays):
            let desc = displays.map { d in
                "#\(d.displayId) \(Int(d.boundsWidth))x\(Int(d.boundsHeight)) @\(String(format: "%.1f", d.scaleFactor))x"
                    + (d.isPrimary ? " primary" : "")
            }.joined(separator: ", ")
            return "displaysChanged(count=\(displays.count)\(desc.isEmpty ? "" : " [\(desc)]"))"
        case let .presenceChanged(presence):
            return "presenceChanged(\(ShowcasePresets.presenceLabel(presence)))"
        case let .decodeError(eventId, detail):
            return "decodeError(eventId=\(eventId), detail=\(detail))"
        case let .unknown(eventId):
            return "unknown(eventId=\(eventId))"
        }
    }
}

public enum AppSceneEventDecoder {
    public static func decode(eventId: UInt32, payload: [UInt8]) -> DecodedAppSceneEvent {
        var reader = WireReader(payload)
        do {
            let decoded: DecodedAppSceneEvent
            switch eventId {
            case AppSceneDirectConstants.event_surfaceLifecycle:
                let ev = try AppSceneSurfaceLifecycleEvent.decodeWire(from: &reader)
                decoded = .surfaceLifecycle(surfaceId: ev.surfaceId, kind: ev.kind)
            case AppSceneDirectConstants.event_surfaceBoundsChanged:
                let ev = try AppSceneSurfaceBoundsChangedEvent.decodeWire(from: &reader)
                decoded = .surfaceBoundsChanged(ev.update)
            case AppSceneDirectConstants.event_surfaceStateChanged:
                let ev = try AppSceneSurfaceStateChangedEvent.decodeWire(from: &reader)
                decoded = .surfaceStateChanged(surfaceId: ev.surfaceId, state: ev.state)
            case AppSceneDirectConstants.event_displaysChanged:
                let ev = try AppSceneDisplaysChangedEvent.decodeWire(from: &reader)
                decoded = .displaysChanged(ev.displays)
            case AppSceneDirectConstants.event_presenceChanged:
                let ev = try AppScenePresenceChangedEvent.decodeWire(from: &reader)
                decoded = .presenceChanged(ev.presence)
            default:
                return .unknown(eventId: eventId)
            }
            try reader.requireEnd()
            return decoded
        } catch {
            return .decodeError(eventId: eventId, detail: String(describing: error))
        }
    }
}
