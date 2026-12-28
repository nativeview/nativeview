package io.github.nativeview.modules.textinput

import android.view.Gravity
import android.widget.EditText
import android.widget.FrameLayout
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.TestScene
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import java.nio.ByteBuffer
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow

/** Theme placeholder WCAG contrast and LTR/RTL single-line vs multiline gravity tests for [NvTextInputAndroidComponent]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvTextInputThemeAndGravityTest {
    private lateinit var renderer: NvSceneRenderer
    private val resources = HashMap<Int, Pair<Key64, ByteBuffer>>()
    private var lastResKind: Key64 = Key64.ZERO
    private val host = object : FrameHost {
        override fun send(writer: FrameHost.EventWriter): Int = 0
        override fun dispatchesSynchronously(): Boolean = false
        override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = 0
        override fun pressHit(x: Float, y: Float): Long = 0L
        override fun resource(id: Int): ByteBuffer? {
            val entry = resources[id] ?: return null
            lastResKind = entry.first
            return entry.second.duplicate()
        }
        override fun resourceKind(): Key64 = lastResKind
    }

    @Before
    fun setUp() {
        val ctx = RuntimeEnvironment.getApplication()
        renderer = NvSceneRenderer(ctx, FrameLayout(ctx), 1f)
        renderer.registerComponent(NvTextInputAndroidComponent())
    }

    private fun scene(frameId: Long): TestScene {
        val s = TestScene(frameId = frameId)
            .node(1, 0, 0f, 0f, 300f, 400f)
            .node(2, 1, 0f, 0f, 300f, 400f)
            .node(3, 2, 0f, 0f, 300f, 400f)
            .node(4, 3, 10f, 50f, 200f, 40f)
        val inp = s.table(TextInput.KEY, TextInput.WORDS)
        s.set(inp, 4, TextInput.VALUE, "")
        return s
    }

    private fun abgr(r: Int, g: Int, b: Int, a: Int = 0xFF): Int =
        (a shl 24) or (b shl 16) or (g shl 8) or r

    private fun apply(s: TestScene) = renderer.apply(s.reader(), host)
    private fun edit(s: TestScene): EditText = renderer.viewOf(s.id(4)) as EditText

    private fun wcagContrast(fgArgb: Int, bgArgb: Int): Double {
        fun lin(c: Double): Double = if (c <= 0.04045) c / 12.92 else ((c + 0.055) / 1.055).pow(2.4)
        fun lum(r: Double, g: Double, b: Double): Double = 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
        val a = (fgArgb ushr 24) / 255.0
        val bgR = ((bgArgb ushr 16) and 0xFF) / 255.0
        val bgG = ((bgArgb ushr 8) and 0xFF) / 255.0
        val bgB = (bgArgb and 0xFF) / 255.0
        val fgR = ((fgArgb ushr 16) and 0xFF) / 255.0 * a + bgR * (1.0 - a)
        val fgG = ((fgArgb ushr 8) and 0xFF) / 255.0 * a + bgG * (1.0 - a)
        val fgB = (fgArgb and 0xFF) / 255.0 * a + bgB * (1.0 - a)
        val l1 = lum(fgR, fgG, fgB)
        val l2 = lum(bgR, bgG, bgB)
        return (max(l1, l2) + 0.05) / (min(l1, l2) + 0.05)
    }

    @Test
    fun placeholderColorTracksDarkToLightThemeFlipsPreservesWcagContrastAndRespectsExplicitOverride() {
        // Dark theme: white text over #0B0D12 -> muted alpha (< 0xFF) with WCAG contrast >= 4.5:1.
        val dark = scene(1).colorScheme(NvRuntimeAbi.COLOR_SCHEME_DARK).also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(inp, 4, TextInput.PLACEHOLDER, "Filter...")
            it.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(11, 13, 18))
            it.set(typo, 2, NvTables.Typography.COLOR, abgr(255, 255, 255))
        }
        apply(dark)
        val edit = edit(dark)
        val darkHint = edit.currentHintTextColor
        assertEquals(0x00FFFFFF, darkHint and 0x00FFFFFF)
        assertTrue("dark hint should be visually muted (< 0xFF)", (darkHint ushr 24) < 0xFF)
        assertTrue(
            "dark hint WCAG contrast must be >= 4.5:1 (got ${wcagContrast(darkHint, 0xFF0B0D12.toInt())})",
            wcagContrast(darkHint, 0xFF0B0D12.toInt()) >= 4.5,
        )

        // Delta flip to light theme (#111827 over #FFFFFF) on ancestor container: muted + >= 4.5:1.
        val light = scene(2).colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT).also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(inp, 4, TextInput.PLACEHOLDER, "Filter...")
            it.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(255, 255, 255))
            it.set(typo, 2, NvTables.Typography.COLOR, abgr(0x11, 0x18, 0x27))
            it.dirty = intArrayOf(2)
        }
        apply(light)
        val lightHint = edit.currentHintTextColor
        assertEquals(0x00111827, lightHint and 0x00FFFFFF)
        assertTrue("light hint should be visually muted (< 0xFF)", (lightHint ushr 24) < 0xFF)
        assertTrue(
            "light hint WCAG contrast must be >= 4.5:1 (got ${wcagContrast(lightHint, 0xFFFFFFFF.toInt())})",
            wcagContrast(lightHint, 0xFFFFFFFF.toInt()) >= 4.5,
        )

        // Mid-gray #666666 on white (full contrast 5.74:1): must stay >= 4.5:1 (not drop to 2.78:1) while muted!
        val midGray = scene(3).colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT).also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(inp, 4, TextInput.PLACEHOLDER, "Filter...")
            it.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(255, 255, 255))
            it.set(typo, 2, NvTables.Typography.COLOR, abgr(0x66, 0x66, 0x66))
            it.dirty = intArrayOf(2)
        }
        apply(midGray)
        val midHint = edit.currentHintTextColor
        assertEquals(0x00666666, midHint and 0x00FFFFFF)
        assertTrue("mid-gray hint stays muted (< 0xFF)", (midHint ushr 24) < 0xFF)
        assertTrue(
            "#666666 on white must preserve >= 4.5:1 contrast (got ${wcagContrast(midHint, 0xFFFFFFFF.toInt())})",
            wcagContrast(midHint, 0xFFFFFFFF.toInt()) >= 4.5,
        )

        // Low-contrast foreground (#888888 on white, 3.54:1 < 4.5): steers toward neutral to guarantee >= 4.5:1!
        val lowContrast = scene(4).colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT).also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(inp, 4, TextInput.PLACEHOLDER, "Filter...")
            it.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(255, 255, 255))
            it.set(typo, 2, NvTables.Typography.COLOR, abgr(0x88, 0x88, 0x88))
            it.dirty = intArrayOf(2)
        }
        apply(lowContrast)
        val lowHint = edit.currentHintTextColor
        assertTrue(
            "#888888 on white must steer to >= 4.5:1 WCAG contrast (got ${wcagContrast(lowHint, 0xFFFFFFFF.toInt())})",
            wcagContrast(lowHint, 0xFFFFFFFF.toInt()) >= 4.5,
        )

        // Background-only delta change via BACKGROUND_FILL on ancestor 3 (which carries NO Typography row!)
        // with constant colorScheme=LIGHT: MUST refresh the derived placeholder color via Visual watcher
        // to stay >= 4.5:1 against the new dark surface!
        val darkFill = BackgroundFill.solid(abgr(11, 13, 18))
        resources[701] = BackgroundFill.KIND to ByteBuffer.wrap(darkFill.encode())
        val bgOnlyFlip = scene(5).colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT).also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(inp, 4, TextInput.PLACEHOLDER, "Filter...")
            it.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(255, 255, 255))
            it.set(vis, 3, NvTables.Visual.BACKGROUND_FILL, 701)
            it.set(typo, 2, NvTables.Typography.COLOR, abgr(0x88, 0x88, 0x88))
            it.dirty = intArrayOf(3)
        }
        apply(bgOnlyFlip)
        val bgOnlyHint = edit.currentHintTextColor
        assertTrue(
            "background-only BACKGROUND_FILL change on non-typography ancestor must keep >= 4.5:1 over dark surface (got ${wcagContrast(bgOnlyHint, 0xFF0B0D12.toInt())})",
            wcagContrast(bgOnlyHint, 0xFF0B0D12.toInt()) >= 4.5,
        )

        // Mid-gray #808080 background (L ~= 0.2159 < 0.5): black yields 5.32:1 while white yields only 3.95:1!
        // Must steer toward black (not white) to satisfy >= 4.5:1 WCAG contrast!
        val midBgFill = BackgroundFill.solid(abgr(0x80, 0x80, 0x80))
        resources[702] = BackgroundFill.KIND to ByteBuffer.wrap(midBgFill.encode())
        val midBgScene = scene(6).colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT).also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(inp, 4, TextInput.PLACEHOLDER, "Filter...")
            it.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(255, 255, 255))
            it.set(vis, 3, NvTables.Visual.BACKGROUND_FILL, 702)
            it.set(typo, 2, NvTables.Typography.COLOR, abgr(0x88, 0x88, 0x88))
            it.dirty = intArrayOf(3)
        }
        apply(midBgScene)
        val midBgHint = edit.currentHintTextColor
        assertTrue(
            "#808080 background must steer toward black to guarantee >= 4.5:1 contrast (got ${wcagContrast(midBgHint, 0xFF808080.toInt())})",
            wcagContrast(midBgHint, 0xFF808080.toInt()) >= 4.5,
        )

        // Explicit PLACEHOLDER_COLOR overrides derived tint verbatim.
        val explicit = scene(7).colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT).also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(inp, 4, TextInput.PLACEHOLDER, "Filter...")
            it.set(inp, 4, TextInput.PLACEHOLDER_COLOR, 0xCC6633FF.toInt())
            it.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(255, 255, 255))
            it.set(typo, 2, NvTables.Typography.COLOR, abgr(0x11, 0x18, 0x27))
            it.dirty = intArrayOf(4)
        }
        apply(explicit)
        assertEquals(0xCCFF3366.toInt(), edit.currentHintTextColor)

        // Removing PLACEHOLDER_COLOR reverts cleanly to derived muted WCAG color.
        val cleared = scene(8).colorScheme(NvRuntimeAbi.COLOR_SCHEME_LIGHT).also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(inp, 4, TextInput.PLACEHOLDER, "Filter...")
            it.set(vis, 2, NvTables.Visual.BACKGROUND, abgr(255, 255, 255))
            it.set(typo, 2, NvTables.Typography.COLOR, abgr(0x11, 0x18, 0x27))
            it.dirty = intArrayOf(4)
        }
        apply(cleared)
        assertEquals(lightHint, edit.currentHintTextColor)
    }

    @Test
    fun singleLineCentersVerticallyWithLtrAndRtlLogicalAndPhysicalAlignment() {
        val single = scene(1).also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            it.set(inp, 4, TextInput.PLACEHOLDER, "Filter...")
        }
        apply(single)
        val edit = edit(single)
        assertEquals(Gravity.CENTER_VERTICAL, edit.gravity and Gravity.VERTICAL_GRAVITY_MASK)
        assertEquals(Gravity.LEFT, edit.gravity and Gravity.HORIZONTAL_GRAVITY_MASK)

        // Centered single-line preserves horizontal center alignment.
        val centered = scene(2).also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(typo, 4, NvTables.Typography.TEXT_ALIGN, NvTables.Values.TextAlign.CENTER)
            it.dirty = intArrayOf(4)
        }
        apply(centered)
        assertEquals(Gravity.CENTER_VERTICAL, edit.gravity and Gravity.VERTICAL_GRAVITY_MASK)
        assertEquals(Gravity.CENTER_HORIZONTAL, edit.gravity and Gravity.HORIZONTAL_GRAVITY_MASK)

        // RTL START -> Gravity.RIGHT; RTL END -> Gravity.LEFT; physical LEFT/RIGHT stay physical.
        val rtlStart = scene(3).also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.layoutDirection(4, NvRuntimeAbi.LAYOUT_DIR_RTL)
            it.set(typo, 4, NvTables.Typography.TEXT_ALIGN, NvTables.Values.TextAlign.START)
            it.dirty = intArrayOf(4)
        }
        apply(rtlStart)
        assertEquals(Gravity.CENTER_VERTICAL, edit.gravity and Gravity.VERTICAL_GRAVITY_MASK)
        assertEquals(Gravity.RIGHT, edit.gravity and Gravity.HORIZONTAL_GRAVITY_MASK)

        val rtlEnd = scene(4).also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.layoutDirection(4, NvRuntimeAbi.LAYOUT_DIR_RTL)
            it.set(typo, 4, NvTables.Typography.TEXT_ALIGN, NvTables.Values.TextAlign.END)
            it.dirty = intArrayOf(4)
        }
        apply(rtlEnd)
        assertEquals(Gravity.CENTER_VERTICAL, edit.gravity and Gravity.VERTICAL_GRAVITY_MASK)
        assertEquals(Gravity.LEFT, edit.gravity and Gravity.HORIZONTAL_GRAVITY_MASK)

        val rtlPhysicalLeft = scene(5).also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.layoutDirection(4, NvRuntimeAbi.LAYOUT_DIR_RTL)
            it.set(typo, 4, NvTables.Typography.TEXT_ALIGN, NvTables.Values.TextAlign.LEFT)
            it.dirty = intArrayOf(4)
        }
        apply(rtlPhysicalLeft)
        assertEquals(Gravity.LEFT, edit.gravity and Gravity.HORIZONTAL_GRAVITY_MASK)

        val rtlPhysicalRight = scene(6).also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.layoutDirection(4, NvRuntimeAbi.LAYOUT_DIR_RTL)
            it.set(typo, 4, NvTables.Typography.TEXT_ALIGN, NvTables.Values.TextAlign.RIGHT)
            it.dirty = intArrayOf(4)
        }
        apply(rtlPhysicalRight)
        assertEquals(Gravity.RIGHT, edit.gravity and Gravity.HORIZONTAL_GRAVITY_MASK)

        // Multiline pins text/caret to TOP; secure + multiline stays effectively single-line (CENTER_VERTICAL).
        val multi = scene(7).also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            it.set(inp, 4, TextInput.MULTILINE, 1)
            it.dirty = intArrayOf(4)
        }
        apply(multi)
        assertEquals(Gravity.TOP, edit.gravity and Gravity.VERTICAL_GRAVITY_MASK)

        val secureMulti = scene(8).also {
            val inp = it.table(TextInput.KEY, TextInput.WORDS)
            it.set(inp, 4, TextInput.MULTILINE, 1)
            it.set(inp, 4, TextInput.SECURE, 1)
            it.dirty = intArrayOf(4)
        }
        apply(secureMulti)
        assertEquals(Gravity.CENTER_VERTICAL, edit.gravity and Gravity.VERTICAL_GRAVITY_MASK)
    }
}
