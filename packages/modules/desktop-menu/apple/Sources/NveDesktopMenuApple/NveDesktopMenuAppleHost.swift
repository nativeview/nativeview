import CNveAbi
import Foundation
import NveHost

#if os(macOS)
import AppKit
#endif


/// Swift 6 `HybridDesktopMenuHost` leaf for `hosts/swiftui-kit`:
/// - macOS: real AppKit `NSMenu`, non-blocking `popUp(positioning:at:in:)`, and `NSStatusItem`.
/// - iOS/tvOS/watchOS/visionOS: honest all-false capabilities so `nve-ui` renders fallback menus.
public final class NveDesktopMenuAppleHost: HybridDesktopMenuHost, @unchecked Sendable {
    #if os(macOS)
    private let applyToNSApp: Bool
    private let sinkBox: SinkBox
    private var appMenu: NSMenu?
    private var appItemsById: [UInt32: NSMenuItem] = [:]
    private var trayItems: [UInt32: (statusItem: NSStatusItem, itemsById: [UInt32: NSMenuItem])] = [:]
    private var activePopups: [WeakMenu] = []
    private var target: SwiftMenuTarget?
    #endif

    public init(eventSink: NveDirectEventSink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil), applyToNSApp: Bool = true) {
        #if os(macOS)
        self.applyToNSApp = applyToNSApp
        self.sinkBox = SinkBox(eventSink)
        #else
        _ = eventSink
        _ = applyToNSApp
        #endif
    }

    /// Invalidates the event sink immediately and detaches owned AppKit menus/trays/popups on main.
    public func shutdown() {
        #if os(macOS)
        sinkBox.invalidate()
        let runTeardown: @MainActor () -> Void = {
            let td = SendableTeardown(
                applyToNSApp: self.applyToNSApp,
                appMenu: self.appMenu,
                appItems: Array(self.appItemsById.values),
                statusItems: self.trayItems.values.map(\.statusItem),
                trayMenuItems: self.trayItems.values.flatMap { $0.itemsById.values },
                popups: self.activePopups.compactMap(\.value),
                target: self.target
            )
            self.appMenu = nil
            self.appItemsById.removeAll()
            self.trayItems.removeAll()
            self.activePopups.removeAll()
            performMacTeardown(td)
        }
        if Thread.isMainThread {
            MainActor.assumeIsolated(runTeardown)
        } else {
            DispatchQueue.main.async {
                MainActor.assumeIsolated(runTeardown)
            }
        }
        #endif
    }

    deinit {
        #if os(macOS)
        sinkBox.invalidate()
        let td = SendableTeardown(
            applyToNSApp: applyToNSApp,
            appMenu: appMenu,
            appItems: Array(appItemsById.values),
            statusItems: trayItems.values.map(\.statusItem),
            trayMenuItems: trayItems.values.flatMap { $0.itemsById.values },
            popups: activePopups.compactMap(\.value),
            target: target
        )
        appMenu = nil
        appItemsById.removeAll()
        trayItems.removeAll()
        activePopups.removeAll()
        if td.appMenu != nil || !td.statusItems.isEmpty || !td.popups.isEmpty {
            if Thread.isMainThread {
                MainActor.assumeIsolated { performMacTeardown(td) }
            } else {
                DispatchQueue.main.async {
                    MainActor.assumeIsolated { performMacTeardown(td) }
                }
            }
        }
        #endif
    }

    public func setEventSink(_ sink: NveDirectEventSink) {
        #if os(macOS)
        sinkBox.set(sink)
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
            let prevRoot = self.appMenu
            for item in self.appItemsById.values {
                if item.target === tgt {
                    item.target = nil
                    item.action = nil
                }
                tgt.itemMeta.removeValue(forKey: ObjectIdentifier(item))
            }
            let (menu, byId) = try self.buildMenuOnMain(items: items, source: .appMenuBar, windowId: 0, target: tgt)
            self.appMenu = menu
            self.appItemsById = byId
            if self.applyToNSApp, let app = NSApp {
                if items.isEmpty, app.mainMenu === prevRoot {
                    app.mainMenu = nil
                } else {
                    app.mainMenu = menu
                }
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
            let matches = self.findAllItemsOnMain(patch.itemId)
            guard !matches.isEmpty else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            for item in matches {
                if let label = patch.label {
                    item.title = label
                    item.submenu?.title = label
                }
                if let enabled = patch.enabled { item.isEnabled = enabled }
                if let checked = patch.checked { item.state = checked ? .on : .off }
            }
        }
        #else
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    public func showContextMenu(surface: NveSurfaceToken, req: ContextMenuRequest) throws {
        try DesktopMenuValidator.validateContextMenu(req)
        #if os(macOS)
        let sinkBox = self.sinkBox
        let reqCopy = req
        DispatchQueue.main.async { [weak self] in
            MainActor.assumeIsolated {
                guard sinkBox.isAlive() else { return }
                let localTarget = SwiftMenuTarget(sinkBox: sinkBox)
                localTarget.targetSurface = surface
                guard let host = self,
                      let (menu, byId) = try? host.buildMenuOnMain(
                          items: reqCopy.items,
                          source: .contextMenu,
                          windowId: reqCopy.windowId,
                          target: localTarget
                      )
                else {
                    if let sink = sinkBox.snapshot() {
                        _ = DesktopMenuHostRegistration.emitContextMenuClosed(
                            sink: sink, target: surface, requestId: reqCopy.requestId
                        )
                    }
                    return
                }
                let view = NSApp?.keyWindow?.contentView
                var pt = NSPoint(x: CGFloat(reqCopy.x), y: CGFloat(reqCopy.y))
                if let view, !view.isFlipped {
                    pt.y = max(0, view.bounds.height - pt.y)
                }
                host.activePopups.append(WeakMenu(value: menu))
                _ = menu.popUp(positioning: nil, at: pt, in: view)
                host.activePopups.removeAll { $0.value == nil || $0.value === menu }
                for item in byId.values where item.target === localTarget {
                    item.target = nil
                    item.action = nil
                }
                localTarget.itemMeta.removeAll()
                if let sink = sinkBox.snapshot() {
                    _ = DesktopMenuHostRegistration.emitContextMenuClosed(
                        sink: sink, target: surface, requestId: reqCopy.requestId
                    )
                }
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
                    if item.target === tgt {
                        item.target = nil
                        item.action = nil
                    }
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
                    if item.target === tgt {
                        item.target = nil
                        item.action = nil
                    }
                    tgt.itemMeta.removeValue(forKey: ObjectIdentifier(item))
                }
            }
            if let btn = removed.statusItem.button {
                btn.target = nil
                btn.action = nil
            }
            removed.statusItem.menu = nil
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
            guard let item = self.findFirstItemOnMain(itemId), item.isEnabled, let tgt = self.target else {
                return false
            }
            tgt.onMenuItem(item)
            return true
        }
    }

    /// Test helper: inspects a live `NSMenuItem`'s `(title, enabled, checked)`.
    public func inspectItemForTesting(itemId: UInt32) -> (title: String, enabled: Bool, checked: Bool)? {
        runOnMain {
            guard let item = self.findFirstItemOnMain(itemId) else { return nil }
            return (item.title, item.isEnabled, item.state == .on)
        }
    }

    /// Test helper: inspects a live `NSMenuItem`'s `(keyEquivalent, modifierMaskRawValue)`.
    public func inspectKeyEquivalentForTesting(itemId: UInt32) -> (keyEquivalent: String, modifierMask: UInt)? {
        runOnMain {
            guard let item = self.findFirstItemOnMain(itemId) else { return nil }
            return (item.keyEquivalent, item.keyEquivalentModifierMask.rawValue)
        }
    }

    /// Test helper: inspects a live tray `NSImage` point size.
    public func inspectTrayImageSizeForTesting(trayId: UInt32) -> (width: Double, height: Double)? {
        runOnMain {
            guard let img = self.trayItems[trayId]?.statusItem.button?.image else { return nil }
            return (Double(img.size.width), Double(img.size.height))
        }
    }

    public func hasTrayIconForTesting(trayId: UInt32) -> Bool {
        runOnMain { self.trayItems[trayId] != nil }
    }

    @MainActor
    private func ensureTargetOnMain() -> SwiftMenuTarget {
        if let t = target { return t }
        let t = SwiftMenuTarget(sinkBox: sinkBox)
        target = t
        return t
    }

    @MainActor
    private func findFirstItemOnMain(_ itemId: UInt32) -> NSMenuItem? {
        if let item = appItemsById[itemId] { return item }
        for entry in trayItems.values {
            if let item = entry.itemsById[itemId] { return item }
        }
        return nil
    }

    @MainActor
    private func findAllItemsOnMain(_ itemId: UInt32) -> [NSMenuItem] {
        var matches: [NSMenuItem] = []
        if let item = appItemsById[itemId] { matches.append(item) }
        for entry in trayItems.values {
            if let item = entry.itemsById[itemId] { matches.append(item) }
        }
        return matches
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
                if !defKey.isEmpty { item.keyEquivalentModifierMask = defMods }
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
                // Always assign modifier mask when keyEquivalent is non-empty (even when empty/zero
                // for modifierless keys like F5/Escape) to override AppKit's default `.command`.
                if !keyEq.isEmpty { item.keyEquivalentModifierMask = mods }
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
