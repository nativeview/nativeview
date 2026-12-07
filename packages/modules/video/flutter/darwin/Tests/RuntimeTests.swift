import AppKit
import AVFoundation
import FlutterMacOS
import Foundation

private var failureCount = 0

private func expect(_ condition: @autoclosure () -> Bool, _ message: String, file: StaticString = #file, line: UInt = #line) {
    if !condition() {
        fputs("FAIL [\(file):\(line)] \(message)\n", stderr)
        failureCount += 1
    }
}

private func spinMainRunLoop(seconds: TimeInterval = 0.05) {
    RunLoop.main.run(until: Date().addingTimeInterval(seconds))
}

private func spinUntil(timeout: TimeInterval = 3.0, predicate: () -> Bool) -> Bool {
    let deadline = Date().addingTimeInterval(timeout)
    while Date() < deadline {
        if predicate() { return true }
        RunLoop.main.run(until: Date().addingTimeInterval(0.02))
    }
    return predicate()
}

private final class VideoRecordingMessenger: NSObject, FlutterBinaryMessenger {
    struct CallRecord {
        let method: String
        let arguments: Any?
    }

    var outgoing: [CallRecord] = []

    func send(onChannel channel: String, message: Data?) {
        send(onChannel: channel, message: message, binaryReply: nil)
    }

    func send(onChannel channel: String, message: Data?, binaryReply callback: FlutterBinaryReply?) {
        if let message {
            let call = FlutterStandardMethodCodec.sharedInstance().decodeMethodCall(message)
            outgoing.append(CallRecord(method: call.method, arguments: call.arguments))
        }
        callback?(FlutterStandardMethodCodec.sharedInstance().encodeSuccessEnvelope(nil))
    }

    func setMessageHandlerOnChannel(_ channel: String, binaryMessageHandler handler: FlutterBinaryMessageHandler?) -> FlutterBinaryMessengerConnection {
        return 1
    }

    func cleanUpConnection(_ connection: FlutterBinaryMessengerConnection) {}
}

private func invokeVideo(_ plugin: NvVideoFlutterPlugin, _ method: String, _ args: [String: Any]? = nil) -> Any? {
    var output: Any?
    var done = false
    plugin.handle(FlutterMethodCall(methodName: method, arguments: args)) { res in
        output = res
        done = true
    }
    _ = spinUntil(timeout: 2.0) { done }
    return output
}

private func testVideoPolicyParity() {
    let exactLimit = "https://a.co/" + String(repeating: "v", count: NvVideoPolicy.videoMaxUriBytes - 13)
    expect(exactLimit.utf8.count == NvVideoPolicy.videoMaxUriBytes, "exact URI limit length")
    expect(NvVideoFlutterPlugin.validatedMediaUrl(exactLimit) != nil, "exact 8 KiB media URI allowed")
    expect(NvVideoFlutterPlugin.validatedMediaUrl(exactLimit + "x") == nil, "oversized > 8 KiB media URI rejected")
    expect(NvVideoFlutterPlugin.validatedMediaUrl(" " + exactLimit) == nil, "leading space pushing over 8 KiB rejected")

    expect(NvVideoFlutterPlugin.validatedMediaUrl("  HTTPS://Example.COM/a.mp4") != nil, "leading space + HTTPS allowed")
    expect(NvVideoFlutterPlugin.validatedMediaUrl("FILE:///tmp/demo.mp4") != nil, "literal FILE:// allowed")
    for bad in [
        "", "   ", "file:/etc/passwd", "file:abcdefgh", "file://", "file:///tmp/my video.mp4",
        "javascript:alert(1)", "data:video/mp4;base64,AAAA", "about:blank", "//evil.example/v.mp4",
        "https://", "https:///no-host", "https://?q", "https://#f", "http://",
        "\thttps://example.com/v.mp4", "https://example.com/v.mp4\n", "https://example.com/v.mp4\u{7f}",
    ] {
        expect(NvVideoFlutterPlugin.validatedMediaUrl(bad) == nil, "must reject media URI: \(bad.debugDescription)")
    }

    // Playback rate clamping & validation against NvVideoPolicy.
    expect(NvVideoFlutterPlugin.validatePlaybackRate(0.0) == nil, "rate 0 rejected")
    expect(NvVideoFlutterPlugin.validatePlaybackRate(-1.0) == nil, "negative rate rejected")
    expect(NvVideoFlutterPlugin.validatePlaybackRate(.nan) == nil, "NaN rate rejected")
    expect(NvVideoFlutterPlugin.validatePlaybackRate(.infinity) == nil, "Inf rate rejected")
    expect(NvVideoFlutterPlugin.validatePlaybackRate(0.001) == NvVideoFlutterPlugin.minPlaybackRate, "low rate clamped to minPlaybackRate (0.0625)")
    expect(NvVideoFlutterPlugin.validatePlaybackRate(99.0) == NvVideoFlutterPlugin.maxPlaybackRate, "high rate clamped to maxPlaybackRate (16.0)")
}

private func testDedupMidStreamErrorBufferingResetAndContainerLifecycle() {
    let messenger = VideoRecordingMessenger()
    let channel = FlutterMethodChannel(name: NvVideoFlutterPlugin.channelName, binaryMessenger: messenger)
    let plugin = NvVideoFlutterPlugin(channel: channel)
    let factory = VideoPlatformViewFactory(plugin: plugin)

    // 1. Pre-create container with fit=COVER (1), controls=false before createPlayer; createPlayer adopts it.
    weak var weakContainer: VideoContainerView?
    do {
        let view = factory.create(
            withViewIdentifier: 1,
            arguments: [
                "sessionId": 1,
                "fit": 1,
                "controls": false,
                "posterUri": "https://cdn.example/poster.jpg",
                "sampling": 2,
            ]
        ) as! VideoContainerView
        weakContainer = view
        spinMainRunLoop()
        expect(view.playerLayer.masksToBounds == true, "macOS VideoContainerView sets masksToBounds = true")

        _ = invokeVideo(plugin, "createPlayer", ["sessionId": 1])
        let session = plugin.session(for: 1)!
        expect(session.resizeMode == 1, "createPlayer adopted initial fit=COVER (1)")
        expect(session.controlsEnabled == false, "createPlayer adopted initial controls=false")
        expect(session.posterUri == "https://cdn.example/poster.jpg", "createPlayer adopted initial posterUri")
        expect(session.sampling == 2, "createPlayer adopted initial sampling=2")
        expect(view.playerLayer.player === session.player, "AVPlayer bound to AVPlayerLayer")
        expect(view.playerLayer.videoGravity == .resizeAspectFill, "AVPlayerLayer gravity matches COVER")

        view.frame = NSRect(x: 0, y: 0, width: 320, height: 180)
        view.layout()
        expect(view.playerLayer.frame == view.bounds, "layout updates AVPlayerLayer frame to bounds")

        // Explicit setResizeMode must NOT be clobbered by a newly mounted container's creationParams.
        _ = invokeVideo(plugin, "setResizeMode", ["sessionId": 1, "resizeMode": 2])
        let view2 = factory.create(withViewIdentifier: 2, arguments: ["sessionId": 1, "fit": 0]) as! VideoContainerView
        spinMainRunLoop()
        expect(view2.resizeMode == 2 && view2.playerLayer.videoGravity == .resize, "explicit resizeMode preserved on new container")
    }
    spinMainRunLoop()
    expect(weakContainer == nil, "VideoContainerView deallocated cleanly")

    // 2. Duplicate onPrepared dedup + pause() clears buffering + mid-stream AVPlayerItemFailedToPlayToEndTime dedup.
    let session = plugin.session(for: 1)!
    _ = invokeVideo(plugin, "loadSource", ["sessionId": 1, "sourceGen": 1, "uri": "https://example.com/a.mp4"])
    messenger.outgoing.removeAll()
    session.simulateItemStatusForTest(.readyToPlay, gen: 1)
    session.simulateItemStatusForTest(.readyToPlay, gen: 1)
    spinMainRunLoop()
    let preparedCount = messenger.outgoing.filter { $0.method == "onPrepared" }.count
    expect(preparedCount == 1, "onPrepared must emit at most once per sourceGen, got \(preparedCount)")

    // Buffering reset on pause().
    _ = invokeVideo(plugin, "start", ["sessionId": 1])
    session.simulateBufferEmptyForTest(gen: 1)
    expect(session.buffering == true, "buffering flag set while playing")
    _ = invokeVideo(plugin, "pause", ["sessionId": 1])
    expect(session.buffering == false, "pause() must reset buffering = false")

    // Rate clamping via MethodChannel.
    _ = invokeVideo(plugin, "setPlaybackRate", ["sessionId": 1, "rate": 64.0])
    expect(session.playbackRate == NvVideoFlutterPlugin.maxPlaybackRate, "MethodChannel setPlaybackRate clamped to 16.0")
    let badRateErr = invokeVideo(plugin, "setPlaybackRate", ["sessionId": 1, "rate": -2.0]) as? FlutterError
    expect(badRateErr?.code == "NV_-4", "invalid playback rate returns NV_-4")

    // Mid-stream AVPlayerItemFailedToPlayToEndTime emits onError ONCE and detaches observers.
    messenger.outgoing.removeAll()
    if let item = session.currentItemForTest() {
        let midStreamErr = NSError(domain: "NvVideoTest", code: -1234, userInfo: [NSLocalizedDescriptionKey: "stream drop"])
        NotificationCenter.default.post(
            name: .AVPlayerItemFailedToPlayToEndTime,
            object: item,
            userInfo: [AVPlayerItemFailedToPlayToEndTimeErrorKey: midStreamErr]
        )
        spinMainRunLoop()
        session.simulateItemStatusForTest(.failed, gen: 1, error: midStreamErr)
        spinMainRunLoop()
    }
    let errorEvents = messenger.outgoing.filter { $0.method == "onError" }
    expect(errorEvents.count == 1, "onError must emit at most once per sourceGen, got \(errorEvents.count)")
    let errCode = (errorEvents.first?.arguments as? [String: Any])?["code"] as? Int
    expect(errCode == -1234, "AVPlayerItemFailedToPlayToEndTime error code propagated, got \(String(describing: errCode))")
    expect(session.currentItemForTest() == nil, "terminal error detaches item observers")

    // 3. Detached error code parity: NV_-10.
    plugin.detach()
    spinMainRunLoop()
    let detachedErr = invokeVideo(plugin, "capabilities") as? FlutterError
    expect(detachedErr?.code == "NV_-10", "detached video plugin must return NV_-10, got \(String(describing: detachedErr?.code))")

    // 4. Background-thread Plugin.deinit + VideoPlayerSession.deinit with active periodic timeObserver.
    weak var weakSession: VideoPlayerSession?
    let bgDone = DispatchSemaphore(value: 0)
    do {
        var bgPlugin: NvVideoFlutterPlugin? = NvVideoFlutterPlugin(channel: nil)
        _ = invokeVideo(bgPlugin!, "createPlayer", ["sessionId": 42])
        _ = invokeVideo(bgPlugin!, "loadSource", ["sessionId": 42, "sourceGen": 1, "uri": "https://example.com/bg.mp4"])
        _ = invokeVideo(bgPlugin!, "start", ["sessionId": 42])
        weakSession = bgPlugin!.session(for: 42)
        let moved = bgPlugin
        bgPlugin = nil
        DispatchQueue.global(qos: .userInitiated).async {
            _ = moved
            bgDone.signal()
        }
    }
    _ = bgDone.wait(timeout: .now() + 2.0)
    let deallocated = spinUntil(timeout: 3.0) { weakSession == nil }
    expect(deallocated, "background-thread Plugin.deinit must safely remove AVPlayer timeObserver and deallocate VideoPlayerSession")
}

@main
struct VideoDarwinRuntimeTests {
    static func main() {
        _ = NSApplication.shared
        testVideoPolicyParity()
        testDedupMidStreamErrorBufferingResetAndContainerLifecycle()
        if failureCount > 0 {
            fputs("VideoDarwinRuntimeTests: \(failureCount) failure(s)\n", stderr)
            exit(1)
        }
        print("VideoDarwinRuntimeTests: ALL PASSED")
    }
}
