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
    static let nullHandle = -10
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

    static let minPlaybackRate: Float = Float(NvVideoPolicy.videoMinPlaybackRateTenThousandths) / 10_000.0
    static let maxPlaybackRate: Float = Float(NvVideoPolicy.videoMaxPlaybackRateTenThousandths) / 10_000.0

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
        } else {
            let ownedChannel = channel
            let ownedSessions = Array(sessions.values)
            let ownedContainers = containers.values.flatMap { $0 }
            DispatchQueue.main.async {
                ownedChannel?.setMethodCallHandler(nil)
                for box in ownedContainers {
                    box.view?.unbindPlayer()
                }
                for session in ownedSessions {
                    session.release()
                }
            }
        }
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

    func session(for sessionId: Int) -> VideoPlayerSession? {
        sessions[sessionId]
    }

    func registerContainer(_ view: VideoContainerView, sessionId: Int) {
        onMain {
            guard !self.detached, sessionId > 0 else { return }
            var list = (self.containers[sessionId] ?? []).filter { $0.view != nil && $0.view !== view }
            list.append(WeakVideoContainerBox(view))
            self.containers[sessionId] = list
            if let session = self.sessions[sessionId], !session.released {
                if !session.resizeModeExplicitlySet {
                    session.adoptInitialResizeMode(view.resizeMode)
                }
                if !session.presentationExplicitlySet {
                    session.adoptInitialPresentation(
                        controls: view.controlsEnabled,
                        posterUri: view.posterUri,
                        sampling: view.sampling,
                        positionX: view.positionX,
                        positionY: view.positionY,
                        viewX: view.viewX,
                        viewY: view.viewY,
                        viewW: view.viewW,
                        viewH: view.viewH,
                        pip: view.pipRequested,
                        pipRequestGen: view.activePipRequestGen
                    )
                }
                view.bind(player: session.player, resizeMode: session.resizeMode)
                view.updatePresentation(
                    controls: session.controlsEnabled,
                    posterUri: session.posterUri,
                    sampling: session.sampling,
                    positionX: session.positionX,
                    positionY: session.positionY,
                    viewX: session.viewX,
                    viewY: session.viewY,
                    viewW: session.viewW,
                    viewH: session.viewH,
                    pip: session.pipEnabled,
                    pipRequestGen: session.pipRequestGen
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

    func notifyContainersVideoSize(sessionId: Int, width: Int, height: Int) {
        onMain {
            self.forEachContainer(sessionId: sessionId) {
                $0.updateVideoSize(width: width, height: height)
            }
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
            result(Self.videoError(VideoModStatus.nullHandle, "Video plugin detached"))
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
                "supportsPip": VideoContainerView.isPipSupported(),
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
            if let existing = latestLiveContainer(for: sid) {
                session.adoptInitialResizeMode(existing.resizeMode)
                session.adoptInitialPresentation(
                    controls: existing.controlsEnabled,
                    posterUri: existing.posterUri,
                    sampling: existing.sampling,
                    positionX: existing.positionX,
                    positionY: existing.positionY,
                    viewX: existing.viewX,
                    viewY: existing.viewY,
                    viewW: existing.viewW,
                    viewH: existing.viewH,
                    pip: existing.pipRequested,
                    pipRequestGen: existing.activePipRequestGen
                )
            }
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
            guard let clamped = Self.validatePlaybackRate(rate) else {
                result(Self.videoError(VideoModStatus.invalidArg, "playback rate must be finite and > 0"))
                return
            }
            withPlayer(args, result: result) { $0.setPlaybackRate(clamped) }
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
            let posX = (args["positionX"] as? NSNumber)?.doubleValue
            let posY = (args["positionY"] as? NSNumber)?.doubleValue
            let vx = (args["viewX"] as? NSNumber)?.doubleValue
            let vy = (args["viewY"] as? NSNumber)?.doubleValue
            let vw = (args["viewW"] as? NSNumber)?.doubleValue
            let vh = (args["viewH"] as? NSNumber)?.doubleValue
            let pip = (args["pip"] as? NSNumber)?.boolValue
            let pipGen = (args["pipRequestGen"] as? NSNumber)?.intValue
            withPlayer(args, result: result) { session in
                session.setPresentation(
                    controls: controls, posterUri: poster, sampling: sampling,
                    positionX: posX, positionY: posY, viewX: vx, viewY: vy, viewW: vw, viewH: vh,
                    pip: pip, pipRequestGen: pipGen
                )
                self.forEachContainer(sessionId: session.sessionId) {
                    $0.updatePresentation(
                        controls: controls, posterUri: poster, sampling: sampling,
                        positionX: session.positionX, positionY: session.positionY,
                        viewX: session.viewX, viewY: session.viewY,
                        viewW: session.viewW, viewH: session.viewH,
                        pip: session.pipEnabled, pipRequestGen: session.pipRequestGen
                    )
                }
            }
        case "attachView":
            let sid = Self.intValue(args, "sessionId")
            let hasMode = args["resizeMode"] != nil
            let mode = Self.intValue(args, "resizeMode")
            if let session = sessions[sid], !session.released {
                if hasMode {
                    session.setResizeMode(mode)
                }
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

    private func latestLiveContainer(for sessionId: Int) -> VideoContainerView? {
        guard var list = containers[sessionId] else { return nil }
        list.removeAll { $0.view == nil }
        containers[sessionId] = list.isEmpty ? nil : list
        return list.last?.view
    }

    private func bindLiveContainers(for session: VideoPlayerSession) {
        forEachContainer(sessionId: session.sessionId) { container in
            container.bind(player: session.player, resizeMode: session.resizeMode)
            container.updatePresentation(
                controls: session.controlsEnabled,
                posterUri: session.posterUri,
                sampling: session.sampling,
                positionX: session.positionX,
                positionY: session.positionY,
                viewX: session.viewX,
                viewY: session.viewY,
                viewW: session.viewW,
                viewH: session.viewH,
                pip: session.pipEnabled,
                pipRequestGen: session.pipRequestGen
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

    static func validatePlaybackRate(_ rate: Float) -> Float? {
        guard rate.isFinite, rate > 0 else { return nil }
        return min(max(rate, minPlaybackRate), maxPlaybackRate)
    }

    /// Validates a native media URI against single-source `NvVideoPolicy` rules matching
    /// `video/src/policy.rs` and `UriPolicy.kt`.
    static func validatedMediaUrl(_ raw: String) -> URL? {
        guard !raw.isEmpty, raw.utf8.count <= NvVideoPolicy.videoMaxUriBytes else { return nil }
        let trimmed = String(raw.drop(while: { $0 == " " }))
        guard !trimmed.isEmpty else { return nil }
        for byte in trimmed.utf8 where byte <= 0x20 || byte == 0x7F {
            return nil
        }
        if hasAsciiPrefixWithTail(trimmed, lowerPrefix: "https://") {
            let rest = trimmed.dropFirst(8)
            guard hasValidAuthority(rest) else { return nil }
            return URL(string: trimmed)
        }
        if hasAsciiPrefixWithTail(trimmed, lowerPrefix: "http://") {
            let rest = trimmed.dropFirst(7)
            guard hasValidAuthority(rest) else { return nil }
            return URL(string: trimmed)
        }
        if hasAsciiPrefixWithTail(trimmed, lowerPrefix: "file://") {
            return URL(string: trimmed)
        }
        return nil
    }

    private static func hasAsciiPrefixWithTail(_ value: String, lowerPrefix: String) -> Bool {
        let valueBytes = value.utf8
        let prefixBytes = lowerPrefix.utf8
        guard valueBytes.count > prefixBytes.count else { return false }
        for (actual, expected) in zip(valueBytes, prefixBytes) {
            let lowered = (actual >= 0x41 && actual <= 0x5A) ? (actual + 0x20) : actual
            if lowered != expected { return false }
        }
        return true
    }

    private static func hasValidAuthority(_ rest: Substring) -> Bool {
        guard let first = rest.first else { return false }
        return first != "/" && first != "?" && first != "#"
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
