#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI

/// Recursive SwiftUI menu builder shared by standalone `NvContextMenuView` and
/// `NvContextMenuOverlayComponent`.
public struct NvContextMenuItemsBuilder: View {
    public nonisolated let items: [NvContextMenuItem]
    public nonisolated let onAction: (@Sendable (UInt32) -> Void)?
    public nonisolated let onDeferredRequest: (@Sendable (UInt32) -> Void)?

    public nonisolated init(
        items: [NvContextMenuItem],
        onAction: (@Sendable (UInt32) -> Void)? = nil,
        onDeferredRequest: (@Sendable (UInt32) -> Void)? = nil
    ) {
        self.items = items
        self.onAction = onAction
        self.onDeferredRequest = onDeferredRequest
    }

    public var body: some View {
        ForEach(Array(items.enumerated()), id: \.offset) { _, item in
            switch item {
            case let .action(id, title, subtitle, icon, attributes, state):
                let role: ButtonRole? = attributes.contains(.destructive) ? .destructive : nil
                Button(role: role) {
                    if !attributes.contains(.disabled) {
                        onAction?(id)
                    }
                } label: {
                    actionLabel(title: title, subtitle: subtitle, icon: icon, state: state)
                }
                .disabled(attributes.contains(.disabled))
            case let .submenu(_, title, _, icon, options, children):
                if options.contains(.displayInline) {
                    Section(header: title.isEmpty ? Text("") : Text(title)) {
                        NvContextMenuItemsBuilder(
                            items: children,
                            onAction: onAction,
                            onDeferredRequest: onDeferredRequest
                        )
                    }
                } else {
                    Menu {
                        NvContextMenuItemsBuilder(
                            items: children,
                            onAction: onAction,
                            onDeferredRequest: onDeferredRequest
                        )
                    } label: {
                        if let icon, !icon.isEmpty {
                            Label(title, systemImage: icon)
                        } else {
                            Text(title)
                        }
                    }
                }
            case .separator:
                Divider()
            case let .deferred(deferredId):
                Button("Loading\u{2026}") {}
                    .disabled(true)
                    .onAppear { onDeferredRequest?(deferredId) }
            }
        }
    }

    @ViewBuilder
    private func actionLabel(
        title: String,
        subtitle: String?,
        icon: String?,
        state: NvMenuItemState
    ) -> some View {
        let resolvedIcon: String? = switch state {
        case .on: "checkmark"
        case .mixed: "minus"
        case .off: icon
        }
        if let resolvedIcon, !resolvedIcon.isEmpty {
            if let subtitle, !subtitle.isEmpty {
                Label {
                    VStack(alignment: .leading) {
                        Text(title)
                        Text(subtitle).font(.caption)
                    }
                } icon: {
                    Image(systemName: resolvedIcon)
                }
            } else {
                Label(title, systemImage: resolvedIcon)
            }
        } else if let subtitle, !subtitle.isEmpty {
            VStack(alignment: .leading) {
                Text(title)
                Text(subtitle).font(.caption)
            }
        } else {
            Text(title)
        }
    }
}

/// Standalone SwiftUI modifier view attaching `.contextMenu` (with optional custom preview) to
/// `content`.
public struct NvContextMenuView<Content: View, Preview: View>: View {
    public nonisolated let model: NvContextMenuModel
    public nonisolated let onAction: (@Sendable (UInt32) -> Void)?
    public nonisolated let onDeferredRequest: (@Sendable (UInt32) -> Void)?
    private let content: Content
    private let preview: Preview?

    public init(
        model: NvContextMenuModel,
        onAction: (@Sendable (UInt32) -> Void)? = nil,
        onDeferredRequest: (@Sendable (UInt32) -> Void)? = nil,
        @ViewBuilder content: () -> Content,
        @ViewBuilder preview: () -> Preview
    ) {
        self.model = model
        self.onAction = onAction
        self.onDeferredRequest = onDeferredRequest
        self.content = content()
        self.preview = preview()
    }

    public var body: some View {
        let resolved = model.resolvedItems()
        let base = Group {
            if model.disabled || resolved.isEmpty {
                content
            } else if let preview {
                content.contextMenu {
                    NvContextMenuItemsBuilder(
                        items: resolved,
                        onAction: onAction,
                        onDeferredRequest: onDeferredRequest
                    )
                } preview: {
                    preview
                }
            } else {
                content.contextMenu {
                    NvContextMenuItemsBuilder(
                        items: resolved,
                        onAction: onAction,
                        onDeferredRequest: onDeferredRequest
                    )
                }
            }
        }
        if !model.label.isEmpty {
            base.accessibilityLabel(Text(model.label))
        } else {
            base
        }
    }
}

public extension NvContextMenuView where Preview == EmptyView {
    init(
        model: NvContextMenuModel,
        onAction: (@Sendable (UInt32) -> Void)? = nil,
        onDeferredRequest: (@Sendable (UInt32) -> Void)? = nil,
        @ViewBuilder content: () -> Content
    ) {
        self.model = model
        self.onAction = onAction
        self.onDeferredRequest = onDeferredRequest
        self.content = content()
        self.preview = nil
    }
}
#endif
