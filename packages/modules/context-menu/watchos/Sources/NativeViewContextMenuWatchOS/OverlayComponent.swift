import CNvAbi
import CoreGraphics
import Foundation
import NativeViewContextMenuApple
import NativeViewHost
import NativeViewWatchOS
import SwiftUI
#if canImport(AppKit)
import AppKit
#elseif canImport(UIKit)
import UIKit
#elseif canImport(WatchKit)
import WatchKit
#endif

/// Mounted overlay descriptor for one live visible `nv.context_menu` node in surface coordinates.
public struct NvContextMenuDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId; public let frame: CGRect; public let visibleClip: CGRect?
    public let model: NvContextMenuModel; public let coreDisabled: Bool; public let isDisabled: Bool
    public let opacity: Double; public let accessibilityLabel: String; public let accessibilityHidden: Bool
    public var dismissRevision: UInt32 { model.dismissRevision }
    public var accessories: [NvContextMenuAccessory] { model.spec.accessories }
    public var preview: NvContextMenuPreviewConfig? { model.spec.preview }

    public init(
        id: NodeId, frame: CGRect, visibleClip: CGRect?, model: NvContextMenuModel, coreDisabled: Bool,
        opacity: Double = 1.0, accessibilityLabel: String = "", accessibilityHidden: Bool = false
    ) {
        self.id = id; self.frame = frame; self.visibleClip = visibleClip; self.model = model
        self.coreDisabled = coreDisabled; self.isDisabled = model.disabled || coreDisabled
        self.opacity = opacity.isFinite ? min(1.0, max(0.0, opacity)) : 1.0
        self.accessibilityLabel = accessibilityLabel; self.accessibilityHidden = accessibilityHidden
    }
}

/// Feeds hold->drag->release scrub samples (`EventFlags.scrub`) from SwiftUI context-menu overlay
/// drags through `NvSurfaceController.session.dispatchEx`, resolving interactive accessory targets.
@MainActor
public final class NvContextMenuScrubber {
    private weak var controller: NvSurfaceController?
    private var batch = EventBatchBuilder()
    public private(set) var active = false

    public init(controller: NvSurfaceController?) { self.controller = controller }

    @discardableResult
    public func begin(at surfacePoint: CGPoint, pointerType: UInt8 = UInt8(nvPointerTypeTouch)) -> UInt32 {
        if active { cancel(at: surfacePoint, pointerType: pointerType) }
        active = true
        return send(.pointerDown, at: surfacePoint, nodeId: 0, pointerType: pointerType)
    }
    @discardableResult
    public func update(at surfacePoint: CGPoint, accessories: [NvContextMenuAccessory], pointerType: UInt8 = UInt8(nvPointerTypeTouch)) -> UInt32 {
        guard active else { return 0 }
        return send(.pointerMove, at: surfacePoint, nodeId: resolveAccessoryNode(at: surfacePoint, accessories: accessories), pointerType: pointerType)
    }
    @discardableResult
    public func end(at surfacePoint: CGPoint, accessories: [NvContextMenuAccessory], pointerType: UInt8 = UInt8(nvPointerTypeTouch)) -> UInt32 {
        guard active else { return 0 }
        active = false
        return send(.pointerUp, at: surfacePoint, nodeId: resolveAccessoryNode(at: surfacePoint, accessories: accessories), pointerType: pointerType)
    }
    @discardableResult
    public func cancel(at surfacePoint: CGPoint = .zero, pointerType: UInt8 = UInt8(nvPointerTypeTouch)) -> UInt32 {
        guard active else { return 0 }
        active = false
        return send(.pointerCancel, at: surfacePoint, nodeId: 0, pointerType: pointerType)
    }

    /// Deepest live visible interactive node inside `accessories` containing `surfacePoint` (0: none).
    public func resolveAccessoryNode(at surfacePoint: CGPoint, accessories: [NvContextMenuAccessory]) -> UInt32 {
        guard let controller, !accessories.isEmpty else { return 0 }
        let store = controller.store
        return store.withTables { t in
            func visualRect(_ start: Int) -> CGRect {
                var r = t.rect(start), idx = start
                for _ in 0...t.scene.nodeCapacity {
                    guard let row = t.scene.row(idx), row.parent != 0, let p = t.scene.index(of: NodeId(raw: row.parent)), p != idx else { break }
                    if t.isScroll(p), let pid = t.scene.nodeId(at: p) { let o = store.scrollOffset(for: pid); r = r.offsetBy(dx: -o.x, dy: -o.y) }
                    idx = p
                }
                return r
            }
            func walk(_ idx: Int) -> UInt32 {
                guard idx > 0, t.scene.isLive(idx), !t.isDisplayNone(idx), !t.isSubtreeDisabled(idx) else { return 0 }
                if let kids = t.scene.children(of: idx) {
                    for raw in kids.reversed() { if let c = t.scene.index(of: NodeId(raw: raw)) { let h = walk(c); if h != 0 { return h } } }
                }
                guard visualRect(idx).contains(surfacePoint) else { return 0 }
                return (t.interactionEvents(idx) != 0 || t.registeredOverlayComponent(at: idx) != nil) ? (t.scene.nodeId(at: idx)?.raw ?? 0) : 0
            }
            for acc in accessories.reversed() where acc.interactive && acc.nodeId != 0 {
                if let r = t.scene.index(of: NodeId(raw: acc.nodeId)) { let h = walk(r); if h != 0 { return h } }
            }
            return 0
        } ?? 0
    }

    private func send(_ event: InteractionEventId, at p: CGPoint, nodeId: UInt32, pointerType: UInt8) -> UInt32 {
        guard let controller else { return 0 }
        batch.clear()
        batch.pushTableEvent(table: Key64(nvTableInteraction), surface: controller.surfaceId, node: nodeId, timestamp: EventRecord.nowUs(), event: event.rawValue, flags: .scrub, p0: Float(p.x).bitPattern, p1: Float(p.y).bitPattern, p2: 1, p3: (UInt32(pointerType) << nvPointerTypeShift) | nvPointerPrimaryBit)
        let outcome = (try? batch.withRawBatch { try controller.session.dispatchEx($0) })?.pointerOutcome ?? 0
        batch.clear(); controller.store.sync(); Self.performHaptics(outcome)
        return outcome
    }

    private static func performHaptics(_ outcome: UInt32) {
        let sel = (outcome & nvPointerOutcomeHapticSelection) != 0, imp = (outcome & nvPointerOutcomeHapticImpact) != 0
        guard sel || imp else { return }
        #if os(macOS)
        NSHapticFeedbackManager.defaultPerformer.perform(sel ? .alignment : .levelChange, performanceTime: .now)
        #elseif os(iOS)
        if imp { UIImpactFeedbackGenerator(style: .light).impactOccurred() } else { UISelectionFeedbackGenerator().selectionChanged() }
        #elseif os(watchOS)
        WKInterfaceDevice.current().play(imp ? .click : .directionUp)
        #endif
    }
}

/// Sends one `nv.context_menu` table event of a context-menu target node.
@MainActor
struct NvContextMenuEvents {
    weak var controller: NvSurfaceController?
    let nodeId: UInt32

    func send(_ event: NvContextMenuTables.ContextMenu.Event, _ word: UInt32 = 0) {
        controller?.dispatchTableEvent(NvContextMenuTables.ContextMenu.key, event.rawValue, node: NodeId(raw: nodeId), p0: word)
    }
}

/// SwiftUI preview card rendered when a context menu spec declares a `PreviewConfig`.
struct NvContextMenuPreviewCard: View {
    let title: String
    let label: String
    let config: NvContextMenuPreviewConfig

    var body: some View {
        let radius = config.borderRadius >= 0 ? CGFloat(config.borderRadius) : CGFloat(NvContextMenuModel.previewDefaultRadiusPx)
        let width: CGFloat? = config.width > 0 ? CGFloat(config.width) : nil
        let height: CGFloat? = config.height > 0 ? CGFloat(config.height) : nil
        let displayTitle = !title.isEmpty ? title : label
        Group {
            if let bg = config.backgroundColor { RoundedRectangle(cornerRadius: radius).fill(nvContextMenuColor(rgba: bg)) }
            else if #available(watchOS 10, *) { RoundedRectangle(cornerRadius: radius).fill(.regularMaterial) }
            else { RoundedRectangle(cornerRadius: radius).fill(Color.secondary.opacity(0.3)) }
        }
        .overlay { if !displayTitle.isEmpty { Text(displayTitle).font(.headline).multilineTextAlignment(.center).padding() } }
        .frame(width: width, height: height)
        .frame(maxWidth: config.sizeMode == .stretch && width == nil ? .infinity : nil)
    }
}

internal struct NvSwiftUIContextMenuOverlayView: View {
    let descriptor: NvContextMenuDescriptor
    let controller: NvSurfaceController
    @State private var scrubber: NvContextMenuScrubber?
    @State private var menuPresented = false

    var body: some View {
        let frame = descriptor.frame, outer = descriptor.visibleClip.map { frame.intersection($0) } ?? frame
        let resolved = descriptor.model.resolvedItems(), enabled = !descriptor.isDisabled
        let events = NvContextMenuEvents(controller: controller, nodeId: descriptor.id.raw)
        let scrubGesture = DragGesture(minimumDistance: 0, coordinateSpace: .local)
            .onChanged { v in
                guard menuPresented && enabled && !descriptor.accessories.isEmpty else { return }
                let s = scrubber ?? { let n = NvContextMenuScrubber(controller: controller); scrubber = n; return n }()
                let pt = CGPoint(x: frame.minX + v.location.x, y: frame.minY + v.location.y)
                if !s.active { s.begin(at: pt) }; s.update(at: pt, accessories: descriptor.accessories)
            }
            .onEnded { v in
                guard let s = scrubber, s.active else { return }
                s.end(at: CGPoint(x: frame.minX + v.location.x, y: frame.minY + v.location.y), accessories: descriptor.accessories)
            }
        let hitArea = Color.clear.contentShape(Rectangle()).frame(width: frame.width, height: frame.height)
            .simultaneousGesture(scrubGesture)
            .modifier(NvContextMenuAttachmentModifier(
                disabled: descriptor.isDisabled || resolved.isEmpty, title: descriptor.model.spec.title, label: descriptor.accessibilityLabel,
                items: resolved, preview: descriptor.model.spec.preview, dismissRevision: descriptor.model.dismissRevision,
                onAction: { id in Task { @MainActor in if enabled { events.send(.action, id) } } },
                onDeferredRequest: { id in Task { @MainActor in if enabled { events.send(.deferredRequest, id) } } },
                onLifecycle: { ev in Task { @MainActor in
                    if ev == .willOpen || ev == .didOpen { menuPresented = true } else if ev == .willClose || ev == .didClose { menuPresented = false; scrubber?.cancel() }
                    events.send(ev)
                } }
            ))
            .onDisappear { menuPresented = false; scrubber?.cancel() }
            .onChange(of: descriptor.dismissRevision) { _ in menuPresented = false; scrubber?.cancel() }
            .accessibilityLabel(descriptor.accessibilityLabel.isEmpty ? Text("") : Text(descriptor.accessibilityLabel))
            .accessibilityHidden(descriptor.accessibilityHidden)

        Color.clear.frame(width: outer.width, height: outer.height)
            .overlay(alignment: .topLeading) { hitArea.offset(x: frame.minX - outer.minX, y: frame.minY - outer.minY) }
            .clipped()
    }
}

private struct NvContextMenuAttachmentModifier: ViewModifier {
    let disabled: Bool; let title: String; let label: String; let items: [NvContextMenuItem]
    let preview: NvContextMenuPreviewConfig?; let dismissRevision: UInt32
    let onAction: @Sendable (UInt32) -> Void; let onDeferredRequest: @Sendable (UInt32) -> Void
    let onLifecycle: @Sendable (NvContextMenuTables.ContextMenu.Event) -> Void

    func body(content: Content) -> some View {
        #if os(watchOS)
        content.modifier(NvWatchContextMenuModifier(
            disabled: disabled, title: title, items: items, dismissRevision: dismissRevision,
            onAction: onAction, onDeferredRequest: onDeferredRequest,
            onWillOpen: { onLifecycle(.willOpen) }, onDidOpen: { onLifecycle(.didOpen) },
            onWillClose: { onLifecycle(.willClose) }, onDidClose: { onLifecycle(.didClose) }
        ))
        #else
        if disabled { content }
        else if let preview {
            content.contextMenu {
                NvContextMenuItemsBuilder(items: items, onAction: onAction, onDeferredRequest: onDeferredRequest)
            } preview: { NvContextMenuPreviewCard(title: title, label: label, config: preview) }
        } else {
            content.contextMenu {
                NvContextMenuItemsBuilder(items: items, onAction: onAction, onDeferredRequest: onDeferredRequest)
            }
        }
        #endif
    }
}

/// SwiftUI `NvSwiftUIOverlayComponent` presenting the OS context menu of every live node carrying
/// `nv.context_menu` (`NvContextMenuTables.ContextMenu.key`).
public final class NvContextMenuOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}
    public var tableKey: Key64 { NvContextMenuTables.ContextMenu.key }
    public var mountsNativeOverlays: Bool { true }
    public var rendersChildrenInOverlay: Bool { false }

    public func makeDescriptor(
        tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int,
        nodeId: NodeId, borderBox: CGRect, visibleClip: CGRect?, opacity: Double
    ) -> NvAnyOverlayDescriptor? {
        let clipped = visibleClip.map { borderBox.intersection($0) } ?? borderBox
        guard !clipped.isNull, clipped.width > 0, clipped.height > 0,
              let model = NvContextMenuModel.decode(
                  table: table, row: rowIndex,
                  resolveText: { tables.scene.text($0) },
                  resolveResource: { tables.flatResource($0, kind: $1) }
              ) else { return nil }
        let a11y = tables.accessibility(nodeIndex)
        let a11yLabel = a11y?.label?.isEmpty == false ? a11y?.label : nil
        let payload = NvContextMenuDescriptor(
            id: nodeId, frame: borderBox, visibleClip: visibleClip, model: model,
            coreDisabled: tables.isSubtreeDisabled(nodeIndex), opacity: opacity,
            accessibilityLabel: a11yLabel ?? model.label, accessibilityHidden: a11y?.hidden == true
        )
        return NvAnyOverlayDescriptor(id: nodeId, tableKey: tableKey, frame: borderBox, visibleClip: visibleClip, opacity: opacity, payload: payload)
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvContextMenuDescriptor.self) else { return AnyView(EmptyView()) }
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
