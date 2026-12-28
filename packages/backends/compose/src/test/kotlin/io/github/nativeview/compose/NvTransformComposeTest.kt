package io.github.nativeview.compose

import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.internal.NvBoxContour
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * `nv.transform` in the Compose renderer: the host-conformance `paint/transform` scene (rotation,
 * a scaled parent carrying its child, translate + bottom-anchored `scaleY`) plus a sheared box
 * (`scale(2, 1) rotate(90deg)`, drawn through the exact matrix), checked pixel by pixel.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvTransformComposeTest {
    @get:Rule
    val compose = createComposeRule()

    private fun abgr(r: Int, g: Int, b: Int): Int = (0xFF shl 24) or (b shl 16) or (g shl 8) or r

    private fun TestScene.transform(
        index: Int, tx: Float = 0f, ty: Float = 0f, sx: Float = 1f, sy: Float = 1f, deg: Float = 0f, ox: Float = 0.5f, oy: Float = 0.5f,
    ) {
        val t = table(NvTables.Transform.KEY, NvTables.Transform.WORDS)
        set(t, index, NvTables.Transform.TRANSLATE_X, tx).set(t, index, NvTables.Transform.TRANSLATE_Y, ty)
        set(t, index, NvTables.Transform.SCALE_X, sx).set(t, index, NvTables.Transform.SCALE_Y, sy)
        set(t, index, NvTables.Transform.ROTATE_DEG, deg)
        set(t, index, NvTables.Transform.ORIGIN_X, ox).set(t, index, NvTables.Transform.ORIGIN_Y, oy)
        set(t, index, NvTables.Transform.PERSPECTIVE_ORIGIN_X, 0.5f)
        set(t, index, NvTables.Transform.PERSPECTIVE_ORIGIN_Y, 0.5f)
    }

    @Test
    fun paintsTheReferenceMatrix() {
        val s = TestScene()
            .node(2, 1, 0f, 0f, 320f, 240f)
            .node(3, 2, 40f, 40f, 80f, 40f)
            .node(4, 2, 200f, 40f, 40f, 40f)
            .node(5, 4, 220f, 60f, 10f, 10f)
            .node(6, 2, 40f, 150f, 40f, 40f)
            .node(7, 2, 260f, 150f, 40f, 20f)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        s.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(240, 240, 240))
            .set(vis, 3, NvTables.Visual.BACKGROUND, abgr(220, 38, 38))
            .set(vis, 4, NvTables.Visual.BACKGROUND, abgr(22, 163, 74))
            .set(vis, 5, NvTables.Visual.BACKGROUND, abgr(255, 255, 255))
            .set(vis, 6, NvTables.Visual.BACKGROUND, abgr(37, 99, 235))
            .set(vis, 7, NvTables.Visual.BACKGROUND, abgr(0, 0, 0))
        for (i in 2..7) s.set(vis, i, NvTables.Visual.OPACITY, 1f)
        s.transform(3, deg = 90f)
        s.transform(4, sx = 2f, sy = 2f, ox = 0f, oy = 0f)
        s.transform(6, tx = 100f, ty = 10f, sy = 0.5f, oy = 1f)
        s.transform(7, sx = 2f, sy = 1f, deg = 90f, ox = 0f, oy = 0f)
        val controller = NvSurfaceController(FakeRuntimeHost(s))
        controller.start(NvSource.App("/libnv_app.so"))
        var hostView: android.view.View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(320.dp, 240.dp))
        }
        compose.waitForIdle()
        assertNull("identity nodes carry no transform", controller.scene[s.id(2)]!!.transform)
        assertEquals(NvTransform(0f, 0f, 1f, 1f, 90f, 0.5f, 0.5f), controller.scene[s.id(3)]!!.transform)

        // `captureToImage` times out under Robolectric (robolectric#8071); draw the view instead.
        val density = hostView!!.resources.displayMetrics.density
        val bmp = android.graphics.Bitmap.createBitmap((320 * density).toInt(), (240 * density).toInt(), android.graphics.Bitmap.Config.ARGB_8888)
        compose.runOnIdle { hostView!!.draw(android.graphics.Canvas(bmp)) }
        fun px(x: Int, y: Int): Triple<Int, Int, Int> {
            val c = bmp.getPixel((x * density).toInt(), (y * density).toInt())
            return Triple(android.graphics.Color.red(c), android.graphics.Color.green(c), android.graphics.Color.blue(c))
        }
        val red = Triple(220, 38, 38); val green = Triple(22, 163, 74); val white = Triple(255, 255, 255)
        val blue = Triple(37, 99, 235); val bg = Triple(240, 240, 240); val black = Triple(0, 0, 0)
        val checks = listOf(
            Triple(80, 30, red), Triple(80, 90, red), Triple(50, 60, bg), Triple(110, 60, bg),
            Triple(270, 110, green), Triple(225, 65, green), Triple(250, 90, white),
            Triple(160, 190, blue), Triple(160, 175, bg), Triple(60, 170, bg),
            // scale(2, 1) rotate(90deg) about (260, 150): local (x, y) -> (-2y, x), so the 40 x 20
            // box paints 220..260 x 150..190 (its unsheared box, 260..300 x 150..170, stays clear).
            Triple(240, 170, black), Triple(225, 185, black), Triple(280, 160, bg),
        )
        val wrong = checks.filter { (x, y, want) -> px(x, y) != want }.map { (x, y, want) -> "($x, $y) = ${px(x, y)}, want $want" }
        assertTrue(wrong.joinToString("\n"), wrong.isEmpty())
    }

    @Test
    fun translateZUnderStagePerspectiveOriginScalesPixelsMatchesHitTestingAndClearsOnRemoval() {
        // Stage 3 (0,0,360,200) has perspective 800 centered at (180, 100).
        // Node 4 (60,60,80,80) translateZ=+200 (s=4/3) projects around (180,100) => x in [20, 126.7], y in [46.7, 153.3].
        // Node 5 (220,60,80,80) inside nested preserve-3d wrapper 6, translateZ=-800 (s=0.5) => x in [200, 240], y in [80, 120].
        // Node 7 (260,150,40,20) sheared scale(2,1) rotate(90deg) about (0,0) => painted at 220..260 x 150..190 (outside 260..300 x 150..170).
        // Node 8 (child of 7 at local 10,0,20,20 => scene 270,150) => painted at 220..260 x 160..180!
        fun makeScene(frameId: Long, stagePersp: Float, stageOx: Float = 0.5f): TestScene {
            val s = TestScene(frameId = frameId)
                .node(2, 1, 0f, 0f, 360f, 200f)
                .node(3, 2, 0f, 0f, 360f, 200f)
                .node(4, 3, 60f, 60f, 80f, 80f)
                .node(6, 3, 0f, 0f, 360f, 200f) // nested preserve-3d wrapper
                .node(5, 6, 220f, 60f, 80f, 80f)
                .node(7, 2, 260f, 150f, 40f, 20f) // sheared pressable (paints 220..260 x 150..190)
                .node(8, 7, 270f, 150f, 20f, 20f) // child pressable inside sheared parent (paints 220..260 x 160..180)
            val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            val dbg = s.table(NvTables.DebugId.KEY, NvTables.DebugId.WORDS)
            val tf = s.table(NvTables.Transform.KEY, NvTables.Transform.WORDS)
            s.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(240, 240, 240))
                .set(vis, 4, NvTables.Visual.BACKGROUND, abgr(220, 38, 38))
                .set(vis, 5, NvTables.Visual.BACKGROUND, abgr(37, 99, 235))
                .set(vis, 7, NvTables.Visual.BACKGROUND, abgr(22, 163, 74))
                .set(vis, 8, NvTables.Visual.BACKGROUND, abgr(234, 179, 8))
            for (i in 2..8) s.set(vis, i, NvTables.Visual.OPACITY, 1f)
            s.setEvents(inter, 4, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            s.setEvents(inter, 5, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            s.setEvents(inter, 7, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            s.setEvents(inter, 8, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            s.set(dbg, 7, NvTables.DebugId.TEST_ID, "sheared-btn")
            s.transform(3); s.transform(4); s.transform(5); s.transform(6)
            s.transform(7, sx = 2f, sy = 1f, deg = 90f, ox = 0f, oy = 0f)
            s.set(tf, 3, NvTables.Transform.PERSPECTIVE, stagePersp)
                .set(tf, 3, NvTables.Transform.PERSPECTIVE_ORIGIN_X, stageOx)
                .set(tf, 3, NvTables.Transform.PERSPECTIVE_ORIGIN_Y, 0.5f)
            s.set(tf, 6, NvTables.Transform.TRANSFORM_STYLE, NvTables.Values.TransformStyle.PRESERVE3D)
            s.set(tf, 4, NvTables.Transform.TRANSLATE_Z, 200f)
            s.set(tf, 5, NvTables.Transform.TRANSLATE_Z, -800f)
            return s
        }

        val s1 = makeScene(1L, 800f)
        val host = FakeRuntimeHost(s1)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        var hostView: android.view.View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(360.dp, 200.dp).testTag("surface"))
        }
        compose.waitForIdle()

        val density = hostView!!.resources.displayMetrics.density
        fun px(x: Int, y: Int): Triple<Int, Int, Int> {
            val bmp = android.graphics.Bitmap.createBitmap((360 * density).toInt(), (200 * density).toInt(), android.graphics.Bitmap.Config.ARGB_8888)
            compose.runOnIdle { hostView!!.draw(android.graphics.Canvas(bmp)) }
            val c = bmp.getPixel((x * density).toInt(), (y * density).toInt())
            return Triple(android.graphics.Color.red(c), android.graphics.Color.green(c), android.graphics.Color.blue(c))
        }
        fun pressedAt(x: Float, y: Float): Int? {
            host.rings.clear()
            compose.onNodeWithTag("surface").performTouchInput { click(Offset(x * density, y * density)) }
            compose.waitForIdle()
            return host.rings.firstOrNull { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS) }?.node(0)
        }

        val red = Triple(220, 38, 38); val blue = Triple(37, 99, 235); val bg = Triple(240, 240, 240)
        // Near box projects around stage origin (180,100) to x=20..126.7:
        assertEquals(red, px(30, 100))
        assertEquals(bg, px(134, 100))
        // Far box through preserve-3d projects around (180,100) to x=200..240:
        assertEquals(blue, px(210, 100))
        assertEquals(bg, px(260, 100))
        // Hit-testing matches painted stage-origin geometry on both boxes:
        assertEquals("near painted band 20..126.7 hits node 4", s1.id(4), pressedAt(30f, 100f))
        assertNull("right of near painted box misses", pressedAt(134f, 100f))
        assertEquals("far painted band 200..240 hits node 5", s1.id(5), pressedAt(210f, 100f))
        assertNull("right of far painted box (inside original 220..300) misses", pressedAt(260f, 100f))

        // Matrix-transformed (sheared) pressable preserves a11y SemanticsActions.OnClick AND pointer hit-testing:
        // - Semantic click fires node 7 directly via SemanticsActions.OnClick.
        // - Tap on painted sheared parent band (240, 155 -> local x=5, y=10) hits node 7 outside its layout rect!
        // - Tap on painted sheared child band (240, 170 -> local x=20, y=10 inside child 8) hits child node 8!
        // - Tap on untransformed layout ghost (280, 160) MUST NOT hit either node 7 or node 8!
        host.rings.clear()
        compose.onNodeWithTag("sheared-btn").performSemanticsAction(SemanticsActions.OnClick)
        compose.waitForIdle()
        assertEquals(
            "sheared pressable preserves SemanticsActions.OnClick",
            s1.id(7),
            host.rings.firstOrNull { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS) }?.node(0),
        )
        assertEquals("painted sheared parent outside layout rect hits node 7", s1.id(7), pressedAt(240f, 155f))
        assertEquals("painted child inside sheared parent hits node 8", s1.id(8), pressedAt(240f, 170f))
        assertNull("untransformed layout ghost of sheared node/child misses", pressedAt(280f, 160f))

        // Delta frame moving stage perspective_origin to (0.25, 0.5) => stage origin (90, 100):
        // Node 4 (60..140, translateZ=+200, s=4/3) shifts right to x in [50, 156.7] (x=30 becomes bg, x=148 becomes red).
        val sOrigin = makeScene(2L, 800f, stageOx = 0.25f).apply { dirty = intArrayOf(3) }
        host.scene = sOrigin
        compose.runOnIdle { host.render() }
        compose.waitForIdle()
        assertEquals(bg, px(30, 100))
        assertEquals(red, px(148, 100))
        assertEquals("custom perspective_origin shifts hit band to 50..156.7", sOrigin.id(4), pressedAt(148f, 100f))

        // Delta frame transitioning stage perspective 800 -> 0 (ONLY stage node 3 dirty):
        // clean descendants (node 4 & nested preserve-3d node 5) MUST revert to layout rects 60..140 and 220..300!
        val s2 = makeScene(3L, 0f).apply { dirty = intArrayOf(3) }
        host.scene = s2
        compose.runOnIdle { host.render() }
        compose.waitForIdle()
        assertEquals(bg, px(30, 100))
        assertEquals(bg, px(148, 100))
        assertEquals(red, px(134, 100))
        assertEquals(bg, px(210, 100))
        assertEquals(blue, px(260, 100))
        assertEquals("restored node 4 hits original 60..140", s2.id(4), pressedAt(134f, 100f))
        assertEquals("restored nested node 5 hits original 220..300", s2.id(5), pressedAt(260f, 100f))
    }

    @Test
    fun incrementalStagePerspectiveZeroTo800RefreshesSimultaneouslyMovedChildAndDisplayContentsDescendant() {
        // Frame 1: stage 3 has perspective=0; node 4 is a moved child; node 5 is display:contents wrapping node 6.
        fun makeFrame(frameId: Long, persp: Float, child4X: Float): TestScene {
            val s = TestScene(frameId = frameId)
                .node(2, 1, 0f, 0f, 360f, 200f)
                .node(3, 2, 0f, 0f, 360f, 200f)
                .node(4, 3, child4X, 60f, 80f, 80f)
                .node(5, 3, 0f, 0f, 0f, 0f)
                .boxKind(5, NvRuntimeAbi.BOX_KIND_CONTENTS)
                .node(6, 5, 220f, 60f, 80f, 80f)
            val tf = s.table(NvTables.Transform.KEY, NvTables.Transform.WORDS)
            s.transform(3); s.transform(4); s.transform(6)
            s.set(tf, 3, NvTables.Transform.PERSPECTIVE, persp)
            s.set(tf, 4, NvTables.Transform.TRANSLATE_Z, 200f)
            s.set(tf, 6, NvTables.Transform.TRANSLATE_Z, -800f)
            return s
        }

        val state = NvSceneState()
        val f1 = makeFrame(1L, 0f, 40f)
        assertTrue(NvSceneCapture.capture(f1.reader(), { null }, state))
        assertEquals(0f, state[f1.id(4)]!!.transform!!.stagePerspective, 1e-4f)
        assertEquals(0f, state[f1.id(6)]!!.transform!!.stagePerspective, 1e-4f)

        // Frame 2: stage 3 changes 0 -> 800 (dirty) on the SAME incremental frame node 4 moves (moved=[4])
        // while node 6 sits behind a display:contents intermediary (node 5). Both MUST pick up stagePerspective=800
        // and the new stageOriginX!
        val f2 = makeFrame(2L, 800f, 60f).apply {
            dirty = intArrayOf(3)
            moved = intArrayOf(4)
        }
        assertTrue(NvSceneCapture.capture(f2.reader(), { null }, state))
        val tf4 = state[f2.id(4)]!!.transform!!
        assertTrue("simultaneously moved child must gain stage perspective", tf4.hasStagePerspective)
        assertEquals(800f, tf4.stagePerspective, 1e-4f)
        assertEquals("stageOriginX reflects moved child x=60 (180 - 60 = 120)", 120f, tf4.stageOriginX, 1e-4f)
        val tf6 = state[f2.id(6)]!!.transform!!
        assertTrue("display:contents descendant must gain stage perspective", tf6.hasStagePerspective)
        assertEquals(800f, tf6.stagePerspective, 1e-4f)
        assertEquals(-40f, tf6.stageOriginX, 1e-4f)
    }

    @Test
    fun opaqueForegroundOccludesShearedButtonBehindIt() {
        // Node 3: sheared pressable at (260,150,40,20) painting at 220..260 x 150..190.
        // Node 4: opaque non-pressable foreground card at (220,150,20,40) covering left half (220..240).
        val s = TestScene()
            .node(2, 1, 0f, 0f, 360f, 200f)
            .node(3, 2, 260f, 150f, 40f, 20f)
            .node(4, 2, 220f, 150f, 20f, 40f)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(240, 240, 240))
            .set(vis, 3, NvTables.Visual.BACKGROUND, abgr(22, 163, 74))
            .set(vis, 4, NvTables.Visual.BACKGROUND, abgr(30, 41, 59))
        for (i in 2..4) s.set(vis, i, NvTables.Visual.OPACITY, 1f)
        s.setEvents(inter, 3, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        s.transform(3, sx = 2f, sy = 1f, deg = 90f, ox = 0f, oy = 0f)

        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        var hostView: android.view.View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(360.dp, 200.dp).testTag("surface"))
        }
        compose.waitForIdle()
        val density = hostView!!.resources.displayMetrics.density
        fun pressedAt(x: Float, y: Float): Int? {
            host.rings.clear()
            compose.onNodeWithTag("surface").performTouchInput { click(Offset(x * density, y * density)) }
            compose.waitForIdle()
            return host.rings.firstOrNull { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS) }?.node(0)
        }
        // Covered left half (230, 170) is occluded by opaque foreground node 4 -> MUST NOT hit sheared node 3!
        assertNull("opaque foreground card occludes sheared button behind it", pressedAt(230f, 170f))
        // Uncovered right half (250, 170) hits sheared node 3!
        assertEquals("uncovered painted band of sheared button still hits", s.id(3), pressedAt(250f, 170f))
    }

    @Test
    fun transparentDisabledForegroundPressableOccludesShearedButtonBehindIt() {
        // Node 3: sheared pressable at (260,150,40,20) painting at 220..260 x 150..190.
        // Node 4: TRANSPARENT disabled pressable at (220,150,20,40) covering left half (220..240).
        val s = TestScene()
            .node(2, 1, 0f, 0f, 360f, 200f)
            .node(3, 2, 260f, 150f, 40f, 20f)
            .node(4, 2, 220f, 150f, 20f, 40f)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        s.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(240, 240, 240))
            .set(vis, 3, NvTables.Visual.BACKGROUND, abgr(22, 163, 74))
        for (i in 2..4) s.set(vis, i, NvTables.Visual.OPACITY, 1f)
        s.setEvents(inter, 3, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        s.setEvents(inter, 4, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        s.set(inter, 4, NvTables.Interaction.DISABLED, 1)
        s.transform(3, sx = 2f, sy = 1f, deg = 90f, ox = 0f, oy = 0f)

        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        var hostView: android.view.View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(360.dp, 200.dp).testTag("surface"))
        }
        compose.waitForIdle()
        val density = hostView!!.resources.displayMetrics.density
        fun pressedAt(x: Float, y: Float): Int? {
            host.rings.clear()
            compose.onNodeWithTag("surface").performTouchInput { click(Offset(x * density, y * density)) }
            compose.waitForIdle()
            return host.rings.firstOrNull { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS) }?.node(0)
        }
        assertNull("transparent disabled foreground pressable occludes sheared button", pressedAt(230f, 170f))
        assertEquals("uncovered painted band of sheared button hits cleanly", s.id(3), pressedAt(250f, 170f))
    }

    @Test
    fun exactContourClipAndRootOverlayClipMatchPaintedGeometry() {
        // Asymmetric border inset (left=20, top=right=bottom=0) on radius=20 over 100x100:
        // left corners collapse to sharp (rx=0), right corners keep circular radius=20.
        assertTrue(
            "sharp inset left corner (21, 1) must be inside",
            NvBoxContour.containsContour(null, 20f, false, 1f, 0f, 0f, 100f, 100f, 0f, 0f, 0f, 20f, 21f, 1f),
        )
        assertFalse(
            "rounded right corner (99, 1) must be outside",
            NvBoxContour.containsContour(null, 20f, false, 1f, 0f, 0f, 100f, 100f, 0f, 0f, 0f, 20f, 99f, 1f),
        )
        // G2 continuous squircle: corner tip (1, 1) outside, interior (50, 50) inside.
        assertFalse(
            "continuous squircle outer corner (1, 1) outside",
            NvBoxContour.containsContour(null, 30f, true, 1f, 0f, 0f, 100f, 100f, 0f, 0f, 0f, 0f, 1f, 1f),
        )
        assertTrue(
            "continuous squircle center (50, 50) inside",
            NvBoxContour.containsContour(null, 30f, true, 1f, 0f, 0f, 100f, 100f, 0f, 0f, 0f, 0f, 50f, 50f),
        )
        // Large radius (1000x1000, r=500 continuous): adaptive de Casteljau matches true curve at (475, 1) (inside) and (460, 1) (outside).
        assertTrue(
            "1000x1000 continuous r=500 must include (475, 1)",
            NvBoxContour.containsContour(null, 500f, true, 1f, 0f, 0f, 1000f, 1000f, 0f, 0f, 0f, 0f, 475f, 1f),
        )
        assertFalse(
            "1000x1000 continuous r=500 must exclude (460, 1)",
            NvBoxContour.containsContour(null, 500f, true, 1f, 0f, 0f, 1000f, 1000f, 0f, 0f, 0f, 0f, 460f, 1f),
        )
        // Rounded clipping root must clip overlay hits outside the root's rounded corner.
        val scene = NvSceneState()
        val ovId = 42
        scene.setRoot(NvBox(radius = 30f, clipsOverflow = true, visible = true), emptyList())
        scene.put(
            NvNode(
                id = ovId, kind = NvNodeKind.CONTAINER, x = 0f, y = 0f, width = 100f, height = 100f,
                box = NvBox(visible = true), semantics = NvSemantics(), pressable = true,
                transform = NvTransform(0f, 0f, 2f, 1f, 90f, 0.5f, 0.5f),
                children = emptyList(),
            ),
        )
        scene.setOverlays(listOf(NvOverlay(ovId, 0f, 0f, 100f, 100f, 0, 0, 0)), null, 0, 0)
        val scratch = NvMatrixHitScratch()
        assertEquals(
            "overlay point in clipped root corner (2, 2) must be rejected",
            HIT_NONE,
            NvMatrixHitTest.hitTestSurface(scene, 2f, 2f, 100f, 100f, 1f, scratch),
        )
        assertEquals(
            "overlay point inside rounded root (50, 50) must hit",
            HIT_TARGET,
            NvMatrixHitTest.hitTestSurface(scene, 50f, 50f, 100f, 100f, 1f, scratch),
        )
    }

    @Test
    fun zeroOpacityAndTransparentFillOverrideDoNotOccludeTransformedButton() {
        val scene = NvSceneState()
        val btnId = 10
        val fadedCardId = 11
        val transparentFillCardId = 12
        scene.setRoot(NvBox(visible = true), listOf(btnId, fadedCardId, transparentFillCardId))
        scene.put(
            NvNode(
                id = btnId, kind = NvNodeKind.CONTAINER, x = 0f, y = 0f, width = 100f, height = 100f,
                box = NvBox(background = abgr(22, 163, 74), visible = true), semantics = NvSemantics(),
                pressable = true, transform = NvTransform(0f, 0f, 2f, 1f, 90f, 0.5f, 0.5f),
                children = emptyList(),
            ),
        )
        // Opaque background but opacity = 0f -> paints invisible, must NOT occlude btnId!
        scene.put(
            NvNode(
                id = fadedCardId, kind = NvNodeKind.CONTAINER, x = 0f, y = 0f, width = 50f, height = 100f,
                box = NvBox(background = abgr(30, 41, 59), opacity = 0f, visible = true),
                semantics = NvSemantics(), pressable = false, children = emptyList(),
            ),
        )
        // Opaque base background overridden by transparent BackgroundFill.solid(0) -> must NOT occlude btnId!
        scene.put(
            NvNode(
                id = transparentFillCardId, kind = NvNodeKind.CONTAINER, x = 50f, y = 0f, width = 50f, height = 100f,
                box = NvBox(
                    background = abgr(30, 41, 59),
                    backgroundFill = BackgroundFill.solid(0),
                    opacity = 1f,
                    visible = true,
                ),
                semantics = NvSemantics(), pressable = false, children = emptyList(),
            ),
        )
        val scratch = NvMatrixHitScratch()
        assertEquals(
            "opacity=0 foreground card must not occlude transformed button",
            HIT_TARGET,
            NvMatrixHitTest.hitTestSurface(scene, 25f, 50f, 100f, 100f, 1f, scratch),
        )
        assertEquals(btnId, scratch.hitNodeId)
        assertEquals(
            "transparent BackgroundFill overriding opaque base background must not occlude transformed button",
            HIT_TARGET,
            NvMatrixHitTest.hitTestSurface(scene, 75f, 50f, 100f, 100f, 1f, scratch),
        )
        assertEquals(btnId, scratch.hitNodeId)

        // Shared translucent parent (opacity = 0.5f): an opaque foreground card inside the group MUST
        // still occlude its sheared button sibling inside that same group, while the translucent group
        // as a whole does NOT occlude an outer sheared button behind the group!
        val groupScene = NvSceneState()
        val outerBtnId = 20
        val groupId = 21
        val innerBtnId = 22
        val innerOpaqueCardId = 23
        groupScene.setRoot(NvBox(visible = true), listOf(outerBtnId, groupId))
        groupScene.put(
            NvNode(
                id = outerBtnId, kind = NvNodeKind.CONTAINER, x = 50f, y = 0f, width = 50f, height = 100f,
                box = NvBox(background = abgr(37, 99, 235), visible = true), semantics = NvSemantics(),
                pressable = true, transform = NvTransform(0f, 0f, 1f, 1f, 0f, 0.5f, 0.5f),
                children = emptyList(),
            ),
        )
        groupScene.put(
            NvNode(
                id = groupId, kind = NvNodeKind.CONTAINER, x = 0f, y = 0f, width = 100f, height = 100f,
                box = NvBox(opacity = 0.5f, visible = true), semantics = NvSemantics(),
                pressable = false, children = listOf(innerBtnId, innerOpaqueCardId),
            ),
        )
        groupScene.put(
            NvNode(
                id = innerBtnId, kind = NvNodeKind.CONTAINER, x = 0f, y = 0f, width = 100f, height = 100f,
                box = NvBox(background = abgr(22, 163, 74), visible = true), semantics = NvSemantics(),
                pressable = true, transform = NvTransform(0f, 0f, 2f, 1f, 90f, 0.5f, 0.5f),
                children = emptyList(),
            ),
        )
        groupScene.put(
            NvNode(
                id = innerOpaqueCardId, kind = NvNodeKind.CONTAINER, x = 0f, y = 0f, width = 100f, height = 100f,
                box = NvBox(background = abgr(30, 41, 59), opacity = 1f, visible = true),
                semantics = NvSemantics(), pressable = false, children = emptyList(),
            ),
        )
        // Left half (25, 50): no outer button -> innerOpaqueCard occludes innerBtn inside translucent group!
        assertEquals(
            "opaque card inside 0.5f parent must occlude sheared sibling inside the same parent",
            HIT_NONE,
            NvMatrixHitTest.hitTestSurface(groupScene, 25f, 50f, 100f, 100f, 1f, scratch),
        )
        // Right half (75, 50): translucent group downgrades surface occlusion -> hits outerBtn behind group!
        assertEquals(
            "0.5f group containing opaque card must not occlude outer sibling behind the group",
            HIT_TARGET,
            NvMatrixHitTest.hitTestSurface(groupScene, 75f, 50f, 100f, 100f, 1f, scratch),
        )
        assertEquals(outerBtnId, scratch.hitNodeId)

        // Pressable translucent parent (opacity = 0.5f) carrying an opaque decorative child MUST still receive presses!
        groupScene.put(
            NvNode(
                id = groupId, kind = NvNodeKind.CONTAINER, x = 0f, y = 0f, width = 100f, height = 100f,
                box = NvBox(opacity = 0.5f, visible = true), semantics = NvSemantics(),
                pressable = true, transform = NvTransform(0f, 0f, 2f, 1f, 90f, 0.5f, 0.5f),
                children = listOf(innerOpaqueCardId),
            ),
        )
        assertEquals(
            "pressable 0.5f parent with opaque decorative child must still hit itself",
            HIT_TARGET,
            NvMatrixHitTest.hitTestSurface(groupScene, 25f, 50f, 100f, 100f, 1f, scratch),
        )
        assertEquals(groupId, scratch.hitNodeId)
    }

    @Test
    fun ownPerspectiveTranslateZAndCombinedRotateYRouteThroughMatrixAndMatchHitTesting() {
        // Node 3 (40, 40, 80, 80): own perspective=800 + translateZ=+200 (s=4/3 about center (80,80))
        //   => painted x in [26.7, 133.3], y in [26.7, 133.3] (expanded outside original 40..120).
        // Node 4 (200, 40, 80, 80): own perspective=800 + translateZ=+200 + rotateY=45deg
        //   => routes through NvTransformMatrix (usesCanvasMatrix == true) + NvMatrixHitRouter.
        val s = TestScene()
            .node(2, 1, 0f, 0f, 340f, 180f)
            .node(3, 2, 40f, 40f, 80f, 80f)
            .node(4, 2, 200f, 40f, 80f, 80f)
        val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
        val inter = s.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        val tf = s.table(NvTables.Transform.KEY, NvTables.Transform.WORDS)
        s.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(240, 240, 240))
            .set(vis, 3, NvTables.Visual.BACKGROUND, abgr(220, 38, 38))
            .set(vis, 4, NvTables.Visual.BACKGROUND, abgr(37, 99, 235))
        for (i in 2..4) s.set(vis, i, NvTables.Visual.OPACITY, 1f)
        s.setEvents(inter, 3, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        s.setEvents(inter, 4, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
        s.transform(3); s.transform(4)
        s.set(tf, 3, NvTables.Transform.PERSPECTIVE, 800f)
            .set(tf, 3, NvTables.Transform.TRANSLATE_Z, 200f)
        s.set(tf, 4, NvTables.Transform.PERSPECTIVE, 800f)
            .set(tf, 4, NvTables.Transform.TRANSLATE_Z, 200f)
            .set(tf, 4, NvTables.Transform.ROTATE_Y, 45f)

        val host = FakeRuntimeHost(s)
        val controller = NvSurfaceController(host)
        controller.start(NvSource.App("/libnv_app.so"))
        var hostView: android.view.View? = null
        compose.setContent {
            hostView = LocalView.current
            NvSurface(controller, Modifier.size(340.dp, 180.dp).testTag("surface"))
        }
        compose.waitForIdle()

        assertTrue("own perspective + translateZ + rotateY must route through NvTransformMatrix", controller.scene[s.id(4)]!!.usesCanvasMatrix())
        val density = hostView!!.resources.displayMetrics.density
        fun px(x: Int, y: Int): Triple<Int, Int, Int> {
            val bmp = android.graphics.Bitmap.createBitmap((340 * density).toInt(), (180 * density).toInt(), android.graphics.Bitmap.Config.ARGB_8888)
            compose.runOnIdle { hostView!!.draw(android.graphics.Canvas(bmp)) }
            val c = bmp.getPixel((x * density).toInt(), (y * density).toInt())
            return Triple(android.graphics.Color.red(c), android.graphics.Color.green(c), android.graphics.Color.blue(c))
        }
        fun pressedAt(x: Float, y: Float): Int? {
            host.rings.clear()
            compose.onNodeWithTag("surface").performTouchInput { click(Offset(x * density, y * density)) }
            compose.waitForIdle()
            return host.rings.firstOrNull { it.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS) }?.node(0)
        }

        val red = Triple(220, 38, 38); val blue = Triple(37, 99, 235); val bg = Triple(240, 240, 240)
        // Own-perspective node 3 expands from 40..120 to 26.7..133.3:
        assertEquals(red, px(32, 80))
        assertEquals(red, px(128, 80))
        assertEquals(bg, px(20, 80))
        assertEquals("expanded near edge hits own-perspective translateZ node 3", s.id(3), pressedAt(32f, 80f))
        assertEquals("expanded far edge hits own-perspective translateZ node 3", s.id(3), pressedAt(128f, 80f))
        assertNull("outside projected quad misses node 3", pressedAt(20f, 80f))

        // Combined perspective + translateZ + rotateY node 4 projects center (240, 80), expands vertically
        // on the left/near side, and foreshortens horizontally on the right/far side to x ≈ 275.98 (inside original 280):
        assertEquals(blue, px(240, 80))
        assertEquals(blue, px(215, 34))
        assertEquals(bg, px(279, 80))
        assertEquals("projected matrix quad center hits node 4", s.id(4), pressedAt(240f, 80f))
        assertEquals("projected near-edge vertical expansion hits node 4", s.id(4), pressedAt(215f, 34f))
        assertNull("foreshortened far edge outside projected quad misses node 4", pressedAt(279f, 80f))
    }
}
