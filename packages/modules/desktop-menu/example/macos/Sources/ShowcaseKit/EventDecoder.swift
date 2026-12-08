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
            switch eventId {
            case DesktopMenuDirectConstants.event_menuAction:
                let sourceRaw = try reader.readU8()
                let surfaceId = try reader.readU32()
                let itemId = try reader.readU32()
                guard let source = MenuEventSource(rawValue: sourceRaw) else {
                    return .unknown(eventId: eventId)
                }
                return .menuAction(source: source, surfaceId: surfaceId, itemId: itemId)
            case DesktopMenuDirectConstants.event_contextMenuClosed:
                let requestId = try reader.readU64()
                return .contextMenuClosed(requestId: requestId)
            case DesktopMenuDirectConstants.event_trayActivated:
                let trayId = try reader.readU32()
                let triggerRaw = try reader.readU8()
                let anchor = try TrayAnchorRect.decodeWire(from: &reader)
                guard let trigger = TrayTrigger(rawValue: triggerRaw) else {
                    return .unknown(eventId: eventId)
                }
                return .trayActivated(trayId: trayId, trigger: trigger, anchor: anchor)
            case DesktopMenuDirectConstants.event_trayAvailabilityChanged:
                let available = try reader.readBool()
                return .trayAvailabilityChanged(available: available)
            default:
                return .unknown(eventId: eventId)
            }
        } catch {
            return .unknown(eventId: eventId)
        }
    }
}
