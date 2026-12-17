package io.github.nativeview.compose

import io.github.nativeview.modules.button.generated.NvButtonTables
import io.github.nativeview.modules.checkbox.generated.NvCheckboxTables
import io.github.nativeview.modules.date_picker.generated.NvDatePickerTables
import io.github.nativeview.modules.segmented_control.generated.NvSegmentedControlTables
import io.github.nativeview.modules.select.generated.NvSelectTables
import io.github.nativeview.modules.slider.generated.NvSliderTables
import io.github.nativeview.modules.stepper.generated.NvStepperTables
import io.github.nativeview.modules.time_picker.generated.NvTimePickerTables
import io.github.nativeview.modules.toggle.generated.NvToggleTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The table keys the standard pack's Android Views and Compose registries report as the host
 * environment: both realize the same leaves, including every control with an OS-native leaf.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvStandardHostEnvironmentTest {
    private val controlLeaves = listOf(
        NvSelectTables.Select.KEY, NvSegmentedControlTables.SegmentedControl.KEY, NvToggleTables.Toggle.KEY,
        NvCheckboxTables.Checkbox.KEY, NvSliderTables.Slider.KEY, NvStepperTables.Stepper.KEY,
        NvButtonTables.Button.KEY, NvDatePickerTables.DatePicker.KEY, NvTimePickerTables.TimePicker.KEY,
    ).map { it.value() }

    @Test
    fun viewsAndComposeReportTheSameLeavesIncludingEveryNativeControl() {
        val views = NvStandardAndroidComponents.androidRegistry().tableKeys()
        val compose = NvStandardAndroidComponents.composeRegistry().tableKeys()
        assertEquals("keys are unique", views.size, views.toSet().size)
        assertEquals("Views and Compose realize the same tables", views.toSet(), compose.toSet())
        for (key in controlLeaves) assertTrue("control leaf 0x${java.lang.Long.toHexString(key)} reported", key in views)
    }
}
