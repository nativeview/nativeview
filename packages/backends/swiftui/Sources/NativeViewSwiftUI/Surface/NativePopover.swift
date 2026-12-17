import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import SwiftUI
#if canImport(UIKit)
import UIKit
#elseif canImport(AppKit)
import AppKit
#endif

/// Whether this platform presents `NATIVE` popover overlays in an OS popover (`NSPopover` on
/// macOS, `UIPopoverPresentationController` on iOS / visionOS). The host declares
/// `nvHostCapNativeOverlay` exactly when it does; elsewhere the runtime never asks for one.
public enum NvNativePopoverSupport {
    #if os(macOS) || os(iOS) || os(visionOS)
    public static let isAvailable = true
    #else
    public static let isAvailable = false
    #endif
}

/// One open native popover overlay of a published frame, and the native views of its subtree.
public struct NvNativePopoverItem: Identifiable, Equatable, Sendable {
    public let id: NodeId
    /// The overlay box the runtime laid out, in surface coordinates: its size is the popover's
    /// content size, its origin maps popover-local points back to the surface.
    public let frame: CGRect
    /// The anchor's visual box in surface coordinates (`nil`: unanchored, points at `frame.origin`).
    public let anchorRect: CGRect?
    public let placement: NvOverlayPlacement
    public let lightDismiss: Bool
    /// Overlay components, selectable texts and accessibility elements of the subtree, in surface
    /// coordinates (the popover content shifts them by `-frame.origin`).
    public let overlays: [NvAnyOverlayDescriptor]
    public let selectableTexts: [NvSelectableTextDescriptor]
    public let accessibilityLayer: [NvSceneAccessibilityElement]
    public let skip: NvLayeredSceneOverlays.Skip

    init<Item: OverlayItemABI>(
        overlay ov: Item, anchorRect: CGRect?,
        content: ([NvAnyOverlayDescriptor], [NvSelectableTextDescriptor], [NvSceneAccessibilityElement])
    ) {
        id = ov.nodeId
        frame = CGRect(x: CGFloat(ov.x), y: CGFloat(ov.y), width: CGFloat(max(1, ov.width)), height: CGFloat(max(1, ov.height)))
        self.anchorRect = anchorRect
        placement = ov.overlayPlacement ?? .bottom
        lightDismiss = ov.lightDismiss
        (overlays, selectableTexts) = (content.0, content.1)
        let skip = NvLayeredSceneOverlays.Skip(content.0, content.1)
        self.skip = skip
        accessibilityLayer = content.2.filter { !skip.accessibility.contains($0.id) }
    }

    /// Where the popover points: the anchor, else a point at the overlay's origin.
    var sourceRect: CGRect {
        anchorRect.flatMap { $0.width > 0 && $0.height > 0 ? $0 : nil } ?? CGRect(origin: frame.origin, size: CGSize(width: 1, height: 1))
    }
}

extension NvSurfaceController {
    /// Sends the non-bubbling `close` custom event every overlay handles (light dismiss, OS dismiss).
    @discardableResult
    func dispatchClose(_ ids: [NodeId], timestampUs: UInt64? = nil) -> Bool {
        guard !ids.isEmpty else { return false }
        let ts = timestampUs ?? NvEvent.nowUs()
        return dispatchBatch { batch in
            for id in ids {
                batch.pushCustom(surface: surfaceId, node: id.raw, timestamp: ts, name: "close", data: EmptyCollection<UInt8>(), flags: .noBubble)
            }
        }
    }
}

/// The SwiftUI content of one native popover: the overlay subtree painted at its own origin,
/// with its native overlay components, selectable text, accessibility elements and raw pointer
/// input (popover-local points shifted back to surface coordinates), the way the AppKit portal
/// hosts the overlay's view.
struct NvNativePopoverContent: View {
    @ObservedObject var controller: NvSurfaceController
    @ObservedObject var store: NvSceneStore
    let id: NodeId
    @Environment(\.displayScale) private var displayScale

    init(controller: NvSurfaceController, id: NodeId) {
        self.controller = controller
        store = controller.store
        self.id = id
    }

    var body: some View {
        let layered = store.layeredSceneOverlays(
            includeOverlays: true, includeSelectableText: NvSelectableTextSupport.usesNativeOverlays)
        if let item = layered.nativePopovers.first(where: { $0.id == id }) {
            let origin = item.frame.origin, skip = item.skip
            let rev = (store.componentRevision, store.paintRevision), scale = displayScale
            ZStack(alignment: .topLeading) {
                Canvas { context, _ in
                    _ = rev
                    context.translateBy(x: -origin.x, y: -origin.y)
                    NvSceneRenderer.drawTopLayer(
                        id, store: store, into: &context, skipOverlayIds: skip.overlays, skipTextIds: skip.texts,
                        displayScale: scale, asyncAllowed: true)
                }
                .accessibilityHidden(true)
                .contentShape(Rectangle())
                .nvScenePointerInput(controller.scenePointers, origin: origin)
                ZStack(alignment: .topLeading) {
                    NvSceneAccessibilityLayer(controller: controller, elements: item.accessibilityLayer)
                    if !item.selectableTexts.isEmpty { NvSelectableTextOverlayLayer(items: item.selectableTexts) }
                    if !item.overlays.isEmpty {
                        NvOverlayComponentLayer(controller: controller, descriptors: item.overlays, components: store.components)
                    }
                }
                .offset(x: -origin.x, y: -origin.y)
            }
            .frame(width: item.frame.width, height: item.frame.height, alignment: .topLeading)
            .clipped()
            .accessibilityElement(children: .contain)
        }
    }
}

/// Shared state of a native popover portal: presentation retries and the OS-dismiss report.
@MainActor
class NvNativePopoverPortalBase: NSObject {
    let id: NodeId
    weak var controller: NvSurfaceController?
    private(set) var item: NvNativePopoverItem?
    /// Rust closed it: no OS-dismiss report, no re-presentation.
    var closingFromRust = false
    /// The OS closed it (light dismiss, Escape): never re-presented before Rust closes it.
    var dismissedByOs = false

    init(controller: NvSurfaceController, id: NodeId) {
        self.controller = controller
        self.id = id
    }

    func update(_ item: NvNativePopoverItem) {
        self.item = item
        apply(item)
        presentIfPending()
    }

    /// Presents on the next turns after the anchor joined a window (a window still ordering in, a
    /// presenter still appearing), retrying a few turns while it cannot.
    func anchorDidMoveToWindow() {
        schedulePresent(attempts: 20, delay: 0)
    }

    private func schedulePresent(attempts: Int, delay: TimeInterval) {
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
            guard let self else { return }
            self.presentIfPending()
            if self.isPending && attempts > 1 { self.schedulePresent(attempts: attempts - 1, delay: 0.05) }
        }
    }

    var isPending: Bool { item != nil && !closingFromRust && !dismissedByOs && !isPresented }

    func presentIfPending() {
        guard isPending, let item else { return }
        present(item)
    }

    /// The OS closed the popover. Only a light-dismiss popover closes on its own (transient
    /// `NSPopover`, `presentationControllerShouldDismiss`): the OS's light dismiss, reported once as
    /// `close`. Any other OS close leaves it open in Rust, so the next update presents it again.
    func osDidClose() {
        guard !closingFromRust, item?.lightDismiss == true else { return }
        dismissedByOs = true
        controller?.dispatchClose([id])
    }

    // Platform hooks.
    var isPresented: Bool { false }
    func apply(_ item: NvNativePopoverItem) {}
    func present(_ item: NvNativePopoverItem) {}
    func closeFromRust() { closingFromRust = true }
}

#if os(macOS)
/// `NSPopover` portal hosting `NvNativePopoverContent`, shown relative to a hit-transparent anchor
/// view placed over the anchor's box.
@MainActor
final class NvNativePopoverPortal: NvNativePopoverPortalBase, NSPopoverDelegate {
    final class Anchor: NSView {
        weak var portal: NvNativePopoverPortal?
        override var isFlipped: Bool { true }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if window != nil { portal?.anchorDidMoveToWindow() }
        }
    }

    let anchor = Anchor(frame: .zero)
    let popover = NSPopover()

    override init(controller: NvSurfaceController, id: NodeId) {
        super.init(controller: controller, id: id)
        let hosting = NSHostingController(rootView: NvNativePopoverContent(controller: controller, id: id))
        hosting.sizingOptions = []
        popover.contentViewController = hosting
        popover.animates = true
        popover.delegate = self
        anchor.portal = self
    }

    override var isPresented: Bool { popover.isShown }

    override func apply(_ item: NvNativePopoverItem) {
        popover.behavior = item.lightDismiss ? .transient : .applicationDefined
        if popover.contentSize != item.frame.size { popover.contentSize = item.frame.size }
        if popover.isShown, popover.positioningRect != anchor.bounds { popover.positioningRect = anchor.bounds }
    }

    override func present(_ item: NvNativePopoverItem) {
        // Without a visible window there is nothing to attach to: the next update or window
        // attach retries.
        guard anchor.window?.isVisible == true else { return }
        popover.show(relativeTo: anchor.bounds, of: anchor, preferredEdge: Self.edge(item.placement))
    }

    override func closeFromRust() {
        super.closeFromRust()
        popover.delegate = nil
        if popover.isShown { popover.close() }
    }

    nonisolated func popoverDidClose(_ notification: Notification) {
        MainActor.assumeIsolated { osDidClose() }
    }

    /// `OverlayPlacement` side to the flipped anchor's `NSRectEdge` (the C++ portal's
    /// `popover_edge_for_placement`).
    static func edge(_ placement: NvOverlayPlacement) -> NSRectEdge {
        switch placement {
        case .top, .topStart, .topEnd: .minY
        case .bottom, .bottomStart, .bottomEnd: .maxY
        case .left, .leftStart, .leftEnd: .minX
        case .right, .rightStart, .rightEnd: .maxX
        }
    }
}

struct NvNativePopoverPresenter: NSViewRepresentable {
    let controller: NvSurfaceController
    let item: NvNativePopoverItem
    func makeCoordinator() -> NvNativePopoverPortal { NvNativePopoverPortal(controller: controller, id: item.id) }
    func makeNSView(context: Context) -> NvNativePopoverPortal.Anchor { context.coordinator.anchor }
    func updateNSView(_ view: NvNativePopoverPortal.Anchor, context: Context) { context.coordinator.update(item) }
    static func dismantleNSView(_ view: NvNativePopoverPortal.Anchor, coordinator: NvNativePopoverPortal) {
        coordinator.closeFromRust()
    }
}
#elseif os(iOS) || os(visionOS)
/// `UIPopoverPresentationController` portal hosting `NvNativePopoverContent`, anchored to a
/// hit-transparent view placed over the anchor's box. Stays a popover in compact width.
@MainActor
final class NvNativePopoverPortal: NvNativePopoverPortalBase, UIPopoverPresentationControllerDelegate {
    final class Anchor: UIView {
        weak var portal: NvNativePopoverPortal?
        override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? { nil }
        override func didMoveToWindow() {
            super.didMoveToWindow()
            if window != nil { portal?.anchorDidMoveToWindow() }
        }
    }

    let anchor = Anchor(frame: .zero)
    private let hosting: UIHostingController<NvNativePopoverContent>
    private var presented = false

    override init(controller: NvSurfaceController, id: NodeId) {
        hosting = UIHostingController(rootView: NvNativePopoverContent(controller: controller, id: id))
        super.init(controller: controller, id: id)
        hosting.modalPresentationStyle = .popover
        hosting.view.backgroundColor = .clear
        anchor.isUserInteractionEnabled = false
        anchor.portal = self
    }

    override var isPresented: Bool { presented }

    override func apply(_ item: NvNativePopoverItem) {
        if hosting.preferredContentSize != item.frame.size { hosting.preferredContentSize = item.frame.size }
        guard let ppc = hosting.popoverPresentationController else { return }
        ppc.delegate = self
        ppc.sourceView = anchor
        ppc.sourceRect = anchor.bounds
        ppc.permittedArrowDirections = Self.arrows(item.placement)
    }

    override func present(_ item: NvNativePopoverItem) {
        guard anchor.window != nil, hosting.presentingViewController == nil,
              let presenter = Self.presenter(of: anchor), presenter.viewIfLoaded?.window != nil,
              presenter.presentedViewController == nil
        else { return }
        apply(item)
        presenter.present(hosting, animated: true)
        // UIKit refuses a presentation while the presenter is still transitioning in.
        presented = hosting.presentingViewController != nil
    }

    override func closeFromRust() {
        super.closeFromRust()
        hosting.popoverPresentationController?.delegate = nil
        if hosting.presentingViewController != nil { hosting.dismiss(animated: true) }
        presented = false
    }

    nonisolated func adaptivePresentationStyle(
        for controller: UIPresentationController, traitCollection: UITraitCollection
    ) -> UIModalPresentationStyle { .none }

    nonisolated func presentationControllerShouldDismiss(_ presentationController: UIPresentationController) -> Bool {
        MainActor.assumeIsolated { item?.lightDismiss ?? true }
    }

    nonisolated func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
        MainActor.assumeIsolated {
            presented = false
            osDidClose()
        }
    }

    /// The nearest view controller owning `view` (the C++ portal's `find_presenting_view_controller`).
    private static func presenter(of view: UIView) -> UIViewController? {
        var r: UIResponder? = view
        while let next = r {
            if let vc = next as? UIViewController { return vc }
            r = next.next
        }
        return nil
    }

    /// `OverlayPlacement` side to the arrow direction (`popover_arrow_directions_for_placement`).
    static func arrows(_ placement: NvOverlayPlacement) -> UIPopoverArrowDirection {
        switch placement {
        case .top, .topStart, .topEnd: .down
        case .bottom, .bottomStart, .bottomEnd: .up
        case .left, .leftStart, .leftEnd: .right
        case .right, .rightStart, .rightEnd: .left
        }
    }
}

struct NvNativePopoverPresenter: UIViewRepresentable {
    let controller: NvSurfaceController
    let item: NvNativePopoverItem
    func makeCoordinator() -> NvNativePopoverPortal { NvNativePopoverPortal(controller: controller, id: item.id) }
    func makeUIView(context: Context) -> NvNativePopoverPortal.Anchor { context.coordinator.anchor }
    func updateUIView(_ view: NvNativePopoverPortal.Anchor, context: Context) { context.coordinator.update(item) }
    static func dismantleUIView(_ view: NvNativePopoverPortal.Anchor, coordinator: NvNativePopoverPortal) {
        coordinator.closeFromRust()
    }
}
#endif

/// The OS popover presenters of a frame's open native popovers, each at its anchor's box.
struct NvNativePopoverLayer: View {
    let controller: NvSurfaceController
    let items: [NvNativePopoverItem]

    var body: some View {
        #if os(macOS) || os(iOS) || os(visionOS)
        ForEach(items) { item in
            let r = item.sourceRect
            NvNativePopoverPresenter(controller: controller, item: item)
                .frame(width: r.width, height: r.height)
                .position(x: r.midX, y: r.midY)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
        #endif
    }
}
