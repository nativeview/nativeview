package dev.nve.android

import android.graphics.Color as AndroidColor
import android.view.View
import android.widget.TextView
import dev.nve.compose.TestScene
import dev.nve.host.generated.NveTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** `NveSceneRenderer` / `NveViewStyle` paragraph styling and text selection (Robolectric). */
class NveRendererTextStyleTest : RendererTestBase() {
    @Test
    fun singleRunParagraphPreservesInlineStyleAndRtlAlignmentAndMultiTokenFontFamily() {
        // P1-A: Single-run paragraph where inline child overrides root style (red, bold, underline, kern)
        // must render via SpannableStringBuilder rather than falling back to plain root TextView text.
        val s = TestScene(frameId = 1, epoch = 7)
            .node(2, 1, 0f, 0f, 240f, 36f)
            .node(3, 2, 0f, 0f, 0f, 0f).inline(3)
            .paragraph(
                2,
                dev.nve.host.PackedSceneBuilder.RunSpec(
                    "Link", 3, 0xFF0000FF.toInt(), 0, 18f, 3f, 0f, "", 700, 0,
                    0, NveTables.Values.TextDecoration.UNDERLINE, 0, 0,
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
        NveViewStyle.applyParagraphLayout(
            tv, NveTables.Values.TextAlign.START, dev.nve.host.generated.NveRuntimeAbi.BASE_DIR_RTL,
        )
        assertEquals(android.view.Gravity.TOP or android.view.Gravity.RIGHT, tv.gravity)
        NveViewStyle.applyParagraphLayout(
            tv, NveTables.Values.TextAlign.END, dev.nve.host.generated.NveRuntimeAbi.BASE_DIR_RTL,
        )
        assertEquals(android.view.Gravity.TOP or android.view.Gravity.LEFT, tv.gravity)
        val appInfo = tv.context.applicationInfo
        val prevFlags = appInfo.flags
        appInfo.flags = prevFlags or android.content.pm.ApplicationInfo.FLAG_SUPPORTS_RTL
        try {
            val rtlTv = TextView(tv.context)
            NveViewStyle.applyParagraphLayout(
                rtlTv, NveTables.Values.TextAlign.START, dev.nve.host.generated.NveRuntimeAbi.BASE_DIR_RTL,
            )
            layout(rtlTv, 240, 36)
            assertEquals(View.TEXT_DIRECTION_RTL, rtlTv.textDirection)
            assertEquals(View.TEXT_ALIGNMENT_TEXT_START, rtlTv.textAlignment)
            NveViewStyle.applyParagraphLayout(
                rtlTv, NveTables.Values.TextAlign.END, dev.nve.host.generated.NveRuntimeAbi.BASE_DIR_RTL,
            )
            layout(rtlTv, 240, 36)
            assertEquals(View.TEXT_DIRECTION_RTL, rtlTv.textDirection)
            assertEquals(View.TEXT_ALIGNMENT_TEXT_END, rtlTv.textAlignment)
        } finally {
            appInfo.flags = prevFlags
        }

        // P2-B: Multi-token CSS font-family stack falls through uninstalled names to generic families.
        assertEquals(android.graphics.Typeface.MONOSPACE, NveTextMeasurer.baseTypeface("\"JetBrains Mono\", monospace"))
        assertEquals(android.graphics.Typeface.SERIF, NveTextMeasurer.baseTypeface("'NonExistentFont', serif"))
    }

    @Test
    fun userSelectTogglesNativeTextViewSelectionHandlesAndInherits() {
        val s1 = scene(1).also {
            val typo = it.table(NveTables.Typography.KEY, NveTables.Typography.WORDS)
            it.set(typo, 2, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.TEXT)
            it.set(typo, 5, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.NONE)
        }
        apply(s1)
        val title = view(s1, 3) as TextView
        val label = view(s1, 5) as TextView
        assertTrue("node 3 inherits UserSelect.TEXT from column 2", title.isTextSelectable)
        assertTrue("non-pressable selectable TextView keeps isClickable=true for Android selection", title.isClickable)
        assertFalse("node 5 overrides to UserSelect.NONE", label.isTextSelectable)

        // Multi-frame reconcile on a non-pressable selectable text MUST keep isClickable=true.
        val s1b = scene(2).also {
            val typo = it.table(NveTables.Typography.KEY, NveTables.Typography.WORDS)
            it.set(typo, 2, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.TEXT)
            it.set(typo, 5, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.NONE)
            it.dirty = intArrayOf(3)
        }
        apply(s1b)
        assertTrue("reconcile preserves isClickable=true on selectable text", title.isClickable)

        // Pressable TextView transitioning TEXT -> NONE must preserve isClickable=true.
        val s2 = scene(3).also {
            val typo = it.table(NveTables.Typography.KEY, NveTables.Typography.WORDS)
            it.set(typo, 5, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.ALL)
            val inter = it.table(NveTables.Interaction.KEY, NveTables.Interaction.WORDS)
            it.setEvents(inter, 5, NveTables.Interaction.EVENTS_WORD, NveTables.Values.InteractionEventSet.PRESS)
            it.dirty = intArrayOf(3, 5)
        }
        apply(s2)
        assertFalse("node 3 reverts to Auto (not selectable)", title.isTextSelectable)
        assertTrue("node 5 switches to UserSelect.ALL (selectable)", label.isTextSelectable)
        assertTrue("pressable selectable text is clickable", label.isClickable)

        val s3 = scene(4).also {
            val typo = it.table(NveTables.Typography.KEY, NveTables.Typography.WORDS)
            it.set(typo, 5, NveTables.Typography.USER_SELECT, NveTables.Values.UserSelect.NONE)
            val inter = it.table(NveTables.Interaction.KEY, NveTables.Interaction.WORDS)
            it.setEvents(inter, 5, NveTables.Interaction.EVENTS_WORD, NveTables.Values.InteractionEventSet.PRESS)
            it.dirty = intArrayOf(5)
        }
        apply(s3)
        assertFalse("node 5 switches to NONE", label.isTextSelectable)
        assertTrue("pressable node transitioning TEXT -> NONE keeps isClickable=true", label.isClickable)
    }
}
