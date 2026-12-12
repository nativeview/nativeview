import CNvAbi
import CoreGraphics
import Foundation
import NativeViewContextMenuApple
import NativeViewHost
import NativeViewSwiftUI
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

internal struct NvSwiftUIContextMenuOverlayView: View {
    let descriptor: NvContextMenuDescriptor
    let controller: NvSurfaceController

    @MainActor
    internal func dispatchAction(_ itemId: UInt32) {
        guard !descriptor.isDisabled else { return }
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId,
            nodeId: descriptor.id.raw,
            timestampUs: NvEvent.nowUs(),
            kind: .tableEvent,
            payload: .tableWords(
                table: NvContextMenuTables.ContextMenu.key,
                event: NvContextMenuTables.ContextMenu.Event.action.rawValue,
                p0: itemId
            )
        ))
    }

    @MainActor
    internal func dispatchDeferredRequest(_ deferredId: UInt32) {
        guard !descriptor.isDisabled else { return }
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId,
            nodeId: descriptor.id.raw,
            timestampUs: NvEvent.nowUs(),
            kind: .tableEvent,
            payload: .tableWords(
                table: NvContextMenuTables.ContextMenu.key,
                event: NvContextMenuTables.ContextMenu.Event.deferredRequest.rawValue,
                p0: deferredId
            )
        ))
    }

    #if os(watchOS)
    @MainActor
    internal func dispatchLifecycle(_ event: NvContextMenuTables.ContextMenu.Event) {
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId,
            nodeId: descriptor.id.raw,
            timestampUs: NvEvent.nowUs(),
            kind: .tableEvent,
            payload: .tableWords(
                table: NvContextMenuTables.ContextMenu.key,
                event: event.rawValue
            )
        ))
    }
    #endif

    var body: some View {
        let frame = descriptor.frame
        let outer = descriptor.visibleClip.map { frame.intersection($0) } ?? frame
        let resolved = descriptor.model.resolvedItems()

        let hitArea = Color.clear
            .contentShape(Rectangle())
            .frame(width: frame.width, height: frame.height)
            .modifier(NvContextMenuAttachmentModifier(
                disabled: descriptor.isDisabled || resolved.isEmpty,
                title: descriptor.model.spec.title,
                items: resolved,
                previewConfig: descriptor.model.spec.preview,
                onAction: { id in Task { @MainActor in dispatchAction(id) } },
                onDeferredRequest: { id in Task { @MainActor in dispatchDeferredRequest(id) } },
                onLifecycle: { event in
                    #if os(watchOS)
                    Task { @MainActor in dispatchLifecycle(event) }
                    #else
                    _ = event
                    #endif
                }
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

private struct NvContextMenuAttachmentModifier: ViewModifier {
    let disabled: Bool
    let title: String
    let items: [NvContextMenuItem]
    let previewConfig: NvContextMenuPreviewConfig?
    let onAction: @Sendable (UInt32) -> Void
    let onDeferredRequest: @Sendable (UInt32) -> Void
    let onLifecycle: @Sendable (NvContextMenuTables.ContextMenu.Event) -> Void

    func body(content: Content) -> some View {
        #if os(watchOS)
        content.modifier(NvWatchContextMenuModifier(
            disabled: disabled,
            title: title,
            items: items,
            onAction: onAction,
            onDeferredRequest: onDeferredRequest,
            onWillOpen: { onLifecycle(.willOpen) },
            onDidOpen: { onLifecycle(.didOpen) },
            onWillClose: { onLifecycle(.willClose) },
            onDidClose: { onLifecycle(.didClose) }
        ))
        #elseif os(tvOS)
        if disabled {
            content
        } else {
            content.contextMenu {
                NvContextMenuItemsBuilder(
                    items: items,
                    onAction: onAction,
                    onDeferredRequest: onDeferredRequest
                )
            }
        }
        #else
        if disabled {
            content
        } else if let pv = previewConfig, pv.width > 0, pv.height > 0 {
            let radius = pv.borderRadius >= 0
                ? CGFloat(pv.borderRadius)
                : CGFloat(NvContextMenuModel.previewDefaultRadiusPx)
            content.contextMenu {
                NvContextMenuItemsBuilder(
                    items: items,
                    onAction: onAction,
                    onDeferredRequest: onDeferredRequest
                )
            } preview: {
                RoundedRectangle(cornerRadius: radius)
                    .fill(.regularMaterial)
                    .overlay {
                        if !title.isEmpty {
                            Text(title).font(.headline).padding()
                        }
                    }
                    .frame(width: CGFloat(pv.width), height: CGFloat(pv.height))
            }
        } else {
            content.contextMenu {
                NvContextMenuItemsBuilder(
                    items: items,
                    onAction: onAction,
                    onDeferredRequest: onDeferredRequest
                )
            }
        }
        #endif
    }
}

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` attaching `.contextMenu` (with preview support)
/// to any live node carrying `nv.context_menu` (`NvContextMenuTables.ContextMenu.key`).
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
