import CNveAbi
import Foundation
import NveHost

#if os(macOS)
import AppKit
#endif

/// Ingress validation matching `packages/modules/desktop-menu/src/validate.rs`.
public enum DesktopMenuValidator {
    public static let maxItems = 2048
    public static let maxDepth = 16
    public static let maxTrayIconDim: UInt32 = 256

    public static func validateMenuItems(_ items: [MenuItemSpec]) throws {
        guard items.count <= maxItems else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        var seen: [UInt32: (depth: Int, isSubmenu: Bool)] = [:]
        seen.reserveCapacity(items.count)
        for item in items {
            guard item.id != 0 else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            let depth: Int
            if item.parentId == 0 {
                depth = 1
            } else {
                guard let parent = seen[item.parentId], parent.isSubmenu else {
                    throw DirectError.status(ModStatus.invalidArg.rawValue)
                }
                depth = parent.depth + 1
                guard depth <= maxDepth else {
                    throw DirectError.status(ModStatus.invalidArg.rawValue)
                }
            }
            guard seen[item.id] == nil else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            seen[item.id] = (depth: depth, isSubmenu: item.kind == .submenu)
        }
    }

    public static func validatePatch(_ patch: MenuItemPatch) throws {
        guard patch.itemId != 0 else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }

    public static func validateContextMenu(_ req: ContextMenuRequest) throws {
        guard req.requestId != 0, req.x.isFinite, req.y.isFinite else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        try validateMenuItems(req.items)
    }

    public static func validateTrayIcon(_ spec: TrayIconSpec) throws {
        guard spec.trayId != 0 else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if spec.iconRgba.isEmpty {
            guard spec.iconWidth == 0 && spec.iconHeight == 0 else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
        } else {
            guard spec.iconWidth > 0, spec.iconHeight > 0,
                  spec.iconWidth <= maxTrayIconDim, spec.iconHeight <= maxTrayIconDim
            else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            let expected = UInt64(spec.iconWidth) * UInt64(spec.iconHeight) * 4
            guard UInt64(spec.iconRgba.count) == expected else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
        }
        try validateMenuItems(spec.menuItems)
    }

    public static func validateTrayId(_ trayId: UInt32) throws {
        guard trayId != 0 else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }
}

#if os(macOS)
private struct SendableEventSink: @unchecked Sendable {
    let raw: NveDirectEventSink
}

private struct SendableStatusItems: @unchecked Sendable {
    let items: [NSStatusItem]
}

private struct SwiftMenuItemMeta {
    let source: MenuEventSource
    let windowId: UInt64
    let itemId: UInt32
    let kind: MenuItemKind
    let radioGroup: UInt16
    weak var parentMenu: NSMenu?
}

@MainActor
private final class SwiftMenuTarget: NSObject {
    var eventSink: NveDirectEventSink
    var targetSurface: NveSurfaceToken = NveSurfaceToken(surface_id: 0, reload_gen: 0)
    var itemMeta: [ObjectIdentifier: SwiftMenuItemMeta] = [:]

    init(eventSink: NveDirectEventSink) {
        self.eventSink = eventSink
    }

    @objc func onMenuItem(_ sender: NSMenuItem) {
        guard let meta = itemMeta[ObjectIdentifier(sender)] else { return }
        if meta.kind == .checkbox {
            sender.state = sender.state == .on ? .off : .on
        } else if meta.kind == .radio, meta.radioGroup != 0, let parent = meta.parentMenu {
            for sibling in parent.items {
                if let sm = itemMeta[ObjectIdentifier(sibling)],
                   sm.kind == .radio,
                   sm.radioGroup == meta.radioGroup
                {
                    sibling.state = (sibling === sender) ? .on : .off
                }
            }
        }
        _ = DesktopMenuHostRegistration.emitMenuAction(
            sink: eventSink,
            target: targetSurface,
            source: meta.source,
            windowId: meta.windowId,
            itemId: meta.itemId
        )
    }

    @objc func onTrayButton(_ sender: NSStatusBarButton) {
        let trayId = UInt32(max(0, sender.tag))
        guard trayId != 0 else { return }
        var trigger: TrayTrigger = .leftClick
        var x: Float = 0
        var y: Float = 0
        if let ev = NSApp?.currentEvent {
            if ev.type == .rightMouseUp || ev.type == .rightMouseDown {
                trigger = .rightClick
            } else if ev.clickCount >= 2 {
                trigger = .doubleClick
            }
            x = Float(ev.locationInWindow.x)
            y = Float(ev.locationInWindow.y)
        }
        _ = DesktopMenuHostRegistration.emitTrayActivated(
            sink: eventSink,
            target: targetSurface,
            trayId: trayId,
            trigger: trigger,
            x: x,
            y: y
        )
    }
}

private func parseMacAccelerator(_ spec: String) -> (String, NSEvent.ModifierFlags) {
    let trimmed = spec.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return ("", []) }
    var mods: NSEvent.ModifierFlags = []
    let explicitPlus = trimmed == "+" || trimmed.hasSuffix("++")
    let prefix = trimmed == "+" ? "" : (explicitPlus ? String(trimmed.dropLast(2)) : trimmed)
    let parts = prefix.isEmpty ? [] : prefix.split(separator: "+", omittingEmptySubsequences: false)
    var keyToken = explicitPlus ? "+" : ""
    for (idx, raw) in parts.enumerated() {
        let tok = raw.trimmingCharacters(in: .whitespaces)
        if !explicitPlus && idx == parts.count - 1 {
            keyToken = tok.uppercased()
        } else {
            switch tok.lowercased() {
            case "cmdorctrl", "commandorcontrol", "cmd", "command", "meta", "super":
                mods.insert(.command)
            case "ctrl", "control":
                mods.insert(.control)
            case "shift":
                mods.insert(.shift)
            case "alt", "option":
                mods.insert(.option)
            default:
                return ("", [])
            }
        }
    }
    if keyToken.count == 1 {
        return (keyToken.lowercased(), mods)
    }
    switch keyToken {
    case "ENTER", "RETURN": return ("\r", mods)
    case "ESCAPE", "ESC": return ("\u{001B}", mods)
    case "TAB": return ("\t", mods)
    case "SPACE": return (" ", mods)
    case "BACKSPACE": return ("\u{0008}", mods)
    case "DELETE", "DEL": return (String(UnicodeScalar(NSDeleteFunctionKey)!), mods)
    case "UP", "ARROWUP": return (String(UnicodeScalar(NSUpArrowFunctionKey)!), mods)
    case "DOWN", "ARROWDOWN": return (String(UnicodeScalar(NSDownArrowFunctionKey)!), mods)
    case "LEFT", "ARROWLEFT": return (String(UnicodeScalar(NSLeftArrowFunctionKey)!), mods)
    case "RIGHT", "ARROWRIGHT": return (String(UnicodeScalar(NSRightArrowFunctionKey)!), mods)
    default: return ("", [])
    }
}

private func predefinedMacBinding(_ role: PredefinedMenuRole) -> (String, String, NSEvent.ModifierFlags, Selector?) {
    switch role {
    case .about: return ("About", "", [], #selector(NSApplication.orderFrontStandardAboutPanel(_:)))
    case .hide: return ("Hide", "h", .command, #selector(NSApplication.hide(_:)))
    case .hideOthers: return ("Hide Others", "h", [.command, .option], #selector(NSApplication.hideOtherApplications(_:)))
    case .showAll: return ("Show All", "", [], #selector(NSApplication.unhideAllApplications(_:)))
    case .quit: return ("Quit", "q", .command, #selector(NSApplication.terminate(_:)))
    case .undo: return ("Undo", "z", .command, Selector(("undo:")))
    case .redo: return ("Redo", "z", [.command, .shift], Selector(("redo:")))
    case .cut: return ("Cut", "x", .command, #selector(NSText.cut(_:)))
    case .copy: return ("Copy", "c", .command, #selector(NSText.copy(_:)))
    case .paste: return ("Paste", "v", .command, #selector(NSText.paste(_:)))
    case .selectAll: return ("Select All", "a", .command, #selector(NSText.selectAll(_:)))
    case .minimize: return ("Minimize", "m", .command, #selector(NSWindow.performMiniaturize(_:)))
    case .zoom: return ("Zoom", "", [], #selector(NSWindow.performZoom(_:)))
    case .fullScreen: return ("Toggle Full Screen", "f", [.command, .control], #selector(NSWindow.toggleFullScreen(_:)))
    case .closeWindow: return ("Close Window", "w", .command, #selector(NSWindow.performClose(_:)))
    case .none: return ("", "", [], nil)
    }
}

private func makeMacRgbaImage(width: UInt32, height: UInt32, rgba: [UInt8], isTemplate: Bool) -> NSImage? {
    guard !rgba.isEmpty, width > 0, height > 0 else { return nil }
    guard let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil,
        pixelsWide: Int(width),
        pixelsHigh: Int(height),
        bitsPerSample: 8,
        samplesPerPixel: 4,
        hasAlpha: true,
        isPlanar: false,
        colorSpaceName: .calibratedRGB,
        bytesPerRow: Int(width) * 4,
        bitsPerPixel: 32
    ), let dst = rep.bitmapData else {
        return nil
    }
    rgba.withUnsafeBytes { raw in
        if let src = raw.baseAddress {
            memcpy(dst, src, rgba.count)
        }
    }
    let image = NSImage(size: NSSize(width: CGFloat(width), height: CGFloat(height)))
    image.addRepresentation(rep)
    image.isTemplate = isTemplate
    return image
}
#endif

/// Swift 6 `HybridDesktopMenuHost` leaf for `hosts/swiftui-kit`:
/// - macOS: real AppKit `NSMenu`, non-blocking `popUp(positioning:at:in:)`, and `NSStatusItem`.
/// - iOS/tvOS/watchOS/visionOS: honest all-false capabilities so `nve-ui` renders fallback menus.
public final class NveDesktopMenuAppleHost: HybridDesktopMenuHost, @unchecked Sendable {
    #if os(macOS)
    private let applyToNSApp: Bool
    private var appMenu: NSMenu?
    private var appItemsById: [UInt32: NSMenuItem] = [:]
    private var trayItems: [UInt32: (statusItem: NSStatusItem, itemsById: [UInt32: NSMenuItem])] = [:]
    private var target: SwiftMenuTarget?
    private var eventSink: NveDirectEventSink
    #endif

    public init(eventSink: NveDirectEventSink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil), applyToNSApp: Bool = true) {
        #if os(macOS)
        self.applyToNSApp = applyToNSApp
        self.eventSink = eventSink
        #else
        _ = eventSink
        _ = applyToNSApp
        #endif
    }

    deinit {
        #if os(macOS)
        let statusItems = trayItems.values.map(\.statusItem)
        trayItems.removeAll()
        appItemsById.removeAll()
        appMenu = nil
        if !statusItems.isEmpty {
            let boxed = SendableStatusItems(items: statusItems)
            if Thread.isMainThread {
                MainActor.assumeIsolated {
                    for item in boxed.items {
                        NSStatusBar.system.removeStatusItem(item)
                    }
                }
            } else {
                DispatchQueue.main.async {
                    for item in boxed.items {
                        NSStatusBar.system.removeStatusItem(item)
                    }
                }
            }
        }
        #endif
    }

    public func setEventSink(_ sink: NveDirectEventSink) {
        #if os(macOS)
        let boxed = SendableEventSink(raw: sink)
        runOnMain {
            self.eventSink = boxed.raw
            self.target?.eventSink = boxed.raw
        }
        #else
        _ = sink
        #endif
    }

    public func capabilities(surface: NveSurfaceToken) throws -> DesktopMenuCapabilities {
        _ = surface
        #if os(macOS)
        return DesktopMenuCapabilities(
            hasAppMenuBar: true,
            hasWindowMenuBar: false,
            hasNativeContextMenu: true,
            hasSystemTray: true
        )
        #else
        return DesktopMenuCapabilities(
            hasAppMenuBar: false,
            hasWindowMenuBar: false,
            hasNativeContextMenu: false,
            hasSystemTray: false
        )
        #endif
    }

    public func setAppMenu(surface: NveSurfaceToken, items: [MenuItemSpec]) throws {
        _ = surface
        try DesktopMenuValidator.validateMenuItems(items)
        #if os(macOS)
        try runOnMain {
            let tgt = self.ensureTargetOnMain()
            for item in self.appItemsById.values {
                tgt.itemMeta.removeValue(forKey: ObjectIdentifier(item))
            }
            let (menu, byId) = try self.buildMenuOnMain(items: items, source: .appMenuBar, windowId: 0, target: tgt)
            self.appMenu = menu
            self.appItemsById = byId
            if self.applyToNSApp, let app = NSApp {
                app.mainMenu = menu
            }
        }
        #else
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public func setWindowMenu(surface: NveSurfaceToken, windowId: UInt64, items: [MenuItemSpec]) throws {
        _ = surface
        _ = windowId
        try DesktopMenuValidator.validateMenuItems(items)
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    public func updateItem(surface: NveSurfaceToken, patch: MenuItemPatch) throws {
        _ = surface
        try DesktopMenuValidator.validatePatch(patch)
        #if os(macOS)
        try runOnMain {
            guard let item = self.findItemOnMain(patch.itemId) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            if let label = patch.label { item.title = label }
            if let enabled = patch.enabled { item.isEnabled = enabled }
            if let checked = patch.checked { item.state = checked ? .on : .off }
        }
        #else
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public func showContextMenu(surface: NveSurfaceToken, req: ContextMenuRequest) throws {
        try DesktopMenuValidator.validateContextMenu(req)
        #if os(macOS)
        let boxedSink = SendableEventSink(raw: self.eventSink)
        let reqCopy = req
        DispatchQueue.main.async {
            MainActor.assumeIsolated {
                let sink = boxedSink.raw
                let localTarget = SwiftMenuTarget(eventSink: sink)
                localTarget.targetSurface = surface
                guard let (menu, _) = try? self.buildMenuOnMain(
                    items: reqCopy.items,
                    source: .contextMenu,
                    windowId: reqCopy.windowId,
                    target: localTarget
                ) else {
                    _ = DesktopMenuHostRegistration.emitContextMenuClosed(sink: sink, target: surface, requestId: reqCopy.requestId)
                    return
                }
                let view = NSApp?.keyWindow?.contentView
                var pt = NSPoint(x: CGFloat(reqCopy.x), y: CGFloat(reqCopy.y))
                if let view, !view.isFlipped {
                    pt.y = max(0, view.bounds.height - pt.y)
                }
                _ = menu.popUp(positioning: nil, at: pt, in: view)
                _ = DesktopMenuHostRegistration.emitContextMenuClosed(sink: sink, target: surface, requestId: reqCopy.requestId)
            }
        }
        #else
        _ = surface
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public func setTrayIcon(surface: NveSurfaceToken, spec: TrayIconSpec) throws {
        _ = surface
        try DesktopMenuValidator.validateTrayIcon(spec)
        #if os(macOS)
        try runOnMain {
            let tgt = self.ensureTargetOnMain()
            let statusItem: NSStatusItem
            if let existing = self.trayItems[spec.trayId] {
                for item in existing.itemsById.values {
                    tgt.itemMeta.removeValue(forKey: ObjectIdentifier(item))
                }
                statusItem = existing.statusItem
            } else {
                statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
            }
            var builtMenu: NSMenu? = nil
            var byId: [UInt32: NSMenuItem] = [:]
            if !spec.menuItems.isEmpty {
                let res = try self.buildMenuOnMain(items: spec.menuItems, source: .trayMenu, windowId: 0, target: tgt)
                builtMenu = res.0
                byId = res.1
            }
            if let btn = statusItem.button {
                btn.toolTip = spec.tooltip
                btn.tag = Int(spec.trayId)
                btn.image = makeMacRgbaImage(width: spec.iconWidth, height: spec.iconHeight, rgba: spec.iconRgba, isTemplate: spec.isTemplate)
                if builtMenu == nil {
                    btn.target = tgt
                    btn.action = #selector(SwiftMenuTarget.onTrayButton(_:))
                    btn.sendAction(on: [.leftMouseUp, .rightMouseUp])
                } else {
                    btn.target = nil
                    btn.action = nil
                }
            }
            statusItem.menu = builtMenu
            self.trayItems[spec.trayId] = (statusItem: statusItem, itemsById: byId)
        }
        #else
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public func removeTrayIcon(surface: NveSurfaceToken, trayId: UInt32) throws {
        _ = surface
        try DesktopMenuValidator.validateTrayId(trayId)
        #if os(macOS)
        try runOnMain {
            guard let removed = self.trayItems.removeValue(forKey: trayId) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            if let tgt = self.target {
                for item in removed.itemsById.values {
                    tgt.itemMeta.removeValue(forKey: ObjectIdentifier(item))
                }
            }
            NSStatusBar.system.removeStatusItem(removed.statusItem)
        }
        #else
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    #if os(macOS)
    /// Test helper: triggers the real AppKit `NSMenuItem` target-action for `itemId`.
    @discardableResult
    public func performItemActionForTesting(itemId: UInt32) -> Bool {
        runOnMain {
            guard let item = self.findItemOnMain(itemId), item.isEnabled, let tgt = self.target else {
                return false
            }
            tgt.onMenuItem(item)
            return true
        }
    }

    /// Test helper: inspects a live `NSMenuItem`'s `(title, enabled, checked)`.
    public func inspectItemForTesting(itemId: UInt32) -> (title: String, enabled: Bool, checked: Bool)? {
        runOnMain {
            guard let item = self.findItemOnMain(itemId) else { return nil }
            return (item.title, item.isEnabled, item.state == .on)
        }
    }

    public func hasTrayIconForTesting(trayId: UInt32) -> Bool {
        runOnMain { self.trayItems[trayId] != nil }
    }

    @MainActor
    private func ensureTargetOnMain() -> SwiftMenuTarget {
        if let t = target { return t }
        let t = SwiftMenuTarget(eventSink: eventSink)
        target = t
        return t
    }

    @MainActor
    private func findItemOnMain(_ itemId: UInt32) -> NSMenuItem? {
        if let item = appItemsById[itemId] { return item }
        for entry in trayItems.values {
            if let item = entry.itemsById[itemId] { return item }
        }
        return nil
    }

    @MainActor
    private func buildMenuOnMain(
        items: [MenuItemSpec],
        source: MenuEventSource,
        windowId: UInt64,
        target: SwiftMenuTarget
    ) throws -> (NSMenu, [UInt32: NSMenuItem]) {
        let root = NSMenu(title: "")
        root.autoenablesItems = false
        var menusByParent: [UInt32: NSMenu] = [0: root]
        var byId: [UInt32: NSMenuItem] = [:]
        byId.reserveCapacity(items.count)

        for spec in items {
            guard let parentMenu = menusByParent[spec.parentId] else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            let item: NSMenuItem
            switch spec.kind {
            case .separator:
                item = NSMenuItem.separator()
            case .predefined:
                let (defTitle, defKey, defMods, sel) = predefinedMacBinding(spec.role)
                let title = spec.label.isEmpty ? defTitle : spec.label
                item = NSMenuItem(title: title, action: sel, keyEquivalent: defKey)
                if !defMods.isEmpty { item.keyEquivalentModifierMask = defMods }
                item.target = nil
                item.isEnabled = spec.enabled
                item.tag = Int(spec.id)
            case .submenu:
                item = NSMenuItem(title: spec.label, action: nil, keyEquivalent: "")
                item.isEnabled = spec.enabled
                item.tag = Int(spec.id)
                let sub = NSMenu(title: spec.label)
                sub.autoenablesItems = false
                item.submenu = sub
                menusByParent[spec.id] = sub
            case .action, .checkbox, .radio:
                let (keyEq, mods) = parseMacAccelerator(spec.accelerator)
                item = NSMenuItem(title: spec.label, action: #selector(SwiftMenuTarget.onMenuItem(_:)), keyEquivalent: keyEq)
                if !mods.isEmpty { item.keyEquivalentModifierMask = mods }
                item.target = target
                item.isEnabled = spec.enabled
                item.tag = Int(spec.id)
                if spec.kind == .checkbox || spec.kind == .radio {
                    item.state = spec.checked ? .on : .off
                }
                target.itemMeta[ObjectIdentifier(item)] = SwiftMenuItemMeta(
                    source: source,
                    windowId: windowId,
                    itemId: spec.id,
                    kind: spec.kind,
                    radioGroup: spec.radioGroup,
                    parentMenu: parentMenu
                )
            }
            parentMenu.addItem(item)
            byId[spec.id] = item
        }
        return (root, byId)
    }

    private func runOnMain<R: Sendable>(_ body: @MainActor () throws -> R) rethrows -> R {
        if Thread.isMainThread {
            return try MainActor.assumeIsolated(body)
        }
        return try DispatchQueue.main.sync {
            try MainActor.assumeIsolated(body)
        }
    }
    #endif
}
