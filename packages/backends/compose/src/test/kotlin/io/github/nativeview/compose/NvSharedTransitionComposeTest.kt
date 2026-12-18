package io.github.nativeview.compose

import io.github.nativeview.android.TestScene
import io.github.nativeview.host.SharedTransitions
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class NvSharedTransitionComposeTest {
    @Test
    fun capturesNativeSharedTransitionNodesAndMatchesZoomDestination() {
        val scene = TestScene(capacity = 10, frameId = 1L).apply {
            node(1, 0, 0f, 0f, 390f, 844f)
            node(2, 1, 20f, 100f, 140f, 140f)
            node(3, 1, 20f, 260f, 140f, 140f) // display:none
            node(4, 1, 180f, 100f, 140f, 140f) // cross-platform opt-out
            node(5, 1, 0f, 0f, 390f, 844f) // zoom destination
            node(6, 5, 0f, 0f, 390f, 280f) // hero inside destination
            boxKind(3, NvRuntimeAbi.BOX_KIND_NONE)

            val st = table(NvTables.SharedTransition.KEY, NvTables.SharedTransition.WORDS)
            set(st, 2, NvTables.SharedTransition.TAG, "card-7")
            set(st, 2, NvTables.SharedTransition.MODE, NvTables.Values.HeroTransitionMode.NATIVE)
            set(st, 2, NvTables.SharedTransition.ROLE, NvTables.Values.SharedTransitionRole.ELEMENT)

            set(st, 3, NvTables.SharedTransition.TAG, "hidden-card")
            set(st, 3, NvTables.SharedTransition.MODE, NvTables.Values.HeroTransitionMode.NATIVE)
            set(st, 3, NvTables.SharedTransition.ROLE, NvTables.Values.SharedTransitionRole.ELEMENT)

            set(st, 4, NvTables.SharedTransition.TAG, "cross-platform-card")
            set(st, 4, NvTables.SharedTransition.MODE, NvTables.Values.HeroTransitionMode.CROSS_PLATFORM)
            set(st, 4, NvTables.SharedTransition.ROLE, NvTables.Values.SharedTransitionRole.ELEMENT)

            set(st, 5, NvTables.SharedTransition.TAG, "card-7")
            set(st, 5, NvTables.SharedTransition.MODE, NvTables.Values.HeroTransitionMode.NATIVE)
            set(st, 5, NvTables.SharedTransition.ROLE, NvTables.Values.SharedTransitionRole.ZOOM_DESTINATION)

            set(st, 6, NvTables.SharedTransition.TAG, "card-7")
            set(st, 6, NvTables.SharedTransition.MODE, NvTables.Values.HeroTransitionMode.NATIVE)
            set(st, 6, NvTables.SharedTransition.ROLE, NvTables.Values.SharedTransitionRole.ELEMENT)
        }

        val state = NvSceneState()
        assertTrue(NvSceneCapture.capture(scene.reader(), NvResourceLookup { null }, state))

        assertEquals("card-7", state[scene.id(2)]?.sharedTransitionTag)
        assertEquals(NvTables.Values.SharedTransitionRole.ELEMENT, state[scene.id(2)]?.sharedTransitionRole)
        assertNull(state[scene.id(4)]?.sharedTransitionTag, "CrossPlatform opt-out drops native tag")
        assertEquals("card-7", state[scene.id(5)]?.sharedTransitionTag)
        assertEquals(NvTables.Values.SharedTransitionRole.ZOOM_DESTINATION, state[scene.id(5)]?.sharedTransitionRole)

        val snap = state.sharedTransitions
        assertEquals(1, snap.sources.size)
        assertEquals(scene.id(2), snap.sources[0].id)
        val dest = snap.destination
        assertNotNull(dest)
        assertEquals(scene.id(5), dest!!.id)
        assertEquals("card-7", dest.tag)
        assertEquals(scene.id(2), dest.source?.id)

        // Verify shared predictive-back scrub math scales and pulls toward source thumbnail.
        val tf = SharedTransitions.ScrubTransform()
        SharedTransitions.computePredictiveBackScrub(dest, 0.5f, SharedTransitions.EDGE_LEFT, tf)
        assertTrue(tf.scale in 0.7f..0.99f)
        assertTrue(tf.cornerRadiusDp > 0f)
        assertTrue(tf.translationYDp < 0f, "pulls upward toward source thumbnail y=100..240 from center y=422")
    }
}
