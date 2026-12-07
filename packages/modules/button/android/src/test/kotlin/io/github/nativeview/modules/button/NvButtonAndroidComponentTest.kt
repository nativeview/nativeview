package io.github.nativeview.modules.button

import android.graphics.drawable.GradientDrawable
import android.widget.Button
import android.widget.FrameLayout
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.TestScene
import io.github.nativeview.android.isEvent
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.button.generated.NvButtonPolicy
import io.github.nativeview.modules.button.generated.NvButtonTables
import io.github.nativeview.modules.button.generated.NvButtonValues.ButtonRole
import io.github.nativeview.modules.button.generated.NvButtonValues.ButtonSize
import io.github.nativeview.modules.button.generated.NvButtonValues.ButtonVariant
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.nio.ByteBuffer

/** Full Robolectric verification of [NvButtonAndroidComponent] and [NvButtonStyle]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvButtonAndroidComponentTest {
    private lateinit var root: FrameLayout
    private lateinit var renderer: NvSceneRenderer
    private lateinit var host: RecordingHost

    private class RecordingHost : FrameHost {
        val pressNodeIds = ArrayList<Int>()
        val pressXs = ArrayList<Float>()
        val pressYs = ArrayList<Float>()

        override fun send(writer: FrameHost.EventWriter): Int {
            val ring = EventRingWriter(ByteBuffer.allocate(1024), 1)
            writer.write(ring)
            val reader = EventRingReader().attach(ring.buffer().array().copyOf(ring.length()))
            for (i in 0 until reader.count()) {
                if (reader.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS, i)) {
                    pressNodeIds.add(reader.node(i))
                    pressXs.add(reader.payloadF32(i, 0))
                    pressYs.add(reader.payloadF32(i, 1))
                }
            }
            return 0
        }

        override fun dispatchesSynchronously(): Boolean = true
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = 0
        override fun pressHit(x: Float, y: Float): Long = 0L
        override fun resource(id: Int): ByteBuffer? = null
        override fun resourceKind(): Key64 = Key64.ZERO
    }

    private fun packRgba(r: Int, g: Int, b: Int, a: Int = 255): Int =
        (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

    @Before
    fun setUp() {
        val context = RuntimeEnvironment.getApplication()
        root = FrameLayout(context)
        renderer = NvSceneRenderer(context, root, 2f)
        renderer.registerComponent(NvButtonAndroidComponent())
        host = RecordingHost()
    }

    @Test
    fun mountsRealAndroidButtonAndDispatchesPress() {
        val scene = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 300f, 200f)
            .node(4, 2, 10f, 20f, 120f, 38f)
        scene.table(NvButtonTables.Button.KEY, NvButtonTables.Button.WORDS)
            .set(4, NvButtonTables.Button.LABEL, "Save")
            .set(4, NvButtonTables.Button.VARIANT, ButtonVariant.PRIMARY)
            .set(4, NvButtonTables.Button.SIZE, ButtonSize.MD)
            .set(4, NvButtonTables.Button.ROLE, ButtonRole.SUBMIT)
        val interTbl = scene.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
        scene.setEvents(interTbl, 4, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)

        renderer.apply(scene.reader(), host)

        val view = renderer.viewOf(scene.id(4))
        assertTrue("must mount real android.widget.Button", view is Button)
        val button = view as Button
        assertEquals("Save", button.text.toString())
        assertTrue(button.isEnabled)
        assertEquals(1f, button.alpha, 0.001f)
        assertEquals(Rgba.toArgb(NvButtonPolicy.buttonVariantFgRgba(ButtonVariant.PRIMARY).toInt()), button.currentTextColor)
        assertTrue(button.background is GradientDrawable)

        assertTrue(button.performClick())
        assertEquals(listOf(scene.id(4)), host.pressNodeIds)
        assertEquals(60f, host.pressXs[0], 0.1f)
        assertEquals(19f, host.pressYs[0], 0.1f)
    }

    @Test
    fun fallbackClickDispatchesWithoutInteractionPressMaskAndBlocksWhenDisabledOrLoading() {
        val s1 = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 300f, 200f)
            .node(4, 2, 0f, 0f, 100f, 40f)
        s1.table(NvButtonTables.Button.KEY, NvButtonTables.Button.WORDS)
            .set(4, NvButtonTables.Button.LABEL, "Tap")
            .set(4, NvButtonTables.Button.VARIANT, ButtonVariant.DESTRUCTIVE)
        renderer.apply(s1.reader(), host)

        val button = renderer.viewOf(s1.id(4)) as Button
        assertTrue(button.isEnabled)
        assertTrue(button.performClick())
        assertEquals(1, host.pressNodeIds.size)

        // Frame 2: loading=true disables view, sets alpha 0.5, and blocks clicks.
        val s2 = TestScene(frameId = 2L)
            .node(2, 1, 0f, 0f, 300f, 200f)
            .node(4, 2, 0f, 0f, 100f, 40f)
        s2.table(NvButtonTables.Button.KEY, NvButtonTables.Button.WORDS)
            .set(4, NvButtonTables.Button.LABEL, "Saving")
            .set(4, NvButtonTables.Button.LOADING, true)
        s2.dirty = intArrayOf(4)
        renderer.apply(s2.reader(), host)

        assertSame("reuses native Button across delta frames", button, renderer.viewOf(s2.id(4)))
        assertFalse("loading disables Button", button.isEnabled)
        assertEquals(0.5f, button.alpha, 0.001f)
        button.performClick()
        assertEquals("loading blocks press dispatch", 1, host.pressNodeIds.size)

        // Frame 3: disabled=true also blocks clicks even when loading clears.
        val s3 = TestScene(frameId = 3L)
            .node(2, 1, 0f, 0f, 300f, 200f)
            .node(4, 2, 0f, 0f, 100f, 40f)
        s3.table(NvButtonTables.Button.KEY, NvButtonTables.Button.WORDS)
            .set(4, NvButtonTables.Button.LABEL, "Disabled")
            .set(4, NvButtonTables.Button.DISABLED, true)
            .set(4, NvButtonTables.Button.LOADING, false)
        s3.dirty = intArrayOf(4)
        renderer.apply(s3.reader(), host)

        assertFalse("disabled disables Button", button.isEnabled)
        assertEquals(0.5f, button.alpha, 0.001f)
        button.performClick()
        assertEquals(1, host.pressNodeIds.size)
    }

    @Test
    fun honorsTintAndVisualTypographyOverridesAndSizeTokens() {
        val customBg = packRgba(124, 58, 237)
        val customBorder = packRgba(234, 179, 8)
        val customFg = packRgba(254, 240, 138)

        val scene = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 400f, 200f)
            .node(4, 2, 0f, 0f, 160f, 46f)
            .node(5, 2, 0f, 60f, 100f, 30f)
        scene.table(NvButtonTables.Button.KEY, NvButtonTables.Button.WORDS)
            .set(4, NvButtonTables.Button.LABEL, "Styled")
            .set(4, NvButtonTables.Button.VARIANT, ButtonVariant.OUTLINE)
            .set(4, NvButtonTables.Button.SIZE, ButtonSize.LG)
            .set(5, NvButtonTables.Button.LABEL, "Ghost")
            .set(5, NvButtonTables.Button.VARIANT, ButtonVariant.GHOST)
            .set(5, NvButtonTables.Button.SIZE, ButtonSize.SM)
            .set(5, NvButtonTables.Button.TINT, packRgba(16, 185, 129))

        scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            .set(4, NvTables.Visual.BACKGROUND, customBg)
            .set(4, NvTables.Visual.BORDER_COLOR, customBorder)
            .set(4, NvTables.Visual.BORDER_WIDTH, 3f)
            .set(4, NvTables.Visual.BORDER_RADIUS, 16f)
            .set(4, NvTables.Visual.OPACITY, 0.8f)

        scene.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            .set(4, NvTables.Typography.COLOR, customFg)
            .set(4, NvTables.Typography.FONT_SIZE, 20f)
            .set(4, NvTables.Typography.FONT_WEIGHT, 700)

        renderer.apply(scene.reader(), host)

        val dmDensity = RuntimeEnvironment.getApplication().resources.displayMetrics.density
        val styled = renderer.viewOf(scene.id(4)) as Button
        assertEquals(Rgba.toArgb(customFg), styled.currentTextColor)
        assertEquals(0.8f, styled.alpha, 0.001f)
        assertEquals(20f * dmDensity, styled.textSize, 0.1f)
        val drawable = styled.background as GradientDrawable
        assertEquals(32f, drawable.cornerRadius, 0.1f)
        assertEquals(Rgba.toArgb(customBg), drawable.color?.defaultColor)

        // Ghost with tint uses tint as foreground color and SM font size (13dp).
        val ghost = renderer.viewOf(scene.id(5)) as Button
        assertEquals(Rgba.toArgb(packRgba(16, 185, 129)), ghost.currentTextColor)
        assertEquals(NvButtonPolicy.buttonFontSizePx(ButtonSize.SM) * dmDensity, ghost.textSize, 0.1f)
    }

    @Test
    fun styleResolverClampsOutOfRangeDiscriminantsAndSanitizesNaN() {
        val st = NvButtonStyle.resolve(
            NvButtonStyle(),
            99,
            -4,
            false,
            false,
            false,
            false,
            0,
            0,
            0,
            Float.NaN,
            Float.POSITIVE_INFINITY,
            true,
            Float.NaN,
            false,
            0,
            true,
            Float.NaN,
            true,
            0,
        )
        assertEquals(NvButtonPolicy.buttonVariantFillRgba(ButtonVariant.PRIMARY).toInt(), st.fillRgba)
        assertEquals(NvButtonPolicy.buttonFontSizePx(ButtonSize.MD).toFloat(), st.fontSizeDp, 0.001f)
        assertEquals(NvButtonPolicy.BUTTON_RADIUS_PX.toFloat(), st.radiusDp, 0.001f)
        assertEquals(NvButtonStyle.DEFAULT_FONT_WEIGHT, st.fontWeight)
        assertEquals(1f, st.opacity, 0.001f)
        assertEquals(NvButtonPolicy.buttonHeightPx(ButtonSize.MD).toFloat(), st.minHeightDp, 0.001f)
    }
}
