package io.github.nativeview.video.example

import io.github.nativeview.hybrid.VideoPlayerConfig
import io.github.nativeview.video.AndroidVideoHost
import io.github.nativeview.video.UriPolicy

/**
 * Policy rejection probes exercised against [AndroidVideoHost] and [UriPolicy] for both active
 * sessions (`sessionId > 0`) and idle host creation paths (`sessionId == 0`).
 */
internal object ShowcaseProbes {

    fun executePolicyProbe(
        probe: PolicyProbe,
        host: AndroidVideoHost,
        surfaceToken: Long,
        sessionId: Int,
    ) {
        when (probe) {
            PolicyProbe.JavascriptScheme -> probeInvalidUri(host, surfaceToken, sessionId, "javascript:alert(1)")
            PolicyProbe.BareFileScheme -> probeInvalidUri(host, surfaceToken, sessionId, "file:")
            PolicyProbe.DataScheme -> probeInvalidUri(host, surfaceToken, sessionId, "data:video/mp4;base64,AAAA")
            PolicyProbe.BlobScheme -> probeInvalidUri(host, surfaceToken, sessionId, "blob:https://example.com/123")
            PolicyProbe.MissingAuthority -> probeInvalidUri(host, surfaceToken, sessionId, "https:///missing-host.mp4")
            PolicyProbe.EmbeddedNul -> probeInvalidUri(host, surfaceToken, sessionId, "https://example.com/a\u0000b.mp4")
            PolicyProbe.ControlChars -> probeInvalidUri(host, surfaceToken, sessionId, "https://example.com/v.mp4\r\n")
            PolicyProbe.OversizedUri -> probeInvalidUri(host, surfaceToken, sessionId, Presets.oversizedUri('u'))
            // createSession defaults playbackRate == 0.0f to 1.0f, so sessionId == 0 probes UriPolicy directly.
            PolicyProbe.ZeroRate -> probeInvalidRate(host, surfaceToken, sessionId, 0.0f, useDirectCreate = false)
            PolicyProbe.NegativeRate -> probeInvalidRate(host, surfaceToken, sessionId, -1.0f, useDirectCreate = true)
            PolicyProbe.NanRate -> probeInvalidRate(host, surfaceToken, sessionId, Float.NaN, useDirectCreate = true)
            PolicyProbe.InfiniteRate -> probeInvalidRate(
                host,
                surfaceToken,
                sessionId,
                Float.POSITIVE_INFINITY,
                useDirectCreate = true,
            )
            PolicyProbe.NanVolume -> probeInvalidVolume(host, surfaceToken, sessionId, Float.NaN)
            PolicyProbe.PositiveInfinityVolume -> probeInvalidVolume(host, surfaceToken, sessionId, Float.POSITIVE_INFINITY)
            PolicyProbe.NegativeInfinityVolume -> probeInvalidVolume(host, surfaceToken, sessionId, Float.NEGATIVE_INFINITY)
        }
    }

    private fun probeInvalidUri(
        host: AndroidVideoHost,
        surfaceToken: Long,
        sessionId: Int,
        uri: String,
    ) {
        if (sessionId > 0) {
            host.setSource(surfaceToken, sessionId, uri)
        } else if (uri.isEmpty()) {
            UriPolicy.validateMediaUri(uri)
        } else {
            val leaked = host.createSession(
                surfaceToken,
                VideoPlayerConfig(sourceUri = uri, volume = 1.0f, playbackRate = 1.0f),
            )
            host.closeSession(surfaceToken, leaked)
        }
    }

    private fun probeInvalidRate(
        host: AndroidVideoHost,
        surfaceToken: Long,
        sessionId: Int,
        rate: Float,
        useDirectCreate: Boolean,
    ) {
        if (sessionId > 0) {
            host.setPlaybackRate(surfaceToken, sessionId, rate)
        } else if (useDirectCreate) {
            val leaked = host.createSession(
                surfaceToken,
                VideoPlayerConfig(sourceUri = "", volume = 1.0f, playbackRate = rate),
            )
            host.closeSession(surfaceToken, leaked)
        } else {
            UriPolicy.validatePlaybackRate(rate)
        }
    }

    private fun probeInvalidVolume(
        host: AndroidVideoHost,
        surfaceToken: Long,
        sessionId: Int,
        vol: Float,
    ) {
        if (sessionId > 0) {
            host.setVolume(surfaceToken, sessionId, vol)
        } else {
            val leaked = host.createSession(
                surfaceToken,
                VideoPlayerConfig(sourceUri = "", volume = vol, playbackRate = 1.0f),
            )
            host.closeSession(surfaceToken, leaked)
        }
    }
}
