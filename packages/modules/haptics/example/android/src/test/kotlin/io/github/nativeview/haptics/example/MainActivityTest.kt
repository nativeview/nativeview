package io.github.nativeview.haptics.example

import android.content.Context
import android.os.Build
import android.os.Bundle
import android.os.Vibrator
import android.view.HapticFeedbackConstants
import android.view.View
import android.widget.AdapterView
import android.widget.Button
import android.widget.CheckBox
import android.widget.Spinner
import android.widget.Switch
import android.widget.TextView
import io.github.nativeview.haptics.AndroidHapticsHost
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.HapticStyle
import io.github.nativeview.hybrid.ImpactStyle
import io.github.nativeview.hybrid.NotificationHaptic
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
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
        assertNull(activity.controller.lastErrorStatus)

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
    fun switchDetentsPrepareMuteAutoPrepareBatchingAndSpinnerFallbackWork() {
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

        // Prepare single selected style and all 12 styles in a single batched render notification.
        val spinner = activity.findByTag<Spinner>(MainActivity.TAG_PREPARE_SPINNER)
        spinner.setSelection(HapticStyle.entries.indexOf(HapticStyle.LongPress))
        activity.findByTag<Button>(MainActivity.TAG_PREPARE_SELECTED).performClick()
        assertEquals(1, activity.controller.preparedCount)

        var changeNotifications = 0
        val originalOnChanged = activity.controller.onChanged
        activity.controller.onChanged = {
            changeNotifications += 1
            originalOnChanged?.invoke()
        }

        activity.findByTag<Button>(MainActivity.TAG_PREPARE_ALL).performClick()
        assertEquals(1 + HapticStyle.entries.size, activity.controller.preparedCount)
        assertEquals("prepareAllStyles must emit a single UI notification", 1, changeNotifications)

        // Auto-prepare prepares + triggers in a single UI notification per user action.
        activity.findByTag<CheckBox>(MainActivity.TAG_AUTO_PREPARE_TOGGLE).isChecked = true
        changeNotifications = 0
        val preparedBefore = activity.controller.preparedCount
        val firedBefore = activity.controller.totalFiredCount
        activity.findByTag<Button>("impact_Medium").performClick()
        assertEquals(preparedBefore + 1, activity.controller.preparedCount)
        assertEquals(firedBefore + 1, activity.controller.totalFiredCount)
        assertEquals("autoPrepare trigger must emit a single UI notification", 1, changeNotifications)
        assertEquals(HapticCategory.Impact, activity.controller.entries[0].category)
        assertEquals(HapticCategory.Prepare, activity.controller.entries[1].category)

        // Spinner INVALID_POSITION fallback never throws IndexOutOfBoundsException.
        spinner.adapter = null
        assertEquals(AdapterView.INVALID_POSITION, spinner.selectedItemPosition)
        val preparedBeforeFallback = activity.controller.preparedCount
        activity.findByTag<Button>(MainActivity.TAG_PREPARE_SELECTED).performClick()
        assertEquals(preparedBeforeFallback + 1, activity.controller.preparedCount)
        assertEquals("Prepare Selection", activity.controller.entries.first().label)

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
    fun api29NotificationFallsBackToRealVibratorAndReportsUnsupportedWhenAbsent() {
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
        assertNull(activity.controller.lastErrorStatus)
        assertTrue(shadowVibrator.isVibrating)

        // ImpactLight on API 29 still maps to KEYBOARD_TAP via View.performHapticFeedback.
        assertEquals(
            HapticFeedbackConstants.KEYBOARD_TAP,
            AndroidHapticsHost.viewFeedbackConstant(HapticStyle.ImpactLight, Build.VERSION_CODES.Q),
        )

        // Without vibrator hardware on API 29, notification records HapticOutcome.Failed with typed UNSUPPORTED status.
        shadowVibrator.setHasVibrator(false)
        activity.findByTag<Button>("notification_Error").performClick()
        assertEquals(1, activity.controller.totalFiredCount)
        assertEquals(
            WireCodec.ModStatus.UNSUPPORTED.code,
            activity.controller.lastErrorStatus,
        )
        assertNotNull(activity.controller.lastError)
        assertTrue(activity.controller.lastError!!.contains("UNSUPPORTED"))
        val latestOutcome = activity.controller.entries.first().outcome
        assertTrue("expected HapticOutcome.Failed, got $latestOutcome", latestOutcome is HapticOutcome.Failed)
    }

    @Test
    fun onDestroyDetachesCallbackAndConfigChangeRestoresToggleStateWithoutSpuriousTrigger() {
        val controller1 = Robolectric.buildActivity(MainActivity::class.java).setup()
        val activity1 = controller1.get()
        val recorder = RecordingHapticView(activity1)
        activity1.host.attachView(ShowcaseController.DEFAULT_SURFACE_TOKEN, recorder)

        activity1.findByTag<Switch>(MainActivity.TAG_DECLARATIVE_SWITCH).isChecked = true
        activity1.findByTag<Button>("detent_4").performClick()
        activity1.findByTag<CheckBox>(MainActivity.TAG_AUTO_PREPARE_TOGGLE).isChecked = true
        activity1.findByTag<CheckBox>(MainActivity.TAG_MUTE_TOGGLE).isChecked = true

        val savedState = Bundle()
        controller1.saveInstanceState(savedState)
        controller1.destroy()
        assertNull("onDestroy must detach controller.onChanged", activity1.controller.onChanged)

        val activity2 = Robolectric.buildActivity(MainActivity::class.java).setup(savedState).get()
        assertTrue(activity2.controller.isMuted)
        assertTrue(activity2.controller.autoPrepare)
        assertTrue(activity2.controller.switchOn)
        assertEquals(4, activity2.controller.selectedDetent)
        assertTrue(activity2.findByTag<CheckBox>(MainActivity.TAG_MUTE_TOGGLE).isChecked)
        assertTrue(activity2.findByTag<CheckBox>(MainActivity.TAG_AUTO_PREPARE_TOGGLE).isChecked)
        assertTrue(activity2.findByTag<Switch>(MainActivity.TAG_DECLARATIVE_SWITCH).isChecked)
        assertEquals("[Snap 5]", activity2.findByTag<Button>("detent_4").text.toString())
        assertEquals("restoring toggle state must not fire spurious haptics", 0, activity2.controller.totalFiredCount)
    }
}
