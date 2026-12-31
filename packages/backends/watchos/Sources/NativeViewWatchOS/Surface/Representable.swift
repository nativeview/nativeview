import Foundation
import NativeViewHost
import NativeViewHostAbi
import SwiftUI

/// Deterministic prop-content equality token replacing per-render `UUID()` allocations so
/// unrelated SwiftUI body evaluations never schedule redundant `setProps` FFI calls.
internal enum NvPropsToken: Equatable {
    /// `nil`: the props held a value `BinWriter.writeAny` rejects, so nothing is pushed.
    case dynamic(DynamicValue?)
    case direct(NvEquatableDirectProps)

    @discardableResult
    func apply(to controller: NvSurfaceController) -> Bool {
        switch self {
        case let .dynamic(props):
            return props.map(controller.setProps) ?? false
        case let .direct(direct):
            return direct.apply(to: controller)
        }
    }
}

/// Zero-closure type-erased `NvDirectEncodable & Equatable` wrapper.
private protocol NvAnyDirectProps {
    func isEqual(to other: any NvAnyDirectProps) -> Bool
    func apply(to controller: NvSurfaceController) -> Bool
}

private struct NvDirectPropsStorage<P: NvDirectEncodable & Equatable>: NvAnyDirectProps {
    let props: P

    func isEqual(to other: any NvAnyDirectProps) -> Bool {
        (other as? NvDirectPropsStorage<P>)?.props == props
    }

    func apply(to controller: NvSurfaceController) -> Bool {
        controller.setDirectProps(props)
    }
}

internal struct NvEquatableDirectProps: Equatable {
    private let storage: any NvAnyDirectProps

    init<P: NvDirectEncodable & Equatable>(_ props: P) {
        storage = NvDirectPropsStorage(props: props)
    }

    func apply(to controller: NvSurfaceController) -> Bool {
        storage.apply(to: controller)
    }

    static func == (lhs: NvEquatableDirectProps, rhs: NvEquatableDirectProps) -> Bool {
        lhs.storage.isEqual(to: rhs.storage)
    }
}

/// SwiftUI `View` hosting an NV app (`nv_get_interface`) on a `libnv_runtime` surface on every
/// Apple platform: paints the runtime scene with ``NvSceneCanvasView`` (which mounts registered
/// interactive overlay components), negotiates Model A intrinsic sizing and text baselines via
/// ABI v6 `measure_surface`, deduplicates prop pushes deterministically, and forwards outbound
/// app events to `onEvent`.
public struct NvSurfaceRepresentable: View {
    public let componentName: String
    public let vtableSymbol: String
    internal let propsToken: NvPropsToken
    private let externalController: NvSurfaceController?
    private let components: NvSwiftUIComponentRegistry
    private let onEvent: ((BatchEvent) -> Void)?

    @StateObject private var owned = OwnedController()

    public init(
        componentName: String,
        vtableSymbol: String = "nv_get_interface",
        props: [String: Any] = [:],
        controller: NvSurfaceController? = nil,
        components: NvSwiftUIComponentRegistry = NvSwiftUIComponentRegistry(),
        onEvent: ((BatchEvent) -> Void)? = nil
    ) {
        self.componentName = componentName
        self.vtableSymbol = vtableSymbol
        propsToken = .dynamic(try? DynamicValue(any: props))
        externalController = controller
        self.components = components
        self.onEvent = onEvent
    }

    /// Typed props fast path (`NvDirectEncodable & Equatable`): no `[String: Any]` boxing.
    public init<P: NvDirectEncodable & Equatable>(
        componentName: String,
        vtableSymbol: String = "nv_get_interface",
        directProps: P,
        controller: NvSurfaceController? = nil,
        components: NvSwiftUIComponentRegistry = NvSwiftUIComponentRegistry(),
        onEvent: ((BatchEvent) -> Void)? = nil
    ) {
        self.componentName = componentName
        self.vtableSymbol = vtableSymbol
        propsToken = .direct(NvEquatableDirectProps(directProps))
        externalController = controller
        self.components = components
        self.onEvent = onEvent
    }

    public var body: some View {
        if let active = externalController ?? owned.controller(symbol: vtableSymbol, components: components) {
            NvSurfaceBody(
                controller: active,
                store: active.store,
                componentName: componentName,
                propsToken: propsToken,
                onEvent: onEvent
            )
        } else {
            Color.clear.accessibilityLabel(Text(componentName))
        }
    }
}

private struct NvSurfaceBody: View {
    @ObservedObject var controller: NvSurfaceController
    @ObservedObject var store: NvSceneStore
    let componentName: String
    let propsToken: NvPropsToken
    let onEvent: ((BatchEvent) -> Void)?

    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @StateObject private var eventSink = EventHandlerBox()

    var body: some View {
        let _ = eventSink.update(onEvent)

        NvIntrinsicLayout(
            controller: controller,
            intrinsicRevision: controller.intrinsicSizeRevision,
            frameId: store.frameId
        ) {
            NvSceneCanvasView(controller: controller)
        }
        .accessibilityLabel(Text(componentName))
        .onAppear {
            eventSink.isMounted = true
            attachEventForwarder()
            controller.pushTextScale(Self.textScale(for: dynamicTypeSize))
            syncProps(propsToken)
        }
        .onDisappear {
            eventSink.isMounted = false
            eventSink.update(nil)
            controller.onEvent = nil
        }
        .onChange(of: propsToken) { nextToken in
            syncProps(nextToken)
        }
        .onChange(of: dynamicTypeSize) { nextSize in
            controller.pushTextScale(Self.textScale(for: nextSize))
        }
    }

    private static func textScale(for size: DynamicTypeSize) -> Float {
        switch size {
        case .xSmall: return 14.0 / 17.0
        case .small: return 15.0 / 17.0
        case .medium: return 16.0 / 17.0
        case .large: return 1.0
        case .xLarge: return 19.0 / 17.0
        case .xxLarge: return 21.0 / 17.0
        case .xxxLarge: return 23.0 / 17.0
        case .accessibility1: return 28.0 / 17.0
        case .accessibility2: return 33.0 / 17.0
        case .accessibility3: return 40.0 / 17.0
        case .accessibility4: return 47.0 / 17.0
        case .accessibility5: return 53.0 / 17.0
        @unknown default: return 1.0
        }
    }

    private func attachEventForwarder() {
        controller.onEvent = { [weak sink = eventSink] event in sink?.handler?(event) }
    }

    /// Props are applied after the view update (the runtime publishes a frame synchronously).
    /// Gated on `eventSink.isMounted` so an async update never re-attaches `onEvent` or pushes
    /// stale props after `onDisappear`.
    private func syncProps(_ token: NvPropsToken) {
        let active = controller
        let sink = eventSink
        DispatchQueue.main.async { [weak sink] in
            guard let sink, sink.isMounted else { return }
            active.onEvent = { [weak sink] event in sink?.handler?(event) }
            _ = token.apply(to: active)
        }
    }
}

private final class EventHandlerBox: ObservableObject {
    var handler: ((BatchEvent) -> Void)?
    var isMounted = false
    func update(_ next: ((BatchEvent) -> Void)?) { handler = next }
}

private final class OwnedController: ObservableObject {
    private var cached: NvSurfaceController?
    private var failed = false

    func controller(symbol: String, components: NvSwiftUIComponentRegistry) -> NvSurfaceController? {
        if cached == nil && !failed {
            cached = try? NvSurfaceController(vtableSymbol: symbol, components: components)
            failed = cached == nil
        }
        return cached
    }
}

/// Model A SwiftUI `Layout` delegating `sizeThatFits` and `.firstTextBaseline` / `.lastTextBaseline`
/// `explicitAlignment` to Runtime ABI v6 `measure_surface`.
internal struct NvIntrinsicLayout: Layout {
    struct Cache {
        var lastProposal: ProposedViewSize?
        var lastRevision: UInt64 = .max
        var lastFrameId: UInt64 = .max
        var measurement: NvSurfaceMeasurement?
    }

    let controller: NvSurfaceController
    let intrinsicRevision: UInt64
    let frameId: UInt64

    init(controller: NvSurfaceController, intrinsicRevision: UInt64, frameId: UInt64 = 0) {
        self.controller = controller
        self.intrinsicRevision = intrinsicRevision
        self.frameId = frameId
    }

    func makeCache(subviews: Subviews) -> Cache {
        Cache()
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) -> CGSize {
        measure(proposal: proposal, cache: &cache).size
    }

    func explicitAlignment(
        of guide: HorizontalAlignment,
        in bounds: CGRect,
        proposal: ProposedViewSize,
        subviews: Subviews,
        cache: inout Cache
    ) -> CGFloat? {
        nil
    }

    func explicitAlignment(
        of guide: VerticalAlignment,
        in bounds: CGRect,
        proposal: ProposedViewSize,
        subviews: Subviews,
        cache: inout Cache
    ) -> CGFloat? {
        baselineCoordinate(for: guide, in: bounds, proposal: proposal, cache: &cache)
    }

    func baselineCoordinate(
        for guide: VerticalAlignment,
        in bounds: CGRect,
        proposal: ProposedViewSize,
        cache: inout Cache
    ) -> CGFloat? {
        guard guide == .firstTextBaseline || guide == .lastTextBaseline else { return nil }
        let m = measure(proposal: proposal, cache: &cache)
        let offset = guide == .firstTextBaseline ? m.firstBaseline : m.lastBaseline
        guard let offset, offset.isFinite else { return nil }
        return bounds.minY + offset
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) {
        for subview in subviews {
            subview.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
        }
    }

    func measure(proposal: ProposedViewSize, cache: inout Cache) -> NvSurfaceMeasurement {
        if let cached = cache.measurement,
           cache.lastRevision == intrinsicRevision,
           cache.lastFrameId == frameId,
           cache.lastProposal == proposal
        {
            return cached
        }
        let result = controller.measureSurface(proposal: proposal)
        cache.lastProposal = proposal
        cache.lastRevision = intrinsicRevision
        cache.lastFrameId = frameId
        cache.measurement = result
        return result
    }
}
