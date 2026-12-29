import CNvAbi
import Foundation
import NativeViewHost
import SwiftUI
#if os(macOS)
import AppKit
#endif

// MARK: - SwiftUI `NvSceneCanvasView`

private struct NvSurfaceRectClipShape: Shape {
    let rect: CGRect
    func path(in _: CGRect) -> Path { Path(rect) }
}

struct NvOverlayComponentLayer: View {
    let controller: NvSurfaceController
    let descriptors: [NvAnyOverlayDescriptor]
    let components: NvSwiftUIComponentRegistry

    var body: some View {
        ForEach(descriptors) { desc in
            if let comp = components.overlayComponent(for: desc.tableKey) {
                if let mat = desc.transform {
                    if desc.frame.width > 0, desc.frame.height > 0 {
                        let base = comp.makeView(descriptor: desc, controller: controller)
                            .frame(width: desc.frame.width, height: desc.frame.height)
                        let positioned = applyTransform(base, mat: mat)
                            .position(x: desc.frame.midX, y: desc.frame.midY)
                            .opacity(desc.opacity)
                        if let clip = desc.visibleClip {
                            ZStack(alignment: .topLeading) {
                                Color.clear.allowsHitTesting(false)
                                positioned
                            }
                            .clipShape(NvSurfaceRectClipShape(rect: clip))
                        } else {
                            positioned
                        }
                    }
                } else {
                    let outer = desc.visibleClip.map { desc.frame.intersection($0) } ?? desc.frame
                    if !outer.isNull, outer.width > 0, outer.height > 0 {
                        comp.makeView(descriptor: desc, controller: controller)
                            .frame(width: outer.width, height: outer.height)
                            .position(x: outer.midX, y: outer.midY)
                            .opacity(desc.opacity)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func applyTransform<V: View>(_ view: V, mat: NvMat4) -> some View {
        let m = mat.m
        if abs(m.3) <= 1e-6 && abs(m.7) <= 1e-6 && m.15.isFinite && abs(m.15) > 1e-6 {
            let invW = CGFloat(1 / m.15)
            view.transformEffect(CGAffineTransform(
                a: CGFloat(m.0) * invW, b: CGFloat(m.1) * invW,
                c: CGFloat(m.4) * invW, d: CGFloat(m.5) * invW,
                tx: CGFloat(m.12) * invW, ty: CGFloat(m.13) * invW
            ))
        } else {
            view.projectionEffect(NvSceneRenderer.projectionTransform(of: mat))
        }
    }
}

/// SwiftUI `Canvas` over a runtime surface: paints the zero-copy scene, mounts registered
/// interactive overlay components inside `.accessibilityElement(children: .contain)`, exposes
/// VoiceOver elements, and routes press / scroll / remote input through the runtime.
public struct NvSceneCanvasView: View {
    @ObservedObject public var controller: NvSurfaceController
    @ObservedObject private var store: NvSceneStore
    public let backgroundColor: Color?

    @Environment(\.displayScale) private var displayScale
    @Environment(\.accessibilityReduceMotion) private var reducedMotion
    @Namespace private var zoomNamespace

    public init(controller: NvSurfaceController, backgroundColor: Color? = nil) {
        self.controller = controller; self.store = controller.store; self.backgroundColor = backgroundColor
    }

    public var body: some View {
        let _ = store.components.setReducedMotion(reducedMotion)
        let layered = store.layeredSceneOverlays(
            includeOverlays: true,
            includeSelectableText: NvSelectableTextSupport.usesNativeOverlays
        )
        ZStack(alignment: .topLeading) {
            interactiveCanvas(skipOverlayIds: layered.backgroundSkip.overlays, skipTextIds: layered.backgroundSkip.texts, skipNodeIds: layered.zoomDestinationIds, hasTimeVarying: layered.hasTimeVaryingComponents)
            if !layered.zoomSources.isEmpty { NvZoomSourceLayer(sources: layered.zoomSources, namespace: zoomNamespace) }
            if !layered.hasModalOverlay {
                NvSceneAccessibilityLayer(controller: controller, elements: layered.backgroundAccessibilityLayer)
                if !layered.backgroundSelectableTexts.isEmpty { NvSelectableTextOverlayLayer(items: layered.backgroundSelectableTexts) }
                if !layered.backgroundOverlays.isEmpty { NvOverlayComponentLayer(controller: controller, descriptors: layered.backgroundOverlays, components: store.components) }
            }
            if layered.overlayCount > 0 {
                topLayerCanvas(skipOverlayIds: layered.topLayerSkip.overlays, skipTextIds: layered.topLayerSkip.texts, capturesHits: layered.capturesHits, hasTimeVarying: layered.hasTimeVaryingComponents)
                NvSceneAccessibilityLayer(controller: controller, elements: layered.topLayerAccessibilityLayer)
                if !layered.topLayerSelectableTexts.isEmpty { NvSelectableTextOverlayLayer(items: layered.topLayerSelectableTexts) }
                if !layered.topLayerOverlays.isEmpty { NvOverlayComponentLayer(controller: controller, descriptors: layered.topLayerOverlays, components: store.components) }
            }
        }
        .background(GeometryReader { geo in
            let frame = geo.frame(in: .global)
            Color.clear
                .onAppear { controller.resize(geo.size, scale: displayScale, surfaceFrame: frame) }
                .onChange(of: geo.size) { controller.resize($0, scale: displayScale, surfaceFrame: geo.frame(in: .global)) }
                .onChange(of: frame) { controller.syncDisplayCorners(surfaceFrame: $0) }
                .onChange(of: displayScale) { controller.resize(geo.size, scale: $0, surfaceFrame: geo.frame(in: .global)) }
        })
        .nvMacWindowCornerObserver(controller: controller)
        .nvTvRemoteControls(
            onCloseRequest: store.closeRequestTarget != nil ? { controller.forwardCloseKeyPress(CloseRequestKey.goBack) } : nil
        ) { controller.dispatchTvRemoteCommand($0) }
        .nvWatchCrownScroll { dy in
            if let target = store.scrollTarget(at: CGPoint(x: 1, y: 1)) { scroll(target, by: CGVector(dx: 0, dy: dy)) }
        }
        .nvCloseRequestKey { controller.forwardCloseKey(CloseRequestKey.escape, down: $0, repeat: $1) }
        .nvTabFocusKey { controller.handleTabKey(reverse: $0) }
        .onAppear { controller.setReducedMotion(reducedMotion) }
        .onChange(of: reducedMotion) { controller.setReducedMotion($0) }
        .preferredColorScheme(store.preferredColorScheme)
        .nvZoomDestination(controller: controller, destination: layered.zoomDestination, namespace: zoomNamespace)
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder
    private func optionallyTicked<Content: View>(
        _ enabled: Bool, @ViewBuilder content: @escaping (Date?) -> Content
    ) -> some View {
        if enabled { TimelineView(.periodic(from: .now, by: 1.0)) { content($0.date) } } else { content(nil) }
    }

    @ViewBuilder
    private func topLayerCanvas(
        skipOverlayIds: Set<NodeId>, skipTextIds: Set<NodeId>, capturesHits: Bool,
        hasTimeVarying: Bool
    ) -> some View {
        let rev = (store.componentRevision, store.paintRevision), scale = displayScale
        optionallyTicked(hasTimeVarying) { tick in
            let canvas = Canvas { context, size in
                _ = (rev, tick)
                NvSceneRenderer.drawTopLayers(
                    store: store, into: &context, viewportSize: size,
                    skipOverlayIds: skipOverlayIds, skipTextIds: skipTextIds,
                    displayScale: scale, asyncAllowed: true
                )
            }.accessibilityHidden(true)
            if capturesHits {
                canvas.contentShape(Rectangle()).nvScenePointerInput(controller.scenePointers)
            } else {
                canvas.allowsHitTesting(false)
            }
        }
    }

    @ViewBuilder
    private func interactiveCanvas(
        skipOverlayIds: Set<NodeId>, skipTextIds: Set<NodeId>, skipNodeIds: Set<NodeId>, hasTimeVarying: Bool
    ) -> some View {
        let rev = (store.componentRevision, store.paintRevision), scale = displayScale
        optionallyTicked(hasTimeVarying) { tick in
            let canvas = Canvas { context, size in
                _ = (rev, tick)
                if let backgroundColor { context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(backgroundColor)) }
                NvSceneRenderer.draw(
                    store: store, into: &context, skipOverlayIds: skipOverlayIds, skipTextIds: skipTextIds,
                    skipNodeIds: skipNodeIds, displayScale: scale, asyncAllowed: true
                )
            }.accessibilityHidden(true).contentShape(Rectangle())
            #if os(tvOS)
            canvas.onTapGesture {
                controller.dispatchTvRemoteCommand(.select)
            }
            #else
            canvas.nvScenePointerInput(controller.scenePointers)
            #endif
        }
    }

    /// Digital Crown scrolling (wheel-like input, not a pointer).
    private func scroll(_ node: NodeId, by delta: CGVector) {
        controller.dispatchUserScroll(node, by: delta)
    }
}

/// VoiceOver elements of a canvas layer: clear frames carrying the scene's semantics, activating
/// a press on the node (shared by the surface canvas and native popover content).
struct NvSceneAccessibilityLayer: View {
    let controller: NvSurfaceController
    let elements: [NvSceneAccessibilityElement]

    var body: some View {
        ForEach(elements) { elem in
            Color.clear
                .frame(width: elem.frame.width, height: elem.frame.height)
                .position(x: elem.frame.midX, y: elem.frame.midY)
                .allowsHitTesting(false)
                .nvSpatialHoverEffect()
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(elem.label))
                .accessibilityValue(Text(Self.accessibilityValueText(for: elem)))
                .accessibilityHint(Text(Self.accessibilityHintText(for: elem)))
                .accessibilityAddTraits(Self.traits(for: elem))
                .accessibilityAction {
                    if elem.isInteractive { press(elem.id, at: CGPoint(x: elem.frame.midX, y: elem.frame.midY)) }
                }
        }
    }

    /// VoiceOver activation (not a pointer: no slop, no arena).
    private func press(_ node: NodeId, at location: CGPoint) {
        controller.dispatchBatch {
            $0.pushPress(surface: controller.surfaceId, node: node.raw, timestamp: EventRecord.nowUs(),
                         x: Float(location.x), y: Float(location.y))
        }
    }

    internal static func accessibilityValueText(for element: NvSceneAccessibilityElement) -> String {
        var parts: [String] = []
        if let v = element.value, !v.isEmpty {
            parts.append(v)
        } else if let now = element.valueNow, let minV = element.valueMin, let maxV = element.valueMax, maxV >= minV {
            parts.append(String(format: "%g", now))
        } else if let chk = element.checked {
            parts.append(chk == .true_ ? "checked" : chk == .mixed ? "mixed" : "unchecked")
        }
        if let exp = element.expanded {
            parts.append(exp == .false_ ? "collapsed" : "expanded")
        }
        if element.isRequired { parts.append("required") }
        if element.posInSet > 0 && element.setSize > 0 {
            parts.append("\(element.posInSet) of \(element.setSize)")
        } else if element.posInSet > 0 {
            parts.append("item \(element.posInSet)")
        }
        return parts.joined(separator: ", ")
    }

    internal static func accessibilityHintText(for element: NvSceneAccessibilityElement) -> String {
        let hint = element.hint ?? ""
        guard let ks = element.keyShortcuts, !ks.isEmpty else { return hint }
        return hint.isEmpty ? "Shortcut: \(ks)" : "\(hint), Shortcut: \(ks)"
    }

    static func traits(for element: NvSceneAccessibilityElement) -> AccessibilityTraits {
        var result: AccessibilityTraits = []
        if element.isHeading { _ = result.insert(.isHeader) }
        if element.isImage { _ = result.insert(.isImage) }
        if element.role == .link { _ = result.insert(.isLink) }
        if element.isSelected || element.current != nil { _ = result.insert(.isSelected) }
        if element.live != nil && element.live != .off { _ = result.insert(.updatesFrequently) }
        if element.isInteractive && !element.isTextField && element.role != .link { _ = result.insert(.isButton) }
        if !element.isInteractive && !element.isImage { _ = result.insert(.isStaticText) }
        return result
    }
}

public extension NvSceneStore {
    /// The app's declared colour scheme (`color_scheme` scene fact; `nil`: follow the OS).
    var preferredColorScheme: ColorScheme? {
        withTables { t in
            switch t.scene.facts.colorScheme {
            case nvColorSchemeLight: return .light
            case nvColorSchemeDark: return .dark
            default: return nil
            }
        } ?? nil
    }
}

private extension View {
    @ViewBuilder
    func nvMacWindowCornerObserver(controller: NvSurfaceController) -> some View {
        #if os(macOS)
        self.overlay(NvMacWindowCornerResolver(controller: controller).allowsHitTesting(false))
        #else
        self
        #endif
    }
}

#if os(macOS)
/// Zero-hit-test `NSViewRepresentable` capturing the SwiftUI canvas's hosting `NSWindow` and
/// tracking fullscreen/resize transitions to keep hardware display corners synchronized.
private struct NvMacWindowCornerResolver: NSViewRepresentable {
    let controller: NvSurfaceController

    func makeNSView(context: Context) -> NvMacWindowCornerProbeView {
        let view = NvMacWindowCornerProbeView()
        view.controller = controller
        return view
    }

    func updateNSView(_ nsView: NvMacWindowCornerProbeView, context: Context) {
        nsView.controller = controller
        nsView.sync()
    }
}

private final class NvMacWindowCornerProbeView: NSView {
    weak var controller: NvSurfaceController?

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    deinit { NotificationCenter.default.removeObserver(self) }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        let nc = NotificationCenter.default
        nc.removeObserver(self)
        guard let win = window else { return }
        for name: Notification.Name in [
            NSWindow.didEnterFullScreenNotification,
            NSWindow.didExitFullScreenNotification,
            NSWindow.didResizeNotification,
            NSWindow.didChangeScreenNotification,
        ] {
            nc.addObserver(self, selector: #selector(handleWindowNotification(_:)), name: name, object: win)
        }
        sync()
    }

    override func layout() {
        super.layout()
        sync()
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        sync()
    }

    override func setFrameOrigin(_ newOrigin: NSPoint) {
        super.setFrameOrigin(newOrigin)
        sync()
    }

    @objc private func handleWindowNotification(_ note: Notification) {
        sync()
    }

    func sync() {
        guard window != nil, let controller else { return }
        controller.attachMacWindowProbeView(self)
        _ = controller.syncDisplayCorners(surfaceFrame: nil)
    }
}
#endif
