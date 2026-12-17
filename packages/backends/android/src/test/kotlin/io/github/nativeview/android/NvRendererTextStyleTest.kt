package io.github.nativeview.android

import io.github.nativeview.android.internal.*
import android.graphics.Color as AndroidColor
import android.graphics.ColorSpace as AndroidColorSpace
import android.view.View
import android.widget.TextView
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.FontSettings
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer

/** `NvSceneRenderer` / `NvViewStyle` paragraph styling and text selection (Robolectric). */
class NvRendererTextStyleTest : RendererTestBase() {
    @Test
    fun singleRunParagraphPreservesInlineStyleAndRtlAlignmentAndMultiTokenFontFamily() {
        // P1-A: Single-run paragraph where inline child overrides root style (red, bold, underline, kern)
        // must render via SpannableStringBuilder rather than falling back to plain root TextView text.
        val s = TestScene(frameId = 1, epoch = 7)
            .node(2, 1, 0f, 0f, 240f, 36f)
            .node(3, 2, 0f, 0f, 0f, 0f).inline(3)
            .paragraph(
                2,
                io.github.nativeview.host.PackedSceneBuilder.RunSpec(
                    "Link", 3, 0xFF0000FF.toInt(), 0, 18f, 3f, 0f, "", 700, 0,
                    0, NvTables.Values.TextDecoration.UNDERLINE, 0,
                ),
            )
        apply(s)
        val tv = view(s, 2) as TextView
        assertEquals("Link", tv.text.toString())
        assertTrue("1-run paragraph must render as Spanned", tv.text is android.text.Spanned)
        val sp = tv.text as android.text.Spanned
        val fgSpans = sp.getSpans(0, sp.length, android.text.style.ForegroundColorSpan::class.java)
        assertEquals(1, fgSpans.size)
        assertEquals(AndroidColor.RED, fgSpans[0].foregroundColor)
        val ulSpans = sp.getSpans(0, sp.length, android.text.style.UnderlineSpan::class.java)
        assertEquals(1, ulSpans.size)

        // P2-B: RTL START/END alignment sets Gravity fallback (for apps without supportsRtl) AND
        // TEXT_DIRECTION_RTL + TEXT_ALIGNMENT_TEXT_START / TEXT_ALIGNMENT_TEXT_END (when supportsRtl=true).
        NvViewText.applyParagraphLayout(
            tv, NvTables.Values.TextAlign.START, io.github.nativeview.host.generated.NvRuntimeAbi.BASE_DIR_RTL,
        )
        assertEquals(android.view.Gravity.TOP or android.view.Gravity.RIGHT, tv.gravity)
        NvViewText.applyParagraphLayout(
            tv, NvTables.Values.TextAlign.END, io.github.nativeview.host.generated.NvRuntimeAbi.BASE_DIR_RTL,
        )
        assertEquals(android.view.Gravity.TOP or android.view.Gravity.LEFT, tv.gravity)
        val appInfo = tv.context.applicationInfo
        val prevFlags = appInfo.flags
        appInfo.flags = prevFlags or android.content.pm.ApplicationInfo.FLAG_SUPPORTS_RTL
        try {
            val rtlTv = TextView(tv.context)
            NvViewText.applyParagraphLayout(
                rtlTv, NvTables.Values.TextAlign.START, io.github.nativeview.host.generated.NvRuntimeAbi.BASE_DIR_RTL,
            )
            layout(rtlTv, 240, 36)
            assertEquals(View.TEXT_DIRECTION_RTL, rtlTv.textDirection)
            assertEquals(View.TEXT_ALIGNMENT_TEXT_START, rtlTv.textAlignment)
            NvViewText.applyParagraphLayout(
                rtlTv, NvTables.Values.TextAlign.END, io.github.nativeview.host.generated.NvRuntimeAbi.BASE_DIR_RTL,
            )
            layout(rtlTv, 240, 36)
            assertEquals(View.TEXT_DIRECTION_RTL, rtlTv.textDirection)
            assertEquals(View.TEXT_ALIGNMENT_TEXT_END, rtlTv.textAlignment)
        } finally {
            appInfo.flags = prevFlags
        }

        // P2-B: Multi-token CSS font-family stack falls through uninstalled names to generic families.
        assertEquals(android.graphics.Typeface.MONOSPACE, NvTextMeasurer.baseTypeface("\"JetBrains Mono\", monospace"))
        assertEquals(android.graphics.Typeface.SERIF, NvTextMeasurer.baseTypeface("'NonExistentFont', serif"))
    }

    @Test
    fun userSelectTogglesNativeTextViewSelectionHandlesAndInherits() {
        val s1 = scene(1).also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(typo, 2, NvTables.Typography.USER_SELECT, NvTables.Values.UserSelect.TEXT)
            it.set(typo, 5, NvTables.Typography.USER_SELECT, NvTables.Values.UserSelect.NONE)
        }
        apply(s1)
        val title = view(s1, 3) as TextView
        val label = view(s1, 5) as TextView
        assertTrue("node 3 inherits UserSelect.TEXT from column 2", title.isTextSelectable)
        assertTrue("non-pressable selectable TextView keeps isClickable=true for Android selection", title.isClickable)
        assertFalse("node 5 overrides to UserSelect.NONE", label.isTextSelectable)

        // Multi-frame reconcile on a non-pressable selectable text MUST keep isClickable=true.
        val s1b = scene(2).also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(typo, 2, NvTables.Typography.USER_SELECT, NvTables.Values.UserSelect.TEXT)
            it.set(typo, 5, NvTables.Typography.USER_SELECT, NvTables.Values.UserSelect.NONE)
            it.dirty = intArrayOf(3)
        }
        apply(s1b)
        assertTrue("reconcile preserves isClickable=true on selectable text", title.isClickable)

        // Pressable TextView transitioning TEXT -> NONE must preserve isClickable=true.
        val s2 = scene(3).also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(typo, 5, NvTables.Typography.USER_SELECT, NvTables.Values.UserSelect.ALL)
            val inter = it.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            it.setEvents(inter, 5, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            it.dirty = intArrayOf(3, 5)
        }
        apply(s2)
        assertFalse("node 3 reverts to Auto (not selectable)", title.isTextSelectable)
        assertTrue("node 5 switches to UserSelect.ALL (selectable)", label.isTextSelectable)
        assertTrue("pressable selectable text is clickable", label.isClickable)

        val s3 = scene(4).also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(typo, 5, NvTables.Typography.USER_SELECT, NvTables.Values.UserSelect.NONE)
            val inter = it.table(NvTables.Interaction.KEY, NvTables.Interaction.WORDS)
            it.setEvents(inter, 5, NvTables.Interaction.EVENTS_WORD, NvTables.Values.InteractionEventSet.PRESS)
            it.dirty = intArrayOf(5)
        }
        apply(s3)
        assertFalse("node 5 switches to NONE", label.isTextSelectable)
        assertTrue("pressable node transitioning TEXT -> NONE keeps isClickable=true", label.isClickable)
    }

    @Test
    fun fontVariationsApplyInheritResetAndUpdateOnDirtyResource() {
        val fv1 = FontSettings.of(
            intArrayOf(FontSettings.TAG_WGHT, FontSettings.TAG_OPSZ),
            floatArrayOf(650f, 24f),
        )
        host.resources[10] = ByteBuffer.wrap(fv1.encode())
        host.resourceKinds[10] = FontSettings.VARIATIONS_KIND

        val s1 = scene(1).also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(typo, 2, NvTables.Typography.FONT_VARIATIONS, 10)
            // Node 3 inherits 10 from parent 2; node 5 explicitly resets to 0.
            it.set(typo, 5, NvTables.Typography.FONT_VARIATIONS, 0)
        }
        apply(s1)
        val title = view(s1, 3) as TextView
        val label = view(s1, 5) as TextView
        assertEquals("'opsz' 24, 'wght' 650", title.fontVariationSettings)
        assertNull("explicit 0 resets inherited font variations", label.fontVariationSettings)

        // Rewrite resource 10 in place via dirty_resources without dirtying node 3.
        val fv2 = FontSettings.of(intArrayOf(FontSettings.TAG_WGHT), floatArrayOf(800f))
        host.resources[10] = ByteBuffer.wrap(fv2.encode())
        val s2 = scene(2).also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(typo, 2, NvTables.Typography.FONT_VARIATIONS, 10)
            it.set(typo, 5, NvTables.Typography.FONT_VARIATIONS, 0)
            it.dirty = IntArray(0)
            it.dirtyResources.add(10)
        }
        apply(s2)
        assertEquals("'wght' 800", title.fontVariationSettings)
        assertNull(label.fontVariationSettings)

        // Clearing resource id on parent 2 resets node 3 to null.
        val s3 = scene(3).also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(typo, 2, NvTables.Typography.FONT_VARIATIONS, 0)
            it.dirty = intArrayOf(3)
        }
        apply(s3)
        assertNull("resetting font_variations clears TextView settings", title.fontVariationSettings)
    }

    @Test
    fun wideSolidBackgroundFillAppliesWideGamutColorAndUpdatesOnDirtyResource() {
        val p3Red = BackgroundFill.wideSolid(BackgroundFill.ColorSpace.DISPLAY_P3, 1f, 0f, 0f, 1f)
        host.resources[20] = ByteBuffer.wrap(p3Red.encode())
        host.resourceKinds[20] = BackgroundFill.KIND

        val s1 = scene(1).also {
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            it.set(vis, 8, NvTables.Visual.BACKGROUND_FILL, 20)
            it.set(vis, 8, NvTables.Visual.BORDER_RADIUS, 8f)
        }
        apply(s1)
        val box = view(s1, 8)
        val bg = box.background as NvBoxViews.ContinuousBoxDrawable
        assertTrue("WideSolid uses wide-color fill", bg.hasWideColor())
        assertEquals(
            AndroidColorSpace.get(AndroidColorSpace.Named.DISPLAY_P3),
            AndroidColor.colorSpace(bg.fillColorLong),
        )
        assertEquals(1f, AndroidColor.red(bg.fillColorLong), 1e-3f)
        assertEquals(0f, AndroidColor.green(bg.fillColorLong), 1e-3f)
        assertEquals(p3Red.toSrgbArgb(), bg.fillColorArgb)

        // Rewrite resource 20 in place to LinearDisplayP3 (converted to LinearExtendedSrgb).
        val linP3 = BackgroundFill.wideSolid(BackgroundFill.ColorSpace.LINEAR_DISPLAY_P3, 1.5f, 0.25f, 0.1f, 0.8f)
        host.resources[20] = ByteBuffer.wrap(linP3.encode())
        val s2 = scene(2).also {
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            it.set(vis, 8, NvTables.Visual.BACKGROUND_FILL, 20)
            it.set(vis, 8, NvTables.Visual.BORDER_RADIUS, 8f)
            it.dirty = IntArray(0)
            it.dirtyResources.add(20)
        }
        apply(s2)
        assertEquals(
            AndroidColorSpace.get(AndroidColorSpace.Named.LINEAR_EXTENDED_SRGB),
            AndroidColor.colorSpace(bg.fillColorLong),
        )
        assertEquals(0.8f, AndroidColor.alpha(bg.fillColorLong), 1e-2f)
    }

    @Test
    fun linearGradientBackgroundFillRendersWithoutBorderShape() {
        val grad = BackgroundFill.linear(
            135f,
            floatArrayOf(0f, 1f),
            intArrayOf(0xFFE559FF.toInt(), 0xFFCC1EFF.toInt()),
        )
        host.resources[22] = ByteBuffer.wrap(grad.encode())
        host.resourceKinds[22] = BackgroundFill.KIND

        val s1 = scene(1).also {
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            it.set(vis, 8, NvTables.Visual.BACKGROUND_FILL, 22)
            it.set(vis, 8, NvTables.Visual.BORDER_RADIUS, 18f)
        }
        apply(s1)
        val box = view(s1, 8)
        val bg = box.background as NvBoxViews.ContinuousBoxDrawable
        assertEquals(grad, bg.backgroundFill)
        val bmp = android.graphics.Bitmap.createBitmap(64, 64, android.graphics.Bitmap.Config.ARGB_8888)
        val canvas = android.graphics.Canvas(bmp)
        bg.setBounds(0, 0, 64, 64)
        bg.draw(canvas)
        assertTrue("center pixel must be non-transparent", (bmp.getPixel(32, 32) ushr 24) > 0)

        // Updating gradient resource in place refreshes ContinuousBoxDrawable's BackgroundFill.
        val grad2 = BackgroundFill.linear(
            180f,
            floatArrayOf(0f, 1f),
            intArrayOf(0x1D42FFFF, 0x1128A8FF),
        )
        host.resources[22] = ByteBuffer.wrap(grad2.encode())
        val s2 = scene(2).also {
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            it.set(vis, 8, NvTables.Visual.BACKGROUND_FILL, 22)
            it.set(vis, 8, NvTables.Visual.BORDER_RADIUS, 0f)
            it.dirty = IntArray(0)
            it.dirtyResources.add(22)
        }
        apply(s2)
        assertEquals(grad2, bg.backgroundFill)
    }

    @Test
    fun transparentWideSolidDoesNotFallThroughToOpaqueVisualBackground() {
        val clearWide = BackgroundFill.wideSolid(BackgroundFill.ColorSpace.DISPLAY_P3, 1f, 0f, 0f, 0f)
        host.resources[21] = ByteBuffer.wrap(clearWide.encode())
        host.resourceKinds[21] = BackgroundFill.KIND

        val s = scene(1).also {
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            it.set(vis, 8, NvTables.Visual.BACKGROUND, 0xFF0000FF.toInt())
            it.set(vis, 8, NvTables.Visual.BACKGROUND_FILL, 21)
        }
        apply(s)
        val box = view(s, 8)
        assertNull("transparent WideSolid(a=0) must suppress opaque Visual.background", box.background)
    }

    @Test
    fun typefaceUpdatePreservesFontVariationSettingsAndResetClearsCache() {
        val fv = FontSettings.of(intArrayOf(FontSettings.TAG_WGHT), floatArrayOf(650f))
        host.resources[30] = ByteBuffer.wrap(fv.encode())
        host.resourceKinds[30] = FontSettings.VARIATIONS_KIND

        val s1 = scene(1).also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(typo, 3, NvTables.Typography.FONT_WEIGHT, 400)
            it.set(typo, 3, NvTables.Typography.FONT_VARIATIONS, 30)
        }
        apply(s1)
        val tv = view(s1, 3) as NvTextView
        assertEquals("'wght' 650", tv.fontVariationSettings)

        // Update weight without touching font_variations: setTypeface must not wipe variation settings (#7).
        val s2 = scene(2).also {
            val typo = it.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            it.set(typo, 3, NvTables.Typography.FONT_WEIGHT, 700)
            it.set(typo, 3, NvTables.Typography.FONT_VARIATIONS, 30)
            it.dirty = intArrayOf(3)
        }
        apply(s2)
        assertEquals("'wght' 650", tv.fontVariationSettings)

        // Recycling via resetStyleCache() must clear cached variation settings on the view (#7).
        tv.resetStyleCache()
        assertNull("resetStyleCache clears fontVariationSettings on recycled view", tv.fontVariationSettings)
    }

    @Test
    fun truncatedParagraphPaintsTheCutButTalkBackReadsTheFullText() {
        val run = { text: String, node: Int ->
            io.github.nativeview.host.PackedSceneBuilder.RunSpec.simple(text, node, 0xFF000000.toInt(), 16f, 400)
        }
        val cut = TestScene(frameId = 1, epoch = 11)
            .node(2, 1, 0f, 0f, 120f, 20f)
            .node(3, 2, 0f, 0f, 0f, 0f).inline(3)
            .node(4, 2, 0f, 0f, 0f, 0f).inline(4)
            .paragraph(2, run("Read ", 3), run("the\u2026", 4))
            .truncatedFrom("Read the full article")
        apply(cut)
        val tv = view(cut, 2) as NvTextView
        assertEquals("the view paints the cut", "Read the\u2026", tv.text.toString())
        val info = tv.createAccessibilityNodeInfo()
        assertEquals("TalkBack reads the logical text", "Read the full article", info.text.toString())
        assertNull(info.contentDescription)

        // The text fits again: the painted text is what TalkBack reads, no stale override.
        val fits = TestScene(frameId = 2, epoch = 11)
            .node(2, 1, 0f, 0f, 400f, 20f)
            .node(3, 2, 0f, 0f, 0f, 0f).inline(3)
            .node(4, 2, 0f, 0f, 0f, 0f).inline(4)
            .paragraph(2, run("Read ", 3), run("the full article", 4))
        apply(fits)
        val tv2 = view(fits, 2) as NvTextView
        assertTrue("same view, updated in place", tv2 === tv)
        assertEquals("Read the full article", tv2.text.toString())
        assertNull(tv2.accessibilityText())
        assertEquals("Read the full article", tv2.createAccessibilityNodeInfo().text.toString())
    }

    @Test
    fun multiRunParagraphAppliesPerRunFontVariationsAndResets() {
        val fvA = FontSettings.of(intArrayOf(FontSettings.TAG_WGHT), floatArrayOf(300f))
        val fvB = FontSettings.of(intArrayOf(FontSettings.TAG_WGHT, FontSettings.TAG_OPSZ), floatArrayOf(850f, 24f))
        host.resources[40] = ByteBuffer.wrap(fvA.encode())
        host.resourceKinds[40] = FontSettings.VARIATIONS_KIND
        host.resources[41] = ByteBuffer.wrap(fvB.encode())
        host.resourceKinds[41] = FontSettings.VARIATIONS_KIND

        val s = TestScene(frameId = 1, epoch = 9)
            .node(2, 1, 0f, 0f, 240f, 36f)
            .node(3, 2, 0f, 0f, 0f, 0f).inline(3)
            .node(4, 2, 0f, 0f, 0f, 0f).inline(4)
            .node(5, 2, 0f, 0f, 0f, 0f).inline(5)
            .paragraph(
                2,
                io.github.nativeview.host.PackedSceneBuilder.RunSpec.simple("Base ", 3, 0xFF000000.toInt(), 16f, 400).withFontVariations(40),
                io.github.nativeview.host.PackedSceneBuilder.RunSpec.simple("Bold ", 4, 0xFF000000.toInt(), 16f, 400).withFontVariations(41),
                io.github.nativeview.host.PackedSceneBuilder.RunSpec.simple("Plain", 5, 0xFF000000.toInt(), 16f, 400).withFontVariations(0),
            )
        apply(s)
        val tv = view(s, 2) as TextView
        val sp = tv.text as android.text.Spanned
        val spans = sp.getSpans(0, sp.length, NvTextView.RunMetricSpan::class.java)
        assertEquals(3, spans.size)
        assertEquals("'wght' 300", spans[0].fontVariations)
        assertEquals("'opsz' 24, 'wght' 850", spans[1].fontVariations)
        assertNull("explicit 0 resets inline span fontVariations", spans[2].fontVariations)
    }

    @Test
    fun syncDirtyCoreResourcesPreservesNativeViewOwnedVisualStyle() {
        val tableKey = io.github.nativeview.host.Key64.of("nv.test.native_owned_style")
        val tagField = io.github.nativeview.host.FieldSpec(
            0, 0, 32, io.github.nativeview.host.FieldKind.U32,
            io.github.nativeview.host.OptEncoding.REQUIRED,
            io.github.nativeview.host.FieldSpec.NO_WORD,
            io.github.nativeview.host.FieldSpec.NO_WORD, false,
        )
        val sentinelBg = android.graphics.drawable.ColorDrawable(AndroidColor.MAGENTA)
        val comp = object : NvAndroidNativeViewComponent {
            override fun tableKey() = tableKey
            override fun ownsVisualStyle() = true
            override fun mount(
                context: android.content.Context, nodeId: Int, subtag: Int,
                s: io.github.nativeview.host.SceneReader, table: io.github.nativeview.host.TableReader,
                surface: io.github.nativeview.host.FrameHost, density: Float,
            ): View = View(context).apply {
                background = sentinelBg
                alpha = 0.42f
            }
            override fun sync(
                view: View, nodeId: Int, s: io.github.nativeview.host.SceneReader,
                table: io.github.nativeview.host.TableReader, surface: io.github.nativeview.host.FrameHost,
                density: Float, full: Boolean,
            ) {}
            override fun unmount(view: View, nodeId: Int) {}
            override fun clear() {}
        }
        val r = NvSceneRenderer(context, android.widget.FrameLayout(context), 1f, NvAndroidComponentRegistry().register(comp))
        val p3 = BackgroundFill.wideSolid(BackgroundFill.ColorSpace.DISPLAY_P3, 1f, 0f, 0f, 1f)
        host.resources[50] = ByteBuffer.wrap(p3.encode())
        host.resourceKinds[50] = BackgroundFill.KIND

        val s1 = TestScene(frameId = 1, epoch = 11).node(2, 1, 0f, 0f, 100f, 40f).also {
            val ct = it.table(tableKey, 1)
            it.set(ct, 2, tagField, 1)
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            it.set(vis, 2, NvTables.Visual.BACKGROUND_FILL, 50)
        }
        r.apply(s1.reader(), host)
        val nativeView = r.viewOf(s1.id(2))!!
        assertTrue("mount preserves native-owned background", nativeView.background === sentinelBg)
        assertEquals(0.42f, nativeView.alpha, 1e-4f)

        // Now dirty resource 50 in place without dirtying node 2: syncDirtyCoreResources must preserve ownsVisualStyle (#8).
        val s2 = TestScene(frameId = 2, epoch = 11).node(2, 1, 0f, 0f, 100f, 40f).also {
            val ct = it.table(tableKey, 1)
            it.set(ct, 2, tagField, 1)
            val vis = it.table(NvTables.Visual.KEY, NvTables.Visual.WORDS)
            it.set(vis, 2, NvTables.Visual.BACKGROUND_FILL, 50)
            it.dirty = IntArray(0)
            it.dirtyResources.add(50)
        }
        r.apply(s2.reader(), host)
        assertTrue("syncDirtyCoreResources must not overwrite native-owned background (#8)", nativeView.background === sentinelBg)
        assertEquals("syncDirtyCoreResources must not overwrite native-owned alpha (#8)", 0.42f, nativeView.alpha, 1e-4f)
    }
}
