package io.github.nativeview.video

import android.content.Context
import androidx.startup.Initializer
import io.github.nativeview.host.NvLocalEventHub
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.VideoDirectConstants
import io.github.nativeview.hybrid.VideoPlaybackState

/**
 * Registers lazy default [AndroidVideoHost] + [NvLocalEventHub] factories on [NvServiceRegistry]
 * via `androidx.startup` so `VideoClient()` and its event flows work with zero setup.
 */
class VideoInitializer : Initializer<Unit> {
    override fun create(context: Context) {
        val appCtx = context.applicationContext ?: context
        val hub = NvLocalEventHub()
        val sink = object : VideoEventSink {
            override fun emitReady(surfaceToken: Long, sessionId: Int, durationMs: Long, width: Int, height: Int) {
                val w = WireCodec.Writer()
                w.putU32(sessionId); w.putU64(durationMs); w.putU32(width); w.putU32(height)
                hub.emit(VideoDirectConstants.SERVICE_ID, VideoDirectConstants.EVENT_READY, 0, w.toByteArray())
            }

            override fun emitStateChanged(surfaceToken: Long, sessionId: Int, state: VideoPlaybackState) {
                val w = WireCodec.Writer()
                w.putU32(sessionId); w.putU8(state.rawValue)
                hub.emit(VideoDirectConstants.SERVICE_ID, VideoDirectConstants.EVENT_STATE_CHANGED, 0, w.toByteArray())
            }

            override fun emitProgress(
                surfaceToken: Long,
                sessionId: Int,
                positionMs: Long,
                durationMs: Long,
                bufferedMs: Long,
            ) {
                val w = WireCodec.Writer()
                w.putU32(sessionId); w.putU64(positionMs); w.putU64(durationMs); w.putU64(bufferedMs)
                hub.emit(VideoDirectConstants.SERVICE_ID, VideoDirectConstants.EVENT_PROGRESS, 0, w.toByteArray())
            }

            override fun emitEnded(surfaceToken: Long, sessionId: Int) {
                val w = WireCodec.Writer()
                w.putU32(sessionId)
                hub.emit(VideoDirectConstants.SERVICE_ID, VideoDirectConstants.EVENT_ENDED, 0, w.toByteArray())
            }

            override fun emitError(surfaceToken: Long, sessionId: Int, code: Int, message: String) {
                val w = WireCodec.Writer()
                w.putU32(sessionId); w.putI32(code); w.putStr(message)
                hub.emit(VideoDirectConstants.SERVICE_ID, VideoDirectConstants.EVENT_ERROR, 0, w.toByteArray())
            }

            override fun emitPipChanged(
                surfaceToken: Long,
                sessionId: Int,
                active: Boolean,
                rejected: Boolean,
                requestGen: Int,
            ) {
                val w = WireCodec.Writer()
                w.putU32(sessionId); w.putBool(active); w.putBool(rejected); w.putU32(requestGen)
                hub.emit(VideoDirectConstants.SERVICE_ID, VideoDirectConstants.EVENT_PIP_CHANGED, 0, w.toByteArray())
            }
        }
        NvServiceRegistry.registerDefaultProviderFactory(VideoDirectConstants.SERVICE_ID) {
            AndroidVideoHost(context = appCtx, eventSink = sink)
        }
        NvServiceRegistry.registerDefaultEventTransportFactory(VideoDirectConstants.SERVICE_ID) {
            hub
        }
    }

    override fun dependencies(): List<Class<out Initializer<*>>> = emptyList()
}
