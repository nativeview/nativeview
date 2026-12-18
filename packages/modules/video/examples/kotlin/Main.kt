package io.github.nativeview.video.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.VideoCapabilities
import io.github.nativeview.hybrid.VideoClient
import io.github.nativeview.hybrid.VideoDirectConstants
import io.github.nativeview.hybrid.VideoPlaybackSnapshot
import io.github.nativeview.hybrid.VideoPlaybackState
import io.github.nativeview.hybrid.VideoPlayerConfig
import io.github.nativeview.hybrid.VideoProvider

private class ExampleVideoProvider : VideoProvider {
    var snap = VideoPlaybackSnapshot(volume = 0.8f, playbackRate = 1.0f, state = VideoPlaybackState.Ready)

    override fun capabilities(surfaceToken: Long) = VideoCapabilities(supported = true, supportsRateControl = true)
    override fun createSession(surfaceToken: Long, config: VideoPlayerConfig): Int {
        snap = snap.copy(volume = config.volume, muted = config.muted, state = VideoPlaybackState.Ready)
        return 1
    }
    override fun closeSession(surfaceToken: Long, sessionId: Int) {}
    override fun setSource(surfaceToken: Long, sessionId: Int, uri: String) {}
    override fun play(surfaceToken: Long, sessionId: Int) { snap = snap.copy(state = VideoPlaybackState.Playing) }
    override fun pause(surfaceToken: Long, sessionId: Int) { snap = snap.copy(state = VideoPlaybackState.Paused) }
    override fun seekMs(surfaceToken: Long, sessionId: Int, positionMs: Long) { snap = snap.copy(positionMs = positionMs) }
    override fun setVolume(surfaceToken: Long, sessionId: Int, volume: Float) { snap = snap.copy(volume = volume) }
    override fun setMuted(surfaceToken: Long, sessionId: Int, muted: Boolean) { snap = snap.copy(muted = muted) }
    override fun setLooping(surfaceToken: Long, sessionId: Int, looping: Boolean) { snap = snap.copy(looping = looping) }
    override fun setPlaybackRate(surfaceToken: Long, sessionId: Int, rate: Float) { snap = snap.copy(playbackRate = rate) }
    override fun setAllowBackgroundAudio(surfaceToken: Long, sessionId: Int, allow: Boolean) {
        snap = snap.copy(allowBackgroundAudio = allow)
    }
    override fun setProgressIntervalMs(surfaceToken: Long, sessionId: Int, intervalMs: Int) {}
    override fun playbackState(surfaceToken: Long, sessionId: Int) = snap
}

fun main() {
    NvServiceRegistry.registerProvider(VideoDirectConstants.SERVICE_ID, ExampleVideoProvider())

    // #region quickstart
    val video = VideoClient()
    val sid = video.createSession(
        VideoPlayerConfig(
            sourceUri = "https://example.com/clip.mp4",
            volume = 0.8f,
            playbackRate = 1.0f,
            progressIntervalMs = 250,
        ),
    )
    video.play(sid)
    video.seekMs(sid, 15_000L)
    val snap = video.playbackState(sid)
    video.closeSession(sid)
    // #endregion quickstart

    check(snap.state == VideoPlaybackState.Playing && snap.positionMs == 15_000L)
    println("Kotlin VideoClient example passed: pos=${snap.positionMs}")
}
