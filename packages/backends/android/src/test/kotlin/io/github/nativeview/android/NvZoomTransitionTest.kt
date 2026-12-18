package io.github.nativeview.android

import android.widget.FrameLayout
import io.github.nativeview.host.SharedTransitions
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvZoomTransitionTest {
    @Test
    fun syncsTransitionNamesMatchesZoomDestinationAndScrubsPredictiveBack() {
        val ctx = RuntimeEnvironment.getApplication()
        val root = FrameLayout(ctx)
        val renderer = NvSceneRenderer(ctx, root, 2f)
        renderer.setReducedMotion(false)

        val scene = TestScene(capacity = 10, frameId = 1L).apply {
            node(1, 0, 0f, 0f, 390f, 844f)
            node(2, 1, 16f, 80f, 120f, 120f) // visible native source
            node(3, 1, 16f, 220f, 120f, 120f) // display:none source (ignored)
            node(4, 1, 160f, 80f, 120f, 120f) // cross-platform opt-out (ignored)
            node(5, 1, 0f, 0f, 390f, 844f) // zoom destination
            node(6, 5, 0f, 0f, 390f, 300f) // descendant hero inside destination (must not shadow source)
            boxKind(3, NvRuntimeAbi.BOX_KIND_NONE)

            val st = table(NvTables.SharedTransition.KEY, NvTables.SharedTransition.WORDS)
            set(st, 2, NvTables.SharedTransition.TAG, "photo-1")
            set(st, 2, NvTables.SharedTransition.MODE, NvTables.Values.HeroTransitionMode.NATIVE)
            set(st, 2, NvTables.SharedTransition.ROLE, NvTables.Values.SharedTransitionRole.ELEMENT)

            set(st, 3, NvTables.SharedTransition.TAG, "hidden-photo")
            set(st, 3, NvTables.SharedTransition.MODE, NvTables.Values.HeroTransitionMode.NATIVE)
            set(st, 3, NvTables.SharedTransition.ROLE, NvTables.Values.SharedTransitionRole.ELEMENT)

            set(st, 4, NvTables.SharedTransition.TAG, "opt-out")
            set(st, 4, NvTables.SharedTransition.MODE, NvTables.Values.HeroTransitionMode.CROSS_PLATFORM)
            set(st, 4, NvTables.SharedTransition.ROLE, NvTables.Values.SharedTransitionRole.ELEMENT)

            set(st, 5, NvTables.SharedTransition.TAG, "photo-1")
            set(st, 5, NvTables.SharedTransition.MODE, NvTables.Values.HeroTransitionMode.NATIVE)
            set(st, 5, NvTables.SharedTransition.ROLE, NvTables.Values.SharedTransitionRole.ZOOM_DESTINATION)

            set(st, 6, NvTables.SharedTransition.TAG, "photo-1")
            set(st, 6, NvTables.SharedTransition.MODE, NvTables.Values.HeroTransitionMode.NATIVE)
            set(st, 6, NvTables.SharedTransition.ROLE, NvTables.Values.SharedTransitionRole.ELEMENT)
        }

        renderer.apply(scene.reader(), FakeFrameHost())

        val sourceView = renderer.viewOf(scene.id(2))
        val hiddenView = renderer.viewOf(scene.id(3))
        val optOutView = renderer.viewOf(scene.id(4))
        val destView = renderer.viewOf(scene.id(5))

        assertNotNull(sourceView)
        assertNotNull(destView)
        assertEquals("photo-1", sourceView!!.transitionName)
        assertNull("hidden node must not receive transitionName", hiddenView?.transitionName)
        assertNull("CrossPlatform opt-out must not receive transitionName", optOutView?.transitionName)
        assertEquals("photo-1", destView!!.transitionName)

        // Drive live predictive-back scrubbing through PredictiveBackListener.
        val listener = renderer.predictiveBackListener()
        listener.onBackStarted(SharedTransitions.EDGE_LEFT)
        listener.onBackProgressed(0.5f, SharedTransitions.EDGE_LEFT, 120f, 300f)

        assertTrue("destination view scales down during predictive back", destView.scaleX < 1f)
        assertTrue("destination view scales Y uniformly", destView.scaleY == destView.scaleX)
        assertTrue("destination clips rounded corners during scrub", destView.clipToOutline)

        // Cancel restores identity cleanly under reduced motion (immediate snap).
        renderer.setReducedMotion(true)
        listener.onBackCancelled()
        assertEquals(1f, destView.scaleX, 0.001f)
        assertEquals(0f, destView.translationX, 0.001f)
        assertFalse(destView.clipToOutline)
    }
}
