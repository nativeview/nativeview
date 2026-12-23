package io.github.nativeview.video.compose

import android.net.Uri
import android.view.View
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.dp
import androidx.core.view.allViews
import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvSceneCapture
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.hybrid.VideoPlaybackState
import io.github.nativeview.hybrid.VideoPlayerConfig
import io.github.nativeview.video.AndroidVideoHost
import io.github.nativeview.video.VideoPlayerContainerView
import io.github.nativeview.video.generated.NvVideoTables.Values.VideoResizeMode
import io.github.nativeview.video.generated.NvVideoTables.VideoPlayer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowMediaPlayer
import org.robolectric.shadows.util.DataSource

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvVideoComposeComponentTest {
    @get:Rule val compose = createComposeRule()
    private val context = RuntimeEnvironment.getApplication()
    private val host = AndroidVideoHost(context)
    private val registry = NvComposeComponentRegistry().register(NvVideoComposeComponent(host))
    private val node = mutableStateOf<NvNode?>(null)
    private lateinit var root: View

    @After fun close() = host.close()

    private fun capture(session: Int, src: String, fit: Int = VideoResizeMode.CONTAIN): NvNode {
        val scene = TestScene().node(2, 1, 0f, 0f, 240f, 120f)
        val table = scene.table(VideoPlayer.KEY, VideoPlayer.WORDS)
        scene.primary(2, 0)
            .set(table, 2, VideoPlayer.SESSION_ID, session)
            .set(table, 2, VideoPlayer.FIT, fit)
            .set(table, 2, VideoPlayer.CONTROLS, 0)
            .set(table, 2, VideoPlayer.POSTER_URI, "file:///poster.png")
            .set(table, 2, VideoPlayer.INITIAL_SRC, src)
        val state = NvSceneState()
        NvSceneCapture.capture(scene.reader(), { null }, state, registry)
        return state[scene.id(2)]!!
    }

    private fun mount(initial: NvNode) {
        node.value = initial
        compose.setContent {
            root = LocalView.current.rootView
            node.value?.let {
                val component = registry.componentAtSlot(it.componentSlot) as NvVideoComposeComponent
                component.Content(it, it.component!!, Modifier.size(240.dp, 120.dp)) {
                    BasicText("Playback controls")
                }
            }
        }
        compose.onNodeWithText("Playback controls").assertIsDisplayed()
    }

    private fun player() = compose.runOnIdle {
        root.allViews.filterIsInstance<VideoPlayerContainerView>().single()
    }

    private fun media(uri: String) {
        ShadowMediaPlayer.addMediaInfo(
            DataSource.toDataSource(context, Uri.parse(uri)),
            ShadowMediaPlayer.MediaInfo(12_000, 0),
        )
    }

    @Test
    fun directSessionWinsOverInitialSourceAndSurvivesPresentationTeardown() {
        val uri = "file:///data/local/Clip%20one.mp4"
        media(uri)
        val session = host.createSession(7, VideoPlayerConfig(sourceUri = uri, volume = 1f))
        mount(capture(session, "https://example.org/ignored.mp4"))
        val view = player()
        assertEquals(session, view.boundSessionId)
        assertFalse(view.controlsEnabled)
        assertEquals("file:///poster.png", view.posterUri)
        assertEquals(1, host.sessionCount())
        assertEquals(VideoPlaybackState.Ready, host.playbackState(7, session).state)

        compose.runOnIdle {
            host.play(7, session)
            node.value = capture(session, "", VideoResizeMode.COVER)
        }
        assertSame(view, player())
        assertEquals(VideoResizeMode.COVER, view.fitMode)
        assertEquals(VideoPlaybackState.Playing, host.playbackState(7, session).state)
        compose.runOnIdle { node.value = null }
        compose.waitForIdle()
        assertEquals(0, view.boundSessionId)
        assertTrue(shadowOf(view.surfaceView).fakeSurfaceHolder.callbacks.isEmpty())
        assertEquals(VideoPlaybackState.Paused, host.playbackState(7, session).state)
        host.onSurfaceTeardown(7)
        assertEquals(0, host.sessionCount())
    }

    @Test
    fun bootstrapIsOwnedByTheViewAndReleasedOnInvalidSourceHydrationAndUnmount() {
        val first = "https://example.org/one.mp4"
        val second = "file:///data/local/two.mp4"
        media(first)
        media(second)
        mount(capture(0, first))
        val view = player()
        val bootstrap = view.boundSessionId
        assertNotEquals(0, bootstrap)
        assertEquals(1, host.sessionCount())
        compose.runOnIdle { node.value = capture(0, second) }
        assertEquals(bootstrap, player().boundSessionId)
        assertEquals(1, host.sessionCount())
        compose.runOnIdle { node.value = capture(0, "/unsafe/path") }
        assertEquals(0, player().boundSessionId)
        assertEquals(0, host.sessionCount())

        compose.runOnIdle { node.value = capture(0, first) }
        assertNotEquals(0, player().boundSessionId)
        val direct = host.createSession(8, VideoPlayerConfig())
        compose.runOnIdle { node.value = capture(direct, first) }
        assertEquals(direct, player().boundSessionId)
        assertEquals(1, host.sessionCount())
        compose.runOnIdle { node.value = capture(0, second) }
        assertNotEquals(0, player().boundSessionId)
        assertEquals(2, host.sessionCount())
        compose.runOnIdle { node.value = null }
        compose.waitForIdle()
        assertEquals(1, host.sessionCount())
        assertEquals(VideoPlaybackState.Idle, host.playbackState(8, direct).state)
    }

    @Test
    fun standaloneNvVideoMountsAndDetachesWithoutScene() {
        val uri = "https://example.org/standalone.mp4"
        media(uri)
        val session = host.createSession(9, VideoPlayerConfig(sourceUri = uri, volume = 1f))
        val mounted = mutableStateOf(true)
        val fitState = mutableStateOf(VideoResizeMode.CONTAIN)
        compose.setContent {
            root = LocalView.current.rootView
            if (mounted.value) {
                NvVideo(
                    host = host,
                    sessionId = session,
                    fit = fitState.value,
                    controls = true,
                    posterUri = "file:///poster.png",
                    modifier = Modifier.size(200.dp, 112.dp),
                ) {
                    BasicText("Standalone overlay")
                }
            }
        }
        compose.onNodeWithText("Standalone overlay").assertIsDisplayed()
        val view = player()
        assertEquals(session, view.boundSessionId)
        assertTrue(view.controlsEnabled)
        assertEquals(VideoResizeMode.CONTAIN, view.fitMode)

        compose.runOnIdle { fitState.value = VideoResizeMode.COVER }
        assertSame(view, player())
        assertEquals(VideoResizeMode.COVER, view.fitMode)

        compose.runOnIdle { mounted.value = false }
        compose.waitForIdle()
        assertEquals(0, view.boundSessionId)
        host.onSurfaceTeardown(9)
        assertEquals(0, host.sessionCount())
    }
}
