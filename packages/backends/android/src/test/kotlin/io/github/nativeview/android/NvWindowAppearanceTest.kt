package io.github.nativeview.android

import android.app.Activity
import android.content.res.Configuration
import android.os.Looper
import android.provider.Settings
import android.widget.FrameLayout
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvWindowAppearanceTest {
    private val backend = FakeSurfaceBackend()
    private val context get() = RuntimeEnvironment.getApplication()

    private fun values(event: Int) = backend.hostEvents.windowWords(event)

    @Test
    @Config(qualifiers = "night")
    fun darkWindowSeedsBothTraitsBeforeTheFirstFrame() {
        val surface = NvAndroidViewSurface(context, 1, backend)
        assertEquals(0, backend.renderCalls)
        assertEquals(listOf(NvRuntimeAbi.COLOR_SCHEME_DARK), values(NvAbi.EVENT_WINDOW_COLOR_SCHEME))
        assertEquals(listOf(0), values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        surface.attachApp("demo.so", false)
        assertEquals(1, backend.renderCalls)
        assertEquals(listOf(NvRuntimeAbi.COLOR_SCHEME_DARK), values(NvAbi.EVENT_WINDOW_COLOR_SCHEME))
        surface.destroy()
    }

    @Test
    @Config(qualifiers = "notnight")
    fun onlyAChangedTraitRequestsAFrame() {
        val surface = NvAndroidViewSurface(context, 1, backend)
        val config = Configuration(context.resources.configuration)
        val baseline = backend.renderCalls
        config.uiMode = Configuration.UI_MODE_TYPE_CAR or Configuration.UI_MODE_NIGHT_YES
        surface.onConfigurationChanged(config)
        surface.onConfigurationChanged(Configuration(config))
        config.orientation = Configuration.ORIENTATION_LANDSCAPE
        config.keyboard = Configuration.KEYBOARD_QWERTY
        surface.onConfigurationChanged(config)
        assertEquals(baseline + 1, backend.renderCalls)
        config.uiMode = Configuration.UI_MODE_NIGHT_UNDEFINED
        surface.onConfigurationChanged(config)
        config.uiMode = Configuration.UI_MODE_NIGHT_NO
        surface.onConfigurationChanged(config)
        assertEquals(baseline + 2, backend.renderCalls)
        assertEquals(
            listOf(NvRuntimeAbi.COLOR_SCHEME_LIGHT, NvRuntimeAbi.COLOR_SCHEME_DARK, NvRuntimeAbi.COLOR_SCHEME_LIGHT),
            values(NvAbi.EVENT_WINDOW_COLOR_SCHEME),
        )
        assertEquals(listOf(0), values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        surface.destroy()
    }

    @Test
    @Config(qualifiers = "night")
    fun replacingAnAppOrPairReplaysTheCurrentTraitsBeforeRendering() {
        val surface = NvAndroidViewSurface(context, 1, backend)
        surface.attachApp("demo.so", false)
        surface.attachAppSymbol("other.so", "nv_other", true)
        surface.detachApp()
        surface.attachApp("demo.so", false)
        surface.pair("ws://localhost", "")
        assertEquals(List(4) { NvRuntimeAbi.COLOR_SCHEME_DARK }, values(NvAbi.EVENT_WINDOW_COLOR_SCHEME))
        assertEquals(List(4) { 0 }, values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        assertEquals(4, backend.renderCalls)
        surface.destroy()
    }

    @Test
    @Config(sdk = [24, 34])
    fun contrastObserverFollowsWindowAttachmentAndIgnoresQueuedNotificationsAfterDetach() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val parent = FrameLayout(activity)
        activity.setContentView(parent)
        val resolver = activity.contentResolver
        val key = "high_text_contrast_enabled"
        val uri = Settings.Secure.getUriFor(key)
        val main = shadowOf(Looper.getMainLooper())
        Settings.Secure.putInt(resolver, key, 1)
        val before = shadowOf(resolver).getContentObservers(uri).size
        val surface = NvAndroidViewSurface(activity, 1, backend)
        parent.addView(surface)
        main.idle()
        assertEquals(listOf(1), values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        assertEquals(before + 1, shadowOf(resolver).getContentObservers(uri).size)
        val renders = backend.renderCalls
        Settings.Secure.putInt(resolver, key, 0)
        resolver.notifyChange(uri, null)
        main.idle()
        assertEquals(listOf(1, 0), values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        assertEquals(renders + 1, backend.renderCalls)
        Settings.Secure.putInt(resolver, key, 1)
        resolver.notifyChange(uri, null)
        parent.removeView(surface)
        main.idle()
        assertEquals(before, shadowOf(resolver).getContentObservers(uri).size)
        assertEquals(listOf(1, 0), values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        parent.addView(surface)
        assertEquals(listOf(1, 0, 1), values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        assertEquals(2, values(NvAbi.EVENT_WINDOW_COLOR_SCHEME).size)
        surface.destroy()
        assertEquals(before, shadowOf(resolver).getContentObservers(uri).size)
        Settings.Secure.putInt(resolver, key, 0)
        main.idle()
        assertEquals(listOf(1, 0, 1), values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
    }
}
