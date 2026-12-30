package io.github.nativeview.modules.textinput.compose

import android.view.View
import android.view.WindowInsets
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Before
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class KeyboardFocusDeviceTest : KeyboardScenarios() {
    @Before
    fun startWithATouchscreen() {
        InstrumentationRegistry.getInstrumentation().setInTouchMode(true)
    }

    override fun checkIme(view: View, visible: Boolean) {
        super.checkIme(view, visible)
        compose.waitUntil(5_000) {
            compose.runOnUiThread { view.rootWindowInsets?.isVisible(WindowInsets.Type.ime()) == visible }
        }
    }
}
