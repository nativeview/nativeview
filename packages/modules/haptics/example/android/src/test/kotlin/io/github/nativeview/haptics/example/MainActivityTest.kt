package io.github.nativeview.haptics.example

import android.content.Context
import android.os.Build
import android.os.Vibrator
import android.view.HapticFeedbackConstants
import android.view.View
import android.widget.Button
import android.widget.CheckBox
import android.widget.Spinner
import android.widget.Switch
import android.widget.TextView
import io.github.nativeview.haptics.AndroidHapticsHost
import io.github.nativeview.hybrid.HapticStyle
import io.github.nativeview.hybrid.ImpactStyle
import io.github.nativeview.hybrid.NotificationHaptic
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [Build.VERSION_CODES.UPSIDE_DOWN_CAKE])
class MainActivityTest {

    private class RecordingHapticView(context: Context) : View(context) {
        val constants = ArrayList<Int>()

        override fun performHapticFeedback(feedbackConstant: Int): Boolean {
            constants.add(feedbackConstant)
            return true
        }
    }

    private fun <T : View> MainActivity.findByTag(tag: String): T {
        @Suppress("UNCHECKED_CAST")
        return window.decorView.findViewWithTag<View>(tag) as T
    }

    @Test
    fun allImpactsNotificationsSelectionAndDeclarativeDispatchThroughAndroidHapticsHost() {
        val activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()
        val recorder = RecordingHapticView(activity)
        activity.host.attachView(ShowcaseController.DEFAULT_SURFACE_TOKEN, recorder)

        val expectedConstants = ArrayList<Int>()

        for (style in ImpactStyle.entries) {
            activity.findByTag<Button>("impact_${style.name}").performClick()
            val mapped = AndroidHapticsHost.viewFeedbackConstant(
                ShowcaseController.prepareStyleFor(style),
                Build.VERSION.SDK_INT,
            )!!
            expectedConstants.add(mapped)
        }

        for (kind in NotificationHaptic.entries) {
            activity.findByTag<Button>("notification_${kind.name}").performClick()
            val mapped = AndroidHapticsHost.viewFeedbackConstant(
                ShowcaseController.prepareStyleFor(kind),
                Build.VERSION.SDK_INT,
            )!!
            expectedConstants.add(mapped)
        }

        activity.findByTag<Button>(MainActivity.TAG_SELECTION).performClick()
        expectedConstants.add(AndroidHapticsHost.HAPTIC_SEGMENT_TICK)

        for (interaction in DeclarativeInteraction.entries) {
            activity.findByTag<Button>("declarative_${interaction.tagKey}").performClick()
            val mapped = AndroidHapticsHost.viewFeedbackConstant(
                interaction.prepareStyle,
                Build.VERSION.SDK_INT,
            )!!
            expectedConstants.add(mapped)
        }

        assertEquals(expectedConstants, recorder.constants)
        assertEquals(5 + 3 + 1 + 6, activity.controller.totalFiredCount)
        assertNull(activity.controller.lastError)

        val logText = activity.findByTag<TextView>(MainActivity.TAG_TRIGGER_LOG).text.toString()
        assertTrue(logText.contains("Impact Rigid"))
        assertTrue(logText.contains("Notify Error"))
        assertTrue(logText.contains("Selection"))
        assertTrue(logText.contains("Scroll Snap"))
        assertTrue(logText.contains("Long Press"))

        val statusText = activity.findByTag<TextView>(MainActivity.TAG_STATUS_SUMMARY).text.toString()
        assertTrue(statusText.contains("Fired: 15"))
    }

    @Test
    fun switchDetentsPrepareMuteAndClearLogUpdateUiAndRespectMute() {
        val activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()
        val recorder = RecordingHapticView(activity)
        activity.host.attachView(ShowcaseController.DEFAULT_SURFACE_TOKEN, recorder)

        // Interactive switch fires toggleOn then toggleOff.
        val sw = activity.findByTag<Switch>(MainActivity.TAG_DECLARATIVE_SWITCH)
        sw.isChecked = true
        sw.isChecked = false
        assertEquals(
            listOf(AndroidHapticsHost.HAPTIC_TOGGLE_ON, AndroidHapticsHost.HAPTIC_TOGGLE_OFF),
            recorder.constants,
        )

        // Snap detent fires selection tick and marks the selected button.
        activity.findByTag<Button>("detent_4").performClick()
        assertEquals(4, activity.controller.selectedDetent)
        assertEquals("[Snap 5]", activity.findByTag<Button>("detent_4").text.toString())
        assertEquals(AndroidHapticsHost.HAPTIC_SEGMENT_TICK, recorder.constants.last())

        // Prepare single selected style and all 12 styles.
        val spinner = activity.findByTag<Spinner>(MainActivity.TAG_PREPARE_SPINNER)
        spinner.setSelection(HapticStyle.entries.indexOf(HapticStyle.LongPress))
        activity.findByTag<Button>(MainActivity.TAG_PREPARE_SELECTED).performClick()
        assertEquals(1, activity.controller.preparedCount)

        activity.findByTag<Button>(MainActivity.TAG_PREPARE_ALL).performClick()
        assertEquals(1 + HapticStyle.entries.size, activity.controller.preparedCount)

        // Enable Mute: tapping triggers logs Muted and does NOT invoke View.performHapticFeedback.
        val beforeMutedCount = recorder.constants.size
        val firedBeforeMute = activity.controller.totalFiredCount
        activity.findByTag<CheckBox>(MainActivity.TAG_MUTE_TOGGLE).isChecked = true
        activity.findByTag<Button>("impact_Heavy").performClick()
        activity.findByTag<Button>(MainActivity.TAG_PREPARE_SELECTED).performClick()

        assertEquals(beforeMutedCount, recorder.constants.size)
        assertEquals(firedBeforeMute, activity.controller.totalFiredCount)
        assertEquals(HapticOutcome.Muted, activity.controller.entries.first().outcome)

        val statusMuted = activity.findByTag<TextView>(MainActivity.TAG_STATUS_SUMMARY).text.toString()
        assertTrue(statusMuted.contains("State: MUTED"))

        // Clear Log resets log readout cleanly.
        activity.findByTag<Button>(MainActivity.TAG_CLEAR_LOG).performClick()
        assertTrue(activity.controller.entries.isEmpty())
        val clearedText = activity.findByTag<TextView>(MainActivity.TAG_TRIGGER_LOG).text.toString()
        assertTrue(clearedText.contains("No haptic triggers yet"))
    }

    @Test
    @Config(sdk = [Build.VERSION_CODES.Q])
    fun api29NotificationFallsBackToRealVibratorService() {
        val activity = Robolectric.buildActivity(MainActivity::class.java).setup().get()
        @Suppress("DEPRECATION")
        val vibrator = activity.getSystemService(Context.VIBRATOR_SERVICE) as Vibrator
        val shadowVibrator = Shadows.shadowOf(vibrator)
        shadowVibrator.setHasVibrator(true)
        assertFalse(shadowVibrator.isVibrating)

        // On API 29, NotificationSuccess has no View constant -> AndroidHapticsHost falls back to Vibrator.
        activity.findByTag<Button>("notification_Success").performClick()
        assertEquals(1, activity.controller.totalFiredCount)
        assertNull(activity.controller.lastError)
        assertTrue(shadowVibrator.isVibrating)

        // ImpactLight on API 29 still maps to KEYBOARD_TAP via View.performHapticFeedback.
        assertEquals(
            HapticFeedbackConstants.KEYBOARD_TAP,
            AndroidHapticsHost.viewFeedbackConstant(HapticStyle.ImpactLight, Build.VERSION_CODES.Q),
        )
    }
}
