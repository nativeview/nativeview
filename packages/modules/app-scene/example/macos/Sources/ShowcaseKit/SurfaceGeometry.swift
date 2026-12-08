import AppKit
import AppSceneHybridAbi
import Foundation
import NativeViewAppSceneApple

public enum RealizedSurfaceKind: Equatable, Sendable {
    case window
    case floatingPanel
    case flyoutPanel
    case flyoutPopover
    case sheet
}

/// Named bitflags matching `nativeview_interop::WindowFlags`.
public struct WindowFlags: OptionSet, Sendable {
    public let rawValue: UInt32
    public init(rawValue: UInt32) { self.rawValue = rawValue }

    public static let resizable = WindowFlags(rawValue: 1 << 0)
    public static let decorated = WindowFlags(rawValue: 1 << 1)
    public static let transparent = WindowFlags(rawValue: 1 << 2)
    public static let alwaysOnTop = WindowFlags(rawValue: 1 << 3)
    public static let modal = WindowFlags(rawValue: 1 << 4)
    public static let exitOnClose = WindowFlags(rawValue: 1 << 5)
    public static let closable = WindowFlags(rawValue: 1 << 6)
    public static let minimizable = WindowFlags(rawValue: 1 << 7)
    public static let maximizable = WindowFlags(rawValue: 1 << 8)
    public static let standard: WindowFlags = [.resizable, .decorated, .closable, .minimizable, .maximizable]
}

internal enum SurfaceGeometry {
    static func teardownPriority(_ kind: RealizedSurfaceKind) -> Int {
        switch kind {
        case .sheet, .flyoutPopover: return 0
        case .flyoutPanel, .floatingPanel: return 1
        case .window: return 2
        }
    }

    @MainActor
    static func popoverRelativeRect(_ anchorRect: ScreenRect?, in view: NSView) -> NSRect {
        guard let anchorRect else { return view.bounds }
        let x = CGFloat(anchorRect.x)
        let w = max(CGFloat(anchorRect.width), 1)
        let h = max(CGFloat(anchorRect.height), 1)
        let rawY = CGFloat(anchorRect.y)
        let y = view.isFlipped ? rawY : view.bounds.height - (rawY + h)
        return NSRect(x: x, y: y, width: w, height: h)
    }

    static func nsRectEdge(_ edge: FlyoutEdge, isFlipped: Bool) -> NSRectEdge {
        switch edge {
        case .top: return isFlipped ? .minY : .maxY
        case .left: return .minX
        case .right: return .maxX
        case .bottom, .auto: return isFlipped ? .maxY : .minY
        }
    }

    @MainActor
    static func topLeftToCocoaRect(_ rect: ScreenRect) -> NSRect {
        let primaryHeight = NSScreen.screens.first?.frame.height ?? 900.0
        let w = max(CGFloat(rect.width), 1.0)
        let h = max(CGFloat(rect.height), 1.0)
        return NSRect(x: CGFloat(rect.x), y: primaryHeight - (CGFloat(rect.y) + h), width: w, height: h)
    }

    @MainActor
    static func cocoaToTopLeftRect(_ rect: NSRect) -> ScreenRect {
        let primaryHeight = NSScreen.screens.first?.frame.height ?? 900.0
        return ScreenRect(
            x: Float(rect.origin.x),
            y: Float(primaryHeight - rect.maxY),
            width: Float(rect.size.width),
            height: Float(rect.size.height)
        )
    }

    @MainActor
    static func anchoredFlyoutRect(size: NSSize, anchor: ScreenRect?, edge: FlyoutEdge) -> ScreenRect {
        let w = Float(max(size.width, 1.0))
        let h = Float(max(size.height, 1.0))
        guard let anchor else { return ScreenRect(x: 100, y: 100, width: w, height: h) }
        let gap = Float(nv_app_scene_flyout_anchor_gap_px())
        let margin = Float(nv_app_scene_flyout_screen_margin_px())
        let x: Float
        let y: Float
        switch edge {
        case .top:
            x = anchor.x + (anchor.width - w) * 0.5
            y = anchor.y - h - gap
        case .left:
            x = anchor.x - w - gap
            y = anchor.y + (anchor.height - h) * 0.5
        case .right:
            x = anchor.x + anchor.width + gap
            y = anchor.y + (anchor.height - h) * 0.5
        case .bottom, .auto:
            x = anchor.x + (anchor.width - w) * 0.5
            y = anchor.y + anchor.height + gap
        }
        if let screen = NSScreen.screens.first {
            let maxX = Float(screen.frame.width) - w - margin
            let maxY = Float(screen.frame.height) - h - margin
            return ScreenRect(
                x: min(max(x, margin), max(margin, maxX)),
                y: min(max(y, margin), max(margin, maxY)),
                width: w, height: h
            )
        }
        return ScreenRect(x: max(x, margin), y: max(y, margin), width: w, height: h)
    }
}

internal final class RealizedSurfaceEntry {
    let kind: RealizedSurfaceKind
    let window: NSWindow?
    let popover: NSPopover?
    weak var attachedSheetParent: NSWindow?
    let titleLabel: NSTextField
    var spec: SurfaceOpenSpec
    var lastPreferredEdge: FlyoutEdge
    var isVisible: Bool
    var isHibernated: Bool

    init(
        kind: RealizedSurfaceKind,
        window: NSWindow? = nil,
        popover: NSPopover? = nil,
        attachedSheetParent: NSWindow? = nil,
        titleLabel: NSTextField,
        spec: SurfaceOpenSpec
    ) {
        self.kind = kind
        self.window = window
        self.popover = popover
        self.attachedSheetParent = attachedSheetParent
        self.titleLabel = titleLabel
        self.spec = spec
        self.lastPreferredEdge = spec.preferredEdge
        self.isVisible = true
        self.isHibernated = false
    }
}

internal final class RealizedSurfaceStore: @unchecked Sendable {
    var entries: [UInt32: RealizedSurfaceEntry] = [:]

    @MainActor
    func teardown() {
        guard !entries.isEmpty else { return }
        let ordered = entries.values.sorted {
            SurfaceGeometry.teardownPriority($0.kind) < SurfaceGeometry.teardownPriority($1.kind)
        }
        entries.removeAll()
        for entry in ordered {
            if let popover = entry.popover {
                popover.delegate = nil
                popover.close()
            }
            if let win = entry.window {
                if let parent = entry.attachedSheetParent { parent.endSheet(win) }
                win.delegate = nil
                win.orderOut(nil)
                win.close()
            }
        }
    }
}
