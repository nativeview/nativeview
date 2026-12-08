import AppKit
import AppSceneHybridAbi
import Foundation
import NativeViewAppSceneApple

private final class RealizedSurfaceEntry {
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

private final class RealizedSurfaceStore: @unchecked Sendable {
    var entries: [UInt32: RealizedSurfaceEntry] = [:]

    func drainForTeardown() -> [(RealizedSurfaceKind, NSWindow?, NSPopover?, NSWindow?)] {
        let items = entries.values.map { ($0.kind, $0.window, $0.popover, $0.attachedSheetParent) }
        entries.removeAll()
        return items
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
public final class SurfaceRealizer: NSObject, NvAppSceneSurfaceDelegate, NSWindowDelegate, NSPopoverDelegate {
    private let store = RealizedSurfaceStore()
    private var realized: [UInt32: RealizedSurfaceEntry] {
        get { store.entries }
        set { store.entries = newValue }
    }

    /// Optional callback routed when the user clicks a realized window's close button.
    public var onUserCloseRequest: (@MainActor (UInt32) -> Void)?

    /// Optional callback routed when an `NSPopover` closes natively (e.g. transient dismiss).
    public var onPopoverClosed: (@MainActor (UInt32) -> Void)?

    /// Optional provider returning the host app's primary window for attaching sheets.
    public var parentWindowProvider: (@MainActor () -> NSWindow?)?

    public override init() {
        super.init()
        _ = NSApplication.shared
    }

    deinit {
        let remaining = store.drainForTeardown()
        guard !remaining.isEmpty else { return }
        let box = MainThreadTeardownBox(remaining)
        if Thread.isMainThread {
            MainActor.assumeIsolated { box.teardown() }
        } else {
            DispatchQueue.main.async { MainActor.assumeIsolated { box.teardown() } }
        }
    }

    public var realizedSurfaceIds: Set<UInt32> { Set(realized.keys) }
    public func surfaceKind(for surfaceId: UInt32) -> RealizedSurfaceKind? { realized[surfaceId]?.kind }
    public func window(for surfaceId: UInt32) -> NSWindow? { realized[surfaceId]?.window }
    public func popover(for surfaceId: UInt32) -> NSPopover? { realized[surfaceId]?.popover }
    public func attachedSheetParent(for surfaceId: UInt32) -> NSWindow? { realized[surfaceId]?.attachedSheetParent }
    public func isSurfaceVisible(_ surfaceId: UInt32) -> Bool { realized[surfaceId]?.isVisible ?? false }

    public func teardownAll() {
        let ordered = realized.sorted {
            SurfaceGeometry.teardownPriority($0.value.kind) < SurfaceGeometry.teardownPriority($1.value.kind)
        }.map(\.key)
        for sid in ordered { closeMain(surfaceId: sid) }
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

    // MARK: - NSPopoverDelegate

    public func popoverDidClose(_ notification: Notification) {
        guard let popover = notification.object as? NSPopover,
              let (sid, entry) = realized.first(where: { $0.value.popover === popover }) else {
            return
        }
        guard entry.isVisible else { return }
        entry.isVisible = false
        onPopoverClosed?(sid)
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
        entry.isHibernated = false
        if let popover = entry.popover {
            showPopover(popover, entry: entry)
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
        entry.isVisible = false
        entry.isHibernated = true
        entry.popover?.close()
        if let win = entry.window {
            if let parent = entry.attachedSheetParent {
                parent.endSheet(win)
                entry.attachedSheetParent = nil
            }
            win.orderOut(nil)
        }
    }

    private func closeMain(surfaceId: UInt32) {
        guard let entry = realized.removeValue(forKey: surfaceId) else { return }
        entry.isVisible = false
        entry.isHibernated = false
        if let popover = entry.popover {
            popover.delegate = nil
            popover.close()
        }
        if let win = entry.window {
            if let parent = entry.attachedSheetParent {
                parent.endSheet(win)
                entry.attachedSheetParent = nil
            }
            win.delegate = nil
            win.orderOut(nil)
            win.close()
        }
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
            entry.isVisible = false
            entry.isHibernated = false
            entry.popover?.close()
            if let win = entry.window {
                if NSApp.isRunning && win.styleMask.contains(.miniaturizable) {
                    win.miniaturize(nil)
                } else {
                    win.orderOut(nil)
                }
            }
        case .maximized:
            entry.isHibernated = false
            if let win = entry.window {
                if win.isMiniaturized { win.deminiaturize(nil) }
                if NSApp.isRunning && !win.isZoomed { win.zoom(nil) }
                win.orderFront(nil)
                entry.isVisible = true
            }
        case .fullscreen:
            entry.isHibernated = false
            if let win = entry.window {
                if NSApp.isRunning && !win.styleMask.contains(.fullScreen) { win.toggleFullScreen(nil) }
                entry.isVisible = true
            }
        case .normal:
            if entry.isHibernated {
                showMain(surfaceId: surfaceId, spec: entry.spec)
                return
            }
            if let popover = entry.popover {
                if !entry.isVisible { showPopover(popover, entry: entry) }
                return
            }
            if let win = entry.window {
                if NSApp.isRunning && win.styleMask.contains(.fullScreen) { win.toggleFullScreen(nil) }
                if NSApp.isRunning && win.isZoomed { win.zoom(nil) }
                if win.isMiniaturized { win.deminiaturize(nil) }
                if entry.kind == .sheet, entry.attachedSheetParent == nil,
                   let parent = resolveSheetParent(parentSurfaceId: entry.spec.parentSurfaceId),
                   parent.isVisible, parent.attachedSheet == nil {
                    entry.attachedSheetParent = parent
                    parent.beginSheet(win, completionHandler: nil)
                } else {
                    orderFront(win, activate: entry.kind == .window)
                }
                entry.isVisible = true
            }
        }
    }

    private func reanchorFlyoutMain(surfaceId: UInt32, spec: FlyoutReanchorSpec) {
        guard let entry = realized[surfaceId] else { return }
        entry.lastPreferredEdge = spec.preferredEdge
        entry.spec.anchorKind = spec.anchorKind
        entry.spec.anchorId = spec.anchorId
        if spec.anchorKind == .surfaceRect {
            entry.spec.parentSurfaceId = spec.anchorId
        }
        entry.spec.anchorRect = spec.anchorRect
        entry.spec.preferredEdge = spec.preferredEdge

        if let popover = entry.popover {
            showPopover(popover, entry: entry)
            return
        }
        if let win = entry.window {
            let screenAnchor = resolvedFlyoutScreenAnchor(
                anchorKind: entry.spec.anchorKind,
                anchorId: entry.spec.anchorId,
                parentSurfaceId: entry.spec.parentSurfaceId,
                anchorRect: entry.spec.anchorRect
            )
            let anchored = anchoredFlyoutRect(size: win.frame.size, anchor: screenAnchor, edge: spec.preferredEdge)
            win.setFrame(topLeftToCocoaRect(anchored), display: true)
        }
    }

    // MARK: - Surface Builders

    private func realizeStandardWindow(surfaceId: UInt32, spec: SurfaceOpenSpec) {
        let flags = spec.flags == 0 ? WindowFlags.standard : WindowFlags(rawValue: spec.flags)
        var style: NSWindow.StyleMask = flags.contains(.decorated) ? [.titled] : [.borderless]
        if flags.contains(.resizable) { style.insert(.resizable) }
        if flags.contains(.closable) { style.insert(.closable) }
        if flags.contains(.minimizable) { style.insert(.miniaturizable) }

        let cocoaRect = topLeftToCocoaRect(spec.initialBounds)
        let win = NSWindow(contentRect: cocoaRect, styleMask: style, backing: .buffered, defer: false)
        win.title = spec.title
        win.isReleasedWhenClosed = false
        win.delegate = self
        if flags.contains(.alwaysOnTop) { win.level = .floating }
        if flags.contains(.transparent) {
            win.isOpaque = false
            win.backgroundColor = .clear
        }
        if !flags.contains(.maximizable) {
            win.standardWindowButton(.zoomButton)?.isEnabled = false
        }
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
           let anchor = resolvePopoverAnchor(
               anchorKind: spec.anchorKind,
               anchorId: spec.anchorId,
               parentSurfaceId: spec.parentSurfaceId,
               anchorRect: spec.anchorRect
           ) {
            let vc = NSViewController()
            contentView.frame = NSRect(origin: .zero, size: size)
            vc.view = contentView
            let popover = NSPopover()
            popover.contentViewController = vc
            popover.contentSize = size
            popover.behavior = spec.dismiss == .transient ? .transient : .applicationDefined
            popover.animates = NSApp.isRunning
            popover.delegate = self
            popover.show(relativeTo: anchor.rect, of: anchor.view, preferredEdge: nsRectEdge(spec.preferredEdge))
            realized[surfaceId] = RealizedSurfaceEntry(kind: .flyoutPopover, popover: popover, titleLabel: label, spec: spec)
            return
        }

        let screenAnchor = resolvedFlyoutScreenAnchor(
            anchorKind: spec.anchorKind,
            anchorId: spec.anchorId,
            parentSurfaceId: spec.parentSurfaceId,
            anchorRect: spec.anchorRect
        )
        let cocoaRect = topLeftToCocoaRect(anchoredFlyoutRect(size: size, anchor: screenAnchor, edge: spec.preferredEdge))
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
        if parentSurfaceId != 0, let parentWin = realized[parentSurfaceId]?.window { return parentWin }
        if let provided = parentWindowProvider?() { return provided }
        let owned = Set(realized.values.compactMap { $0.window.map(ObjectIdentifier.init) })
        if let main = NSApp.mainWindow, !owned.contains(ObjectIdentifier(main)) { return main }
        if let key = NSApp.keyWindow, !owned.contains(ObjectIdentifier(key)) { return key }
        return NSApp.windows.first { $0.isVisible && !owned.contains(ObjectIdentifier($0)) }
    }

    private func resolvePopoverAnchorView(parentSurfaceId: UInt32) -> NSView? {
        resolveSheetParent(parentSurfaceId: parentSurfaceId)?.contentView
    }

    private func showPopover(_ popover: NSPopover, entry: RealizedSurfaceEntry) {
        guard let anchor = resolvePopoverAnchor(
            anchorKind: entry.spec.anchorKind,
            anchorId: entry.spec.anchorId,
            parentSurfaceId: entry.spec.parentSurfaceId,
            anchorRect: entry.spec.anchorRect
        ) else {
            return
        }
        popover.show(relativeTo: anchor.rect, of: anchor.view, preferredEdge: nsRectEdge(entry.lastPreferredEdge))
        entry.isVisible = true
    }

    private func resolvePopoverAnchor(
        anchorKind: FlyoutAnchorKind,
        anchorId: UInt32,
        parentSurfaceId: UInt32,
        anchorRect: ScreenRect?
    ) -> (view: NSView, rect: NSRect)? {
        let targetSurfaceId: UInt32
        switch anchorKind {
        case .surfaceRect:
            targetSurfaceId = anchorId != 0 ? anchorId : parentSurfaceId
        case .screenRect, .statusItem, .none:
            targetSurfaceId = 0
        }
        guard let anchorView = resolvePopoverAnchorView(parentSurfaceId: targetSurfaceId) else {
            return nil
        }
        switch anchorKind {
        case .screenRect:
            if let anchorRect, let win = anchorView.window {
                let cocoaScreenRect = topLeftToCocoaRect(anchorRect)
                let winRect = win.convertFromScreen(cocoaScreenRect)
                let viewRect = anchorView.convert(winRect, from: nil)
                return (anchorView, viewRect)
            }
            return (anchorView, anchorView.bounds)
        case .surfaceRect:
            return (anchorView, popoverRelativeRect(anchorRect, in: anchorView))
        case .statusItem, .none:
            return (anchorView, anchorView.bounds)
        }
    }

    public func popoverRelativeRect(_ anchorRect: ScreenRect?, in view: NSView) -> NSRect {
        SurfaceGeometry.popoverRelativeRect(anchorRect, in: view)
    }

    private func resolvedFlyoutScreenAnchor(
        anchorKind: FlyoutAnchorKind,
        anchorId: UInt32,
        parentSurfaceId: UInt32,
        anchorRect: ScreenRect?
    ) -> ScreenRect? {
        guard let anchorRect else { return nil }
        guard anchorKind == .surfaceRect else { return anchorRect }
        let targetSurfaceId = anchorId != 0 ? anchorId : parentSurfaceId
        guard let parentWin = resolveSheetParent(parentSurfaceId: targetSurfaceId) else {
            return anchorRect
        }
        let parentTopLeft = SurfaceGeometry.cocoaToTopLeftRect(parentWin.frame)
        return ScreenRect(
            x: parentTopLeft.x + anchorRect.x,
            y: parentTopLeft.y + anchorRect.y,
            width: anchorRect.width,
            height: anchorRect.height
        )
    }

    private func nsRectEdge(_ edge: FlyoutEdge) -> NSRectEdge {
        SurfaceGeometry.nsRectEdge(edge)
    }

    private func topLeftToCocoaRect(_ rect: ScreenRect) -> NSRect {
        SurfaceGeometry.topLeftToCocoaRect(rect)
    }

    private func anchoredFlyoutRect(size: NSSize, anchor: ScreenRect?, edge: FlyoutEdge) -> ScreenRect {
        SurfaceGeometry.anchoredFlyoutRect(size: size, anchor: anchor, edge: edge)
    }
}
