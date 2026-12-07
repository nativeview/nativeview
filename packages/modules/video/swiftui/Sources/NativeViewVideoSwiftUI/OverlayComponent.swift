import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewMediaFit
import NativeViewSwiftUI
import NativeViewVideoApple
import NativeViewVideoAppleCore
import SwiftUI

#if os(macOS)
import AppKit
import QuartzCore
#elseif canImport(UIKit) && !os(watchOS)
import QuartzCore
import UIKit
#endif

/// Single-source video resize mode matching `packages/modules/video/src/table.rs`.
public typealias NvVideoResizeMode = NvVideoTables.Values.VideoResizeMode

/// Decoded `nv.video_player` row (`NvVideoTables.VideoPlayer`).
public struct NvVideoProps: Equatable, Sendable {
    public let sessionId: UInt32
    public let fit: NvVideoResizeMode
    public let controls: Bool
    public let sampling: NvImageSampling
    public let posterUri: String
    public let initialSrc: String

    public init(
        sessionId: UInt32 = 0,
        fit: NvVideoResizeMode = .contain,
        controls: Bool = true,
        sampling: NvImageSampling = .auto,
        posterUri: String = "",
        initialSrc: String = ""
    ) {
        self.sessionId = sessionId
        self.fit = fit
        self.controls = controls
        self.sampling = sampling
        self.posterUri = posterUri
        self.initialSrc = initialSrc
    }

    public static func decode(tables: NvRuntimeTables, table: TableReader, row: Int) -> NvVideoProps {
        let sessionId = table.u32(row, NvVideoTables.VideoPlayer.sessionId) ?? 0
        let rawFit = table.enumValue(row, NvVideoTables.VideoPlayer.fit) ?? NvVideoResizeMode.contain.rawValue
        let fit = NvVideoResizeMode(rawValue: rawFit) ?? .contain
        let controls = table.bool(row, NvVideoTables.VideoPlayer.controls) ?? true
        let rawSampling = table.enumValue(row, NvVideoTables.VideoPlayer.sampling) ?? NvImageSampling.auto.rawValue
        let sampling = NvImageSampling(rawValue: rawSampling) ?? .auto
        let posterUri = table.str(row, NvVideoTables.VideoPlayer.posterUri)
            .flatMap { tables.scene.text($0) } ?? ""
        let initialSrc = table.str(row, NvVideoTables.VideoPlayer.initialSrc)
            .flatMap { tables.scene.text($0) } ?? ""
        return NvVideoProps(
            sessionId: sessionId,
            fit: fit,
            controls: controls,
            sampling: sampling,
            posterUri: posterUri,
            initialSrc: initialSrc
        )
    }
}

/// Mounted overlay descriptor for one live visible `nv.video_player` node in surface coordinates.
public struct NvVideoDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let cornerRadius: CGFloat
    public let props: NvVideoProps
    public let opacity: Double
    public let hasForegroundContent: Bool

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        cornerRadius: CGFloat,
        props: NvVideoProps,
        opacity: Double,
        hasForegroundContent: Bool = false
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.cornerRadius = NvOverlayGeometry.clampedCornerRadius(cornerRadius, in: frame.size)
        self.props = props
        self.opacity = opacity.isFinite ? min(1.0, max(0.0, opacity)) : 1.0
        self.hasForegroundContent = hasForegroundContent
    }
}

#if !os(watchOS)
private func nvAppleResizeMode(for fit: NvVideoResizeMode) -> NvAppleVideoResizeMode {
    switch fit {
    case .contain: return NV_APPLE_VIDEO_FIT_CONTAIN
    case .cover: return NV_APPLE_VIDEO_FIT_COVER
    case .fill: return NV_APPLE_VIDEO_FIT_FILL
    }
}

@MainActor
private func nvMakeVideoPlayerView(
    for descriptor: NvVideoDescriptor,
    registry: NvVideoAppleRegistryRef
) -> NvAppleVideoPlayerView {
    let view = NvAppleVideoPlayerView(frame: CGRect(origin: .zero, size: descriptor.frame.size), registry: registry)
    nvApplyVideoPlayer(descriptor, to: view)
    return view
}

@MainActor
private func nvApplyVideoPlayer(_ descriptor: NvVideoDescriptor, to view: NvAppleVideoPlayerView) {
    view.attachSessionId(
        descriptor.props.sessionId,
        fit: nvAppleResizeMode(for: descriptor.props.fit),
        controls: descriptor.props.controls
    )
    let layer = view.nvPlayerLayer
    switch descriptor.props.sampling {
    case .nearest:
        layer.minificationFilter = .nearest
        layer.magnificationFilter = .nearest
    case .linear:
        layer.minificationFilter = .linear
        layer.magnificationFilter = .linear
    case .auto, .high:
        layer.minificationFilter = .trilinear
        layer.magnificationFilter = .linear
    }
    layer.cornerRadius = descriptor.cornerRadius
    layer.masksToBounds = true
}

@MainActor
private func nvDismantleVideoPlayerView(_ view: NvAppleVideoPlayerView) {
    view.detachSession()
    view.removeFromSuperview()
}
#endif

#if os(macOS)
private struct NvPlatformVideoView: NSViewRepresentable {
    let descriptor: NvVideoDescriptor
    let registry: NvVideoAppleRegistryRef

    func makeNSView(context: Context) -> NvAppleVideoPlayerView { nvMakeVideoPlayerView(for: descriptor, registry: registry) }
    func updateNSView(_ nsView: NvAppleVideoPlayerView, context: Context) { nvApplyVideoPlayer(descriptor, to: nsView) }
    static func dismantleNSView(_ nsView: NvAppleVideoPlayerView, coordinator: ()) { nvDismantleVideoPlayerView(nsView) }
}
#elseif canImport(UIKit) && !os(watchOS)
private struct NvPlatformVideoView: UIViewRepresentable {
    let descriptor: NvVideoDescriptor
    let registry: NvVideoAppleRegistryRef

    func makeUIView(context: Context) -> NvAppleVideoPlayerView { nvMakeVideoPlayerView(for: descriptor, registry: registry) }
    func updateUIView(_ uiView: NvAppleVideoPlayerView, context: Context) { nvApplyVideoPlayer(descriptor, to: uiView) }
    static func dismantleUIView(_ uiView: NvAppleVideoPlayerView, coordinator: ()) { nvDismantleVideoPlayerView(uiView) }
}
#endif

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing `nv.video_player`
/// (`NvVideoTables.VideoPlayer.key`): mounts native `NvAppleVideoPlayerView` (`AVPlayerLayer`)
/// backed by `NativeViewVideoAppleCore` on macOS/iOS/tvOS/visionOS, paints borders and declarative
/// overlay controls crisp above the video surface, and draws a passive frame on watchOS or snapshots.
public final class NvVideoOverlayComponent: NvSwiftUIOverlayComponent, @unchecked Sendable {
    private let registry: NvVideoAppleRegistryRef

    public init(registry: NvVideoAppleRegistryRef? = nil) {
        let reg = registry ?? nv_video_apple_shared_registry()
        self.registry = reg
        nv_video_apple_registry_retain(reg)
    }

    deinit {
        nv_video_apple_registry_release(registry)
    }

    public var tableKey: Key64 { NvVideoTables.VideoPlayer.key }

    public var mountsNativeOverlays: Bool {
        #if os(watchOS)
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
        let props = NvVideoProps.decode(tables: tables, table: table, row: rowIndex)
        let radius = NvOverlayGeometry.clampedCornerRadius(tables.borderRadius(nodeIndex), in: borderBox.size)
        let hasForeground = NvOverlayGeometry.hasForegroundContent(tables: tables, nodeIndex: nodeIndex)
        let payload = NvVideoDescriptor(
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
        context.fill(shape, with: .color(Color(.sRGB, red: 0.08, green: 0.09, blue: 0.11, opacity: 1.0)))
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        #if os(watchOS)
        return AnyView(EmptyView())
        #else
        guard let desc = descriptor.payload(as: NvVideoDescriptor.self) else {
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
                allowsHitTesting: false
            ) {
                NvPlatformVideoView(descriptor: desc, registry: registry)
            }
        )
        #endif
    }
}

public extension NvSceneStore {
    /// Returns every live visible `nv.video_player` overlay descriptor collected by a registered
    /// ``NvVideoOverlayComponent`` in paint order.
    func videoPlayers() -> [NvVideoDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvVideoDescriptor.self)
        }
    }
}
