import AppKit
import CNvAbi
import Foundation
import NativeViewDesktopMenuApple
import NativeViewHost
import SwiftUI

public struct ShowcaseEventEntry: Identifiable, Equatable, Sendable {
    public let id: Int
    public let event: DecodedDesktopMenuEvent
}

private final class EventSinkBridge: @unchecked Sendable {
    private let lock = NSLock()
    private var handler: (@Sendable (UInt32, [UInt8]) -> Void)?

    func setHandler(_ handler: (@Sendable (UInt32, [UInt8]) -> Void)?) {
        lock.lock()
        self.handler = handler
        lock.unlock()
    }

    func emit(eventId: UInt32, payload: [UInt8]) {
        lock.lock()
        let fn = handler
        lock.unlock()
        fn?(eventId, payload)
    }
}

private let showcaseDirectEmitFn: NvDirectEventSinkFn = { ctx, _, _, eventId, _, ptr, len in
    guard let ctx else { return ModStatus.invalidArg.rawValue }
    let bridge = Unmanaged<EventSinkBridge>.fromOpaque(ctx).takeUnretainedValue()
    let bytes: [UInt8] = (ptr != nil && len > 0) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
    bridge.emit(eventId: eventId, payload: bytes)
    return ModStatus.ok.rawValue
}

@MainActor
public final class DesktopMenuShowcaseController: ObservableObject {
    @Published public private(set) var capabilities: DesktopMenuCapabilities = DesktopMenuCapabilities()
    @Published public private(set) var appMenuInstalled: Bool = false
    @Published public private(set) var autoSaveChecked: Bool = true
    @Published public private(set) var exportEnabled: Bool = true
    @Published public private(set) var dirtySaveLabel: Bool = false
    @Published public private(set) var selectedZoomId: UInt32 = ShowcaseMenuIDs.zoom100Item
    @Published public private(set) var contextPinned: Bool = false

    @Published public private(set) var trayInstalled: Bool = false
    @Published public private(set) var trayVisible: Bool = true
    @Published public private(set) var trayMenuOnLeftClick: Bool = false
    @Published public private(set) var trayBadgeCount: Int = 0
    @Published public private(set) var trayTitle: String = "NV"
    @Published public private(set) var trayTooltip: String = "NativeView Desktop Menu Showcase"
    @Published public private(set) var trayAnchor: TrayAnchorRect?

    @Published public private(set) var statusMessage: String = "Ready"
    @Published public private(set) var lastError: String?
    @Published public private(set) var events: [ShowcaseEventEntry] = []

    public let applyToNSApp: Bool
    public let host: NvDesktopMenuAppleHost
    private let bridge: EventSinkBridge
    private let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)
    private var nextEventId: Int = 1
    private var nextContextRequestId: UInt64 = 1

    public init(applyToNSApp: Bool = false) {
        self.applyToNSApp = applyToNSApp
        let bridge = EventSinkBridge()
        self.bridge = bridge
        let sink = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(bridge).toOpaque(),
            emit_fn: showcaseDirectEmitFn
        )
        self.host = NvDesktopMenuAppleHost(eventSink: sink, applyToNSApp: applyToNSApp)

        bridge.setHandler { [weak self] eventId, payload in
            let decoded = DesktopMenuEventDecoder.decode(eventId: eventId, payload: payload)
            Task { @MainActor [weak self] in
                self?.record(decoded)
            }
        }
        refreshCapabilities()
    }

    deinit {
        bridge.setHandler(nil)
        host.shutdown()
    }

    public func refreshCapabilities() {
        do {
            capabilities = try host.capabilities(surface: surface)
            lastError = nil
        } catch {
            lastError = "capabilities failed: \(error)"
        }
    }

    public func installAppMenu() {
        do {
            let items = ShowcasePresets.appMenuItems(
                autoSaveChecked: autoSaveChecked,
                exportEnabled: exportEnabled,
                dirtySaveLabel: dirtySaveLabel,
                selectedZoomId: selectedZoomId
            )
            try host.setAppMenu(surface: surface, items: items)
            appMenuInstalled = true
            lastError = nil
            statusMessage = "Installed native app menu (\(items.count) items)"
        } catch {
            lastError = "setAppMenu failed: \(error)"
        }
    }

    public func toggleAutoSave() {
        guard ensureAppMenuInstalled() else { return }
        let next = !autoSaveChecked
        do {
            try host.updateItem(surface: surface, patch: MenuItemPatch(
                itemId: ShowcaseMenuIDs.autoSaveItem,
                label: nil,
                enabled: nil,
                checked: next
            ))
            autoSaveChecked = next
            lastError = nil
            statusMessage = "Patched Auto Save checked=\(next)"
        } catch {
            lastError = "updateItem(autoSave) failed: \(error)"
        }
    }

    public func toggleExportEnabled() {
        guard ensureAppMenuInstalled() else { return }
        let next = !exportEnabled
        do {
            try host.updateItem(surface: surface, patch: MenuItemPatch(
                itemId: ShowcaseMenuIDs.exportItem,
                label: nil,
                enabled: next,
                checked: nil
            ))
            exportEnabled = next
            lastError = nil
            statusMessage = "Patched Export Bundle enabled=\(next)"
        } catch {
            lastError = "updateItem(export) failed: \(error)"
        }
    }

    public func toggleDirtySaveLabel() {
        guard ensureAppMenuInstalled() else { return }
        let next = !dirtySaveLabel
        let label = next ? "Save*" : "Save"
        do {
            try host.updateItem(surface: surface, patch: MenuItemPatch(
                itemId: ShowcaseMenuIDs.saveItem,
                label: label,
                enabled: nil,
                checked: nil
            ))
            dirtySaveLabel = next
            lastError = nil
            statusMessage = "Patched Save label=\"\(label)\""
        } catch {
            lastError = "updateItem(save) failed: \(error)"
        }
    }

    public func selectZoom(_ zoomId: UInt32) {
        guard ensureAppMenuInstalled() else { return }
        do {
            for candidate in [ShowcaseMenuIDs.zoom100Item, ShowcaseMenuIDs.zoom125Item, ShowcaseMenuIDs.zoom150Item] {
                try host.updateItem(surface: surface, patch: MenuItemPatch(
                    itemId: candidate,
                    label: nil,
                    enabled: nil,
                    checked: candidate == zoomId
                ))
            }
            selectedZoomId = zoomId
            lastError = nil
            statusMessage = "Selected \(ShowcasePresets.itemName(for: zoomId))"
        } catch {
            lastError = "updateItem(zoom) failed: \(error)"
        }
    }

    public func openContextMenu(x: Float = 240, y: Float = 180) {
        let reqId = nextContextRequestId
        nextContextRequestId += 1
        do {
            let req = ContextMenuRequest(
                requestId: reqId,
                surfaceId: surface.surface_id,
                x: x,
                y: y,
                items: ShowcasePresets.contextMenuItems(pinned: contextPinned)
            )
            try host.showContextMenu(surface: surface, req: req)
            lastError = nil
            statusMessage = "Requested context menu #\(reqId) at (\(Int(x)), \(Int(y)))"
        } catch {
            lastError = "showContextMenu failed: \(error)"
        }
    }

    public func installTrayIcon(menuOnLeftClick: Bool? = nil) {
        let useLeftMenu = menuOnLeftClick ?? trayMenuOnLeftClick
        do {
            let spec = TrayIconSpec(
                trayId: ShowcaseMenuIDs.trayId,
                title: trayTitle,
                tooltip: trayTooltip,
                accessibleLabel: "NativeView Desktop Menu Showcase Tray",
                iconFrames: ShowcasePresets.retinaTrayFrames(),
                isTemplate: true,
                visible: true,
                menuOnLeftClick: useLeftMenu,
                menuItems: ShowcasePresets.trayMenuItems()
            )
            try host.setTrayIcon(surface: surface, spec: spec)
            trayInstalled = true
            trayVisible = true
            trayMenuOnLeftClick = useLeftMenu
            lastError = nil
            statusMessage = "Installed Retina 1x+2x tray icon (menuOnLeftClick=\(useLeftMenu))"
            refreshTrayAnchor()
        } catch {
            lastError = "setTrayIcon failed: \(error)"
        }
    }

    public func bumpTrayBadge() {
        guard trayInstalled else {
            lastError = "Install the tray icon first."
            return
        }
        let nextCount = trayBadgeCount + 1
        let nextTitle = "NV \(nextCount)"
        let nextTooltip = "NativeView Showcase (\(nextCount) pings)"
        do {
            try host.updateTrayIcon(surface: surface, patch: TrayIconPatch(
                trayId: ShowcaseMenuIDs.trayId,
                title: nextTitle,
                tooltip: nextTooltip,
                visible: nil
            ))
            trayBadgeCount = nextCount
            trayTitle = nextTitle
            trayTooltip = nextTooltip
            lastError = nil
            statusMessage = "Updated tray title to \"\(nextTitle)\""
        } catch {
            lastError = "updateTrayIcon failed: \(error)"
        }
    }

    public func toggleTrayVisibility() {
        guard trayInstalled else {
            lastError = "Install the tray icon first."
            return
        }
        let nextVisible = !trayVisible
        do {
            try host.updateTrayIcon(surface: surface, patch: TrayIconPatch(
                trayId: ShowcaseMenuIDs.trayId,
                title: nil,
                tooltip: nil,
                visible: nextVisible
            ))
            trayVisible = nextVisible
            lastError = nil
            statusMessage = "Updated tray visible=\(nextVisible)"
            refreshTrayAnchor()
        } catch {
            lastError = "updateTrayIcon(visible) failed: \(error)"
        }
    }

    public func refreshTrayAnchor() {
        guard trayInstalled else {
            trayAnchor = nil
            return
        }
        do {
            trayAnchor = try host.getTrayAnchorRect(surface: surface, trayId: ShowcaseMenuIDs.trayId)
            lastError = nil
        } catch {
            lastError = "getTrayAnchorRect failed: \(error)"
        }
    }

    public func removeTrayIcon() {
        do {
            try host.removeTrayIcon(surface: surface, trayId: ShowcaseMenuIDs.trayId)
            trayInstalled = false
            trayAnchor = nil
            lastError = nil
            statusMessage = "Removed tray icon"
        } catch {
            lastError = "removeTrayIcon failed: \(error)"
        }
    }

    /// Probes embedded-NUL rejection on menu item labels without mutating existing state.
    public func probeInvalidNulLabel() {
        do {
            try host.setAppMenu(surface: surface, items: [
                MenuItemSpec(id: 999, parentId: 0, kind: .action, label: "Bad\0Label", enabled: true),
            ])
            lastError = "Expected embedded-NUL label to fail, but call succeeded"
        } catch {
            lastError = "Rejected embedded-NUL label as expected: \(error)"
            statusMessage = "Validation probe passed"
        }
    }

    /// Probes embedded-NUL rejection on tray title updates without mutating existing state.
    public func probeInvalidTrayPatch() {
        do {
            try host.updateTrayIcon(surface: surface, patch: TrayIconPatch(
                trayId: ShowcaseMenuIDs.trayId,
                title: "NV\0Bad",
                tooltip: nil,
                visible: nil
            ))
            lastError = "Expected embedded-NUL tray title to fail, but call succeeded"
        } catch {
            lastError = "Rejected embedded-NUL tray patch as expected: \(error)"
            statusMessage = "Validation probe passed"
        }
    }

    public func resetDemoState() {
        autoSaveChecked = true
        exportEnabled = true
        dirtySaveLabel = false
        selectedZoomId = ShowcaseMenuIDs.zoom100Item
        contextPinned = false
        installAppMenu()
        if lastError == nil {
            statusMessage = "Reset demo flags and reinstalled app menu"
        }
    }

    public func clearEvents() {
        events.removeAll()
    }

    public func shutdown() {
        bridge.setHandler(nil)
        host.shutdown()
        trayInstalled = false
        trayAnchor = nil
        statusMessage = "Host shut down cleanly"
    }

    private func ensureAppMenuInstalled() -> Bool {
        if !appMenuInstalled {
            installAppMenu()
        }
        return appMenuInstalled
    }

    private func record(_ event: DecodedDesktopMenuEvent) {
        events.insert(ShowcaseEventEntry(id: nextEventId, event: event), at: 0)
        nextEventId += 1
        if events.count > 40 {
            events.removeLast(events.count - 40)
        }
        if case let .menuAction(_, _, itemId) = event {
            switch itemId {
            case ShowcaseMenuIDs.autoSaveItem:
                toggleAutoSave()
            case ShowcaseMenuIDs.zoom100Item,
                 ShowcaseMenuIDs.zoom125Item,
                 ShowcaseMenuIDs.zoom150Item:
                selectZoom(itemId)
            case ShowcaseMenuIDs.contextPinItem:
                contextPinned.toggle()
            case ShowcaseMenuIDs.contextResetItem:
                resetDemoState()
            case ShowcaseMenuIDs.trayShowItem:
                NSApplication.shared.activate(ignoringOtherApps: true)
                statusMessage = "Activated showcase app from tray"
            case ShowcaseMenuIDs.trayQuitItem:
                removeTrayIcon()
            default:
                break
            }
        }
    }
}
