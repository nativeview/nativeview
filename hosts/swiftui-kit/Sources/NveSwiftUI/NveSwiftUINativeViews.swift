import Foundation
import NveBlurAppleCore
import NveVideoAppleCore
import NveWebViewAppleCore
import SwiftUI
#if canImport(WebKit) && !os(tvOS) && !os(watchOS)
import WebKit
#endif
#if canImport(AppKit)
import AppKit
#elseif canImport(UIKit) && !os(watchOS)
import UIKit
#endif

#if canImport(AppKit)
private struct NveApplePlatformViewBox<V: NSView>: NSViewRepresentable {
    let view: V
    func makeNSView(context: Context) -> V { view }
    func updateNSView(_ nsView: V, context: Context) {}
}
#elseif canImport(UIKit) && !os(watchOS)
private struct NveApplePlatformViewBox<V: UIView>: UIViewRepresentable {
    let view: V
    func makeUIView(context: Context) -> V { view }
    func updateUIView(_ uiView: V, context: Context) {}
}
#endif

/// SwiftUI state adapter wrapping canonical `NveAppleBlurSurfaceView` (`packages/modules/blur/apple`).
public final class NveSwiftUIBlurSurfaceState: ObservableObject {
    @Published public private(set) var props = NveBlurSurfaceProps()
    public private(set) var unmounted = false
    #if !os(watchOS)
    public let nativeView = NveAppleBlurSurfaceView(frame: .zero)
    #endif
    public init() {}
    public func apply(_ p: NveBlurSurfaceProps) {
        props = p
        #if !os(watchOS)
        nativeView.applyBlurMaterialRaw(p.material.rawValue, intensity: p.intensity, hasTint: p.tint != nil, tintRgba: p.tint?.byteSwapped ?? 0, baseOpacity: 1.0, visible: true)
        #endif
    }
    public func markUnmounted() { unmounted = true }
}

public struct NveSwiftUIBlurSurfaceView: View {
    @ObservedObject public var state: NveSwiftUIBlurSurfaceState
    public init(state: NveSwiftUIBlurSurfaceState) { self.state = state }
    public var body: some View {
        #if canImport(AppKit) || (canImport(UIKit) && !os(watchOS))
        NveApplePlatformViewBox(view: state.nativeView).nveSpatialGlassSurface()
        #else
        ZStack {
            if #available(watchOS 10.0, *) { Rectangle().fill(state.props.material.swiftUIMaterial).opacity(Double(state.props.clampedIntensity)) }
            else { Rectangle().fill(Color.secondary.opacity(0.35 * Double(state.props.clampedIntensity))) }
            if let tint = state.props.tint { nveColorFromRRGGBBAA(tint) }
        }
        #endif
    }
}

/// SwiftUI state adapter wrapping canonical `NveAppleWebView` (`packages/modules/webview/apple`).
public final class NveSwiftUIWebViewState: ObservableObject {
    @Published public private(set) var lastRequestedUrl = ""
    @Published public private(set) var allowsBackForward = true
    public private(set) var unmounted = false
    #if canImport(WebKit) && !os(tvOS) && !os(watchOS)
    public let nativeView: NveAppleWebView = NveAppleWebView.makeDefault(withFrame: .zero)
    public var attachedWebView: WKWebView? { nativeView }
    public var navigationCount: Int { Int(nativeView.nveNavigationCount) }
    public var reloadCount: Int { Int(nativeView.nveReloadCount) }
    public var goBackCount: Int { Int(nativeView.nveGoBackCount) }
    public var goForwardCount: Int { Int(nativeView.nveGoForwardCount) }
    public var lastEvaluatedScript: String { nativeView.nveLastEvaluatedScript ?? "" }
    #else
    public private(set) var navigationCount = 0, reloadCount = 0, goBackCount = 0, goForwardCount = 0
    public private(set) var lastEvaluatedScript = ""
    #endif
    public init() {}

    public func apply(_ p: NveWebViewProps) {
        #if canImport(WebKit) && !os(tvOS) && !os(watchOS)
        nativeView.applyUrlString(p.url, allowsBackForward: p.allowsBackForward)
        allowsBackForward = nativeView.nveAllowsBackForward
        lastRequestedUrl = nativeView.nveLastRequestedUrl ?? ""
        #else
        allowsBackForward = p.allowsBackForward
        if lastRequestedUrl != p.url, isSafeNveWebViewURL(p.url) { lastRequestedUrl = p.url; navigationCount += 1 }
        #endif
    }

    public func dispatch(_ cmd: NveWebViewCommand) -> Bool {
        #if canImport(WebKit) && !os(tvOS) && !os(watchOS)
        let ok: Bool = switch cmd {
        case let .navigate(u): nativeView.dispatchCommandKind(NVE_APPLE_WEBVIEW_CMD_NAVIGATE, text: u)
        case .reload: nativeView.dispatchCommandKind(NVE_APPLE_WEBVIEW_CMD_RELOAD, text: nil)
        case .goBack: nativeView.dispatchCommandKind(NVE_APPLE_WEBVIEW_CMD_GO_BACK, text: nil)
        case .goForward: nativeView.dispatchCommandKind(NVE_APPLE_WEBVIEW_CMD_GO_FORWARD, text: nil)
        case let .evaluateScript(js): nativeView.dispatchCommandKind(NVE_APPLE_WEBVIEW_CMD_EVALUATE_SCRIPT, text: js)
        }
        lastRequestedUrl = nativeView.nveLastRequestedUrl ?? ""
        return ok
        #else
        switch cmd {
        case let .navigate(u): guard isSafeNveWebViewURL(u) else { return false }; lastRequestedUrl = u; navigationCount += 1; return true
        case .reload: reloadCount += 1; return true
        case .goBack: guard allowsBackForward else { return false }; goBackCount += 1; return true
        case .goForward: guard allowsBackForward else { return false }; goForwardCount += 1; return true
        case let .evaluateScript(js): lastEvaluatedScript = js; return true
        }
        #endif
    }

    public func markUnmounted() {
        unmounted = true
        #if canImport(WebKit) && !os(tvOS) && !os(watchOS)
        nativeView.stopAndCleanup()
        #endif
    }
}

#if canImport(WebKit) && !os(tvOS) && !os(watchOS) && (canImport(AppKit) || canImport(UIKit))
public struct NveSwiftUIWebViewRepresentable: View {
    @ObservedObject public var state: NveSwiftUIWebViewState
    public init(state: NveSwiftUIWebViewState) { self.state = state }
    public var body: some View { NveApplePlatformViewBox(view: state.nativeView) }
}
#endif

/// SwiftUI state adapter wrapping canonical `NveAppleVideoPlayerView` (`AVPlayer`, `packages/modules/video/apple`).
public final class NveSwiftUIVideoPlayerState: ObservableObject {
    @Published public private(set) var props = NveVideoPlayerProps()
    @Published public private(set) var isPlaying = false
    @Published public private(set) var positionMs: UInt64 = 0
    @Published public private(set) var volume: Float = 1.0
    public private(set) var unmounted = false
    public var onCommand: ((NveVideoPlayerCommand) -> Void)?
    #if !os(watchOS)
    public let nativeView = NveAppleVideoPlayerView(frame: .zero)
    public var playCount: Int { Int(nativeView.nvePlayCount) }
    public var pauseCount: Int { Int(nativeView.nvePauseCount) }
    public var seekCount: Int { Int(nativeView.nveSeekCount) }
    #else
    public private(set) var playCount = 0, pauseCount = 0, seekCount = 0
    #endif
    public init(onCommand: ((NveVideoPlayerCommand) -> Void)? = nil) { self.onCommand = onCommand }

    public func apply(_ n: NveVideoPlayerProps) {
        #if !os(watchOS)
        nativeView.applySourceUri(n.sourceUri, autoplay: n.autoplay, muted: n.muted, looping: n.looping, controls: n.controls)
        props = NveVideoPlayerProps(sourceUri: nativeView.nveSourceUri ?? "", autoplay: nativeView.nveAutoplay, muted: nativeView.nveMuted, looping: nativeView.nveLooping, controls: nativeView.nveControls)
        isPlaying = nativeView.nveIsPlaying
        #else
        let uri = isSafeNveMediaURI(n.sourceUri) ? n.sourceUri : props.sourceUri
        props = NveVideoPlayerProps(sourceUri: uri, autoplay: n.autoplay, muted: n.muted, looping: n.looping, controls: n.controls)
        if props.autoplay && !props.sourceUri.isEmpty && !isPlaying { isPlaying = true; playCount += 1 }
        #endif
    }

    public func dispatch(_ cmd: NveVideoPlayerCommand) -> Bool {
        #if !os(watchOS)
        let ok: Bool = switch cmd {
        case .play: nativeView.dispatchCommandKind(NVE_APPLE_VIDEO_CMD_PLAY, seekMs: 0, volume: 0)
        case .pause: nativeView.dispatchCommandKind(NVE_APPLE_VIDEO_CMD_PAUSE, seekMs: 0, volume: 0)
        case let .seekMs(ms): nativeView.dispatchCommandKind(NVE_APPLE_VIDEO_CMD_SEEK_MS, seekMs: ms, volume: 0)
        case let .setVolume(v): nativeView.dispatchCommandKind(NVE_APPLE_VIDEO_CMD_SET_VOLUME, seekMs: 0, volume: v)
        }
        guard ok else { return false }
        isPlaying = nativeView.nveIsPlaying; positionMs = nativeView.nvePositionMs; volume = nativeView.nveVolume
        onCommand?(cmd); return true
        #else
        switch cmd {
        case .play: isPlaying = true; playCount += 1
        case .pause: isPlaying = false; pauseCount += 1
        case let .seekMs(ms): positionMs = ms; seekCount += 1
        case let .setVolume(v): guard v.isFinite else { return false }; volume = min(max(v, 0.0), 1.0)
        }
        onCommand?(cmd); return true
        #endif
    }

    public func markUnmounted() {
        unmounted = true; isPlaying = false
        #if !os(watchOS)
        nativeView.stopAndCleanup()
        #endif
    }
}

public struct NveSwiftUIVideoPlayerView: View {
    @ObservedObject public var state: NveSwiftUIVideoPlayerState
    public init(state: NveSwiftUIVideoPlayerState) { self.state = state }
    public var body: some View {
        #if canImport(AppKit) || (canImport(UIKit) && !os(watchOS))
        NveApplePlatformViewBox(view: state.nativeView).accessibilityLabel(state.props.sourceUri)
        #else
        Color.black.accessibilityLabel(state.props.sourceUri)
        #endif
    }
}

public extension NveNativeViewRegistry {
    func registerDefaultSwiftUINativeViews() {
        let blur = NveNativeViewAdapter(
            create: { _, _, _ in NveSwiftUIBlurSurfaceState() },
            updateProps: { i, _, d in if let s = i as? NveSwiftUIBlurSurfaceState, let p = try? NveBlurSurfaceProps.decode(from: d) { s.apply(p) } },
            unmount: { i, _ in (i as? NveSwiftUIBlurSurfaceState)?.markUnmounted() },
            makeView: { i in (i as? NveSwiftUIBlurSurfaceState).map { AnyView(NveSwiftUIBlurSurfaceView(state: $0)) } ?? AnyView(EmptyView()) }
        )
        let web = NveNativeViewAdapter(
            create: { _, _, _ in NveSwiftUIWebViewState() },
            updateProps: { i, _, d in if let s = i as? NveSwiftUIWebViewState, let p = try? NveWebViewProps.decode(from: d) { s.apply(p) } },
            dispatchCommand: { i, _, _, d in (i as? NveSwiftUIWebViewState).flatMap { s in (try? NveWebViewCommand.decode(from: d)).map(s.dispatch) } ?? false },
            unmount: { i, _ in (i as? NveSwiftUIWebViewState)?.markUnmounted() },
            makeView: { i in
                #if canImport(WebKit) && !os(tvOS) && !os(watchOS) && (canImport(AppKit) || canImport(UIKit))
                return (i as? NveSwiftUIWebViewState).map { AnyView(NveSwiftUIWebViewRepresentable(state: $0)) } ?? AnyView(EmptyView())
                #else
                return (i as? NveSwiftUIWebViewState).map { AnyView(NveWebViewUnavailablePlaceholder(state: $0)) } ?? AnyView(EmptyView())
                #endif
            }
        )
        let video = NveNativeViewAdapter(
            create: { _, _, _ in NveSwiftUIVideoPlayerState() },
            updateProps: { i, _, d in if let s = i as? NveSwiftUIVideoPlayerState, let p = try? NveVideoPlayerProps.decode(from: d) { s.apply(p) } },
            dispatchCommand: { i, _, _, d in (i as? NveSwiftUIVideoPlayerState).flatMap { s in (try? NveVideoPlayerCommand.decode(from: d)).map(s.dispatch) } ?? false },
            unmount: { i, _ in (i as? NveSwiftUIVideoPlayerState)?.markUnmounted() },
            makeView: { i in (i as? NveSwiftUIVideoPlayerState).map { AnyView(NveSwiftUIVideoPlayerView(state: $0)) } ?? AnyView(EmptyView()) }
        )
        for (k, a) in [(NveNativeViewConstants.kindBlurSurface, blur), (NveNativeViewConstants.kindBlurAlias, blur),
                       (NveNativeViewConstants.kindWebView, web), (NveNativeViewConstants.kindWebViewAlias, web),
                       (NveNativeViewConstants.kindVideoPlayer, video), (NveNativeViewConstants.kindVideoAlias, video)] {
            registerAdapter(k, adapter: a)
        }
    }
}
