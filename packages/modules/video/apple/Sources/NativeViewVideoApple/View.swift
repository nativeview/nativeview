#if canImport(SwiftUI)
import CoreGraphics
import Foundation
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

/// Image sampling filter preference matching `packages/modules/media-fit`.
public enum NvVideoSampling: UInt32, Equatable, Sendable {
    case auto = 0
    case linear = 1
    case nearest = 2
    case high = 3
}

/// Typed presentation properties for ``NvVideo`` and `nv.video_player` (`NvVideoTables.VideoPlayer`).
public struct NvVideoProps: Equatable, Sendable {
    public let sessionId: UInt32
    public let fit: NvVideoResizeMode
    public let positionX: Float
    public let positionY: Float
    public let viewX: Float
    public let viewY: Float
    public let viewW: Float
    public let viewH: Float
    public let controls: Bool
    public let pip: Bool
    public let pipRequestGen: UInt32
    public let sampling: NvVideoSampling
    public let posterUri: String
    public let initialSrc: String

    public init(
        sessionId: UInt32 = 0,
        fit: NvVideoResizeMode = .contain,
        positionX: Float = 0.5,
        positionY: Float = 0.5,
        viewX: Float = 0.0,
        viewY: Float = 0.0,
        viewW: Float = 1.0,
        viewH: Float = 1.0,
        controls: Bool = true,
        pip: Bool = false,
        pipRequestGen: UInt32 = 0,
        sampling: NvVideoSampling = .auto,
        posterUri: String = "",
        initialSrc: String = ""
    ) {
        self.sessionId = sessionId
        self.fit = fit
        self.positionX = positionX
        self.positionY = positionY
        self.viewX = viewX
        self.viewY = viewY
        self.viewW = viewW
        self.viewH = viewH
        self.controls = controls
        self.pip = pip
        self.pipRequestGen = pipRequestGen
        self.sampling = sampling
        self.posterUri = posterUri
        self.initialSrc = initialSrc
    }
}

#if !os(watchOS)
private func nvAppleResizeMode(for fit: NvVideoResizeMode) -> NvAppleVideoResizeMode {
    switch fit {
    case .contain: return NV_APPLE_VIDEO_FIT_CONTAIN
    case .cover: return NV_APPLE_VIDEO_FIT_COVER
    case .fill: return NV_APPLE_VIDEO_FIT_FILL
    case .none_: return NV_APPLE_VIDEO_FIT_NONE
    case .scaleDown: return NV_APPLE_VIDEO_FIT_SCALE_DOWN
    }
}

@MainActor
private func nvMakeVideoPlayerView(
    props: NvVideoProps,
    cornerRadius: CGFloat,
    registry: NvVideoAppleRegistryRef
) -> NvAppleVideoPlayerView {
    let view = NvAppleVideoPlayerView(frame: .zero, registry: registry)
    nvApplyVideoPlayer(props: props, cornerRadius: cornerRadius, to: view)
    return view
}

@MainActor
private func nvApplyVideoPlayer(
    props: NvVideoProps,
    cornerRadius: CGFloat,
    to view: NvAppleVideoPlayerView
) {
    let framing = NvAppleVideoFraming(
        fit: nvAppleResizeMode(for: props.fit),
        position_x: props.positionX,
        position_y: props.positionY,
        view_x: props.viewX,
        view_y: props.viewY,
        view_w: props.viewW,
        view_h: props.viewH
    )
    view.attachSessionId(
        props.sessionId,
        framing: framing,
        controls: props.controls,
        pip: props.pip,
        pipRequestGen: props.pipRequestGen
    )
    let layer = view.nvPlayerLayer
    switch props.sampling {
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
    layer.cornerRadius = cornerRadius
    layer.masksToBounds = true
}

@MainActor
private func nvDismantleVideoPlayerView(_ view: NvAppleVideoPlayerView) {
    view.detachSession()
    view.removeFromSuperview()
}

#if os(macOS)
private struct NvPlatformVideoRepresentable: NSViewRepresentable {
    let props: NvVideoProps
    let cornerRadius: CGFloat
    let registry: NvVideoAppleRegistryRef

    func makeNSView(context: Context) -> NvAppleVideoPlayerView {
        nvMakeVideoPlayerView(props: props, cornerRadius: cornerRadius, registry: registry)
    }

    func updateNSView(_ nsView: NvAppleVideoPlayerView, context: Context) {
        nvApplyVideoPlayer(props: props, cornerRadius: cornerRadius, to: nsView)
    }

    static func dismantleNSView(_ nsView: NvAppleVideoPlayerView, coordinator: ()) {
        nvDismantleVideoPlayerView(nsView)
    }
}
#elseif canImport(UIKit)
private struct NvPlatformVideoRepresentable: UIViewRepresentable {
    let props: NvVideoProps
    let cornerRadius: CGFloat
    let registry: NvVideoAppleRegistryRef

    func makeUIView(context: Context) -> NvAppleVideoPlayerView {
        nvMakeVideoPlayerView(props: props, cornerRadius: cornerRadius, registry: registry)
    }

    func updateUIView(_ uiView: NvAppleVideoPlayerView, context: Context) {
        nvApplyVideoPlayer(props: props, cornerRadius: cornerRadius, to: uiView)
    }

    static func dismantleUIView(_ uiView: NvAppleVideoPlayerView, coordinator: ()) {
        nvDismantleVideoPlayerView(uiView)
    }
}
#endif
#endif

/// Standalone SwiftUI video player view backed by `AVPlayerLayer` (`NativeViewVideoAppleCore`).
///
/// Mount directly in any SwiftUI hierarchy with a session handle created by `VideoClient` or
/// `AppleVideoHost`—no `NvSurfaceController` or `NvSceneView` required.
public struct NvVideo: View {
    public let props: NvVideoProps
    public let cornerRadius: CGFloat
    private let registry: NvVideoAppleRegistryRef

    public init(
        sessionId: UInt32 = 0,
        fit: NvVideoResizeMode = .contain,
        positionX: Float = 0.5,
        positionY: Float = 0.5,
        viewX: Float = 0.0,
        viewY: Float = 0.0,
        viewW: Float = 1.0,
        viewH: Float = 1.0,
        controls: Bool = true,
        pip: Bool = false,
        pipRequestGen: UInt32 = 0,
        sampling: NvVideoSampling = .auto,
        posterUri: String = "",
        initialSrc: String = "",
        cornerRadius: CGFloat = 0,
        registry: NvVideoAppleRegistryRef? = nil
    ) {
        self.props = NvVideoProps(
            sessionId: sessionId,
            fit: fit,
            positionX: positionX,
            positionY: positionY,
            viewX: viewX,
            viewY: viewY,
            viewW: viewW,
            viewH: viewH,
            controls: controls,
            pip: pip,
            pipRequestGen: pipRequestGen,
            sampling: sampling,
            posterUri: posterUri,
            initialSrc: initialSrc
        )
        self.cornerRadius = cornerRadius
        self.registry = registry ?? nv_video_apple_shared_registry()
    }

    public init(
        props: NvVideoProps,
        cornerRadius: CGFloat = 0,
        registry: NvVideoAppleRegistryRef? = nil
    ) {
        self.props = props
        self.cornerRadius = cornerRadius
        self.registry = registry ?? nv_video_apple_shared_registry()
    }

    public var body: some View {
        #if os(watchOS)
        RoundedRectangle(cornerRadius: cornerRadius)
            .fill(Color(.sRGB, red: 0.08, green: 0.09, blue: 0.11, opacity: 1.0))
        #else
        NvPlatformVideoRepresentable(
            props: props,
            cornerRadius: cornerRadius,
            registry: registry
        )
        #endif
    }
}
#endif
