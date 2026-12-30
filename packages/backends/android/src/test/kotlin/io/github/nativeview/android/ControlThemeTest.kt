package io.github.nativeview.android

import android.view.ContextThemeWrapper
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [24, 28, 29, 34, 35])
class ControlThemeTest {
    @Test
    fun preservesTheMatchingHostThemeAndOnlyWrapsTheOppositePolarity() {
        for (dark in listOf(false, true)) {
            val theme = if (dark) android.R.style.Theme_DeviceDefault else android.R.style.Theme_DeviceDefault_Light
            val host = ContextThemeWrapper(RuntimeEnvironment.getApplication(), theme)
            assertSame(host, NvControlViews.materialContext(host, dark))
            val opposite = NvControlViews.materialContext(host, !dark)
            assertNotSame(host, opposite)
            assertSame(opposite, NvControlViews.materialContext(opposite, !dark))
            assertSame(host, NvControlViews.materialContext(host, dark))
        }
    }
}
