import CNvAbi
import CoreGraphics
import Foundation
import NativeViewContextMenuApple
import NativeViewHost
import NativeViewWatchOS
import SwiftUI

/// Mounted overlay descriptor for one live visible `nv.context_menu` node in surface coordinates.
public struct NvContextMenuDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let model: NvContextMenuModel
    public let coreDisabled: Bool
    public let isDisabled: Bool
    public let opacity: Double
    public let accessibilityLabel: String
    public let accessibilityHidden: Bool

    public var dismissRevision: UInt32 { model.dismissRevision }
    public var accessories: [NvContextMenuAccessory] { model.spec.accessories }
    public var preview: NvContextMenuPreviewConfig? { model.spec.preview }

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        model: NvContextMenuModel,
        coreDisabled: Bool,
        opacity: Double = 1.0,
        accessibilityLabel: String = "",
        accessibilityHidden: Bool = false
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.model = model
        self.coreDisabled = coreDisabled
        self.isDisabled = model.disabled || coreDisabled
        self.opacity = opacity.isFinite ? min(1.0, max(0.0, opacity)) : 1.0
        self.accessibilityLabel = accessibilityLabel
        self.accessibilityHidden = accessibilityHidden
    }
}

/// Sends one `nv.context_menu` table event of a context-menu target node.
@MainActor
struct NvContextMenuEvents {
    weak var controller: NvSurfaceController?
    let nodeId: UInt32

    func send(_ event: NvContextMenuTables.ContextMenu.Event, _ word: UInt32 = 0) {
        guard let controller else { return }
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId,
            nodeId: nodeId,
            timestampUs: NvEvent.nowUs(),
            kind: .tableEvent,
            payload: .tableWords(table: NvContextMenuTables.ContextMenu.key, event: event.rawValue, p0: word)
        ))
    }
}

/// SwiftUI preview card rendered when a context menu spec declares a `PreviewConfig`.
struct NvContextMenuPreviewCard: View {
    let title: String
    let label: String
    let config: NvContextMenuPreviewConfig

    var body: some View {
        let radius = config.borderRadius >= 0
            ? CGFloat(config.borderRadius)
            : CGFloat(NvContextMenuModel.previewDefaultRadiusPx)
        let width: CGFloat? = config.width > 0 ? CGFloat(config.width) : nil
        let height: CGFloat? = config.height > 0 ? CGFloat(config.height) : nil
        let stretchWidth = config.sizeMode == .stretch && width == nil
        let displayTitle = !title.isEmpty ? title : label
        Group {
            if let bg = config.backgroundColor {
                RoundedRectangle(cornerRadius: radius)
                    .fill(nvContextMenuColor(rgba: bg))
            } else {
                RoundedRectangle(cornerRadius: radius)
                    .fill(.regularMaterial)
            }
        }
        .overlay {
            if !displayTitle.isEmpty {
                Text(displayTitle)
                    .font(.headline)
                    .multilineTextAlignment(.center)
                    .padding()
            }
        }
        .frame(width: width, height: height)
        .frame(maxWidth: stretchWidth ? .infinity : nil)
    }
}

internal struct NvSwiftUIContextMenuOverlayView: View {
    let descriptor: NvContextMenuDescriptor
    let controller: NvSurfaceController

    var body: some View {
        let frame = descriptor.frame
        let outer = descriptor.visibleClip.map { frame.intersection($0) } ?? frame
        let resolved = descriptor.model.resolvedItems()
        let events = NvContextMenuEvents(controller: controller, nodeId: descriptor.id.raw)
        let enabled = !descriptor.isDisabled
        let hitArea = Color.clear
            .contentShape(Rectangle())
            .frame(width: frame.width, height: frame.height)
            .modifier(NvContextMenuAttachmentModifier(
                disabled: descriptor.isDisabled || resolved.isEmpty,
                title: descriptor.model.spec.title,
                label: descriptor.accessibilityLabel,
                items: resolved,
                preview: descriptor.model.spec.preview,
                dismissRevision: descriptor.model.dismissRevision,
                onAction: { id in Task { @MainActor in if enabled { events.send(.action, id) } } },
                onDeferredRequest: { id in Task { @MainActor in if enabled { events.send(.deferredRequest, id) } } },
                onLifecycle: { event in Task { @MainActor in events.send(event) } }
            ))
            .accessibilityLabel(descriptor.accessibilityLabel.isEmpty ? Text("") : Text(descriptor.accessibilityLabel))
            .accessibilityHidden(descriptor.accessibilityHidden)

        Color.clear
            .frame(width: outer.width, height: outer.height)
            .overlay(alignment: .topLeading) {
                hitArea.offset(x: frame.minX - outer.minX, y: frame.minY - outer.minY)
            }
            .clipped()
    }
}

/// Pure SwiftUI / watchOS context menu attachment (long-press sheet on watchOS with programmatic
/// `dismissRevision` support; `.contextMenu` with optional preview on host tests).
private struct NvContextMenuAttachmentModifier: ViewModifier {
    let disabled: Bool
    let title: String
    let label: String
    let items: [NvContextMenuItem]
    let preview: NvContextMenuPreviewConfig?
    let dismissRevision: UInt32
    let onAction: @Sendable (UInt32) -> Void
    let onDeferredRequest: @Sendable (UInt32) -> Void
    let onLifecycle: @Sendable (NvContextMenuTables.ContextMenu.Event) -> Void

    func body(content: Content) -> some View {
        #if os(watchOS)
        content.modifier(NvWatchContextMenuModifier(
            disabled: disabled,
            title: title,
            items: items,
            dismissRevision: dismissRevision,
            onAction: onAction,
            onDeferredRequest: onDeferredRequest,
            onWillOpen: { onLifecycle(.willOpen) },
            onDidOpen: { onLifecycle(.didOpen) },
            onWillClose: { onLifecycle(.willClose) },
            onDidClose: { onLifecycle(.didClose) }
        ))
        #else
        if disabled {
            content
        } else if let preview {
            content.contextMenu {
                NvContextMenuItemsBuilder(items: items, onAction: onAction, onDeferredRequest: onDeferredRequest)
            } preview: {
                NvContextMenuPreviewCard(title: title, label: label, config: preview)
            }
        } else {
            content.contextMenu {
                NvContextMenuItemsBuilder(items: items, onAction: onAction, onDeferredRequest: onDeferredRequest)
            }
        }
        #endif
    }
}

/// SwiftUI `NvSwiftUIOverlayComponent` presenting the OS context menu of every live node carrying
/// `nv.context_menu` (`NvContextMenuTables.ContextMenu.key`): `NSMenu` on macOS,
/// `UIContextMenuInteraction` (with preview) on iOS / visionOS, `.contextMenu` on tvOS, a sheet on
/// watchOS. Every other press on the node still reaches the scene.
public final class NvContextMenuOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvContextMenuTables.ContextMenu.key }

    public var mountsNativeOverlays: Bool { true }

    public var rendersChildrenInOverlay: Bool { false }

    public func makeDescriptor(
        tables: NvRuntimeTables,
        table: TableReader,
        rowIndex: Int,
        nodeIndex: Int,
        nodeId: NodeId,
        borderBox: CGRect,
        visibleClip: CGRect?,
        opacity: Double
    ) -> NvAnyOverlayDescriptor? {
        let clipped = visibleClip.map { borderBox.intersection($0) } ?? borderBox
        guard !clipped.isNull, clipped.width > 0, clipped.height > 0 else { return nil }
        guard let model = NvContextMenuModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) },
            resolveResource: { tables.flatResource($0, kind: $1) }
        ) else { return nil }

        let a11y = tables.accessibility(nodeIndex)
        let a11yLabel = a11y?.label?.isEmpty == false ? a11y?.label : nil
        let payload = NvContextMenuDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            model: model,
            coreDisabled: tables.isSubtreeDisabled(nodeIndex),
            opacity: opacity,
            accessibilityLabel: a11yLabel ?? model.label,
            accessibilityHidden: a11y?.hidden == true
        )
        return NvAnyOverlayDescriptor(
            id: nodeId,
            tableKey: tableKey,
            frame: borderBox,
            visibleClip: visibleClip,
            opacity: opacity,
            payload: payload
        )
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvContextMenuDescriptor.self) else {
            return AnyView(EmptyView())
        }
        return AnyView(NvSwiftUIContextMenuOverlayView(descriptor: desc, controller: controller).id(desc.id))
    }
}

public extension NvSceneStore {
    /// Returns every live visible `nv.context_menu` descriptor collected by a registered
    /// ``NvContextMenuOverlayComponent`` in paint order.
    func contextMenus() -> [NvContextMenuDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvContextMenuDescriptor.self)
        }
    }
}
