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

@MainActor
private final class RealizedSurfaceEntry {
    let kind: RealizedSurfaceKind
    let window: NSWindow?
    let popover: NSPopover?
    weak var attachedSheetParent: NSWindow?
    let titleLabel: NSTextField
    var spec: SurfaceOpenSpec
    var lastPreferredEdge: FlyoutEdge
    var isVisible: Bool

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
    }
}

private final class NonActivatingFlyoutPanel: NSPanel {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }
}

/// Real AppKit `NvAppSceneSurfaceDelegate` realizing `NSWindow` (Secondary), vibrant floating
/// `NSPanel` (FloatingPanel), anchored borderless `NSPanel` / `NSPopover` (AnchoredFlyout),
/// and `beginSheet`/`endSheet` (or modal panel fallback when no parent window is attached) for Sheet.
@MainActor
public final class SurfaceRealizer: NSObject, NvAppSceneSurfaceDelegate, NSWindowDelegate {
    private var realized: [UInt32: RealizedSurfaceEntry] = [:]

    /// Optional callback routed when the user clicks a realized window's close button.
    public var onUserCloseRequest: (@MainActor (UInt32) -> Void)?

    /// Optional provider returning the host app's primary window for attaching sheets.
    public var parentWindowProvider: (@MainActor () -> NSWindow?)?

    public override init() {
        super.init()
        _ = NSApplication.shared
    }

    public var realizedSurfaceIds: Set<UInt32> { Set(realized.keys) }
    public func surfaceKind(for surfaceId: UInt32) -> RealizedSurfaceKind? { realized[surfaceId]?.kind }
    public func window(for surfaceId: UInt32) -> NSWindow? { realized[surfaceId]?.window }
    public func popover(for surfaceId: UInt32) -> NSPopover? { realized[surfaceId]?.popover }
    public func attachedSheetParent(for surfaceId: UInt32) -> NSWindow? { realized[surfaceId]?.attachedSheetParent }
    public func isSurfaceVisible(_ surfaceId: UInt32) -> Bool { realized[surfaceId]?.isVisible ?? false }

    public func teardownAll() {
        for sid in Array(realized.keys) { closeMain(surfaceId: sid) }
    }

    // MARK: - NvAppSceneSurfaceDelegate

    public nonisolated func onOpenSurface(surfaceId: UInt32, spec: SurfaceOpenSpec) {
        onMain { [weak self] in self?.openMain(surfaceId: surfaceId, spec: spec) }
    }

    public nonisolated func onShowSurface(surfaceId: UInt32, spec: SurfaceOpenSpec) {
        onMain { [weak self] in self?.showMain(surfaceId: surfaceId, spec: spec) }
    }

    public nonisolated func onHibernateSurface(surfaceId: UInt32) {
        onMain { [weak self] in self?.hibernateMain(surfaceId: surfaceId) }
    }

    public nonisolated func onCloseSurface(surfaceId: UInt32) {
        onMain { [weak self] in self?.closeMain(surfaceId: surfaceId) }
    }

    public nonisolated func onFocusSurface(surfaceId: UInt32) {
        onMain { [weak self] in self?.focusMain(surfaceId: surfaceId) }
    }

    public nonisolated func onSetSurfaceTitle(surfaceId: UInt32, title: String) {
        onMain { [weak self] in self?.setTitleMain(surfaceId: surfaceId, title: title) }
    }

    public nonisolated func onSetSurfaceBounds(surfaceId: UInt32, bounds: ScreenRect) {
        onMain { [weak self] in self?.setBoundsMain(surfaceId: surfaceId, bounds: bounds) }
    }

    public nonisolated func onSetSurfaceState(surfaceId: UInt32, state: SceneState) {
        onMain { [weak self] in self?.setStateMain(surfaceId: surfaceId, state: state) }
    }

    public nonisolated func onReanchorFlyout(surfaceId: UInt32, spec: FlyoutReanchorSpec) {
        onMain { [weak self] in self?.reanchorFlyoutMain(surfaceId: surfaceId, spec: spec) }
    }

    public nonisolated func onRequestAppQuit() {
        onMain { if NSApp.isRunning { NSApp.terminate(nil) } }
    }

    // MARK: - NSWindowDelegate

    public func windowShouldClose(_ sender: NSWindow) -> Bool {
        guard let sid = realized.first(where: { $0.value.window === sender })?.key else { return true }
        guard let onUserCloseRequest else { return true }
        onUserCloseRequest(sid)
        return false
    }

    // MARK: - MainActor Realization

    private nonisolated func onMain(_ work: @escaping @MainActor @Sendable () -> Void) {
        if Thread.isMainThread {
            MainActor.assumeIsolated { work() }
        } else {
            DispatchQueue.main.async { MainActor.assumeIsolated { work() } }
        }
    }

    private func openMain(surfaceId: UInt32, spec: SurfaceOpenSpec) {
        if realized[surfaceId] != nil { closeMain(surfaceId: surfaceId) }
        switch spec.role {
        case .floatingPanel: realizeFloatingPanel(surfaceId: surfaceId, spec: spec)
        case .anchoredFlyout: realizeAnchoredFlyout(surfaceId: surfaceId, spec: spec)
        case .sheet: realizeSheet(surfaceId: surfaceId, spec: spec)
        case .primary, .secondary, .pictureInPicture: realizeStandardWindow(surfaceId: surfaceId, spec: spec)
        }
    }

    private func showMain(surfaceId: UInt32, spec: SurfaceOpenSpec) {
        guard let entry = realized[surfaceId] else {
            openMain(surfaceId: surfaceId, spec: spec)
            return
        }
        if let popover = entry.popover {
            if let anchorView = resolvePopoverAnchorView(parentSurfaceId: spec.parentSurfaceId) {
                let relRect = popoverRelativeRect(spec.anchorRect, in: anchorView)
                popover.show(relativeTo: relRect, of: anchorView, preferredEdge: nsRectEdge(entry.lastPreferredEdge))
                entry.isVisible = true
            }
            return
        }
        guard let win = entry.window else { return }
        if entry.kind == .sheet, let parent = resolveSheetParent(parentSurfaceId: entry.spec.parentSurfaceId),
           parent.isVisible, parent.attachedSheet == nil {
            entry.attachedSheetParent = parent
            parent.beginSheet(win, completionHandler: nil)
        } else {
            orderFront(win, activate: entry.kind == .window)
        }
        entry.isVisible = true
    }

    private func hibernateMain(surfaceId: UInt32) {
        guard let entry = realized[surfaceId] else { return }
        entry.popover?.close()
        if let win = entry.window {
            if let parent = entry.attachedSheetParent {
                parent.endSheet(win)
                entry.attachedSheetParent = nil
            }
            win.orderOut(nil)
        }
        entry.isVisible = false
    }

    private func closeMain(surfaceId: UInt32) {
        guard let entry = realized.removeValue(forKey: surfaceId) else { return }
        entry.popover?.close()
        if let win = entry.window {
            if let parent = entry.attachedSheetParent {
                parent.endSheet(win)
                entry.attachedSheetParent = nil
            }
            win.delegate = nil
            win.orderOut(nil)
            win.close()
        }
        entry.isVisible = false
    }

    private func focusMain(surfaceId: UInt32) {
        guard let entry = realized[surfaceId], let win = entry.window else { return }
        if win.isMiniaturized { win.deminiaturize(nil) }
        orderFront(win, activate: true)
        entry.isVisible = true
    }

    private func setTitleMain(surfaceId: UInt32, title: String) {
        guard let entry = realized[surfaceId] else { return }
        entry.spec.title = title
        entry.window?.title = title
        entry.titleLabel.stringValue = surfaceDescription(surfaceId: surfaceId, spec: entry.spec)
    }

    private func setBoundsMain(surfaceId: UInt32, bounds: ScreenRect) {
        guard let entry = realized[surfaceId] else { return }
        entry.spec.initialBounds = bounds
        entry.popover?.contentSize = NSSize(width: max(CGFloat(bounds.width), 1), height: max(CGFloat(bounds.height), 1))
        entry.window?.setFrame(topLeftToCocoaRect(bounds), display: true)
    }

    private func setStateMain(surfaceId: UInt32, state: SceneState) {
        guard let entry = realized[surfaceId] else { return }
        switch state {
        case .hibernated:
            hibernateMain(surfaceId: surfaceId)
        case .minimized:
            if let win = entry.window {
                if NSApp.isRunning && win.styleMask.contains(.miniaturizable) {
                    win.miniaturize(nil)
                } else {
                    win.orderOut(nil)
                }
            }
            entry.isVisible = false
        case .maximized:
            if let win = entry.window {
                if win.isMiniaturized { win.deminiaturize(nil) }
                if NSApp.isRunning && !win.isZoomed { win.zoom(nil) }
                win.orderFront(nil)
                entry.isVisible = true
            }
        case .fullscreen:
            if let win = entry.window {
                if NSApp.isRunning && !win.styleMask.contains(.fullScreen) { win.toggleFullScreen(nil) }
                entry.isVisible = true
            }
        case .normal:
            if let win = entry.window {
                if win.isMiniaturized { win.deminiaturize(nil) }
                win.orderFront(nil)
                entry.isVisible = true
            }
        }
    }

    private func reanchorFlyoutMain(surfaceId: UInt32, spec: FlyoutReanchorSpec) {
        guard let entry = realized[surfaceId] else { return }
        entry.lastPreferredEdge = spec.preferredEdge
        entry.spec.anchorKind = spec.anchorKind
        entry.spec.anchorId = spec.anchorId
        entry.spec.anchorRect = spec.anchorRect
        entry.spec.preferredEdge = spec.preferredEdge

        if let popover = entry.popover,
           let anchorView = resolvePopoverAnchorView(parentSurfaceId: spec.anchorId) {
            let relRect = popoverRelativeRect(spec.anchorRect, in: anchorView)
            popover.show(relativeTo: relRect, of: anchorView, preferredEdge: nsRectEdge(spec.preferredEdge))
            entry.isVisible = true
            return
        }
        if let win = entry.window {
            let anchored = anchoredFlyoutRect(size: win.frame.size, anchor: spec.anchorRect, edge: spec.preferredEdge)
            win.setFrame(topLeftToCocoaRect(anchored), display: true)
        }
    }

    // MARK: - Surface Builders

    private func realizeStandardWindow(surfaceId: UInt32, spec: SurfaceOpenSpec) {
        var style: NSWindow.StyleMask = [.titled, .closable, .miniaturizable, .resizable]
        if (spec.flags & (1 << 1)) == 0 && spec.flags != 0 { style.remove(.titled) }
        let cocoaRect = topLeftToCocoaRect(spec.initialBounds)
        let win = NSWindow(contentRect: cocoaRect, styleMask: style, backing: .buffered, defer: false)
        win.title = spec.title
        win.isReleasedWhenClosed = false
        win.delegate = self
        applySizeLimits(to: win, spec: spec)
        let (contentView, label) = makeContentView(surfaceId: surfaceId, spec: spec, vibrant: false, rounded: false)
        win.contentView = contentView
        win.setFrame(cocoaRect, display: true)
        orderFront(win, activate: true)
        realized[surfaceId] = RealizedSurfaceEntry(kind: .window, window: win, titleLabel: label, spec: spec)
    }

    private func realizeFloatingPanel(surfaceId: UInt32, spec: SurfaceOpenSpec) {
        let cocoaRect = topLeftToCocoaRect(spec.initialBounds)
        let style: NSWindow.StyleMask = [.titled, .closable, .resizable, .utilityWindow, .nonactivatingPanel]
        let panel = NSPanel(contentRect: cocoaRect, styleMask: style, backing: .buffered, defer: false)
        panel.title = spec.title
        panel.isFloatingPanel = true
        panel.level = .floating
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.delegate = self
        panel.collectionBehavior = spaceBehavior(followActiveSpace: spec.followActiveSpace)
        applySizeLimits(to: panel, spec: spec)
        let vibrant = spec.material == .windowBackdrop || spec.material == .popoverVibrancy
        let (contentView, label) = makeContentView(surfaceId: surfaceId, spec: spec, vibrant: vibrant, rounded: false)
        panel.contentView = contentView
        panel.setFrame(cocoaRect, display: true)
        panel.orderFront(nil)
        realized[surfaceId] = RealizedSurfaceEntry(kind: .floatingPanel, window: panel, titleLabel: label, spec: spec)
    }

    private func realizeAnchoredFlyout(surfaceId: UInt32, spec: SurfaceOpenSpec) {
        let size = NSSize(width: max(CGFloat(spec.initialBounds.width), 160), height: max(CGFloat(spec.initialBounds.height), 100))
        let vibrant = spec.material == .popoverVibrancy || spec.material == .windowBackdrop
        let (contentView, label) = makeContentView(
            surfaceId: surfaceId, spec: spec, vibrant: vibrant, rounded: spec.chrome != .attachedPopover
        )
        if spec.chrome == .attachedPopover,
           let anchorView = resolvePopoverAnchorView(parentSurfaceId: spec.parentSurfaceId) {
            let vc = NSViewController()
            contentView.frame = NSRect(origin: .zero, size: size)
            vc.view = contentView
            let popover = NSPopover()
            popover.contentViewController = vc
            popover.contentSize = size
            popover.behavior = spec.dismiss == .transient ? .transient : .applicationDefined
            popover.animates = true
            let relRect = popoverRelativeRect(spec.anchorRect, in: anchorView)
            popover.show(relativeTo: relRect, of: anchorView, preferredEdge: nsRectEdge(spec.preferredEdge))
            realized[surfaceId] = RealizedSurfaceEntry(kind: .flyoutPopover, popover: popover, titleLabel: label, spec: spec)
            return
        }

        let cocoaRect = topLeftToCocoaRect(anchoredFlyoutRect(size: size, anchor: spec.anchorRect, edge: spec.preferredEdge))
        let panel = NonActivatingFlyoutPanel(
            contentRect: cocoaRect, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false
        )
        panel.title = spec.title
        panel.isFloatingPanel = true
        panel.level = .popUpMenu
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.collectionBehavior = spaceBehavior(followActiveSpace: spec.followActiveSpace)
        panel.contentView = contentView
        panel.setFrame(cocoaRect, display: true)
        panel.orderFront(nil)
        realized[surfaceId] = RealizedSurfaceEntry(kind: .flyoutPanel, window: panel, titleLabel: label, spec: spec)
    }

    private func realizeSheet(surfaceId: UInt32, spec: SurfaceOpenSpec) {
        let cocoaRect = topLeftToCocoaRect(spec.initialBounds)
        let panel = NSPanel(contentRect: cocoaRect, styleMask: [.titled, .closable], backing: .buffered, defer: false)
        panel.title = spec.title
        panel.isReleasedWhenClosed = false
        panel.delegate = self
        let (contentView, label) = makeContentView(surfaceId: surfaceId, spec: spec, vibrant: false, rounded: false)
        panel.contentView = contentView

        var attachedParent: NSWindow? = nil
        if let parent = resolveSheetParent(parentSurfaceId: spec.parentSurfaceId),
           parent.isVisible, parent.attachedSheet == nil {
            attachedParent = parent
            parent.beginSheet(panel, completionHandler: nil)
        } else {
            panel.level = .modalPanel
            panel.setFrame(cocoaRect, display: true)
            panel.orderFront(nil)
        }
        realized[surfaceId] = RealizedSurfaceEntry(
            kind: .sheet, window: panel, attachedSheetParent: attachedParent, titleLabel: label, spec: spec
        )
    }

    // MARK: - Helpers

    private func orderFront(_ win: NSWindow, activate: Bool) {
        if activate && NSApp.isRunning { win.makeKeyAndOrderFront(nil) } else { win.orderFront(nil) }
    }

    private func spaceBehavior(followActiveSpace: Bool) -> NSWindow.CollectionBehavior {
        followActiveSpace
            ? [.canJoinAllSpaces, .fullScreenAuxiliary, .transient]
            : [.moveToActiveSpace, .transient]
    }

    private func applySizeLimits(to win: NSWindow, spec: SurfaceOpenSpec) {
        if let minSize = spec.minSize {
            win.minSize = NSSize(width: CGFloat(minSize.width), height: CGFloat(minSize.height))
        }
        if let maxSize = spec.maxSize {
            win.maxSize = NSSize(width: CGFloat(maxSize.width), height: CGFloat(maxSize.height))
        }
    }

    private func makeContentView(
        surfaceId: UInt32, spec: SurfaceOpenSpec, vibrant: Bool, rounded: Bool
    ) -> (NSView, NSTextField) {
        let container: NSView
        if vibrant {
            let vfx = NSVisualEffectView()
            vfx.material = spec.material == .windowBackdrop ? .sidebar : .popover
            vfx.blendingMode = .behindWindow
            vfx.state = .active
            container = vfx
        } else {
            container = NSView()
        }
        if rounded {
            container.wantsLayer = true
            container.layer?.cornerRadius = 10
            container.layer?.masksToBounds = true
        }
        let label = NSTextField(wrappingLabelWithString: surfaceDescription(surfaceId: surfaceId, spec: spec))
        label.font = NSFont.monospacedSystemFont(ofSize: 12, weight: .regular)
        label.translatesAutoresizingMaskIntoConstraints = false
        container.addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: container.leadingAnchor, constant: 16),
            label.trailingAnchor.constraint(equalTo: container.trailingAnchor, constant: -16),
            label.topAnchor.constraint(equalTo: container.topAnchor, constant: 16),
        ])
        return (container, label)
    }

    private func surfaceDescription(surfaceId: UInt32, spec: SurfaceOpenSpec) -> String {
        "Surface #\(surfaceId) [\(ShowcasePresets.roleLabel(spec.role))]\nkey: \(spec.surfaceKey)\ntitle: \(spec.title)"
    }

    private func resolveSheetParent(parentSurfaceId: UInt32) -> NSWindow? {
        if let parentWin = realized[parentSurfaceId]?.window { return parentWin }
        if let provided = parentWindowProvider?() { return provided }
        let owned = Set(realized.values.compactMap { $0.window.map(ObjectIdentifier.init) })
        if let main = NSApp.mainWindow, !owned.contains(ObjectIdentifier(main)) { return main }
        if let key = NSApp.keyWindow, !owned.contains(ObjectIdentifier(key)) { return key }
        return NSApp.windows.first { $0.isVisible && !owned.contains(ObjectIdentifier($0)) }
    }

    private func resolvePopoverAnchorView(parentSurfaceId: UInt32) -> NSView? {
        resolveSheetParent(parentSurfaceId: parentSurfaceId)?.contentView
    }

    private func popoverRelativeRect(_ anchorRect: ScreenRect?, in view: NSView) -> NSRect {
        guard let anchorRect else { return view.bounds }
        return NSRect(
            x: CGFloat(anchorRect.x), y: CGFloat(anchorRect.y),
            width: max(CGFloat(anchorRect.width), 1), height: max(CGFloat(anchorRect.height), 1)
        )
    }

    private func nsRectEdge(_ edge: FlyoutEdge) -> NSRectEdge {
        switch edge {
        case .top: return .maxY
        case .left: return .minX
        case .right: return .maxX
        case .bottom, .auto: return .minY
        }
    }

    private func topLeftToCocoaRect(_ rect: ScreenRect) -> NSRect {
        let primaryHeight = NSScreen.screens.first?.frame.height ?? 900.0
        let w = max(CGFloat(rect.width), 1.0)
        let h = max(CGFloat(rect.height), 1.0)
        return NSRect(x: CGFloat(rect.x), y: primaryHeight - (CGFloat(rect.y) + h), width: w, height: h)
    }

    private func anchoredFlyoutRect(size: NSSize, anchor: ScreenRect?, edge: FlyoutEdge) -> ScreenRect {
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
