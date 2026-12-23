import Foundation
import NativeViewHost

/// One navigation hop into a nested submenu (used by watchOS `NavigationStack` drill-down).
public struct NvContextMenuSubmenuHop: Hashable, Sendable {
    public let id: UInt32
    public let index: Int

    public init(id: UInt32, index: Int) {
        self.id = id
        self.index = index
    }
}

/// Route identifying a nested submenu inside a live `[NvContextMenuItem]` tree.
public struct NvContextMenuSubmenuRoute: Hashable, Sendable {
    public let path: [NvContextMenuSubmenuHop]

    public init(path: [NvContextMenuSubmenuHop] = []) {
        self.path = path
    }

    public func appending(_ hop: NvContextMenuSubmenuHop) -> Self {
        Self(path: path + [hop])
    }

    /// Resolves the submenu title and live children at `path` inside `rootItems`.
    /// Matches by non-zero submenu `id` first so live deferred splicing before the submenu
    /// preserves navigation stability, falling back to non-inline submenu ordinal when `id == 0`.
    public func resolve(in rootItems: [NvContextMenuItem]) -> (title: String, children: [NvContextMenuItem])? {
        var current = rootItems
        var resolvedTitle = ""
        for hop in path {
            let submenus = Self.collectNonInlineSubmenus(in: current, depth: 0)
            let candidate: NvContextMenuItem? = {
                if hop.id != 0, let byId = submenus.first(where: {
                    if case let .submenu(subId, _, _, _, _, _, _, _, _) = $0 { return subId == hop.id }
                    return false
                }) {
                    return byId
                }
                if hop.index >= 0, hop.index < submenus.count {
                    return submenus[hop.index]
                }
                return nil
            }()
            guard case let .submenu(_, title, _, _, _, _, _, _, children) = candidate else {
                return nil
            }
            resolvedTitle = title
            current = children
        }
        return (resolvedTitle, current)
    }

    internal static func collectNonInlineSubmenus(in items: [NvContextMenuItem], depth: Int) -> [NvContextMenuItem] {
        guard depth <= NvContextMenuCodec.maxDepth else { return [] }
        var out: [NvContextMenuItem] = []
        for item in items {
            if case let .submenu(_, _, _, _, _, _, opts, _, children) = item {
                if opts.contains(.displayInline) {
                    out.append(contentsOf: collectNonInlineSubmenus(in: children, depth: depth + 1))
                } else {
                    out.append(item)
                }
            }
        }
        return out
    }
}

/// One grouped entry for watchOS `List` rendering, preserving the level-wide non-inline submenu
/// ordinal across `.separator` splits and inline `.submenu` wrappers.
internal struct NvWatchIndexedItem {
    let item: NvContextMenuItem
    let submenuOrdinal: Int
}

internal func nvContextMenuIndexSections(_ items: [NvContextMenuItem]) -> [[NvWatchIndexedItem]] {
    var ordinal = 0
    return nvContextMenuIndexSections(items, nextOrdinal: &ordinal)
}

private func nvContextMenuIndexSections(
    _ items: [NvContextMenuItem],
    nextOrdinal: inout Int
) -> [[NvWatchIndexedItem]] {
    var groups: [[NvWatchIndexedItem]] = []
    var current: [NvWatchIndexedItem] = []
    for item in items {
        if case .separator = item {
            if !current.isEmpty {
                groups.append(current)
                current = []
            }
        } else if case let .submenu(_, _, _, _, _, _, opts, _, children) = item {
            if opts.contains(.displayInline) {
                let startOrd = nextOrdinal
                nextOrdinal += NvContextMenuSubmenuRoute.collectNonInlineSubmenus(in: children, depth: 0).count
                current.append(NvWatchIndexedItem(item: item, submenuOrdinal: startOrd))
            } else {
                let ord = nextOrdinal
                nextOrdinal += 1
                current.append(NvWatchIndexedItem(item: item, submenuOrdinal: ord))
            }
        } else {
            current.append(NvWatchIndexedItem(item: item, submenuOrdinal: -1))
        }
    }
    if !current.isEmpty {
        groups.append(current)
    }
    return groups
}

/// Splits a menu item list on `.separator` boundaries into non-empty grouped chunks for `List`
/// presentation on watchOS.
public func nvContextMenuSplitSections(_ items: [NvContextMenuItem]) -> [[NvContextMenuItem]] {
    var groups: [[NvContextMenuItem]] = []
    var current: [NvContextMenuItem] = []
    for item in items {
        if case .separator = item {
            if !current.isEmpty {
                groups.append(current)
                current = []
            }
        } else {
            current.append(item)
        }
    }
    if !current.isEmpty {
        groups.append(current)
    }
    return groups
}

#if canImport(SwiftUI) && os(watchOS)
import SwiftUI

/// watchOS `List` rows for one menu level inside `NavigationStack`, supporting actions,
/// destructive `ButtonRole`, checkmarks/mixed icons, subtitles, inline `Section` submenus,
/// `NavigationLink` drill-down for nested submenus, and deferred item resolution.
internal struct NvWatchContextMenuListContent: View {
    let items: [NvContextMenuItem]
    let routePrefix: NvContextMenuSubmenuRoute?
    let ordinalBase: Int
    let onAction: (@Sendable (UInt32) -> Void)?
    let onDeferredRequest: (@Sendable (UInt32) -> Void)?
    let onDismiss: (@MainActor () -> Void)?

    init(
        items: [NvContextMenuItem],
        routePrefix: NvContextMenuSubmenuRoute?,
        ordinalBase: Int = 0,
        onAction: (@Sendable (UInt32) -> Void)?,
        onDeferredRequest: (@Sendable (UInt32) -> Void)?,
        onDismiss: (@MainActor () -> Void)?
    ) {
        self.items = items
        self.routePrefix = routePrefix
        self.ordinalBase = ordinalBase
        self.onAction = onAction
        self.onDeferredRequest = onDeferredRequest
        self.onDismiss = onDismiss
    }

    var body: some View {
        let groups = nvContextMenuIndexSections(items)
        if groups.count <= 1 {
            renderItems(groups.first ?? [])
        } else {
            ForEach(Array(groups.enumerated()), id: \.offset) { _, group in
                Section {
                    renderItems(group)
                }
            }
        }
    }

    @ViewBuilder
    private func renderItems(_ list: [NvWatchIndexedItem]) -> some View {
        ForEach(Array(list.enumerated()), id: \.offset) { _, indexed in
            let item = indexed.item
            switch item {
            case let .action(id, title, subtitle, icon, iconColor, iconRendering, attributes, state):
                let role: ButtonRole? = attributes.contains(.destructive) ? .destructive : nil
                Button(role: role) {
                    guard !attributes.contains(.disabled) else { return }
                    onAction?(id)
                    if !attributes.contains(.keepsMenuPresented) {
                        onDismiss?()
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
            case let .submenu(id, title, subtitle, icon, iconColor, iconRendering, options, elemSize, children):
                if options.contains(.displayInline) {
                    if elemSize == .small && !children.isEmpty && children.allSatisfy({
                        if case .action = $0 { return true }
                        return false
                    }) {
                        compactActionBar(title: title, items: children)
                    } else if title.isEmpty {
                        Section {
                            NvWatchContextMenuListContent(
                                items: children,
                                routePrefix: routePrefix,
                                ordinalBase: ordinalBase + indexed.submenuOrdinal,
                                onAction: onAction,
                                onDeferredRequest: onDeferredRequest,
                                onDismiss: onDismiss
                            )
                        }
                    } else {
                        Section(title) {
                            NvWatchContextMenuListContent(
                                items: children,
                                routePrefix: routePrefix,
                                ordinalBase: ordinalBase + indexed.submenuOrdinal,
                                onAction: onAction,
                                onDeferredRequest: onDeferredRequest,
                                onDismiss: onDismiss
                            )
                        }
                    }
                } else if let routePrefix {
                    let target = routePrefix.appending(
                        NvContextMenuSubmenuHop(id: id, index: ordinalBase + indexed.submenuOrdinal)
                    )
                    NavigationLink(value: target) {
                        submenuLabel(
                            title: title,
                            subtitle: subtitle,
                            icon: icon,
                            iconColor: iconColor,
                            iconRendering: iconRendering,
                            destructive: options.contains(.destructive)
                        )
                    }
                } else {
                    NavigationLink {
                        List {
                            NvWatchContextMenuListContent(
                                items: children,
                                routePrefix: nil,
                                onAction: onAction,
                                onDeferredRequest: onDeferredRequest,
                                onDismiss: onDismiss
                            )
                        }
                        .navigationTitle(title)
                    } label: {
                        submenuLabel(
                            title: title,
                            subtitle: subtitle,
                            icon: icon,
                            iconColor: iconColor,
                            iconRendering: iconRendering,
                            destructive: options.contains(.destructive)
                        )
                    }
                }
            case .separator:
                EmptyView()
            case let .deferred(deferredId):
                HStack(spacing: 8) {
                    ProgressView()
                    Text("Loading\u{2026}")
                        .foregroundStyle(.secondary)
                }
                .onAppear { onDeferredRequest?(deferredId) }
            }
        }
    }

    @ViewBuilder
    private func compactActionBar(title: String, items: [NvContextMenuItem]) -> some View {
        Section {
            HStack(spacing: 6) {
                ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                    if case let .action(id, label, _, icon, iconColor, iconRendering, attributes, state) = item {
                        let role: ButtonRole? = attributes.contains(.destructive) ? .destructive : nil
                        Button(role: role) {
                            guard !attributes.contains(.disabled) else { return }
                            onAction?(id)
                            if !attributes.contains(.keepsMenuPresented) {
                                onDismiss?()
                            }
                        } label: {
                            Group {
                                if let icon, !icon.isEmpty {
                                    nvContextMenuSymbolImage(
                                        systemName: icon,
                                        iconColor: state == .off ? iconColor : nil,
                                        iconRendering: state == .off ? iconRendering : .automatic
                                    )
                                } else {
                                    Text(label).font(.caption2).lineLimit(1)
                                }
                            }
                            .frame(maxWidth: .infinity)
                        }
                        .accessibilityLabel(Text(label))
                        .disabled(attributes.contains(.disabled))
                    }
                }
            }
        } header: {
            if !title.isEmpty {
                Text(title)
            }
        }
    }

    @ViewBuilder
    private func submenuLabel(
        title: String,
        subtitle: String?,
        icon: String?,
        iconColor: UInt32?,
        iconRendering: NvMenuIconRenderingMode,
        destructive: Bool
    ) -> some View {
        let content = Group {
            if let icon, !icon.isEmpty {
                if let subtitle, !subtitle.isEmpty {
                    Label {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(title)
                            Text(subtitle)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    } icon: {
                        nvContextMenuSymbolImage(
                            systemName: icon,
                            iconColor: iconColor,
                            iconRendering: iconRendering
                        )
                    }
                } else {
                    Label {
                        Text(title)
                    } icon: {
                        nvContextMenuSymbolImage(
                            systemName: icon,
                            iconColor: iconColor,
                            iconRendering: iconRendering
                        )
                    }
                }
            } else if let subtitle, !subtitle.isEmpty {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                    Text(subtitle)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            } else {
                Text(title)
            }
        }
        if destructive {
            content.foregroundStyle(.red)
        } else {
            content
        }
    }
}

/// watchOS context-menu presentation modifier following Apple HIG:
/// `.onLongPressGesture` presenting a `.sheet` (`NavigationStack` + `List`).
public struct NvWatchContextMenuModifier: ViewModifier {
    public let disabled: Bool
    public let title: String
    public let items: [NvContextMenuItem]
    public let dismissRevision: UInt32
    public let onAction: (@Sendable (UInt32) -> Void)?
    public let onDeferredRequest: (@Sendable (UInt32) -> Void)?
    public let onWillOpen: (@Sendable () -> Void)?
    public let onDidOpen: (@Sendable () -> Void)?
    public let onWillClose: (@Sendable () -> Void)?
    public let onDidClose: (@Sendable () -> Void)?

    @State private var isPresented = false
    @State private var navPath: [NvContextMenuSubmenuRoute] = []
    @State private var lastDismissRevision: UInt32?

    public init(
        disabled: Bool,
        title: String,
        items: [NvContextMenuItem],
        dismissRevision: UInt32 = 0,
        onAction: (@Sendable (UInt32) -> Void)? = nil,
        onDeferredRequest: (@Sendable (UInt32) -> Void)? = nil,
        onWillOpen: (@Sendable () -> Void)? = nil,
        onDidOpen: (@Sendable () -> Void)? = nil,
        onWillClose: (@Sendable () -> Void)? = nil,
        onDidClose: (@Sendable () -> Void)? = nil
    ) {
        self.disabled = disabled
        self.title = title
        self.items = items
        self.dismissRevision = dismissRevision
        self.onAction = onAction
        self.onDeferredRequest = onDeferredRequest
        self.onWillOpen = onWillOpen
        self.onDidOpen = onDidOpen
        self.onWillClose = onWillClose
        self.onDidClose = onDidClose
    }

    public func body(content: Content) -> some View {
        let interactive = !disabled && !items.isEmpty
        content
            .onLongPressGesture(minimumDuration: Double(NvContextMenuModel.longPressMs) / 1000.0) {
                guard interactive, !isPresented else { return }
                navPath = []
                onWillOpen?()
                isPresented = true
            }
            .sheet(
                isPresented: $isPresented,
                onDismiss: {
                    navPath = []
                    onWillClose?()
                    onDidClose?()
                }
            ) {
                NavigationStack(path: $navPath) {
                    List {
                        NvWatchContextMenuListContent(
                            items: items,
                            routePrefix: NvContextMenuSubmenuRoute(),
                            onAction: onAction,
                            onDeferredRequest: onDeferredRequest,
                            onDismiss: { isPresented = false }
                        )
                    }
                    .navigationTitle(title)
                    .navigationDestination(for: NvContextMenuSubmenuRoute.self) { route in
                        if let resolved = route.resolve(in: items) {
                            List {
                                NvWatchContextMenuListContent(
                                    items: resolved.children,
                                    routePrefix: route,
                                    onAction: onAction,
                                    onDeferredRequest: onDeferredRequest,
                                    onDismiss: { isPresented = false }
                                )
                            }
                            .navigationTitle(resolved.title)
                        } else {
                            List {
                                NvWatchContextMenuListContent(
                                    items: items,
                                    routePrefix: NvContextMenuSubmenuRoute(),
                                    onAction: onAction,
                                    onDeferredRequest: onDeferredRequest,
                                    onDismiss: { isPresented = false }
                                )
                            }
                            .navigationTitle(title)
                        }
                    }
                }
                .onAppear { onDidOpen?() }
            }
            .task(id: interactive) {
                if !interactive && isPresented {
                    isPresented = false
                }
            }
            .task(id: dismissRevision) {
                if let prev = lastDismissRevision {
                    if dismissRevision != prev && isPresented {
                        isPresented = false
                    }
                    lastDismissRevision = dismissRevision
                } else {
                    lastDismissRevision = dismissRevision
                }
            }
    }
}
#endif
