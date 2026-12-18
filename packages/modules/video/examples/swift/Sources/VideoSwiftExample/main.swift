import Foundation
import NativeViewHost
import NativeViewVideoApple

@main
struct VideoSwiftExample {
    static func main() throws {
        NvServiceRegistry.shared.registerProvider(
            AppleVideoHost(isolated: true),
            for: VideoDirectConstants.serviceId
        )

        // #region quickstart
        let video = VideoClient()
        let caps = try video.capabilities()

        var finalVolume: Float = 0
        if caps.supported {
            let sid = try video.createSession(
                VideoPlayerConfig(sourceUri: "", volume: 0.75, playbackRate: 1.0, progressIntervalMs: 250)
            )
            try video.setMuted(sessionId: sid, muted: true)
            let snap = try video.playbackState(sid)
            finalVolume = snap.volume
            try video.closeSession(sid)
        }
        // #endregion quickstart

        precondition(caps.supported && abs(finalVolume - 0.75) < 0.01)
        print("Swift VideoClient example passed: volume=\(finalVolume)")
    }
}
