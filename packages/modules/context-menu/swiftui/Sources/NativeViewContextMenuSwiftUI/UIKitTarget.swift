#if os(iOS) || os(visionOS)
import NativeViewContextMenuApple
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI
import UIKit

/// iOS / visionOS context-menu target: forwards every touch, pencil and pointer contact over the
/// node to the scene (taps, drags and scrolls keep working) and opens the OS menu through a
/// `UIContextMenuInteraction` (long press, secondary click), reporting its lifecycle
/// (`willOpen` on configuration, `didOpen` / `didClose` after the animations, `willClose`), item
/// actions, deferred requests (`UIDeferredMenuElement`, completed once Rust resolves them) and
/// preview commits.
final class NvContextMenuTargetView: NvScenePointerUIView, UIContextMenuInteractionDelegate {
    private typealias Completion = ([UIMenuElement]) -> Void
    private var descriptor: NvContextMenuDescriptor
    private var events: NvContextMenuEvents
    /// Completions of deferred elements the open menu waits for, by deferred id.
    private var pending: [UInt32: [Completion]] = [:]

    init(descriptor: NvContextMenuDescriptor, controller: NvSurfaceController, origin: CGPoint) {
        self.descriptor = descriptor
        events = NvContextMenuEvents(controller: controller, nodeId: descriptor.id.raw)
        super.init(controller: controller, origin: origin)
        addInteraction(UIContextMenuInteraction(delegate: self))
    }

    func update(_ descriptor: NvContextMenuDescriptor, controller: NvSurfaceController, origin: CGPoint) {
        self.descriptor = descriptor
        events = NvContextMenuEvents(controller: controller, nodeId: descriptor.id.raw)
        self.origin = origin
        resolvePending()
    }

    private func build(_ items: [NvContextMenuItem], depth: Int) -> [UIMenuElement] {
        guard depth <= NvContextMenuCodec.maxDepth else { return [] }
        // UIKit has no separator element: a separator closes an inline group.
        var groups: [[UIMenuElement]] = [[]]
        for item in items {
            switch item {
            case .separator:
                if !(groups.last?.isEmpty ?? true) { groups.append([]) }
            case let .action(id, title, subtitle, icon, attributes, state):
                if attributes.contains(.hidden) { continue }
                var attrs: UIMenuElement.Attributes = []
                if attributes.contains(.destructive) { attrs.insert(.destructive) }
                if attributes.contains(.disabled) { attrs.insert(.disabled) }
                if #available(iOS 16.0, *), attributes.contains(.keepsMenuPresented) { attrs.insert(.keepsMenuPresented) }
                let events = events
                let action = UIAction(
                    title: title, image: icon.flatMap { $0.isEmpty ? nil : UIImage(systemName: $0) },
                    attributes: attrs, state: state == .on ? .on : state == .mixed ? .mixed : .off
                ) { [weak self] _ in
                    guard self?.descriptor.isDisabled == false else { return }
                    events.send(.action, id)
                }
                if let subtitle, !subtitle.isEmpty { action.subtitle = subtitle }
                groups[groups.count - 1].append(action)
            case let .submenu(_, title, _, icon, options, children):
                var opts: UIMenu.Options = []
                if options.contains(.displayInline) { opts.insert(.displayInline) }
                if options.contains(.destructive) { opts.insert(.destructive) }
                if options.contains(.singleSelection) { opts.insert(.singleSelection) }
                groups[groups.count - 1].append(UIMenu(
                    title: title, image: icon.flatMap { $0.isEmpty ? nil : UIImage(systemName: $0) },
                    options: opts, children: build(children, depth: depth + 1)))
            case let .deferred(deferredId):
                groups[groups.count - 1].append(UIDeferredMenuElement.uncached { [weak self] completion in
                    MainActor.assumeIsolated { self?.provide(deferredId, completion) ?? completion([]) }
                })
            }
        }
        let filled = groups.filter { !$0.isEmpty }
        guard filled.count > 1 else { return filled.first ?? [] }
        return filled.map { UIMenu(title: "", options: .displayInline, children: $0) }
    }

    private func provide(_ deferredId: UInt32, _ completion: @escaping Completion) {
        if let resolved = descriptor.model.deferred.entries[deferredId] {
            completion(build(resolved, depth: 1))
            return
        }
        if pending[deferredId] == nil { events.send(.deferredRequest, deferredId) }
        pending[deferredId, default: []].append(completion)
    }

    private func resolvePending() {
        for (deferredId, completions) in pending {
            guard let resolved = descriptor.model.deferred.entries[deferredId] else { continue }
            pending[deferredId] = nil
            for completion in completions { completion(build(resolved, depth: 1)) }
        }
    }

    private func cancelPending() {
        let waiting = pending
        pending.removeAll()
        for completions in waiting.values { for completion in completions { completion([]) } }
    }

    // MARK: UIContextMenuInteractionDelegate

    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction, configurationForMenuAtLocation location: CGPoint
    ) -> UIContextMenuConfiguration? {
        let items = descriptor.model.resolvedItems()
        guard !descriptor.isDisabled, !items.isEmpty else { return nil }
        events.send(.willOpen)
        let spec = descriptor.model.spec
        let preview: UIContextMenuContentPreviewProvider? = spec.preview.flatMap { config in
            guard config.width > 0, config.height > 0 else { return nil }
            return {
                let host = UIHostingController(rootView: NvContextMenuPreviewCard(title: spec.title, config: config))
                host.preferredContentSize = CGSize(width: CGFloat(config.width), height: CGFloat(config.height))
                host.view.backgroundColor = .clear
                return host
            }
        }
        return UIContextMenuConfiguration(identifier: nil, previewProvider: preview) { [weak self] _ in
            guard let self else { return nil }
            return UIMenu(title: spec.title, children: self.build(items, depth: 0))
        }
    }

    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction, willDisplayMenuFor configuration: UIContextMenuConfiguration,
        animator: (any UIContextMenuInteractionAnimating)?
    ) {
        let events = events
        if let animator { animator.addCompletion { events.send(.didOpen) } } else { events.send(.didOpen) }
    }

    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction, willEndFor configuration: UIContextMenuConfiguration,
        animator: (any UIContextMenuInteractionAnimating)?
    ) {
        events.send(.willClose)
        let finish = { [weak self, events] in
            self?.cancelPending()
            events.send(.didClose)
        }
        if let animator { animator.addCompletion(finish) } else { finish() }
    }

    func contextMenuInteraction(
        _ interaction: UIContextMenuInteraction,
        willPerformPreviewActionForMenuWith configuration: UIContextMenuConfiguration,
        animator: any UIContextMenuInteractionCommitAnimating
    ) {
        animator.preferredCommitStyle = descriptor.model.spec.preview?.commitStyle == .pop ? .pop : .dismiss
        let events = events
        animator.addCompletion { events.send(.previewCommit) }
    }
}

struct NvContextMenuTarget: UIViewRepresentable {
    let descriptor: NvContextMenuDescriptor
    let controller: NvSurfaceController
    let origin: CGPoint

    func makeUIView(context: Context) -> NvContextMenuTargetView {
        NvContextMenuTargetView(descriptor: descriptor, controller: controller, origin: origin)
    }

    func updateUIView(_ view: NvContextMenuTargetView, context: Context) {
        view.update(descriptor, controller: controller, origin: origin)
    }

    static func dismantleUIView(_ view: NvContextMenuTargetView, coordinator: ()) { view.cancelScenePointers() }
}
#endif
