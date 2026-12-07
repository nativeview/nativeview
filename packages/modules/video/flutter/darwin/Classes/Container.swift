import AVFoundation
import Foundation
import QuartzCore

#if os(iOS)
import Flutter
import UIKit
public typealias NvVideoNativeView = UIView
#elseif os(macOS)
import AppKit
import FlutterMacOS
public typealias NvVideoNativeView = NSView
#endif

func nvVideoGravity(for resizeMode: Int) -> AVLayerVideoGravity {
    switch resizeMode {
    case 1:
        return .resizeAspectFill
    case 2:
        return .resize
    default:
        return .resizeAspect
    }
}

/// Native iOS/macOS `AVPlayerLayer` host view mounted by Flutter PlatformViews for `nv.video_player`.
///
/// Renders the hardware-decoded video surface directly via `AVPlayerLayer`. Presentation metadata
/// (`controlsEnabled`, `posterUri`, `sampling`) is recorded on the container for synchronization
/// while transport controls and poster chrome are rendered by the Flutter/NV overlay UI layer.
final class VideoContainerView: NvVideoNativeView {
    let sessionId: Int
    private weak var plugin: NvVideoFlutterPlugin?
    private(set) var resizeMode: Int
    private(set) var controlsEnabled: Bool
    private(set) var posterUri: String
    private(set) var sampling: Int

    #if os(iOS)
    override class var layerClass: AnyClass {
        AVPlayerLayer.self
    }

    var playerLayer: AVPlayerLayer {
        layer as! AVPlayerLayer
    }
    #elseif os(macOS)
    let playerLayer: AVPlayerLayer
    #endif

    init(
        frame: CGRect,
        sessionId: Int,
        resizeMode: Int,
        controls: Bool,
        posterUri: String,
        sampling: Int,
        plugin: NvVideoFlutterPlugin?
    ) {
        self.sessionId = sessionId
        self.resizeMode = resizeMode
        self.controlsEnabled = controls
        self.posterUri = posterUri
        self.sampling = sampling
        self.plugin = plugin
        #if os(macOS)
        let pl = AVPlayerLayer()
        pl.videoGravity = nvVideoGravity(for: resizeMode)
        self.playerLayer = pl
        super.init(frame: frame)
        self.layer = pl
        self.wantsLayer = true
        if #available(macOS 14.0, *) {
            self.clipsToBounds = true
        }
        pl.masksToBounds = true
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        pl.frame = bounds
        CATransaction.commit()
        #elseif os(iOS)
        super.init(frame: frame)
        self.clipsToBounds = true
        self.playerLayer.videoGravity = nvVideoGravity(for: resizeMode)
        #endif
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    deinit {
        if Thread.isMainThread {
            playerLayer.player = nil
            plugin?.unregisterContainer(self, sessionId: sessionId)
        } else {
            let sid = sessionId
            let weakPlugin = plugin
            DispatchQueue.main.async {
                weakPlugin?.pruneContainers(sessionId: sid)
            }
        }
    }

    func bind(player: AVPlayer?, resizeMode: Int) {
        self.resizeMode = resizeMode
        playerLayer.videoGravity = nvVideoGravity(for: resizeMode)
        if playerLayer.player !== player {
            playerLayer.player = player
        }
    }

    func updateResizeMode(_ mode: Int) {
        resizeMode = mode
        playerLayer.videoGravity = nvVideoGravity(for: mode)
    }

    func updatePresentation(controls: Bool, posterUri: String, sampling: Int) {
        self.controlsEnabled = controls
        self.posterUri = posterUri
        self.sampling = sampling
    }

    func unbindPlayer() {
        playerLayer.player = nil
    }

    #if os(macOS)
    override var isFlipped: Bool { true }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        playerLayer.frame = bounds
        CATransaction.commit()
    }
    #endif
}

#if os(iOS)
final class VideoPlatformViewWrapper: NSObject, FlutterPlatformView {
    private let container: VideoContainerView

    init(container: VideoContainerView) {
        self.container = container
        super.init()
    }

    func view() -> UIView {
        container
    }
}
#endif

/// `FlutterPlatformViewFactory` registered under `io.github.nativeview.video/platform_view`.
final class VideoPlatformViewFactory: NSObject, FlutterPlatformViewFactory {
    private weak var plugin: NvVideoFlutterPlugin?

    init(plugin: NvVideoFlutterPlugin) {
        self.plugin = plugin
        super.init()
    }

    #if os(iOS)
    func createArgsCodec() -> FlutterMessageCodec & NSObjectProtocol {
        FlutterStandardMessageCodec.sharedInstance()
    }

    func create(
        withFrame frame: CGRect,
        viewIdentifier viewId: Int64,
        arguments args: Any?
    ) -> FlutterPlatformView {
        VideoPlatformViewWrapper(container: makeContainer(frame: frame, arguments: args))
    }
    #elseif os(macOS)
    func createArgsCodec() -> (FlutterMessageCodec & NSObjectProtocol)? {
        FlutterStandardMessageCodec.sharedInstance()
    }

    func create(withViewIdentifier viewId: Int64, arguments args: Any?) -> NSView {
        makeContainer(frame: .zero, arguments: args)
    }
    #endif

    private func makeContainer(frame: CGRect, arguments args: Any?) -> VideoContainerView {
        let params = args as? [String: Any] ?? [:]
        let sid = (params["sessionId"] as? NSNumber)?.intValue ?? 0
        let fit = (params["fit"] as? NSNumber)?.intValue ?? 0
        let controls = (params["controls"] as? NSNumber)?.boolValue ?? true
        let posterUri = params["posterUri"] as? String ?? ""
        let sampling = (params["sampling"] as? NSNumber)?.intValue ?? 0
        let owner = plugin
        let container = VideoContainerView(
            frame: frame,
            sessionId: sid,
            resizeMode: fit,
            controls: controls,
            posterUri: posterUri,
            sampling: sampling,
            plugin: owner
        )
        owner?.registerContainer(container, sessionId: sid)
        return container
    }
}
