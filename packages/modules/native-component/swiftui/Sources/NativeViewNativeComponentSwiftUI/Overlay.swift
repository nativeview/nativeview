import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewNativeComponentApple
import NativeViewSwiftUI
import SwiftUI

#if os(macOS)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

/// Mounted overlay descriptor for one live visible `nv.native_component` node in surface coordinates.
public struct NvNativeComponentDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let cornerRadius: CGFloat
    public let continuousCorners: Bool
    public let model: NvNativeComponentModel
    public let opacity: Double
    public let hasForegroundContent: Bool
    public let accessibilityLabel: String
    public let accessibilityHint: String?
    public let accessibilityHidden: Bool

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        cornerRadius: CGFloat,
        continuousCorners: Bool = false,
        model: NvNativeComponentModel,
        opacity: Double = 1.0,
        hasForegroundContent: Bool = false,
        accessibilityLabel: String = "",
        accessibilityHint: String? = nil,
        accessibilityHidden: Bool = false
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.cornerRadius = NvOverlayGeometry.clampedCornerRadius(cornerRadius, in: frame.size)
        self.continuousCorners = continuousCorners
        self.model = model
        self.opacity = opacity.isFinite ? min(1.0, max(0.0, opacity)) : 1.0
        self.hasForegroundContent = hasForegroundContent
        self.accessibilityLabel = accessibilityLabel
        self.accessibilityHint = accessibilityHint
        self.accessibilityHidden = accessibilityHidden
    }
}

private func nvColorFromPacked(_ packed: UInt32) -> Color {
    let r = Double(packed & 0xFF) / 255.0
    let g = Double((packed >> 8) & 0xFF) / 255.0
    let b = Double((packed >> 16) & 0xFF) / 255.0
    let a = Double((packed >> 24) & 0xFF) / 255.0
    return Color(.sRGB, red: r, green: g, blue: b, opacity: a)
}

#if !os(watchOS)
#if os(macOS)
private func nvPlatformColor(_ packed: UInt32) -> NSColor {
    NSColor(
        srgbRed: CGFloat(packed & 0xFF) / 255.0,
        green: CGFloat((packed >> 8) & 0xFF) / 255.0,
        blue: CGFloat((packed >> 16) & 0xFF) / 255.0,
        alpha: CGFloat((packed >> 24) & 0xFF) / 255.0
    )
}
#else
private func nvPlatformColor(_ packed: UInt32) -> UIColor {
    UIColor(
        red: CGFloat(packed & 0xFF) / 255.0,
        green: CGFloat((packed >> 8) & 0xFF) / 255.0,
        blue: CGFloat((packed >> 16) & 0xFF) / 255.0,
        alpha: CGFloat((packed >> 24) & 0xFF) / 255.0
    )
}
#endif

/// Thread-safe weak controller gate preventing retain cycles between mounted native views,
/// their `NvNativeComponentEmit` closures, and `NvSurfaceController`.
///
/// The `@MainActor` weak `controller` reference is only ever read or mutated on the main actor;
/// off-main emitters check `active` under `lock` and hop to `@MainActor` via `[weak self]`.
private final class NvNativeComponentEmitGate: @unchecked Sendable {
    private let lock = NSLock()
    private var active: Bool = true
    private var nodeId: NodeId
    @MainActor private weak var controller: NvSurfaceController?

    @MainActor
    init(controller: NvSurfaceController, nodeId: NodeId) {
        self.controller = controller
        self.nodeId = nodeId
    }

    @MainActor
    func rebind(controller: NvSurfaceController, nodeId: NodeId) {
        self.controller = controller
        lock.lock()
        self.nodeId = nodeId
        lock.unlock()
    }

    @MainActor
    func invalidate() {
        controller = nil
        lock.lock()
        active = false
        lock.unlock()
    }

    func markInactive() {
        lock.lock()
        active = false
        lock.unlock()
    }

    @MainActor
    private func activeTarget() -> (NvSurfaceController, NodeId)? {
        lock.lock()
        let isActive = active
        let nid = nodeId
        lock.unlock()
        guard isActive, let ctrl = controller else { return nil }
        return (ctrl, nid)
    }

    func emit(name: String, payload: Data) -> Bool {
        guard !name.isEmpty else { return false }
        lock.lock()
        let isActive = active
        lock.unlock()
        guard isActive else { return false }

        if Thread.isMainThread {
            return MainActor.assumeIsolated {
                guard let (ctrl, nid) = self.activeTarget() else { return false }
                return Self.dispatchOnMain(controller: ctrl, nodeId: nid, name: name, payload: payload)
            }
        }
        Task { @MainActor [weak self] in
            guard let self, let (ctrl, nid) = self.activeTarget() else { return }
            _ = Self.dispatchOnMain(controller: ctrl, nodeId: nid, name: name, payload: payload)
        }
        return true
    }

    @MainActor
    private static func dispatchOnMain(
        controller: NvSurfaceController,
        nodeId: NodeId,
        name: String,
        payload: Data
    ) -> Bool {
        var batch = EventBatchBuilder(eventCapacity: 1)
        batch.pushCustom(
            surface: controller.surfaceId,
            node: nodeId.raw,
            timestamp: NvEvent.nowUs(),
            name: name,
            data: payload,
            flags: [.noBubble]
        )
        guard !batch.isEmpty else { return false }
        do {
            _ = try batch.withRawBatch { try controller.session.dispatch($0) }
            controller.pump()
            return true
        } catch {
            return false
        }
    }
}

/// Native placeholder view shown for unregistered or oversized `nv.native_component` names.
@MainActor
public final class NvNativeComponentPlaceholderView: NvNativeComponentPlatformView {
    public let labelText: String

    public init(frame: CGRect, label: String) {
        self.labelText = label
        super.init(frame: frame)
        let fill = nvPlatformColor(NvNativeComponentPlaceholderStyle.fillRgba)
        let stroke = nvPlatformColor(NvNativeComponentPlaceholderStyle.strokeRgba)
        #if os(macOS)
        wantsLayer = true
        layer?.backgroundColor = fill.cgColor
        layer?.borderColor = stroke.cgColor
        layer?.borderWidth = 1.0
        let textField = NSTextField(wrappingLabelWithString: label)
        textField.alignment = .center
        textField.textColor = stroke
        textField.frame = bounds
        textField.autoresizingMask = [.width, .height]
        addSubview(textField)
        setAccessibilityLabel(label)
        #else
        layer.backgroundColor = fill.cgColor
        layer.borderColor = stroke.cgColor
        layer.borderWidth = 1.0
        let uiLabel = UILabel(frame: bounds)
        uiLabel.text = label
        uiLabel.numberOfLines = 0
        uiLabel.textAlignment = .center
        uiLabel.adjustsFontSizeToFitWidth = true
        uiLabel.textColor = stroke
        uiLabel.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        addSubview(uiLabel)
        isAccessibilityElement = true
        accessibilityLabel = label
        #endif
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is unavailable")
    }

    #if os(macOS)
    public override var isFlipped: Bool { true }
    #endif
}

/// Platform host container mounting a registered `NSView`/`UIView` (or magenta placeholder)
/// inside SwiftUI with live `NvBinValue` props sync, component-rename remounting, and clean ARC detach.
@MainActor
public final class NvNativeComponentHostView: NvNativeComponentPlatformView {
    private let registry: NvNativeComponentRegistry
    private var activeFactory: (any NvNativeComponentFactory)?
    private var emitGate: NvNativeComponentEmitGate?
    private weak var emitGateController: NvSurfaceController?
    private var emitGateNodeId: NodeId = .null
    private var appliedAccessibilityLabel: String = ""
    private var appliedAccessibilityHint: String?

    public private(set) var mountedView: NvNativeComponentPlatformView?
    public private(set) var activeComponentName: String = ""
    public private(set) var activeProps: Data = Data()
    public private(set) var isPlaceholder: Bool = false
    public private(set) var nvCornerRadius: CGFloat = 0
    public private(set) var nvContinuousCorners: Bool = false

    public init(frame: CGRect, registry: NvNativeComponentRegistry = .shared) {
        self.registry = registry
        super.init(frame: frame)
        #if os(macOS)
        wantsLayer = true
        #endif
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) is unavailable")
    }

    deinit {
        emitGate?.markInactive()
    }

    #if os(macOS)
    public override var isFlipped: Bool { true }

    public override func layout() {
        super.layout()
        if let mounted = mountedView, mounted.frame != bounds {
            mounted.frame = bounds
        }
    }
    #else
    public override func layoutSubviews() {
        super.layoutSubviews()
        if let mounted = mountedView, mounted.frame != bounds {
            mounted.frame = bounds
        }
    }
    #endif

    public func apply(descriptor: NvNativeComponentDescriptor, controller: NvSurfaceController) {
        nvCornerRadius = descriptor.cornerRadius
        nvContinuousCorners = descriptor.continuousCorners
        #if os(macOS)
        wantsLayer = true
        layer?.cornerRadius = descriptor.cornerRadius
        layer?.cornerCurve = descriptor.continuousCorners ? .continuous : .circular
        layer?.masksToBounds = descriptor.cornerRadius > 0
        alphaValue = CGFloat(descriptor.opacity)
        #else
        layer.cornerRadius = descriptor.cornerRadius
        layer.cornerCurve = descriptor.continuousCorners ? .continuous : .circular
        layer.masksToBounds = descriptor.cornerRadius > 0
        alpha = CGFloat(descriptor.opacity)
        #endif

        let model = descriptor.model
        let resolvedFactory = model.isNameInvalidOrOversized ? nil : registry.factory(forName: model.component)
        let factoryChanged = (activeFactory !== resolvedFactory)
            || (isPlaceholder && resolvedFactory != nil)
            || (!isPlaceholder && resolvedFactory == nil)
        let needsRemount = mountedView == nil
            || activeComponentName != model.component
            || factoryChanged

        if needsRemount {
            releaseMountedView()
            activeComponentName = model.component
            activeProps = model.props
            if let factory = resolvedFactory {
                let gate = NvNativeComponentEmitGate(controller: controller, nodeId: descriptor.id)
                let emit: NvNativeComponentEmit = { [gate] name, payload in
                    gate.emit(name: name, payload: payload)
                }
                let created = factory.createView(props: model.props, emit: emit)
                created.frame = bounds
                addSubview(created)
                activeFactory = factory
                emitGate = gate
                emitGateController = controller
                emitGateNodeId = descriptor.id
                mountedView = created
                isPlaceholder = false
            } else {
                if registry.markWarnedOnce(name: model.component) {
                    NSLog("nativeview: %@", model.placeholderLabel)
                }
                let placeholder = NvNativeComponentPlaceholderView(frame: bounds, label: model.placeholderLabel)
                addSubview(placeholder)
                mountedView = placeholder
                isPlaceholder = true
            }
            applyAccessibility(descriptor)
            return
        }

        if !isPlaceholder && (emitGateController !== controller || emitGateNodeId != descriptor.id) {
            emitGate?.rebind(controller: controller, nodeId: descriptor.id)
            emitGateController = controller
            emitGateNodeId = descriptor.id
        }

        if let factory = activeFactory, let view = mountedView, activeProps != model.props {
            activeProps = model.props
            factory.updateView(view, props: model.props)
        }
        applyAccessibility(descriptor)
    }

    private func applyAccessibility(_ descriptor: NvNativeComponentDescriptor) {
        #if os(macOS)
        if !descriptor.accessibilityLabel.isEmpty {
            setAccessibilityLabel(descriptor.accessibilityLabel)
        } else if !appliedAccessibilityLabel.isEmpty {
            setAccessibilityLabel(nil)
        }
        if descriptor.accessibilityHint != appliedAccessibilityHint {
            setAccessibilityHelp(descriptor.accessibilityHint)
        }
        #else
        accessibilityElementsHidden = descriptor.accessibilityHidden
        if !descriptor.accessibilityLabel.isEmpty {
            accessibilityLabel = descriptor.accessibilityLabel
        } else if !appliedAccessibilityLabel.isEmpty {
            accessibilityLabel = nil
        }
        if descriptor.accessibilityHint != appliedAccessibilityHint {
            accessibilityHint = descriptor.accessibilityHint
        }
        #endif
        appliedAccessibilityLabel = descriptor.accessibilityLabel
        appliedAccessibilityHint = descriptor.accessibilityHint
    }

    public func detach() {
        releaseMountedView()
        removeFromSuperview()
    }

    private func releaseMountedView() {
        emitGate?.invalidate()
        emitGate = nil
        emitGateController = nil
        emitGateNodeId = .null
        if let view = mountedView {
            activeFactory?.releaseView(view)
            view.removeFromSuperview()
        }
        mountedView = nil
        activeFactory = nil
        activeComponentName = ""
        activeProps = Data()
        isPlaceholder = false
    }
}

#if os(macOS)
private struct NvPlatformNativeComponentView: NSViewRepresentable {
    let descriptor: NvNativeComponentDescriptor
    let registry: NvNativeComponentRegistry
    let controller: NvSurfaceController

    func makeNSView(context: Context) -> NvNativeComponentHostView {
        let host = NvNativeComponentHostView(
            frame: CGRect(origin: .zero, size: descriptor.frame.size),
            registry: registry
        )
        host.apply(descriptor: descriptor, controller: controller)
        return host
    }

    func updateNSView(_ nsView: NvNativeComponentHostView, context: Context) {
        nsView.apply(descriptor: descriptor, controller: controller)
    }

    static func dismantleNSView(_ nsView: NvNativeComponentHostView, coordinator: ()) {
        nsView.detach()
    }
}
#elseif canImport(UIKit)
private struct NvPlatformNativeComponentView: UIViewRepresentable {
    let descriptor: NvNativeComponentDescriptor
    let registry: NvNativeComponentRegistry
    let controller: NvSurfaceController

    func makeUIView(context: Context) -> NvNativeComponentHostView {
        let host = NvNativeComponentHostView(
            frame: CGRect(origin: .zero, size: descriptor.frame.size),
            registry: registry
        )
        host.apply(descriptor: descriptor, controller: controller)
        return host
    }

    func updateUIView(_ uiView: NvNativeComponentHostView, context: Context) {
        uiView.apply(descriptor: descriptor, controller: controller)
    }

    static func dismantleUIView(_ uiView: NvNativeComponentHostView, coordinator: ()) {
        uiView.detach()
    }
}
#endif
#endif

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing `nv.native_component`
/// (`NvNativeComponentTables.NativeComponent.key`): mounts registered `NSView`/`UIView` views via
/// `NvNativeComponentRegistry`, syncs live `NvBinValue` props, dispatches custom events back to
/// `NvSurfaceController`, clips to `visibleClip` + corner radius, paints overlay children above
/// the hosted view, and renders a policy-colored magenta placeholder for unregistered names.
public final class NvNativeComponentOverlayComponent: NvSwiftUIOverlayComponent, @unchecked Sendable {
    #if !os(watchOS)
    private let registry: NvNativeComponentRegistry

    public init(registry: NvNativeComponentRegistry = .shared) {
        self.registry = registry
    }
    #else
    public init() {}
    #endif

    public var tableKey: Key64 { NvNativeComponentTables.NativeComponent.key }

    public var mountsNativeOverlays: Bool {
        #if os(watchOS)
        return false
        #else
        return true
        #endif
    }

    public var rendersChildrenInOverlay: Bool { true }

    public var ownsNativePointer: Bool { true }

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
        let model = NvNativeComponentModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) },
            resolveResource: { tables.flatResource($0, kind: $1) }
        )
        let radius = NvOverlayGeometry.clampedCornerRadius(tables.borderRadius(nodeIndex), in: borderBox.size)
        let continuous = tables.cornerCurveContinuous(nodeIndex)
        let hasForeground = NvOverlayGeometry.hasForegroundContent(tables: tables, nodeIndex: nodeIndex)
        let a11y = tables.accessibility(nodeIndex)
        let explicitLabel = (a11y?.label?.isEmpty == false) ? (a11y?.label ?? "") : ""
        let registered = isComponentRegistered(model)
        let label = !explicitLabel.isEmpty ? explicitLabel : (registered ? "" : model.placeholderLabel)
        let hint = (a11y?.hint?.isEmpty == true) ? nil : a11y?.hint
        let payload = NvNativeComponentDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            cornerRadius: radius,
            continuousCorners: continuous,
            model: model,
            opacity: opacity,
            hasForegroundContent: hasForeground,
            accessibilityLabel: label,
            accessibilityHint: hint,
            accessibilityHidden: a11y?.hidden == true
        )
        return NvAnyOverlayDescriptor(
            id: nodeId,
            tableKey: tableKey,
            frame: borderBox,
            visibleClip: visibleClip,
            opacity: 1.0,
            payload: payload
        )
    }

    public func paintFallback(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        let tables = paintContext.tables
        let model = NvNativeComponentModel.decode(
            table: paintContext.table,
            row: paintContext.rowIndex,
            resolveText: { tables.scene.text($0) },
            resolveResource: { id, kind in
                tables.flatResource(id, kind: kind) ?? paintContext.store.flatResource(id, kind: kind, in: tables.scene)
            }
        )
        let cornerStyle: RoundedCornerStyle = tables.cornerCurveContinuous(paintContext.nodeIndex) ? .continuous : .circular
        let shape = paintContext.cornerRadius > 0
            ? Path(roundedRect: paintContext.rect, cornerRadius: paintContext.cornerRadius, style: cornerStyle)
            : Path(paintContext.rect)
        let fill = nvColorFromPacked(NvNativeComponentPlaceholderStyle.fillRgba)
        let stroke = nvColorFromPacked(NvNativeComponentPlaceholderStyle.strokeRgba)
        context.fill(shape, with: .color(fill))
        context.stroke(shape, with: .color(stroke), lineWidth: 1.0)
        let resolved = context.resolve(Text(model.placeholderLabel).font(.system(size: 11)).foregroundColor(stroke))
        context.draw(resolved, at: CGPoint(x: paintContext.rect.midX, y: paintContext.rect.midY), anchor: .center)
    }

    private func isComponentRegistered(_ model: NvNativeComponentModel) -> Bool {
        #if os(watchOS)
        return false
        #else
        return !model.isNameInvalidOrOversized && registry.factory(forName: model.component) != nil
        #endif
    }

    public func accessibilityInfo(
        tables: NvRuntimeTables,
        table: TableReader,
        rowIndex: Int,
        nodeIndex: Int
    ) -> NvOverlayAccessibilityInfo? {
        let model = NvNativeComponentModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) },
            resolveResource: { tables.flatResource($0, kind: $1) }
        )
        let a11y = tables.accessibility(nodeIndex)
        let explicitLabel = (a11y?.label?.isEmpty == false) ? (a11y?.label ?? "") : ""
        let hint = (a11y?.hint?.isEmpty == true) ? nil : a11y?.hint
        let registered = isComponentRegistered(model)
        if !explicitLabel.isEmpty {
            return NvOverlayAccessibilityInfo(role: .none, label: explicitLabel, value: nil, hint: hint)
        }
        if !registered {
            return NvOverlayAccessibilityInfo(role: .text, label: model.placeholderLabel, value: nil, hint: hint)
        }
        if let hint {
            return NvOverlayAccessibilityInfo(role: .none, label: "", value: nil, hint: hint)
        }
        return nil
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        #if os(watchOS)
        return AnyView(EmptyView())
        #else
        guard let desc = descriptor.payload(as: NvNativeComponentDescriptor.self) else {
            return AnyView(EmptyView())
        }
        return AnyView(
            NvClippedOverlayHost(
                nodeId: desc.id,
                frame: desc.frame,
                visibleClip: desc.visibleClip,
                cornerRadius: desc.cornerRadius,
                store: controller.store,
                hasForegroundContent: desc.hasForegroundContent,
                foregroundOpacity: desc.opacity,
                allowsHitTesting: true,
                controller: controller,
                cornerStyle: desc.continuousCorners ? .continuous : .circular
            ) {
                NvPlatformNativeComponentView(descriptor: desc, registry: registry, controller: controller)
                    .modifier(NvNativeComponentA11yModifier(
                        label: desc.accessibilityLabel,
                        hint: desc.accessibilityHint,
                        hidden: desc.accessibilityHidden
                    ))
            }
        )
        #endif
    }
}

#if !os(watchOS)
private struct NvNativeComponentA11yModifier: ViewModifier {
    let label: String
    let hint: String?
    let hidden: Bool

    @ViewBuilder
    func body(content: Content) -> some View {
        let withLabel: AnyView = label.isEmpty ? AnyView(content) : AnyView(content.accessibilityLabel(Text(label)))
        let withHint: AnyView = (hint?.isEmpty == false)
            ? AnyView(withLabel.accessibilityHint(Text(hint!)))
            : withLabel
        if hidden {
            withHint.accessibilityHidden(true)
        } else {
            withHint
        }
    }
}
#endif

public extension NvSceneStore {
    /// Returns every live visible `nv.native_component` overlay descriptor collected by a
    /// registered ``NvNativeComponentOverlayComponent`` in paint order.
    func nativeComponents() -> [NvNativeComponentDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvNativeComponentDescriptor.self)
        }
    }
}
