#if os(macOS)
import AppKit
import NativeViewContextMenuApple
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI

/// macOS context-menu target: forwards every press, drag, wheel and hover over the node to the
/// scene and opens an `NSMenu` on a right click or control-click, reporting its lifecycle
/// (`willOpen`/`didOpen` from `menuWillOpen`, `willClose`/`didClose` from `menuDidClose`), item
/// actions and deferred requests (a "Loading…" placeholder replaced live once Rust resolves it).
final class NvContextMenuTargetView: NvScenePointerNSView, NSMenuDelegate {
    private var descriptor: NvContextMenuDescriptor
    private var events: NvContextMenuEvents
    private var activeMenu: NSMenu?
    /// Open placeholders of unresolved deferred elements, by deferred id.
    private var placeholders: [UInt32: [NSMenuItem]] = [:]

    init(descriptor: NvContextMenuDescriptor, controller: NvSurfaceController, origin: CGPoint) {
        self.descriptor = descriptor
        events = NvContextMenuEvents(controller: controller, nodeId: descriptor.id.raw)
        super.init(controller: controller, origin: origin)
        forwardsHover = true
    }

    func update(_ descriptor: NvContextMenuDescriptor, controller: NvSurfaceController, origin: CGPoint) {
        self.descriptor = descriptor
        events = NvContextMenuEvents(controller: controller, nodeId: descriptor.id.raw)
        self.origin = origin
        resolvePlaceholders()
    }

    override func sceneContextMenu(for event: NSEvent) -> NSMenu? {
        let items = descriptor.model.resolvedItems()
        guard !descriptor.isDisabled, !items.isEmpty else { return nil }
        placeholders.removeAll()
        let title = descriptor.model.spec.title
        let menu = NSMenu(title: title)
        menu.autoenablesItems = false
        menu.delegate = self
        if !title.isEmpty { menu.addItem(Self.header(title)) }
        for item in build(items, depth: 0) { menu.addItem(item) }
        activeMenu = menu
        return menu
    }

    private static func header(_ title: String) -> NSMenuItem {
        if #available(macOS 14.0, *) { return .sectionHeader(title: title) }
        let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        item.isEnabled = false
        return item
    }

    private func build(_ items: [NvContextMenuItem], depth: Int) -> [NSMenuItem] {
        guard depth <= NvContextMenuCodec.maxDepth else { return [] }
        var out: [NSMenuItem] = []
        for item in items {
            switch item {
            case .separator:
                out.append(.separator())
            case let .action(id, title, subtitle, icon, attributes, state):
                if attributes.contains(.hidden) { continue }
                let mi = NSMenuItem(title: title, action: #selector(performItem(_:)), keyEquivalent: "")
                mi.target = self
                mi.tag = Int(id)
                mi.isEnabled = !attributes.contains(.disabled)
                mi.state = switch state { case .on: .on; case .mixed: .mixed; case .off: .off }
                Self.decorate(mi, title: title, subtitle: subtitle, icon: icon, destructive: attributes.contains(.destructive))
                out.append(mi)
            case let .submenu(_, title, subtitle, icon, options, children):
                if options.contains(.displayInline) {
                    if let last = out.last, !last.isSeparatorItem { out.append(.separator()) }
                    if !title.isEmpty { out.append(Self.header(title)) }
                    out += build(children, depth: depth + 1)
                    out.append(.separator())
                } else {
                    let mi = NSMenuItem(title: title, action: nil, keyEquivalent: "")
                    Self.decorate(mi, title: title, subtitle: subtitle, icon: icon, destructive: options.contains(.destructive))
                    let sub = NSMenu(title: title)
                    sub.autoenablesItems = false
                    for child in build(children, depth: depth + 1) { sub.addItem(child) }
                    mi.submenu = sub
                    out.append(mi)
                }
            case let .deferred(deferredId):
                let placeholder = NSMenuItem(title: "Loading\u{2026}", action: nil, keyEquivalent: "")
                placeholder.isEnabled = false
                if placeholders[deferredId] == nil { events.send(.deferredRequest, deferredId) }
                placeholders[deferredId, default: []].append(placeholder)
                out.append(placeholder)
            }
        }
        while out.last?.isSeparatorItem == true { out.removeLast() }
        return out
    }

    private static func decorate(_ mi: NSMenuItem, title: String, subtitle: String?, icon: String?, destructive: Bool) {
        if let subtitle, !subtitle.isEmpty {
            if #available(macOS 14.4, *) { mi.subtitle = subtitle } else { mi.toolTip = subtitle }
        }
        if let icon, !icon.isEmpty, var image = NSImage(systemSymbolName: icon, accessibilityDescription: title) {
            if destructive {
                image = image.withSymbolConfiguration(.init(hierarchicalColor: .systemRed)) ?? image
            }
            mi.image = image
        }
        if destructive {
            mi.attributedTitle = NSAttributedString(string: title, attributes: [.foregroundColor: NSColor.systemRed])
        }
    }

    /// Replaces the open menu's placeholders whose deferred elements Rust resolved.
    private func resolvePlaceholders() {
        guard activeMenu != nil, !placeholders.isEmpty else { return }
        for (deferredId, items) in placeholders {
            guard let resolved = descriptor.model.deferred.entries[deferredId] else { continue }
            placeholders[deferredId] = nil
            for placeholder in items {
                guard let menu = placeholder.menu else { continue }
                var at = menu.index(of: placeholder)
                guard at >= 0 else { continue }
                menu.removeItem(at: at)
                for replacement in build(resolved, depth: 1) {
                    menu.insertItem(replacement, at: at)
                    at += 1
                }
            }
        }
    }

    @objc private func performItem(_ sender: NSMenuItem) {
        guard !descriptor.isDisabled else { return }
        events.send(.action, UInt32(truncatingIfNeeded: sender.tag))
    }

    func menuWillOpen(_ menu: NSMenu) {
        guard menu === activeMenu else { return }
        events.send(.willOpen)
        events.send(.didOpen)
    }

    func menuDidClose(_ menu: NSMenu) {
        guard menu === activeMenu else { return }
        activeMenu = nil
        placeholders.removeAll()
        events.send(.willClose)
        events.send(.didClose)
    }
}

struct NvContextMenuTarget: NSViewRepresentable {
    let descriptor: NvContextMenuDescriptor
    let controller: NvSurfaceController
    let origin: CGPoint

    func makeNSView(context: Context) -> NvContextMenuTargetView {
        NvContextMenuTargetView(descriptor: descriptor, controller: controller, origin: origin)
    }

    func updateNSView(_ view: NvContextMenuTargetView, context: Context) {
        view.update(descriptor, controller: controller, origin: origin)
    }

    static func dismantleNSView(_ view: NvContextMenuTargetView, coordinator: ()) { view.cancelScenePointers() }
}
#endif
