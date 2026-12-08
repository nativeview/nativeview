import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSwiftUI
import NativeViewWebViewApple
import NativeViewWebViewAppleCore
import SwiftUI

#if os(macOS)
import AppKit
public typealias NvWebViewPlatformBaseView = NSView
#elseif canImport(UIKit) && !os(tvOS) && !os(watchOS)
import UIKit
public typealias NvWebViewPlatformBaseView = UIView
#endif

/// Decoded `nv.web_view` row (`NvWebviewTables.WebView`).
public struct NvWebViewProps: Equatable, Sendable {
    public let sessionId: UInt32
    public let scrollable: Bool
    public let initialUrl: String

    public init(sessionId: UInt32 = 0, scrollable: Bool = true, initialUrl: String = "") {
        self.sessionId = sessionId
        self.scrollable = scrollable
        self.initialUrl = initialUrl
    }

    public static func decode(tables: NvRuntimeTables, table: TableReader, row: Int) -> NvWebViewProps {
        let sessionId = table.u32(row, NvWebviewTables.WebView.sessionId) ?? 0
        let scrollable = table.bool(row, NvWebviewTables.WebView.scrollable) ?? true
        let initialUrl = table.str(row, NvWebviewTables.WebView.initialUrl)
            .flatMap { tables.scene.text($0) } ?? ""
        return NvWebViewProps(sessionId: sessionId, scrollable: scrollable, initialUrl: initialUrl)
    }
}

/// Mounted overlay descriptor for one live visible `nv.web_view` node in surface coordinates.
public typealias NvWebViewDescriptor = NvTypedOverlayDescriptor<NvWebViewProps>

#if !os(tvOS) && !os(watchOS)
private struct SendableWebViewRegistry: @unchecked Sendable {
    let ptr: OpaquePointer
}

/// Platform host container mounting a `NativeViewWebViewAppleCore` session's live `WKWebView`
/// with strict 1-to-1 mount lock semantics, layer corner-radius clipping, and safe registry lifetime.
@MainActor
public final class NvWebViewHostView: NvWebViewPlatformBaseView {
    private let registryBox: SendableWebViewRegistry
    public private(set) var nvSessionId: UInt32 = 0
    public private(set) var nvScrollEnabled: Bool = true
    public private(set) var nvAttached: Bool = false
    public private(set) var nvCornerRadius: CGFloat = 0

    public init(frame: CGRect, registry: OpaquePointer? = nil) {
        let reg = registry ?? nv_webview_apple_registry_shared()
        self.registryBox = SendableWebViewRegistry(ptr: reg)
        nv_webview_apple_registry_retain(reg)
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
        nv_webview_apple_registry_release(registryBox.ptr)
    }

    #if os(macOS)
    public override var isFlipped: Bool { true }

    public override func layout() {
        super.layout()
        for sub in subviews where sub.frame != bounds {
            sub.frame = bounds
        }
    }

    public override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        retryAttachIfNeeded()
    }
    #else
    public override func layoutSubviews() {
        super.layoutSubviews()
        for sub in subviews where sub.frame != bounds {
            sub.frame = bounds
        }
    }

    public override func didMoveToWindow() {
        super.didMoveToWindow()
        retryAttachIfNeeded()
    }
    #endif

    private func retryAttachIfNeeded() {
        guard window != nil, nvSessionId != 0, !nvAttached || subviews.isEmpty else { return }
        nvAttached = nv_webview_apple_attach_view(registryBox.ptr, nvSessionId, self, nvScrollEnabled)
    }

    public func apply(sessionId: UInt32, scrollEnabled: Bool, cornerRadius: CGFloat) {
        if nvAttached && !subviews.isEmpty
            && nvSessionId == sessionId && nvScrollEnabled == scrollEnabled && nvCornerRadius == cornerRadius
        {
            return
        }
        nvScrollEnabled = scrollEnabled
        nvCornerRadius = cornerRadius
        #if os(macOS)
        wantsLayer = true
        layer?.cornerRadius = cornerRadius
        layer?.masksToBounds = cornerRadius > 0
        #else
        layer.cornerRadius = cornerRadius
        layer.masksToBounds = cornerRadius > 0
        #endif

        if nvSessionId != 0 && nvSessionId != sessionId {
            nv_webview_apple_detach_view(registryBox.ptr, nvSessionId, self)
            nvAttached = false
        }
        nvSessionId = sessionId
        guard sessionId != 0 else {
            nvAttached = false
            return
        }
        nvAttached = nv_webview_apple_attach_view(registryBox.ptr, sessionId, self, scrollEnabled)
    }

    public func detachSession() {
        if nvSessionId != 0 {
            nv_webview_apple_detach_view(registryBox.ptr, nvSessionId, self)
            nvSessionId = 0
        }
        nvAttached = false
    }
}

@MainActor
private func nvMakeWebViewHost(
    for descriptor: NvWebViewDescriptor,
    registry: OpaquePointer
) -> NvWebViewHostView {
    let view = NvWebViewHostView(frame: CGRect(origin: .zero, size: descriptor.frame.size), registry: registry)
    nvApplyWebView(descriptor, to: view)
    return view
}

@MainActor
private func nvApplyWebView(_ descriptor: NvWebViewDescriptor, to view: NvWebViewHostView) {
    view.apply(
        sessionId: descriptor.props.sessionId,
        scrollEnabled: descriptor.props.scrollable,
        cornerRadius: descriptor.cornerRadius
    )
}

@MainActor
private func nvDismantleWebViewHost(_ view: NvWebViewHostView) {
    view.detachSession()
    view.removeFromSuperview()
}
#endif

#if os(macOS)
private struct NvPlatformWebView: NSViewRepresentable {
    let descriptor: NvWebViewDescriptor
    let registry: OpaquePointer

    func makeNSView(context: Context) -> NvWebViewHostView { nvMakeWebViewHost(for: descriptor, registry: registry) }
    func updateNSView(_ nsView: NvWebViewHostView, context: Context) { nvApplyWebView(descriptor, to: nsView) }
    static func dismantleNSView(_ nsView: NvWebViewHostView, coordinator: ()) { nvDismantleWebViewHost(nsView) }
}
#elseif canImport(UIKit) && !os(tvOS) && !os(watchOS)
private struct NvPlatformWebView: UIViewRepresentable {
    let descriptor: NvWebViewDescriptor
    let registry: OpaquePointer

    func makeUIView(context: Context) -> NvWebViewHostView { nvMakeWebViewHost(for: descriptor, registry: registry) }
    func updateUIView(_ uiView: NvWebViewHostView, context: Context) { nvApplyWebView(descriptor, to: uiView) }
    static func dismantleUIView(_ uiView: NvWebViewHostView, coordinator: ()) { nvDismantleWebViewHost(uiView) }
}
#endif

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing `nv.web_view`
/// (`NvWebviewTables.WebView.key`): mounts native `WKWebView` sessions managed by
/// `NativeViewWebViewAppleCore` on macOS/iOS/visionOS, paints borders and overlay children crisp
/// above the web surface, and draws a passive placeholder on tvOS/watchOS or offscreen snapshots.
public final class NvWebViewOverlayComponent: NvSwiftUIOverlayComponent, @unchecked Sendable {
    private let registry: OpaquePointer

    public init(registry: OpaquePointer? = nil) {
        let reg = registry ?? nv_webview_apple_registry_shared()
        self.registry = reg
        nv_webview_apple_registry_retain(reg)
    }

    deinit {
        nv_webview_apple_registry_release(registry)
    }

    public var tableKey: Key64 { NvWebviewTables.WebView.key }

    public var mountsNativeOverlays: Bool {
        #if os(tvOS) || os(watchOS)
        return false
        #else
        return true
        #endif
    }

    public var rendersChildrenInOverlay: Bool { true }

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
        let props = NvWebViewProps.decode(tables: tables, table: table, row: rowIndex)
        let radius = NvOverlayGeometry.clampedCornerRadius(tables.borderRadius(nodeIndex), in: borderBox.size)
        let hasForeground = NvOverlayGeometry.hasForegroundContent(tables: tables, nodeIndex: nodeIndex)
        let payload = NvWebViewDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            cornerRadius: radius,
            props: props,
            opacity: opacity,
            hasForegroundContent: hasForeground
        )
        return NvAnyOverlayDescriptor(
            id: nodeId,
            tableKey: tableKey,
            frame: borderBox,
            visibleClip: visibleClip,
            opacity: payload.opacity,
            payload: payload
        )
    }

    public func paintFallback(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        let shape = paintContext.cornerRadius > 0
            ? Path(roundedRect: paintContext.rect, cornerRadius: paintContext.cornerRadius)
            : Path(paintContext.rect)
        context.fill(shape, with: .color(Color(.sRGB, red: 0.96, green: 0.97, blue: 0.98, opacity: 1.0)))
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        #if os(tvOS) || os(watchOS)
        return AnyView(EmptyView())
        #else
        guard let desc = descriptor.payload(as: NvWebViewDescriptor.self) else {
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
                allowsHitTesting: true,
                controller: controller
            ) {
                NvPlatformWebView(descriptor: desc, registry: registry)
            }
        )
        #endif
    }
}

public extension NvSceneStore {
    /// Returns every live visible `nv.web_view` overlay descriptor collected by a registered
    /// ``NvWebViewOverlayComponent`` in paint order.
    func webViews() -> [NvWebViewDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvWebViewDescriptor.self)
        }
    }
}
