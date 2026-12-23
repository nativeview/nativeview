#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI

/// Unpacks engine `Rgba` (`r | g << 8 | b << 16 | a << 24`) into a SwiftUI `Color`.
public func nvContextMenuColor(rgba: UInt32) -> Color {
    let r = Double(rgba & 0xFF) / 255.0
    let g = Double((rgba >> 8) & 0xFF) / 255.0
    let b = Double((rgba >> 16) & 0xFF) / 255.0
    let a = Double((rgba >> 24) & 0xFF) / 255.0
    return Color(.sRGB, red: r, green: g, blue: b, opacity: a)
}

@ViewBuilder
internal func nvContextMenuSymbolImage(
    systemName: String,
    iconColor: UInt32?,
    iconRendering: NvMenuIconRenderingMode
) -> some View {
    let base = Image(systemName: systemName)
    let tinted: Bool = iconColor != nil && iconRendering != .multicolor
    switch iconRendering {
    case .monochrome:
        if let iconColor, tinted {
            base.symbolRenderingMode(.monochrome).foregroundStyle(nvContextMenuColor(rgba: iconColor))
        } else {
            base.symbolRenderingMode(.monochrome)
        }
    case .hierarchical:
        if let iconColor, tinted {
            base.symbolRenderingMode(.hierarchical).foregroundStyle(nvContextMenuColor(rgba: iconColor))
        } else {
            base.symbolRenderingMode(.hierarchical)
        }
    case .multicolor:
        base.symbolRenderingMode(.multicolor)
    case .automatic:
        if let iconColor, tinted {
            base.foregroundStyle(nvContextMenuColor(rgba: iconColor))
        } else {
            base
        }
    }
}

@ViewBuilder
internal func nvContextMenuActionLabel(
    title: String,
    subtitle: String?,
    icon: String?,
    iconColor: UInt32? = nil,
    iconRendering: NvMenuIconRenderingMode = .automatic,
    state: NvMenuItemState
) -> some View {
    let resolvedIcon: String? = switch state {
    case .on: "checkmark"
    case .mixed: "minus"
    case .off: icon
    }
    let useCustomTint = state == .off
    if let resolvedIcon, !resolvedIcon.isEmpty {
        if let subtitle, !subtitle.isEmpty {
            Label {
                VStack(alignment: .leading) {
                    Text(title)
                    Text(subtitle)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            } icon: {
                nvContextMenuSymbolImage(
                    systemName: resolvedIcon,
                    iconColor: useCustomTint ? iconColor : nil,
                    iconRendering: useCustomTint ? iconRendering : .automatic
                )
            }
        } else if useCustomTint && (iconColor != nil || iconRendering != .automatic) {
            Label {
                Text(title)
            } icon: {
                nvContextMenuSymbolImage(
                    systemName: resolvedIcon,
                    iconColor: iconColor,
                    iconRendering: iconRendering
                )
            }
        } else {
            Label(title, systemImage: resolvedIcon)
        }
    } else if let subtitle, !subtitle.isEmpty {
        VStack(alignment: .leading) {
            Text(title)
            Text(subtitle)
                .font(.caption)
                .foregroundStyle(.secondary)
        }
    } else {
        Text(title)
    }
}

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
        #if os(watchOS)
        NvWatchContextMenuListContent(
            items: items,
            routePrefix: nil,
            onAction: onAction,
            onDeferredRequest: onDeferredRequest,
            onDismiss: nil
        )
        #else
        ForEach(Array(items.enumerated()), id: \.offset) { _, item in
            switch item {
            case let .action(id, title, subtitle, icon, iconColor, iconRendering, attributes, state):
                let role: ButtonRole? = attributes.contains(.destructive) ? .destructive : nil
                Button(role: role) {
                    if !attributes.contains(.disabled) {
                        onAction?(id)
                    }
                } label: {
                    nvContextMenuActionLabel(
                        title: title,
                        subtitle: subtitle,
                        icon: icon,
                        iconColor: iconColor,
                        iconRendering: iconRendering,
                        state: state
                    )
                }
                .disabled(attributes.contains(.disabled))
            case let .submenu(_, title, _, icon, iconColor, iconRendering, options, _, children):
                if options.contains(.displayInline) {
                    inlineSection(title: title, children: children)
                } else {
                    #if os(tvOS)
                    if #available(tvOS 17.0, *) {
                        Menu {
                            NvContextMenuItemsBuilder(
                                items: children,
                                onAction: onAction,
                                onDeferredRequest: onDeferredRequest
                            )
                        } label: {
                            submenuLabel(title: title, icon: icon, iconColor: iconColor, iconRendering: iconRendering)
                        }
                    } else {
                        inlineSection(title: title, children: children)
                    }
                    #else
                    Menu {
                        NvContextMenuItemsBuilder(
                            items: children,
                            onAction: onAction,
                            onDeferredRequest: onDeferredRequest
                        )
                    } label: {
                        submenuLabel(title: title, icon: icon, iconColor: iconColor, iconRendering: iconRendering)
                    }
                    #endif
                }
            case .separator:
                Divider()
            case let .deferred(deferredId):
                Button("Loading\u{2026}") {}
                    .disabled(true)
                    .onAppear { onDeferredRequest?(deferredId) }
            }
        }
        #endif
    }

    #if !os(watchOS)
    @ViewBuilder
    private func inlineSection(title: String, children: [NvContextMenuItem]) -> some View {
        Section {
            NvContextMenuItemsBuilder(
                items: children,
                onAction: onAction,
                onDeferredRequest: onDeferredRequest
            )
        } header: {
            if !title.isEmpty {
                Text(title)
            }
        }
    }

    @ViewBuilder
    private func submenuLabel(
        title: String,
        icon: String?,
        iconColor: UInt32?,
        iconRendering: NvMenuIconRenderingMode
    ) -> some View {
        if let icon, !icon.isEmpty {
            if iconColor != nil || iconRendering != .automatic {
                Label {
                    Text(title)
                } icon: {
                    nvContextMenuSymbolImage(
                        systemName: icon,
                        iconColor: iconColor,
                        iconRendering: iconRendering
                    )
                }
            } else {
                Label(title, systemImage: icon)
            }
        } else {
            Text(title)
        }
    }
    #endif
}

/// Standalone SwiftUI modifier view attaching platform-native context menu presentation to
/// `content`:
/// - iOS 16+ / macOS 13+ / visionOS 1+: `.contextMenu(menuItems:preview:)` + `Menu` submenus.
/// - tvOS 16+: `.contextMenu(menuItems:)` (with `Menu` submenus on tvOS 17+, inline `Section` fallback on tvOS 16).
/// - watchOS 9+: `.onLongPressGesture` presenting a `.sheet` (`NavigationStack` + `List`).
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
            #if os(watchOS)
            content.modifier(NvWatchContextMenuModifier(
                disabled: model.disabled || resolved.isEmpty,
                title: model.spec.title,
                items: resolved,
                dismissRevision: model.dismissRevision,
                onAction: onAction,
                onDeferredRequest: onDeferredRequest
            ))
            #elseif os(tvOS)
            if model.disabled || resolved.isEmpty {
                content
            } else {
                content.contextMenu {
                    NvContextMenuItemsBuilder(
                        items: resolved,
                        onAction: onAction,
                        onDeferredRequest: onDeferredRequest
                    )
                }
            }
            #else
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
            #endif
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
