import Foundation
import NativeViewDesktopMenuApple
import NativeViewHost

public enum DecodedDesktopMenuEvent: Equatable, Sendable {
    case menuAction(source: MenuEventSource, surfaceId: UInt32, itemId: UInt32)
    case contextMenuClosed(requestId: UInt64)
    case trayActivated(trayId: UInt32, trigger: TrayTrigger, anchor: TrayAnchorRect)
    case trayAvailabilityChanged(available: Bool)
    case unknown(eventId: UInt32)

    public var summary: String {
        switch self {
        case let .menuAction(source, surfaceId, itemId):
            return "menuAction(source=\(sourceLabel(source)), surface=\(surfaceId), item=\(ShowcasePresets.itemName(for: itemId)) [#\(itemId)])"
        case let .contextMenuClosed(requestId):
            return "contextMenuClosed(requestId=\(requestId))"
        case let .trayActivated(trayId, trigger, anchor):
            return "trayActivated(trayId=\(trayId), trigger=\(triggerLabel(trigger)), anchor=(\(Int(anchor.x)), \(Int(anchor.y)), \(Int(anchor.width))x\(Int(anchor.height)), exact=\(anchor.isExact)))"
        case let .trayAvailabilityChanged(available):
            return "trayAvailabilityChanged(available=\(available))"
        case let .unknown(eventId):
            return "unknown(eventId=\(eventId))"
        }
    }

    private func sourceLabel(_ source: MenuEventSource) -> String {
        switch source {
        case .appMenuBar: return "appMenuBar"
        case .windowMenuBar: return "windowMenuBar"
        case .contextMenu: return "contextMenu"
        case .trayMenu: return "trayMenu"
        }
    }

    private func triggerLabel(_ trigger: TrayTrigger) -> String {
        switch trigger {
        case .leftClick: return "leftClick"
        case .doubleClick: return "doubleClick"
        case .rightClick: return "rightClick"
        case .middleClick: return "middleClick"
        }
    }
}

public enum DesktopMenuEventDecoder {
    public static func decode(eventId: UInt32, payload: [UInt8]) -> DecodedDesktopMenuEvent {
        var reader = WireReader(payload)
        do {
            let decoded: DecodedDesktopMenuEvent
            switch eventId {
            case DesktopMenuDirectConstants.event_menuAction:
                let ev = try DesktopMenuMenuActionEvent.decodeWire(from: &reader)
                decoded = .menuAction(source: ev.source, surfaceId: ev.surfaceId, itemId: ev.itemId)
            case DesktopMenuDirectConstants.event_contextMenuClosed:
                let ev = try DesktopMenuContextMenuClosedEvent.decodeWire(from: &reader)
                decoded = .contextMenuClosed(requestId: ev.requestId)
            case DesktopMenuDirectConstants.event_trayActivated:
                let ev = try DesktopMenuTrayActivatedEvent.decodeWire(from: &reader)
                decoded = .trayActivated(trayId: ev.trayId, trigger: ev.trigger, anchor: ev.anchor)
            case DesktopMenuDirectConstants.event_trayAvailabilityChanged:
                let ev = try DesktopMenuTrayAvailabilityChangedEvent.decodeWire(from: &reader)
                decoded = .trayAvailabilityChanged(available: ev.available)
            default:
                return .unknown(eventId: eventId)
            }
            try reader.requireEnd()
            return decoded
        } catch {
            return .unknown(eventId: eventId)
        }
    }
}
