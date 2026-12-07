package io.github.nativeview.android

import android.graphics.Color as AndroidColor
import android.graphics.ColorSpace as AndroidColorSpace
import android.view.View
import android.widget.TextView
import io.github.nativeview.host.BackgroundFill
import io.github.nativeview.host.FontVariations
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
                    0, NvTables.Values.TextDecoration.UNDERLINE, 0, 0,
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
        NvViewStyle.applyParagraphLayout(
            tv, NvTables.Values.TextAlign.START, io.github.nativeview.host.generated.NvRuntimeAbi.BASE_DIR_RTL,
        )
        assertEquals(android.view.Gravity.TOP or android.view.Gravity.RIGHT, tv.gravity)
        NvViewStyle.applyParagraphLayout(
            tv, NvTables.Values.TextAlign.END, io.github.nativeview.host.generated.NvRuntimeAbi.BASE_DIR_RTL,
        )
        assertEquals(android.view.Gravity.TOP or android.view.Gravity.LEFT, tv.gravity)
        val appInfo = tv.context.applicationInfo
        val prevFlags = appInfo.flags
        appInfo.flags = prevFlags or android.content.pm.ApplicationInfo.FLAG_SUPPORTS_RTL
        try {
            val rtlTv = TextView(tv.context)
            NvViewStyle.applyParagraphLayout(
                rtlTv, NvTables.Values.TextAlign.START, io.github.nativeview.host.generated.NvRuntimeAbi.BASE_DIR_RTL,
            )
            layout(rtlTv, 240, 36)
            assertEquals(View.TEXT_DIRECTION_RTL, rtlTv.textDirection)
            assertEquals(View.TEXT_ALIGNMENT_TEXT_START, rtlTv.textAlignment)
            NvViewStyle.applyParagraphLayout(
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
        val fv1 = FontVariations.of(
            intArrayOf(FontVariations.TAG_WGHT, FontVariations.TAG_OPSZ),
            floatArrayOf(650f, 24f),
        )
        host.resources[10] = ByteBuffer.wrap(fv1.encode())
        host.resourceKinds[10] = FontVariations.KIND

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
        val fv2 = FontVariations.of(intArrayOf(FontVariations.TAG_WGHT), floatArrayOf(800f))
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
}
