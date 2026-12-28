package io.github.nativeview.video

import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.TableReader
import io.github.nativeview.host.WireCodec
import io.github.nativeview.host.DirectException
import io.github.nativeview.hybrid.VideoPlayerConfig
import io.github.nativeview.mediafit.MediaFitPlacement
import io.github.nativeview.video.generated.NvVideoTables.VideoPlayer

/** A video presentation captured while the scene is acquired. No borrowed buffers escape. */
data class VideoPlayerSpec(
    val sessionId: Int,
    val fit: Int,
    val controls: Boolean,
    val posterUri: String,
    val initialSrc: String,
    val positionX: Float = 0.5f,
    val positionY: Float = 0.5f,
    val viewX: Float = 0f,
    val viewY: Float = 0f,
    val viewW: Float = 1f,
    val viewH: Float = 1f,
    val pip: Boolean = false,
    val pipRequestGen: Int = 0,
) {
    fun toMediaFitFraming(): MediaFitPlacement.Framing = MediaFitPlacement.Framing(
        SurfaceSizing.videoFitToImageFit(fit),
        positionX,
        positionY,
        viewX,
        viewY,
        viewW,
        viewH,
    )

    companion object {
        fun capture(scene: SceneReader, table: TableReader, nodeIndex: Int): VideoPlayerSpec? {
            if (nodeIndex <= 0) return null
            val row = scene.rowOf(table, nodeIndex)
            if (row < 0) return null
            return VideoPlayerSpec(
                sessionId = table.u32(row, VideoPlayer.SESSION_ID),
                fit = table.u32(row, VideoPlayer.FIT),
                controls = table.bool(row, VideoPlayer.CONTROLS),
                posterUri = scene.text(table, row, VideoPlayer.POSTER_URI).orEmpty(),
                initialSrc = scene.text(table, row, VideoPlayer.INITIAL_SRC).orEmpty(),
                positionX = table.f32(row, VideoPlayer.POSITION_X),
                positionY = table.f32(row, VideoPlayer.POSITION_Y),
                viewX = table.f32(row, VideoPlayer.VIEW_X),
                viewY = table.f32(row, VideoPlayer.VIEW_Y),
                viewW = table.f32(row, VideoPlayer.VIEW_W),
                viewH = table.f32(row, VideoPlayer.VIEW_H),
                pip = table.bool(row, VideoPlayer.PIP),
                pipRequestGen = table.u32(row, VideoPlayer.PIP_REQUEST_GEN),
            )
        }
    }
}

/**
 * A view can own one player for an initial source until the app supplies a session. The host
 * validates every source. Explicit Direct sessions remain owned by their runtime surface.
 */
internal class BootstrapSession(private val host: AndroidVideoHost) : AutoCloseable {
    var id = 0
        private set
    private var source = ""

    fun resolve(uri: String): Int {
        if (uri.isEmpty()) return 0
        if (id != 0) {
            if (uri == source) return id
            try {
                host.setSource(0, id, uri)
                source = uri
                return id
            } catch (e: DirectException) {
                if (e.statusCode() != WireCodec.ModStatus.NOT_FOUND.code) return 0
                id = 0
            }
        }
        id = runCatching {
            host.createSession(0, VideoPlayerConfig(sourceUri = uri, volume = 1f, playbackRate = 1f))
        }.getOrDefault(0)
        source = uri
        return id
    }

    override fun close() {
        val previous = id
        if (previous == 0) return
        id = 0
        source = ""
        runCatching { host.closeSession(0, previous) }
    }
}
