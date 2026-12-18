import CNvAbi
import Foundation
import NativeViewHost
import SwiftUI

// MARK: - SwiftUI `NvSceneCanvasView`

struct NvOverlayComponentLayer: View {
    let controller: NvSurfaceController
    let descriptors: [NvAnyOverlayDescriptor]
    let components: NvSwiftUIComponentRegistry

    var body: some View {
        ForEach(descriptors) { desc in
            let outer = desc.visibleClip.map { desc.frame.intersection($0) } ?? desc.frame
            if !outer.isNull, outer.width > 0, outer.height > 0,
               let comp = components.overlayComponent(for: desc.tableKey)
            {
                comp.makeView(descriptor: desc, controller: controller)
                    .frame(width: outer.width, height: outer.height)
                    .position(x: outer.midX, y: outer.midY)
                    .opacity(desc.opacity)
            }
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
    @Namespace private var zoomNamespace

    public init(controller: NvSurfaceController, backgroundColor: Color? = nil) {
        self.controller = controller; self.store = controller.store; self.backgroundColor = backgroundColor
    }

    public var body: some View {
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
                topLayerCanvas(skipOverlayIds: layered.topLayerSkip.overlays, skipTextIds: layered.topLayerSkip.texts, skipPopoverIds: layered.nativePopoverIds, capturesHits: layered.capturesHits, hasTimeVarying: layered.hasTimeVaryingComponents)
                NvSceneAccessibilityLayer(controller: controller, elements: layered.topLayerAccessibilityLayer)
                if !layered.topLayerSelectableTexts.isEmpty { NvSelectableTextOverlayLayer(items: layered.topLayerSelectableTexts) }
                if !layered.topLayerOverlays.isEmpty { NvOverlayComponentLayer(controller: controller, descriptors: layered.topLayerOverlays, components: store.components) }
                if !layered.nativePopovers.isEmpty { NvNativePopoverLayer(controller: controller, items: layered.nativePopovers) }
            }
        }
        .background(NvWindowInsetsBridge(controller: controller))
        .background(GeometryReader { geo in
            Color.clear
                .onAppear { controller.resize(geo.size, scale: displayScale) }
                .onChange(of: geo.size) { controller.resize($0, scale: displayScale) }
                .onChange(of: displayScale) { controller.resize(geo.size, scale: $0) }
        })
        .nvTvRemoteControls(
            surfaceId: controller.surfaceId,
            resolveNodeId: { [controller] in controller.tvRemoteTargetNodeId },
            onCloseRequest: store.closeRequestTarget != nil ? { controller.forwardCloseKeyPress(CloseRequestKey.goBack) } : nil
        ) { controller.dispatchEvent($0) }
        .nvWatchCrownScroll { dy in
            if let target = store.scrollTarget(at: CGPoint(x: 1, y: 1)) { scroll(target, by: CGVector(dx: 0, dy: dy)) }
        }
        .nvCloseRequestKey { controller.forwardCloseKey(CloseRequestKey.escape, down: $0, repeat: $1) }
        .nvTabFocusKey { controller.handleTabKey(reverse: $0) }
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
        skipOverlayIds: Set<NodeId>, skipTextIds: Set<NodeId>, skipPopoverIds: Set<NodeId>, capturesHits: Bool,
        hasTimeVarying: Bool
    ) -> some View {
        let rev = (store.componentRevision, store.paintRevision), scale = displayScale
        optionallyTicked(hasTimeVarying) { tick in
            let canvas = Canvas { context, size in
                _ = (rev, tick)
                NvSceneRenderer.drawTopLayers(
                    store: store, into: &context, viewportSize: size,
                    skipOverlayIds: skipOverlayIds, skipTextIds: skipTextIds, skipPopoverIds: skipPopoverIds,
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
                .accessibilityHint(Text(elem.hint ?? ""))
                .accessibilityAddTraits(Self.traits(for: elem))
                .accessibilityAction {
                    if elem.isInteractive { press(elem.id, at: CGPoint(x: elem.frame.midX, y: elem.frame.midY)) }
                }
        }
    }

    /// VoiceOver activation (not a pointer: no slop, no arena).
    private func press(_ node: NodeId, at location: CGPoint) {
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId, nodeId: node.raw, timestampUs: NvEvent.nowUs(), kind: .press,
            payload: .point(x: Float(location.x), y: Float(location.y))))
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
        return parts.joined(separator: ", ")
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
