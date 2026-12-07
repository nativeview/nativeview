import AVFoundation
import CoreMedia
import Foundation

#if os(iOS)
import Flutter
import UIKit
#elseif os(macOS)
import AppKit
import FlutterMacOS
#endif

enum VideoModStatus {
    static let invalidArg = -4
    static let notFound = -5
    static let ioError = -7
}

private final class WeakVideoContainerBox {
    weak var view: VideoContainerView?

    init(_ view: VideoContainerView) {
        self.view = view
    }
}

/// Native Darwin (iOS & macOS) Flutter plugin bridging `FlutterVideoChannelBackend`
/// (`io.github.nativeview.video/flutter`) and `io.github.nativeview.video/platform_view`
/// to real `AVPlayer` + `AVPlayerLayer` sessions.
@objc(NvVideoFlutterPlugin)
public final class NvVideoFlutterPlugin: NSObject, FlutterPlugin {
    public static let channelName = "io.github.nativeview.video/flutter"
    public static let platformViewType = "io.github.nativeview.video/platform_view"

    private var channel: FlutterMethodChannel?
    private let playerFactory: () -> AVPlayer
    private var sessions: [Int: VideoPlayerSession] = [:]
    private var containers: [Int: [WeakVideoContainerBox]] = [:]
    private var detached = false

    public override convenience init() {
        self.init(channel: nil, playerFactory: { AVPlayer() })
    }

    init(channel: FlutterMethodChannel?, playerFactory: @escaping () -> AVPlayer = { AVPlayer() }) {
        self.channel = channel
        self.playerFactory = playerFactory
        super.init()
    }

    deinit {
        if Thread.isMainThread {
            detachAll()
        }
    }

    static func fallbackPlaceholder() -> NvVideoFlutterPlugin {
        NvVideoFlutterPlugin(channel: nil)
    }

    public static func register(with registrar: FlutterPluginRegistrar) {
        #if os(iOS)
        let messenger = registrar.messenger()
        #elseif os(macOS)
        let messenger = registrar.messenger
        #endif
        let channel = FlutterMethodChannel(name: channelName, binaryMessenger: messenger)
        let instance = NvVideoFlutterPlugin(channel: channel)
        registrar.addMethodCallDelegate(instance, channel: channel)
        registrar.register(VideoPlatformViewFactory(plugin: instance), withId: platformViewType)
        registrar.publish(instance)
    }

    #if os(iOS)
    public func detachFromEngine(for registrar: FlutterPluginRegistrar) {
        onMain { self.detachAll() }
    }
    #endif

    public func detach() {
        onMain { self.detachAll() }
    }

    var sessionCount: Int { sessions.count }

    func player(for sessionId: Int) -> AVPlayer? {
        sessions[sessionId]?.player
    }

    func registerContainer(_ view: VideoContainerView, sessionId: Int) {
        onMain {
            guard !self.detached, sessionId > 0 else { return }
            var list = (self.containers[sessionId] ?? []).filter { $0.view != nil && $0.view !== view }
            list.append(WeakVideoContainerBox(view))
            self.containers[sessionId] = list
            if let session = self.sessions[sessionId], !session.released {
                view.bind(player: session.player, resizeMode: session.resizeMode)
                view.updatePresentation(
                    controls: session.controlsEnabled,
                    posterUri: session.posterUri,
                    sampling: session.sampling
                )
            }
        }
    }

    func unregisterContainer(_ view: VideoContainerView, sessionId: Int) {
        guard var list = containers[sessionId] else { return }
        list.removeAll { $0.view == nil || $0.view === view }
        if list.isEmpty {
            containers.removeValue(forKey: sessionId)
        } else {
            containers[sessionId] = list
        }
    }

    func pruneContainers(sessionId: Int) {
        guard var list = containers[sessionId] else { return }
        list.removeAll { $0.view == nil }
        if list.isEmpty {
            containers.removeValue(forKey: sessionId)
        } else {
            containers[sessionId] = list
        }
    }

    func emitVideoEvent(_ method: String, arguments: [String: Any]) {
        onMain {
            guard !self.detached else { return }
            self.channel?.invokeMethod(method, arguments: arguments)
        }
    }

    public func handle(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
        onMain {
            self.handleVideoCall(call, result: result)
        }
    }

    private func handleVideoCall(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
        if detached {
            result(Self.videoError(VideoModStatus.notFound, "Video plugin detached"))
            return
        }
        let args = call.arguments as? [String: Any] ?? [:]
        switch call.method {
        case "capabilities":
            result([
                "supported": true,
                "supportsHardwareDecode": true,
                "supportsExternalTexture": false,
                "supportsRateControl": true,
                "supportsPip": false,
            ])
        case "createPlayer":
            let sid = Self.intValue(args, "sessionId")
            guard sid > 0 else {
                result(Self.videoError(VideoModStatus.invalidArg, "sessionId must be positive"))
                return
            }
            releaseSession(sid)
            let session = VideoPlayerSession(sessionId: sid, player: playerFactory(), plugin: self)
            sessions[sid] = session
            bindLiveContainers(for: session)
            result(nil)
        case "loadSource":
            handleLoadSource(args, result: result)
        case "resetPlayer":
            withPlayer(args, result: result) { $0.reset() }
        case "start":
            withPlayer(args, result: result) { $0.start() }
        case "pause":
            withPlayer(args, result: result) { $0.pause() }
        case "seekTo":
            let posMs = Self.int64Value(args, "positionMs")
            withPlayer(args, result: result) { $0.seekTo(positionMs: posMs) }
        case "setVolume":
            let vol = (args["volume"] as? NSNumber)?.floatValue ?? Float.nan
            guard vol.isFinite else {
                result(Self.videoError(VideoModStatus.invalidArg, "volume must be finite"))
                return
            }
            withPlayer(args, result: result) { $0.setVolume(vol) }
        case "setPlaybackRate":
            let rate = (args["rate"] as? NSNumber)?.floatValue ?? Float.nan
            guard rate.isFinite, rate > 0 else {
                result(Self.videoError(VideoModStatus.invalidArg, "playback rate must be finite and > 0"))
                return
            }
            withPlayer(args, result: result) { $0.setPlaybackRate(rate) }
        case "setResizeMode":
            let mode = Self.intValue(args, "resizeMode")
            withPlayer(args, result: result) { session in
                session.setResizeMode(mode)
                self.forEachContainer(sessionId: session.sessionId) { $0.updateResizeMode(mode) }
            }
        case "setViewPresentation":
            let controls = (args["controls"] as? NSNumber)?.boolValue ?? true
            let poster = args["posterUri"] as? String ?? ""
            let sampling = Self.intValue(args, "sampling")
            withPlayer(args, result: result) { session in
                session.setPresentation(controls: controls, posterUri: poster, sampling: sampling)
                self.forEachContainer(sessionId: session.sessionId) {
                    $0.updatePresentation(controls: controls, posterUri: poster, sampling: sampling)
                }
            }
        case "attachView":
            let sid = Self.intValue(args, "sessionId")
            let mode = Self.intValue(args, "resizeMode")
            if let session = sessions[sid], !session.released {
                session.setResizeMode(mode)
                bindLiveContainers(for: session)
            }
            result(nil)
        case "detachView":
            result(nil)
        case "releasePlayer":
            let sid = Self.intValue(args, "sessionId")
            releaseSession(sid)
            result(nil)
        default:
            result(FlutterMethodNotImplemented)
        }
    }

    private func handleLoadSource(_ args: [String: Any], result: @escaping FlutterResult) {
        let sid = Self.intValue(args, "sessionId")
        let gen = Self.intValue(args, "sourceGen")
        let rawUri = args["uri"] as? String ?? ""
        guard let session = sessions[sid], !session.released else {
            result(Self.videoError(VideoModStatus.notFound, "unknown video session \(sid)"))
            return
        }
        guard let safeUrl = Self.validatedMediaUrl(rawUri) else {
            result(Self.videoError(VideoModStatus.invalidArg, "blocked media URI"))
            return
        }
        session.loadSource(sourceGen: gen, url: safeUrl)
        result(nil)
    }

    private func bindLiveContainers(for session: VideoPlayerSession) {
        forEachContainer(sessionId: session.sessionId) { container in
            container.bind(player: session.player, resizeMode: session.resizeMode)
            container.updatePresentation(
                controls: session.controlsEnabled,
                posterUri: session.posterUri,
                sampling: session.sampling
            )
        }
    }

    private func forEachContainer(sessionId: Int, body: (VideoContainerView) -> Void) {
        guard var list = containers[sessionId] else { return }
        list.removeAll { $0.view == nil }
        containers[sessionId] = list.isEmpty ? nil : list
        for box in list {
            if let view = box.view {
                body(view)
            }
        }
    }

    private func releaseSession(_ sessionId: Int) {
        if let existing = sessions.removeValue(forKey: sessionId) {
            forEachContainer(sessionId: sessionId) { $0.unbindPlayer() }
            existing.release()
        }
    }

    private func detachAll() {
        detached = true
        channel?.setMethodCallHandler(nil)
        channel = nil
        for sid in Array(sessions.keys) {
            releaseSession(sid)
        }
        containers.removeAll()
    }

    private func withPlayer(
        _ args: [String: Any],
        result: @escaping FlutterResult,
        body: (VideoPlayerSession) -> Void
    ) {
        let sid = Self.intValue(args, "sessionId")
        guard let session = sessions[sid], !session.released else {
            result(Self.videoError(VideoModStatus.notFound, "unknown video session \(sid)"))
            return
        }
        body(session)
        result(nil)
    }

    private func onMain(_ work: @escaping () -> Void) {
        if Thread.isMainThread {
            work()
        } else {
            DispatchQueue.main.async(execute: work)
        }
    }

    static func validatedMediaUrl(_ raw: String) -> URL? {
        guard !raw.isEmpty else { return nil }
        let trimmed = String(raw.drop(while: { $0 == " " }))
        guard !trimmed.isEmpty else { return nil }
        for byte in trimmed.utf8 where byte <= 0x20 || byte == 0x7F {
            return nil
        }
        guard let url = URL(string: trimmed), let scheme = url.scheme?.lowercased() else {
            return nil
        }
        switch scheme {
        case "https", "http":
            guard let host = url.host, !host.isEmpty else { return nil }
            return url
        case "file":
            guard trimmed.count > 7 else { return nil }
            return url
        default:
            return nil
        }
    }

    private static func videoError(_ status: Int, _ message: String) -> FlutterError {
        FlutterError(code: "NV_\(status)", message: message, details: nil)
    }

    private static func intValue(_ args: [String: Any], _ key: String) -> Int {
        (args[key] as? NSNumber)?.intValue ?? 0
    }

    private static func int64Value(_ args: [String: Any], _ key: String) -> Int64 {
        (args[key] as? NSNumber)?.int64Value ?? 0
    }
}
