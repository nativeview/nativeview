package io.github.nativeview.textinput.example

import io.github.nativeview.host.Rgba
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Typeface
import android.text.InputType
import android.text.method.PasswordTransformationMethod
import android.text.style.BackgroundColorSpan
import android.text.style.ForegroundColorSpan
import android.text.style.StrikethroughSpan
import android.text.style.StyleSpan
import android.text.style.TypefaceSpan
import android.text.style.UnderlineSpan
import android.view.View
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import io.github.nativeview.modules.textinput.NvTextInputSpans
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import kotlin.math.roundToInt

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class MainActivityTest {
    private fun captureStagePixels(activity: MainActivity, w: Int = 360, h: Int = 148): IntArray {
        val stage = activity.stageContainer
        stage.measure(
            View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
        )
        stage.layout(0, 0, w, h)
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        try {
            stage.draw(Canvas(bmp))
            val pixels = IntArray(w * h)
            bmp.getPixels(pixels, 0, w, 0, 0, w, h)
            return pixels
        } finally {
            bmp.recycle()
        }
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun activityExercisesAllFivePresetsSpansTogglesControlledResetAndTelemetry() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity = controller.get()

        // 1. Plain Text preset mounts real NvEditText with initial value, placeholder, autofill, and renders cleanly.
        val edit: EditText = checkNotNull(activity.stageHost.editText())
        assertEquals("Ada Lovelace", edit.text.toString())
        assertEquals("Enter full name", edit.hint.toString())
        assertEquals(0, activity.state.changeCount)
        assertEquals(0, activity.state.submitCount)
        assertEquals(listOf(View.AUTOFILL_HINT_NAME), edit.autofillHints?.toList())
        assertTrue((edit.inputType and InputType.TYPE_TEXT_FLAG_CAP_WORDS) != 0)
        assertEquals(0, edit.inputType and InputType.TYPE_TEXT_FLAG_MULTI_LINE)
        val initialPixels = captureStagePixels(activity)
        val distinctInitialColors = HashSet<Int>(initialPixels.size / 16)
        for (px in initialPixels) distinctInitialColors.add(px)
        assertTrue(
            "initial stage draw must paint non-uniform pixels (backdrop, border, text), found ${distinctInitialColors.size} distinct color(s)",
            distinctInitialColors.size >= 4,
        )

        // 2. Real EditText typing emits Change and IME action emits Submit via EventRingWriter -> FrameHost.send.
        edit.setText("Ada Byron")
        assertEquals(1, activity.state.changeCount)
        assertEquals("Ada Byron", activity.state.value)
        assertEquals("Ada Byron", edit.text.toString())
        assertTrue(activity.telemetryText.text.toString().contains("Changes: 1"))

        edit.onEditorAction(EditorInfo.IME_ACTION_DONE)
        assertEquals(1, activity.state.submitCount)
        assertEquals("Ada Byron", activity.state.lastSubmitted)
        assertTrue(activity.telemetryText.text.toString().contains("Submits: 1"))

        // 3. Email preset applies TYPE_TEXT_VARIATION_EMAIL_ADDRESS and email autofill hint.
        activity.presetButtons[FieldPreset.Email]!!.performClick()
        assertEquals("ada@nativeview.dev", edit.text.toString())
        assertEquals("name@example.com", edit.hint.toString())
        assertEquals(
            InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
            edit.inputType and InputType.TYPE_MASK_VARIATION,
        )
        assertEquals(listOf(View.AUTOFILL_HINT_EMAIL_ADDRESS), edit.autofillHints?.toList())
        assertEquals("preset switch must not emit spurious Change", 1, activity.state.changeCount)

        // 4. Password preset (secure=true, multiline=true) proves TYPE_TEXT_VARIATION_PASSWORD,
        //    single-line enforcement, IME_ACTION_DONE, and strict span suppression.
        activity.presetButtons[FieldPreset.Password]!!.performClick()
        assertTrue(activity.state.secure)
        assertTrue(activity.state.multiline)
        assertFalse(activity.state.isEffectiveMultiline)
        assertEquals("hunter2-secret", edit.text.toString())
        assertEquals(
            InputType.TYPE_TEXT_VARIATION_PASSWORD,
            edit.inputType and InputType.TYPE_MASK_VARIATION,
        )
        assertEquals(
            "password field with multiline=true must stay single-line",
            0,
            edit.inputType and InputType.TYPE_TEXT_FLAG_MULTI_LINE,
        )
        assertEquals(
            EditorInfo.IME_ACTION_DONE,
            edit.imeOptions and EditorInfo.IME_MASK_ACTION,
        )
        assertTrue(edit.transformationMethod is PasswordTransformationMethod)
        assertTrue(
            "password autofill hint must include AUTOFILL_HINT_PASSWORD",
            edit.autofillHints?.contains(View.AUTOFILL_HINT_PASSWORD) == true,
        )
        // Even with Styled Spans toggled ON during Password preset, zero visual spans attach.
        activity.spansButton.performClick()
        assertTrue(activity.state.enableSpans)
        val pwEditable = checkNotNull(edit.text)
        assertEquals(0, pwEditable.getSpans(0, pwEditable.length, ForegroundColorSpan::class.java).size)
        assertEquals(0, pwEditable.getSpans(0, pwEditable.length, BackgroundColorSpan::class.java).size)

        // 5. Multiline preset sets TYPE_TEXT_FLAG_MULTI_LINE and IME_ACTION_NONE.
        activity.presetButtons[FieldPreset.Multiline]!!.performClick()
        assertTrue(activity.state.isEffectiveMultiline)
        assertTrue(edit.text.toString().contains("\n"))
        assertTrue((edit.inputType and InputType.TYPE_TEXT_FLAG_MULTI_LINE) != 0)
        assertEquals(EditorInfo.IME_ACTION_NONE, edit.imeOptions and EditorInfo.IME_MASK_ACTION)

        // 6. Styled Spans preset attaches all 4 canonical token spans (color, background, bold,
        //    italic, underline, strikethrough, monospace) and renders cleanly.
        activity.presetButtons[FieldPreset.StyledSpans]!!.performClick()
        val spanText = "deploy nv.text_input @urgent old_api"
        assertEquals(spanText, edit.text.toString())
        val ed = checkNotNull(edit.text)

        val fgs = ed.getSpans(0, ed.length, ForegroundColorSpan::class.java)
        assertEquals("4 canonical tokens each attach ForegroundColorSpan", 4, fgs.size)
        val deployFg = fgs.first { ed.getSpanStart(it) == 0 && ed.getSpanEnd(it) == "deploy".length }
        assertEquals(NvTextInputSpans.rgbaToArgb(Rgba.pack(56, 189, 248, 255)), deployFg.foregroundColor)

        val bgs = ed.getSpans(0, ed.length, BackgroundColorSpan::class.java)
        assertEquals("nv.text_input attaches BackgroundColorSpan", 1, bgs.size)
        val tokenStart = spanText.indexOf("nv.text_input")
        assertEquals(tokenStart, ed.getSpanStart(bgs[0]))
        assertEquals(tokenStart + "nv.text_input".length, ed.getSpanEnd(bgs[0]))

        val styles = ed.getSpans(0, ed.length, StyleSpan::class.java)
        assertTrue("deploy attaches BOLD StyleSpan", styles.any { it.style == Typeface.BOLD })
        assertTrue("@urgent attaches ITALIC StyleSpan", styles.any { it.style == Typeface.ITALIC })

        val underlines = ed.getSpans(0, ed.length, UnderlineSpan::class.java)
        assertEquals("@urgent attaches UnderlineSpan", 1, underlines.size)
        assertEquals(spanText.indexOf("@urgent"), ed.getSpanStart(underlines[0]))

        val strikes = ed.getSpans(0, ed.length, StrikethroughSpan::class.java)
        assertEquals("old_api attaches StrikethroughSpan", 1, strikes.size)
        assertEquals(spanText.indexOf("old_api"), ed.getSpanStart(strikes[0]))

        val monos = ed.getSpans(0, ed.length, TypefaceSpan::class.java)
        assertEquals("nv.text_input attaches monospace TypefaceSpan", 1, monos.size)
        assertEquals("monospace", monos[0].family)

        val spansOnPixels = captureStagePixels(activity)

        // Toggling Styled Spans OFF removes all applied spans and visibly changes rendered pixels.
        activity.spansButton.performClick()
        assertFalse(activity.state.enableSpans)
        assertEquals(0, ed.getSpans(0, ed.length, ForegroundColorSpan::class.java).size)
        assertEquals(0, ed.getSpans(0, ed.length, BackgroundColorSpan::class.java).size)
        assertEquals(0, ed.getSpans(0, ed.length, StrikethroughSpan::class.java).size)

        val spansOffPixels = captureStagePixels(activity)
        var differingPixels = 0
        for (i in spansOnPixels.indices) {
            if (spansOnPixels[i] != spansOffPixels[i]) differingPixels++
        }
        assertTrue(
            "StyledSpans enableSpans=true vs false must produce distinct rendered pixels (diff=$differingPixels)",
            differingPixels > 20,
        )

        // 7. Read Only toggle clears and restores keyListener.
        activity.readOnlyButton.performClick()
        assertTrue(activity.state.readOnly)
        assertNull("Read Only clears EditText keyListener", edit.keyListener)
        activity.readOnlyButton.performClick()
        assertFalse(activity.state.readOnly)
        assertNotNull("clearing Read Only restores keyListener", edit.keyListener)

        // 8. Controlled Clear and Reset bump valueGen without emitting spurious Change events.
        val changesBeforeClear = activity.state.changeCount
        val genBeforeClear = activity.state.valueGen
        activity.clearButton.performClick()
        assertEquals("", edit.text.toString())
        assertEquals("", activity.state.value)
        assertEquals(genBeforeClear + 1, activity.state.valueGen)
        assertEquals("controlled Clear must not emit spurious Change", changesBeforeClear, activity.state.changeCount)

        activity.resetButton.performClick()
        assertEquals(FieldPreset.StyledSpans.initialValue, edit.text.toString())
        assertEquals(genBeforeClear + 2, activity.state.valueGen)
        assertEquals("controlled Reset must not emit spurious Change", changesBeforeClear, activity.state.changeCount)

        // 9. Stage resize updates both ROOT_INDEX and PRIMARY_INDEX dimensions via S_MOVED.
        val density = activity.stageHost.density
        val resizedWDp = 600f
        val resizedHDp = 220f
        val resizedW = (resizedWDp * density).roundToInt()
        val resizedH = (resizedHDp * density).roundToInt()
        activity.stageHost.apply(activity.state, resizedWDp, resizedHDp)
        val resizedScene = checkNotNull(activity.stageHost.lastScene)
        val rootIdx = resizedScene.resolve(StageHost.ROOT_NODE_ID)
        val primaryIdx = resizedScene.resolve(StageHost.PRIMARY_NODE_ID)
        assertEquals("S_MOVED must include both ROOT_INDEX and PRIMARY_INDEX", 2, resizedScene.movedCount())
        assertEquals(rootIdx, resizedScene.movedIndex(0))
        assertEquals(primaryIdx, resizedScene.movedIndex(1))
        assertEquals("ROOT_INDEX width must update on stage resize", resizedWDp, resizedScene.width(rootIdx), 0.5f)
        assertEquals("ROOT_INDEX height must update on stage resize", resizedHDp, resizedScene.height(rootIdx), 0.5f)
        assertEquals("PRIMARY_INDEX width must update on stage resize", resizedWDp - 24f, resizedScene.width(primaryIdx), 0.5f)
        val expectedFieldW = ((resizedWDp - 24f) * density).roundToInt()
        assertEquals("live EditText width must update on stage resize", expectedFieldW, edit.layoutParams.width)
        val resizedPixels = captureStagePixels(activity, resizedW, resizedH)
        val rightHalfColors = HashSet<Int>()
        for (y in 0 until resizedH) {
            for (x in (400 * density).roundToInt() until resizedW) {
                rightHalfColors.add(resizedPixels[y * resizedW + x])
            }
        }
        assertTrue(
            "resized stage must paint input surface/border beyond original 360dp width",
            rightHalfColors.size >= 3,
        )

        // 10. Teardown cleans renderer and component cleanly.
        controller.destroy()
        assertTrue(activity.stageHost.isDisposed)
    }
}
