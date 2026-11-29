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

    @inline(__always)
    private static func containsNul(_ s: String) -> Bool {
        s.utf8.contains(0)
    }

    public static func validateMenuItems(_ items: [MenuItemSpec]) throws {
        guard items.count <= maxItems else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        var seen: [UInt32: (depth: Int, isSubmenu: Bool)] = [:]
        seen.reserveCapacity(items.count)
        for item in items {
            guard item.id != 0,
                  !containsNul(item.label),
                  !containsNul(item.accelerator)
            else {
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
        if let label = patch.label, containsNul(label) {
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
        guard spec.trayId != 0, !containsNul(spec.tooltip) else {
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
/// Thread-safe event-sink lifetime guard shared by AppKit targets, async context menus, and teardown.
final class SinkBox: @unchecked Sendable {
    private let lock = NSLock()
    private var alive = true
    private var sink: NveDirectEventSink

    init(_ sink: NveDirectEventSink) {
        self.sink = sink
    }

    func set(_ next: NveDirectEventSink) {
        lock.lock()
        defer { lock.unlock() }
        if alive {
            sink = next
        }
    }

    func invalidate() {
        lock.lock()
        defer { lock.unlock() }
        alive = false
        sink = NveDirectEventSink(sink_ctx: nil, emit_fn: nil)
    }

    func isAlive() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return alive
    }

    func snapshot() -> NveDirectEventSink? {
        lock.lock()
        defer { lock.unlock() }
        guard alive, sink.emit_fn != nil else { return nil }
        return sink
    }
}

struct WeakMenu {
    weak var value: NSMenu?
}

struct SendableTeardown: @unchecked Sendable {
    let applyToNSApp: Bool
    let appMenu: NSMenu?
    let appItems: [NSMenuItem]
    let statusItems: [NSStatusItem]
    let trayMenuItems: [NSMenuItem]
    let popups: [NSMenu]
    let target: SwiftMenuTarget?
}

struct SwiftMenuItemMeta {
    let source: MenuEventSource
    let windowId: UInt64
    let itemId: UInt32
    let kind: MenuItemKind
    let radioGroup: UInt16
    weak var parentMenu: NSMenu?
}

@MainActor
final class SwiftMenuTarget: NSObject {
    let sinkBox: SinkBox
    var targetSurface: NveSurfaceToken = NveSurfaceToken(surface_id: 0, reload_gen: 0)
    var itemMeta: [ObjectIdentifier: SwiftMenuItemMeta] = [:]

    init(sinkBox: SinkBox) {
        self.sinkBox = sinkBox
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
        guard let sink = sinkBox.snapshot() else { return }
        _ = DesktopMenuHostRegistration.emitMenuAction(
            sink: sink,
            target: targetSurface,
            source: meta.source,
            windowId: meta.windowId,
            itemId: meta.itemId
        )
    }

    @objc func onTrayButton(_ sender: NSStatusBarButton) {
        let trayId = UInt32(max(0, sender.tag))
        guard trayId != 0, let sink = sinkBox.snapshot() else { return }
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
            sink: sink,
            target: targetSurface,
            trayId: trayId,
            trigger: trigger,
            x: x,
            y: y
        )
    }
}

func parseMacAccelerator(_ spec: String) -> (String, NSEvent.ModifierFlags) {
    let trimmed = spec.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return ("", []) }
    var mods: NSEvent.ModifierFlags = []
    var seenCmdOrCtrl = false
    var seenCtrl = false
    var seenShift = false
    var seenAlt = false
    var seenMeta = false
    let explicitPlus = trimmed == "+" || trimmed.hasSuffix("++")
    let prefix = trimmed == "+" ? "" : (explicitPlus ? String(trimmed.dropLast(2)) : trimmed)
    let parts = prefix.isEmpty ? [] : prefix.split(separator: "+", omittingEmptySubsequences: false)
    var keyToken = explicitPlus ? "+" : ""
    for (idx, raw) in parts.enumerated() {
        let tok = raw.trimmingCharacters(in: .whitespaces)
        guard !tok.isEmpty else { return ("", []) }
        if !explicitPlus && idx == parts.count - 1 {
            keyToken = tok.uppercased()
        } else {
            switch tok.lowercased() {
            case "cmdorctrl", "commandorcontrol":
                if seenCmdOrCtrl { return ("", []) }
                seenCmdOrCtrl = true
                mods.insert(.command)
            case "cmd", "command", "meta", "super":
                if seenMeta { return ("", []) }
                seenMeta = true
                mods.insert(.command)
            case "ctrl", "control":
                if seenCtrl { return ("", []) }
                seenCtrl = true
                mods.insert(.control)
            case "shift":
                if seenShift { return ("", []) }
                seenShift = true
                mods.insert(.shift)
            case "alt", "option":
                if seenAlt { return ("", []) }
                seenAlt = true
                mods.insert(.option)
            default:
                return ("", [])
            }
        }
    }
    guard !keyToken.isEmpty else { return ("", []) }
    if keyToken.count == 4, keyToken.hasPrefix("KEY"),
       let ch = keyToken.last, ch.isASCII, ch.isLetter
    {
        return (String(ch).lowercased(), mods)
    }
    if keyToken.count == 6, keyToken.hasPrefix("DIGIT"),
       let ch = keyToken.last, ch.isASCII, ch.isNumber
    {
        return (String(ch), mods)
    }
    if keyToken.count == 1, let scalar = keyToken.unicodeScalars.first, scalar.isASCII {
        let ch = Character(scalar)
        if ch.isLetter || ch.isNumber || ",./;'[]\\-=`+".contains(ch) {
            return (keyToken.lowercased(), mods)
        }
        return ("", [])
    }
    switch keyToken {
    case "ENTER", "RETURN": return ("\r", mods)
    case "ESCAPE", "ESC": return ("\u{001B}", mods)
    case "TAB": return ("\t", mods)
    case "SPACE", "SPACEBAR": return (" ", mods)
    case "BACKSPACE": return ("\u{0008}", mods)
    case "DELETE", "DEL": return (String(UnicodeScalar(NSDeleteFunctionKey)!), mods)
    case "INSERT", "INS": return (String(UnicodeScalar(NSInsertFunctionKey)!), mods)
    case "HOME": return (String(UnicodeScalar(NSHomeFunctionKey)!), mods)
    case "END": return (String(UnicodeScalar(NSEndFunctionKey)!), mods)
    case "PAGEUP", "PGUP": return (String(UnicodeScalar(NSPageUpFunctionKey)!), mods)
    case "PAGEDOWN", "PGDN": return (String(UnicodeScalar(NSPageDownFunctionKey)!), mods)
    case "UP", "ARROWUP": return (String(UnicodeScalar(NSUpArrowFunctionKey)!), mods)
    case "DOWN", "ARROWDOWN": return (String(UnicodeScalar(NSDownArrowFunctionKey)!), mods)
    case "LEFT", "ARROWLEFT": return (String(UnicodeScalar(NSLeftArrowFunctionKey)!), mods)
    case "RIGHT", "ARROWRIGHT": return (String(UnicodeScalar(NSRightArrowFunctionKey)!), mods)
    case "PLUS": return ("+", mods)
    case "MINUS": return ("-", mods)
    case "EQUAL", "EQUALS": return ("=", mods)
    case "COMMA": return (",", mods)
    case "PERIOD", "DOT": return (".", mods)
    case "SLASH": return ("/", mods)
    case "BACKSLASH": return ("\\", mods)
    case "SEMICOLON": return (";", mods)
    case "QUOTE", "APOSTROPHE": return ("'", mods)
    case "BRACKETLEFT": return ("[", mods)
    case "BRACKETRIGHT": return ("]", mods)
    case "BACKQUOTE", "GRAVE": return ("`", mods)
    default:
        if keyToken.hasPrefix("F"), let fn = Int(keyToken.dropFirst()), (1...24).contains(fn),
           let scalar = UnicodeScalar(NSF1FunctionKey + (fn - 1))
        {
            return (String(scalar), mods)
        }
        return ("", [])
    }
}

func predefinedMacBinding(_ role: PredefinedMenuRole) -> (String, String, NSEvent.ModifierFlags, Selector?) {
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

func makeMacRgbaImage(width: UInt32, height: UInt32, rgba: [UInt8], isTemplate: Bool) -> NSImage? {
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
        bitmapFormat: .alphaNonpremultiplied,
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
    // Clamp high-DPI Retina tray icons (> 22 px) proportionally to 18 pt so 36x36 @2x renders crisp.
    let maxDim = CGFloat(max(width, height))
    let scale: CGFloat = maxDim > 22.0 ? (18.0 / maxDim) : 1.0
    let image = NSImage(size: NSSize(width: CGFloat(width) * scale, height: CGFloat(height) * scale))
    image.addRepresentation(rep)
    image.isTemplate = isTemplate
    return image
}

@MainActor
func performMacTeardown(_ td: SendableTeardown) {
    for popup in td.popups {
        popup.cancelTrackingWithoutAnimation()
    }
    if td.applyToNSApp, let app = NSApp, let root = td.appMenu, app.mainMenu === root {
        app.mainMenu = nil
    }
    for item in td.appItems {
        if item.target === td.target {
            item.target = nil
            item.action = nil
        }
        td.target?.itemMeta.removeValue(forKey: ObjectIdentifier(item))
    }
    for item in td.trayMenuItems {
        if item.target === td.target {
            item.target = nil
            item.action = nil
        }
        td.target?.itemMeta.removeValue(forKey: ObjectIdentifier(item))
    }
    for statusItem in td.statusItems {
        if let btn = statusItem.button {
            btn.target = nil
            btn.action = nil
        }
        statusItem.menu = nil
        NSStatusBar.system.removeStatusItem(statusItem)
    }
}
#endif
