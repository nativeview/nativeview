package io.github.nativeview.android

import android.app.Activity
import android.app.UiModeManager
import android.content.res.Configuration
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.widget.FrameLayout
import io.github.nativeview.host.SurfaceRenderQueue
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
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadow.api.Shadow
import org.robolectric.shadows.ShadowUIModeManager
import java.time.Duration
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvWindowAppearanceTest {
    private val backend = FakeSurfaceBackend()
    private val context get() = RuntimeEnvironment.getApplication()

    private fun values(event: Int) = backend.hostEvents.windowWords(event)
    private fun floats(event: Int) = backend.hostEvents.windowFloats(event)

    @Test
    @Config(qualifiers = "night")
    fun darkWindowSeedsBothTraitsBeforeTheFirstFrame() {
        val surface = NvAndroidViewSurface(context, 1, backend)
        assertEquals(0, backend.renderCalls)
        assertEquals(listOf(NvRuntimeAbi.COLOR_SCHEME_DARK), values(NvAbi.EVENT_WINDOW_COLOR_SCHEME))
        assertEquals(listOf(0), values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        assertEquals(listOf(1f), floats(NvAbi.EVENT_WINDOW_TEXT_SCALE))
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
    fun reattachingAnUnchangedWindowDoesNotRenderAgain() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val parent = FrameLayout(activity)
        activity.setContentView(parent)
        val surface = NvAndroidViewSurface(activity, 1, backend)
        parent.addView(surface)
        val renders = backend.renderCalls
        parent.removeView(surface)
        parent.addView(surface)
        assertEquals(renders, backend.renderCalls)
        surface.destroy()
    }

    @Test
    fun queuedWakeSurvivesRapidWindowReplacementAndLaterWakesStillRun() {
        exerciseDetach(null)
    }

    @Test
    fun pendingTimerResumesOnAnUnchangedWindow() {
        exerciseDetach(NvRuntimeAbi.TICK_DEMAND_AFTER_MS)
    }

    @Test
    fun pendingAnimationResumesOnAnUnchangedWindow() {
        exerciseDetach(NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME)
    }

    private fun exerciseDetach(demand: Int?) {
        val root = ControlAppearance.attachedRoot()
        val looper = shadowOf(Looper.getMainLooper())
        val main = Handler(Looper.getMainLooper())
        val queue = SurfaceRenderQueue(main::post, NvAndroidFrameScheduler(main)) { backend.render() }
        val paced = object : SurfaceBackend by backend {
            override fun pauseRendering() = queue.pause()
            override fun resumeRendering() = queue.resume()
        }
        val surface = NvAndroidViewSurface(root.context, 1, main, paced, NvAndroidComponentRegistry())
        root.addView(surface)
        looper.idle()
        try {
            repeat(8) {
                val start = backend.renderCalls
                if (demand == null) queue.wake() else queue.schedule(demand, 50)
                root.removeView(surface)
                looper.idleFor(Duration.ofMillis(100))
                assertEquals(start, backend.renderCalls)
                root.addView(surface)
                looper.idle()
                assertEquals("one recovery tick", start + 1, backend.renderCalls)
                queue.wake()
                queue.wake()
                looper.idle()
                assertEquals("next wake", start + 2, backend.renderCalls)
            }
        } finally {
            surface.destroy()
        }
    }

    @Implements(UiModeManager::class, minSdk = 34)
    class ContrastSettings : ShadowUIModeManager() {
        val listeners = mutableMapOf<UiModeManager.ContrastChangeListener, Executor>()
        private var value = 0f

        @Implementation fun getContrast() = value
        @Implementation fun addContrastChangeListener(executor: Executor, listener: UiModeManager.ContrastChangeListener) {
            listeners[listener] = executor
        }
        @Implementation fun removeContrastChangeListener(listener: UiModeManager.ContrastChangeListener) {
            listeners.remove(listener)
        }

        fun change(next: Float) {
            value = next
            listeners.forEach { (listener, executor) -> executor.execute { listener.onContrastChanged(next) } }
            shadowOf(Looper.getMainLooper()).idle()
        }
    }

    @Test
    @Config(sdk = [34], shadows = [ContrastSettings::class])
    fun highColourContrastAndHighTextContrastAreIndependentAndDeduplicated() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val parent = FrameLayout(activity)
        activity.setContentView(parent)
        val settings = Shadow.extract<ContrastSettings>(activity.getSystemService(UiModeManager::class.java))
        val before = settings.listeners.size
        val key = "high_text_contrast_enabled"
        fun text(value: Int) {
            Settings.Secure.putInt(activity.contentResolver, key, value)
            activity.contentResolver.notifyChange(Settings.Secure.getUriFor(key), null)
            shadowOf(Looper.getMainLooper()).idle()
        }
        text(0)
        settings.change(0.5f)
        val surface = NvAndroidViewSurface(activity, 1, backend)
        parent.addView(surface)
        assertEquals(listOf(1), values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        assertEquals(before + 1, settings.listeners.size)
        settings.change(0.49f)
        text(1)
        settings.change(1f)
        text(0)
        assertEquals(listOf(1, 0, 1), values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        settings.change(-1f)
        assertEquals(listOf(1, 0, 1, 0), values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        parent.removeView(surface)
        assertEquals(before, settings.listeners.size)
        settings.change(1f)
        assertEquals(listOf(1, 0, 1, 0), values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        parent.addView(surface)
        assertEquals(listOf(1, 0, 1, 0, 1), values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        surface.destroy()
        assertEquals(before, settings.listeners.size)
    }

    @Test
    fun configurationSampleBetweenQueuedContrastChangesCannotLeaveTheWrongContrast() {
        val root = ControlAppearance.attachedRoot()
        val key = "high_text_contrast_enabled"
        val resolver = root.context.contentResolver
        Settings.Secure.putInt(resolver, key, 0)
        val surface = NvAndroidViewSurface(root.context, 1, backend)
        root.addView(surface)
        Settings.Secure.putInt(resolver, key, 1)
        surface.dispatchConfigurationChanged(root.resources.configuration)
        Settings.Secure.putInt(resolver, key, 0)
        resolver.notifyChange(Settings.Secure.getUriFor(key), null)
        shadowOf(Looper.getMainLooper()).idle()
        assertEquals(listOf(0, 1, 0), values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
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
        assertEquals(1, values(NvAbi.EVENT_WINDOW_COLOR_SCHEME).size)
        surface.destroy()
        assertEquals(before, shadowOf(resolver).getContentObservers(uri).size)
        Settings.Secure.putInt(resolver, key, 0)
        main.idle()
        assertEquals(listOf(1, 0, 1), values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
    }
}
