package io.github.nativeview.modules.button

import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.widget.Button
import android.widget.FrameLayout
import android.widget.TextView
import io.github.nativeview.android.ControlAppearance
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.TestScene
import io.github.nativeview.android.isEvent
import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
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

/** Full Robolectric verification of [NvButtonAndroidComponent], [NvPressableAndroidComponent], and [NvButtonStyle]. */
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
        val focusEvents = ArrayList<Pair<Int, Boolean>>()

        override fun send(writer: FrameHost.EventWriter): Int {
            val ring = EventRingWriter(ByteBuffer.allocate(1024), 1)
            writer.write(ring)
            val reader = EventRingReader().attach(ring.buffer().array().copyOf(ring.length()))
            for (i in 0 until reader.count()) {
                when {
                    reader.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_PRESS, i) -> {
                        pressNodeIds.add(reader.node(i))
                        pressXs.add(reader.payloadF32(i, 0))
                        pressYs.add(reader.payloadF32(i, 1))
                    }
                    reader.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_FOCUS, i) -> {
                        focusEvents.add(reader.node(i) to true)
                    }
                    reader.isEvent(NvAbi.TABLE_INTERACTION, NvAbi.INTERACTION_EVENT_BLUR, i) -> {
                        focusEvents.add(reader.node(i) to false)
                    }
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
        renderer.registerComponent(NvPressableAndroidComponent())
        host = RecordingHost()
    }

    @Test
    fun secondaryButtonFollowsNightModeWithoutANewScene() {
        val scene = TestScene().node(2, 1, 0f, 0f, 120f, 38f)
        scene.table(NvButtonTables.Button.KEY, NvButtonTables.Button.WORDS)
            .set(2, NvButtonTables.Button.LABEL, "Save")
            .set(2, NvButtonTables.Button.VARIANT, ButtonVariant.SECONDARY)
        ControlAppearance.assertFollowsNightMode(NvButtonAndroidComponent(), scene, 2) {
            ((it as Button).background as GradientDrawable).color!!.defaultColor
        }
    }

    @Test
    fun mountsRealAndroidButtonAndDispatchesPress() {
        val scene = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 300f, 200f)
            .node(4, 2, 10f, 20f, 120f, 38f)
            .focusable(4)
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
        assertTrue(button.isFocusable)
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
        assertFalse("unfocusable fact respected", button.isFocusable)
        assertTrue(button.performClick())
        assertEquals(1, host.pressNodeIds.size)

        // Frame 2: loading=true disables view, sets alpha 0.5, stateDescription="Loading", and blocks clicks.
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
        assertEquals("\u2026", button.text.toString())
        assertEquals("Saving", button.contentDescription?.toString())
        if (Build.VERSION.SDK_INT >= 30) {
            assertEquals("Loading", button.stateDescription?.toString())
        }
        button.performClick()
        assertEquals("loading blocks press dispatch", 1, host.pressNodeIds.size)

        // Frame 3: ancestor Interaction.disabled also blocks clicks even when loading clears.
        val s3 = TestScene(frameId = 3L)
            .node(2, 1, 0f, 0f, 300f, 200f)
            .node(4, 2, 0f, 0f, 100f, 40f)
        s3.table(NvButtonTables.Button.KEY, NvButtonTables.Button.WORDS)
            .set(4, NvButtonTables.Button.LABEL, "Active")
            .set(4, NvButtonTables.Button.DISABLED, false)
            .set(4, NvButtonTables.Button.LOADING, false)
        s3.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            .set(2, NvTables.Interaction.DISABLED, true)
        s3.dirty = intArrayOf(2, 4)
        renderer.apply(s3.reader(), host)

        assertFalse("ancestor Interaction.disabled disables Button", button.isEnabled)
        assertEquals(0.5f, button.alpha, 0.001f)
        button.performClick()
        assertEquals(1, host.pressNodeIds.size)
    }

    @Test
    fun defersToChildHostingFrameLayoutWhenVisualChildrenExistAndResyncsOnDisplayNoneToggle() {
        val s1 = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 300f, 200f)
            .node(4, 2, 0f, 0f, 140f, 44f)
            .node(5, 4, 8f, 8f, 100f, 24f)
        s1.table(NvButtonTables.Button.KEY, NvButtonTables.Button.WORDS)
            .set(4, NvButtonTables.Button.LABEL, "Fallback")
        s1.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            .set(5, NvTables.Text.TEXT, "Custom Child")
        renderer.apply(s1.reader(), host)

        val container = renderer.viewOf(s1.id(4))
        assertTrue("visual children switch subtag to FrameLayout container", container is FrameLayout)
        val frame = container as FrameLayout
        assertEquals(1, frame.childCount)
        assertTrue(frame.getChildAt(0) is TextView)
        assertEquals("Custom Child", (frame.getChildAt(0) as TextView).text.toString())
        assertTrue(frame.performClick())
        assertEquals(listOf(s1.id(4)), host.pressNodeIds)

        // Frame 2 (delta): toggling only child 5 to display:none re-syncs parent 4 via watchesChildren() back to Button.
        val s2 = TestScene(frameId = 2L)
            .node(2, 1, 0f, 0f, 300f, 200f)
            .node(4, 2, 0f, 0f, 140f, 44f)
            .node(5, 4, 8f, 8f, 100f, 24f)
            .boxKind(5, NvRuntimeAbi.BOX_KIND_NONE)
        s2.table(NvButtonTables.Button.KEY, NvButtonTables.Button.WORDS)
            .set(4, NvButtonTables.Button.LABEL, "Fallback")
        s2.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            .set(5, NvTables.Text.TEXT, "Custom Child")
        s2.dirty = intArrayOf(5)
        renderer.apply(s2.reader(), host)

        val rebuilt = renderer.viewOf(s2.id(4))
        assertTrue("hiding visual child switches parent back to native Button", rebuilt is Button)
        assertEquals("Fallback", (rebuilt as Button).text.toString())
    }

    @Test
    fun pressableMountsUnstyledFrameLayoutAndBlocksWhenDisabledOrLoading() {
        val s1 = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 300f, 200f)
            .node(4, 2, 0f, 0f, 120f, 44f)
            .node(5, 4, 4f, 4f, 80f, 24f)
        s1.table(NvButtonTables.Pressable.KEY, NvButtonTables.Pressable.WORDS)
            .set(4, NvButtonTables.Pressable.ROLE, ButtonRole.BUTTON)
        s1.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            .set(5, NvTables.Text.TEXT, "Press Child")
        renderer.apply(s1.reader(), host)

        val pressable = renderer.viewOf(s1.id(4)) as FrameLayout
        assertEquals(1, pressable.childCount)
        assertTrue(pressable.isEnabled)
        assertTrue(pressable.performClick())
        assertEquals(listOf(s1.id(4)), host.pressNodeIds)

        val s2 = TestScene(frameId = 2L)
            .node(2, 1, 0f, 0f, 300f, 200f)
            .node(4, 2, 0f, 0f, 120f, 44f)
            .node(5, 4, 4f, 4f, 80f, 24f)
        s2.table(NvButtonTables.Pressable.KEY, NvButtonTables.Pressable.WORDS)
            .set(4, NvButtonTables.Pressable.LOADING, true)
        s2.table(NvTables.Text.KEY, NvTables.Text.WORDS)
            .set(5, NvTables.Text.TEXT, "Press Child")
        s2.dirty = intArrayOf(4)
        renderer.apply(s2.reader(), host)

        assertFalse(pressable.isEnabled)
        if (Build.VERSION.SDK_INT >= 30) {
            assertEquals("Loading", pressable.stateDescription?.toString())
        }
        pressable.performClick()
        assertEquals(1, host.pressNodeIds.size)
    }

    @Test
    fun honorsTintVisualTypographyOverridesAndResizeClamping() {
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

        // Shrinking view via layout triggers OnLayoutChangeListener and re-clamps radius + padding.
        styled.layout(0, 0, 40, 20)
        assertEquals("radius clamped to half of 20px height", 10f, drawable.cornerRadius, 0.1f)
        assertTrue("padX clamped to <= 25% of 40px width", styled.paddingLeft <= 10)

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
            false,
        )
        assertEquals(NvButtonPolicy.buttonVariantFillRgba(ButtonVariant.PRIMARY).toInt(), st.fillRgba)
        assertEquals(NvButtonPolicy.buttonFontSizePx(ButtonSize.MD).toFloat(), st.fontSizeDp, 0.001f)
        assertEquals(NvButtonPolicy.BUTTON_RADIUS_PX.toFloat(), st.radiusDp, 0.001f)
        assertEquals(NvButtonStyle.DEFAULT_FONT_WEIGHT, st.fontWeight)
        assertEquals(1f, st.opacity, 0.001f)
        assertEquals(NvButtonPolicy.buttonHeightPx(ButtonSize.MD).toFloat(), st.minHeightDp, 0.001f)
    }

    @Test
    fun styleResolverPicksTheDarkPolicyPalette() {
        fun resolve(variant: Int, dark: Boolean) = NvButtonStyle.resolve(
            NvButtonStyle(), variant, ButtonSize.MD, false, false, false, false, 0, 0, 0, 0f, 0f,
            false, 1f, false, 0, false, 0f, false, 0, dark,
        )
        val light = resolve(ButtonVariant.SECONDARY, false)
        val dark = resolve(ButtonVariant.SECONDARY, true)
        assertEquals(NvButtonPolicy.buttonVariantFillDarkRgba(ButtonVariant.SECONDARY).toInt(), dark.fillRgba)
        assertEquals(NvButtonPolicy.buttonVariantFgDarkRgba(ButtonVariant.SECONDARY).toInt(), dark.fgRgba)
        assertEquals(NvButtonPolicy.buttonVariantBorderDarkRgba(ButtonVariant.SECONDARY).toInt(), dark.borderRgba)
        assertTrue("dark Secondary differs from light", light.fillRgba != dark.fillRgba)
        assertEquals(
            NvButtonPolicy.buttonVariantFgDarkRgba(ButtonVariant.GHOST).toInt(),
            resolve(ButtonVariant.GHOST, true).fgRgba,
        )
    }
}
