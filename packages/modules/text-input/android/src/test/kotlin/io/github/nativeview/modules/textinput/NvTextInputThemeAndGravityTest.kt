package io.github.nativeview.modules.textinput

import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.widget.EditText
import android.widget.FrameLayout
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.TestScene
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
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

    private fun pt(v: Float): Int =
        (java.lang.Float.floatToRawIntBits(v) and NvAbi.LENGTH_TAG_MASK.inv()) or NvAbi.LENGTH_TAG_POINTS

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

    /** Android underlines a field and gives its caret a color of its own theme, which knows nothing of the app. */
    @Test
    fun aFieldLooksLikeTheAppAndNotLikeTheSystem() {
        fun page(frameId: Long, color: Int, background: Int? = null) = scene(frameId).also {
            it.set(it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS), 2, NvTables.Typography.COLOR, color)
            val visual = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            background?.let { own -> it.set(visual, 4, NvTables.Visual.BACKGROUND, own) }
            if (frameId > 1) it.dirty = intArrayOf(2, 4)
        }
        val first = page(1, abgr(0xF4, 0xF4, 0xF5))
        apply(first)
        val edit = edit(first)
        fun caret() = (edit.textCursorDrawable as GradientDrawable).color!!.defaultColor
        assertNull("nothing around it", edit.background)
        assertEquals(0xFFF4F4F5.toInt(), caret())
        assertEquals("as wide as two points", 2, edit.textCursorDrawable!!.intrinsicWidth)

        apply(page(2, abgr(0x11, 0x18, 0x27), background = abgr(0xFF, 0xFF, 0xFF)))
        assertNotNull("the app gives it a background", edit.background)
        assertEquals("it follows the text", 0xFF111827.toInt(), caret())

        apply(page(3, abgr(0x11, 0x18, 0x27)))
        assertNull("and takes it away again", edit.background)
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

    @Test
    fun colorSchemeOnlyDeltaAndDeepAncestorTreeKeepPlaceholderVisibleAcrossThemeFlips() {
        // Build a 20-level deep ancestor chain (> 16) with opaque dark surface at the root and
        // transparent inner containers, then flip dark -> light -> dark via colorScheme-only delta.
        fun deepScene(frameId: Long, scheme: Int, rootBg: Int?, textColor: Int): TestScene {
            val s = TestScene(capacity = 24, frameId = frameId).colorScheme(scheme)
            s.node(1, 0, 0f, 0f, 320f, 640f)
            for (idx in 2..20) s.node(idx, idx - 1, 0f, 0f, 320f, 640f)
            s.node(21, 20, 12f, 12f, 176f, 28f)
            val inp = s.table(TextInput.KEY, TextInput.WORDS)
            s.set(inp, 21, TextInput.VALUE, "")
            s.set(inp, 21, TextInput.PLACEHOLDER, "Filter...")
            val typo = s.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            s.set(typo, 21, NvTables.Typography.COLOR, textColor)
            if (rootBg != null) {
                val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
                s.set(vis, 2, NvTables.Visual.BACKGROUND, rootBg)
            }
            return s
        }

        // Deep ancestor background (#0B0D12 at depth 19 above node 21) with low-contrast mid-gray text.
        val s1 = deepScene(1, NvRuntimeAbi.COLOR_SCHEME_LIGHT, abgr(11, 13, 18), abgr(0x70, 0x70, 0x70))
        apply(s1)
        val deepEdit = renderer.viewOf(s1.id(21)) as EditText
        assertTrue(
            "deep (>16) dark ancestor background must steer placeholder to >= 4.5:1 over dark bg (got ${wcagContrast(deepEdit.currentHintTextColor, 0xFF0B0D12.toInt())})",
            wcagContrast(deepEdit.currentHintTextColor, 0xFF0B0D12.toInt()) >= 4.5,
        )

        // Transparent tree (no Visual.BACKGROUND anywhere): delta flips ONLY colorScheme DARK -> LIGHT -> DARK.
        val s2 = deepScene(2, NvRuntimeAbi.COLOR_SCHEME_DARK, null, abgr(0x88, 0x88, 0x88)).also {
            it.dirty = intArrayOf(2)
        }
        apply(s2)
        val darkSchemeHint = deepEdit.currentHintTextColor
        assertTrue(
            "DARK colorScheme fallback must yield >= 4.5:1 over dark surface (got ${wcagContrast(darkSchemeHint, 0xFF0B0D12.toInt())})",
            wcagContrast(darkSchemeHint, 0xFF0B0D12.toInt()) >= 4.5,
        )

        val s3 = deepScene(3, NvRuntimeAbi.COLOR_SCHEME_LIGHT, null, abgr(0x88, 0x88, 0x88)).also {
            it.dirty = intArrayOf()
        }
        apply(s3)
        val lightSchemeHint = deepEdit.currentHintTextColor
        assertTrue(
            "colorScheme-only delta DARK->LIGHT must refresh placeholder to >= 4.5:1 over white (got ${wcagContrast(lightSchemeHint, 0xFFFFFFFF.toInt())})",
            wcagContrast(lightSchemeHint, 0xFFFFFFFF.toInt()) >= 4.5,
        )
        assertTrue("DARK->LIGHT colorScheme-only flip must change hint color", lightSchemeHint != darkSchemeHint)

        val s4 = deepScene(4, NvRuntimeAbi.COLOR_SCHEME_DARK, null, abgr(0x88, 0x88, 0x88)).also {
            it.dirty = intArrayOf()
        }
        apply(s4)
        assertEquals("LIGHT->DARK colorScheme-only flip restores dark hint", darkSchemeHint, deepEdit.currentHintTextColor)
    }

    @Test
    fun compactSingleLineInputsCenterVerticallyWithoutClippingAt28dp32dp36dpAndPreserveMultilineTop() {
        val ctx = RuntimeEnvironment.getApplication()
        val dm = ctx.resources.displayMetrics
        val origDensity = dm.density
        try {
            for (density in floatArrayOf(1f, 3f)) {
                dm.density = density
                val r = NvSceneRenderer(ctx, FrameLayout(ctx), density)
                r.registerComponent(NvTextInputAndroidComponent())
                for ((idx, heightDp) in floatArrayOf(28f, 32f, 36f).withIndex()) {
                    val frameId = (idx + 1).toLong()
                    val s = TestScene(frameId = frameId)
                        .node(1, 0, 0f, 0f, 320f, 400f)
                        .node(2, 1, 12f, 8f, 176f, heightDp)
                    val inp = s.table(TextInput.KEY, TextInput.WORDS)
                    s.set(inp, 2, TextInput.VALUE, "")
                    s.set(inp, 2, TextInput.PLACEHOLDER, "Filter...")
                    val typo = s.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
                    s.set(typo, 2, NvTables.Typography.FONT_SIZE, 14f)
                    val lay = s.table(NvTables.Layout.KEY, NvTables.Layout.WORDS)
                    // Generous authored vertical padding (8dp top + 8dp bottom + 1dp border = 18dp) on a
                    // compact 28dp/32dp/36dp field must clamp cleanly so glyphs/caret stay centered and unclipped.
                    s.set(lay, 2, NvTables.Layout.PADDING_LEFT, pt(8f))
                    s.set(lay, 2, NvTables.Layout.PADDING_RIGHT, pt(8f))
                    s.set(lay, 2, NvTables.Layout.PADDING_TOP, pt(8f))
                    s.set(lay, 2, NvTables.Layout.PADDING_BOTTOM, pt(8f))
                    val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
                    s.set(vis, 2, NvTables.Visual.BORDER_WIDTH, 1f)
                    r.apply(s.reader(), host)

                    val edit = r.viewOf(s.id(2)) as EditText
                    val hPx = Math.round(heightDp * density)
                    val wPx = Math.round(176f * density)
                    edit.measure(
                        android.view.View.MeasureSpec.makeMeasureSpec(wPx, android.view.View.MeasureSpec.EXACTLY),
                        android.view.View.MeasureSpec.makeMeasureSpec(hPx, android.view.View.MeasureSpec.EXACTLY),
                    )
                    edit.layout(0, 0, wPx, hPx)

                    assertEquals("includeFontPadding must be false", false, edit.includeFontPadding)
                    assertEquals("minimumHeight must be 0 on compact field", 0, edit.minimumHeight)
                    assertTrue("minHeight must not force taller box (got ${edit.minHeight})", edit.minHeight <= 0)
                    assertEquals("single-line must center vertically", Gravity.CENTER_VERTICAL, edit.gravity and Gravity.VERTICAL_GRAVITY_MASK)
                    val lineH = edit.paint.getFontMetricsInt(null)
                    assertTrue(
                        "clamped vertical padding must leave >= lineH=$lineH px inside hPx=$hPx (padT=${edit.paddingTop}, padB=${edit.paddingBottom})",
                        hPx - edit.paddingTop - edit.paddingBottom >= min(hPx, lineH),
                    )
                    assertTrue(
                        "symmetric authored padding must remain balanced (padT=${edit.paddingTop}, padB=${edit.paddingBottom})",
                        kotlin.math.abs(edit.paddingTop - edit.paddingBottom) <= 1,
                    )
                    val baseline = edit.baseline
                    val layout = edit.layout
                    if (baseline > 0 && layout != null && layout.height <= hPx) {
                        val fm = edit.paint.fontMetricsInt
                        val textTop = baseline + fm.ascent
                        val textBottom = baseline + fm.descent
                        val mid = (textTop + textBottom) / 2f
                        val boxMid = hPx / 2f
                        assertTrue(
                            "compact ${heightDp}dp @${density}x text midpoint ($mid) must center near box midpoint ($boxMid) " +
                                "[baseline=$baseline asc=${fm.ascent} desc=${fm.descent} padT=${edit.paddingTop} padB=${edit.paddingBottom} " +
                                "lineH=$lineH layoutH=${layout.height} layoutBase=${layout.getLineBaseline(0)}]",
                            kotlin.math.abs(mid - boxMid) <= max(2f, density),
                        )
                    }
                }

                // Multiline textarea keeps Gravity.TOP and full authored padding (no single-line clamp).
                val multiScene = TestScene(frameId = 10)
                    .node(1, 0, 0f, 0f, 320f, 400f)
                    .node(2, 1, 12f, 8f, 176f, 28f)
                val inp = multiScene.table(TextInput.KEY, TextInput.WORDS)
                multiScene.set(inp, 2, TextInput.VALUE, "")
                multiScene.set(inp, 2, TextInput.MULTILINE, 1)
                val lay = multiScene.table(NvTables.Layout.KEY, NvTables.Layout.WORDS)
                multiScene.set(lay, 2, NvTables.Layout.PADDING_TOP, pt(8f))
                multiScene.set(lay, 2, NvTables.Layout.PADDING_BOTTOM, pt(8f))
                r.apply(multiScene.reader(), host)
                val multiEdit = r.viewOf(multiScene.id(2)) as EditText
                assertEquals(Gravity.TOP, multiEdit.gravity and Gravity.VERTICAL_GRAVITY_MASK)
                assertEquals(Math.round(8f * density), multiEdit.paddingTop)
                assertEquals(Math.round(8f * density), multiEdit.paddingBottom)
            }
        } finally {
            dm.density = origDensity
        }
    }

    @Test
    fun layoutOnlyResizesAndMultilineTogglesReevaluateAndRestoreVerticalPadding() {
        val ctx = RuntimeEnvironment.getApplication()
        val dm = ctx.resources.displayMetrics
        val origDensity = dm.density
        try {
            val density = 1f
            dm.density = density
            val r = NvSceneRenderer(ctx, FrameLayout(ctx), density)
            r.registerComponent(NvTextInputAndroidComponent())

            fun makeFrame(frameId: Long, heightDp: Float, multiline: Int, movedOnly: Boolean): TestScene {
                val s = TestScene(frameId = frameId)
                    .node(1, 0, 0f, 0f, 320f, 400f)
                    .node(2, 1, 12f, 8f, 176f, heightDp)
                val inp = s.table(TextInput.KEY, TextInput.WORDS)
                s.set(inp, 2, TextInput.VALUE, "")
                s.set(inp, 2, TextInput.PLACEHOLDER, "Filter...")
                if (multiline != 0) s.set(inp, 2, TextInput.MULTILINE, 1)
                val typo = s.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
                s.set(typo, 2, NvTables.Typography.FONT_SIZE, 14f)
                val lay = s.table(NvTables.Layout.KEY, NvTables.Layout.WORDS)
                s.set(lay, 2, NvTables.Layout.PADDING_LEFT, pt(8f))
                s.set(lay, 2, NvTables.Layout.PADDING_RIGHT, pt(8f))
                s.set(lay, 2, NvTables.Layout.PADDING_TOP, pt(8f))
                s.set(lay, 2, NvTables.Layout.PADDING_BOTTOM, pt(8f))
                val vis = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
                s.set(vis, 2, NvTables.Visual.BORDER_WIDTH, 1f)
                if (movedOnly) {
                    s.dirty = intArrayOf()
                    s.moved = intArrayOf(2)
                }
                return s
            }

            fun layoutAt(edit: EditText, wPx: Int, hPx: Int) {
                edit.measure(
                    android.view.View.MeasureSpec.makeMeasureSpec(wPx, android.view.View.MeasureSpec.EXACTLY),
                    android.view.View.MeasureSpec.makeMeasureSpec(hPx, android.view.View.MeasureSpec.EXACTLY),
                )
                edit.layout(0, 0, wPx, hPx)
            }

            // 1. 64dp -> 28dp -> 64dp layout-only (`moved`-only) delta frames:
            // Authored vertical inset = 8dp padding + 1dp border = 9px each side (unclamped at 64dp).
            val f1 = makeFrame(1, 64f, 0, movedOnly = false)
            r.apply(f1.reader(), host)
            val edit = r.viewOf(f1.id(2)) as EditText
            layoutAt(edit, 176, 64)
            assertEquals(9, edit.paddingTop)
            assertEquals(9, edit.paddingBottom)

            // Shrink 64dp -> 28dp via layout-only movedIndices (applyRow does NOT run; OnLayoutChangeListener clamps).
            val f2 = makeFrame(2, 28f, 0, movedOnly = true)
            r.apply(f2.reader(), host)
            layoutAt(edit, 176, 28)
            val lineH = edit.paint.getFontMetricsInt(null)
            assertTrue(
                "layout-only shrink 64->28 must clamp vertical padding (padT=${edit.paddingTop}, padB=${edit.paddingBottom}, lineH=$lineH)",
                edit.paddingTop < 9 && edit.paddingBottom < 9 && (28 - edit.paddingTop - edit.paddingBottom) >= min(28, lineH),
            )

            // Grow back 28dp -> 64dp via layout-only movedIndices (must restore full authored 9px padding!).
            val f3 = makeFrame(3, 64f, 0, movedOnly = true)
            r.apply(f3.reader(), host)
            layoutAt(edit, 176, 64)
            assertEquals("layout-only grow 28->64 must restore authored padT", 9, edit.paddingTop)
            assertEquals("layout-only grow 28->64 must restore authored padB", 9, edit.paddingBottom)

            // 2. 0dp -> 28dp layout-only resize on a fresh renderer:
            val r2 = NvSceneRenderer(ctx, FrameLayout(ctx), density)
            r2.registerComponent(NvTextInputAndroidComponent())
            val z1 = makeFrame(1, 0f, 0, movedOnly = false)
            r2.apply(z1.reader(), host)
            val zEdit = r2.viewOf(z1.id(2)) as EditText
            layoutAt(zEdit, 176, 0)
            assertEquals(9, zEdit.paddingTop)
            val z2 = makeFrame(2, 28f, 0, movedOnly = true)
            r2.apply(z2.reader(), host)
            layoutAt(zEdit, 176, 28)
            assertTrue(
                "0->28 layout-only resize must clamp vertical padding (padT=${zEdit.paddingTop}, padB=${zEdit.paddingBottom})",
                zEdit.paddingTop < 9 && zEdit.paddingBottom < 9,
            )

            // 3. multiline: false -> true -> false at compact 28dp:
            val m1 = makeFrame(3, 28f, 1, movedOnly = false).also { it.dirty = intArrayOf(2) }
            r2.apply(m1.reader(), host)
            assertEquals(Gravity.TOP, zEdit.gravity and Gravity.VERTICAL_GRAVITY_MASK)
            assertEquals("multiline=true must restore full authored padT", 9, zEdit.paddingTop)
            assertEquals("multiline=true must restore full authored padB", 9, zEdit.paddingBottom)

            val m2 = makeFrame(4, 28f, 0, movedOnly = false).also { it.dirty = intArrayOf(2) }
            r2.apply(m2.reader(), host)
            assertEquals(Gravity.CENTER_VERTICAL, zEdit.gravity and Gravity.VERTICAL_GRAVITY_MASK)
            assertTrue(
                "multiline=false again must re-clamp compact vertical padding (padT=${zEdit.paddingTop}, padB=${zEdit.paddingBottom})",
                zEdit.paddingTop < 9 && zEdit.paddingBottom < 9,
            )
        } finally {
            dm.density = origDensity
        }
    }
}
