package io.github.nativeview.compose

import android.content.res.Configuration
import android.provider.Settings
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.test.junit4.createComposeRule
import io.github.nativeview.android.windowWords
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvWindowAppearanceComposeTest {
    @get:Rule val compose = createComposeRule()
    private val context get() = RuntimeEnvironment.getApplication()
    private val host = FakeRuntimeHost(TestScene())
    private val controller = NvSurfaceController(host)
    private val config = mutableStateOf(Configuration(context.resources.configuration).apply {
        uiMode = Configuration.UI_MODE_NIGHT_YES or Configuration.UI_MODE_TYPE_NORMAL
    })

    private fun FakeRuntimeHost.values(event: Int) = hostPushEvents.windowWords(event)

    @Test
    fun activityCanStartBeforeSetContentWithoutAnUnseededFrame() {
        val window = context.createConfigurationContext(config.value)
        val seeded = NvSurfaceController(host, context = window)
        assertEquals(0, host.renderCount)
        assertEquals(listOf(NvRuntimeAbi.COLOR_SCHEME_DARK), host.values(NvAbi.EVENT_WINDOW_COLOR_SCHEME))
        assertEquals(listOf(0), host.values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        seeded.start(NvSource.App("demo.so"))
        assertEquals(1, host.renderCount)
        seeded.close()
    }

    @Test
    @Config(qualifiers = "notnight")
    fun rememberedControllerUsesTheLocalOverrideEvenBeforeTheFirstRender() {
        val initial = mutableListOf<Int>()
        val recording = object : NvRuntimeHost by host {
            override fun render(): Boolean {
                if (host.renderCount == 0) initial.addAll(host.values(NvAbi.EVENT_WINDOW_COLOR_SCHEME))
                return host.render()
            }
        }
        compose.setContent {
            CompositionLocalProvider(LocalConfiguration provides config.value) {
                val remembered = rememberNvSurfaceController(
                    NvSource.App("demo.so"),
                    hostFactory = { _, _, _, _, _ -> recording },
                )
                NvSurface(remembered)
            }
        }
        compose.waitForIdle()
        assertEquals(listOf(NvRuntimeAbi.COLOR_SCHEME_DARK), initial)
        assertEquals(initial, host.values(NvAbi.EVENT_WINDOW_COLOR_SCHEME))
    }

    @Test
    fun localNightModeIsDeliveredOnMountAndOnlyChangesRequestFrames() {
        compose.setContent {
            CompositionLocalProvider(LocalConfiguration provides config.value) { NvSurface(controller) }
        }
        compose.waitForIdle()
        assertEquals(listOf(NvRuntimeAbi.COLOR_SCHEME_DARK), host.values(NvAbi.EVENT_WINDOW_COLOR_SCHEME))
        val before = host.renderCount
        fun setMode(mode: Int) {
            config.value = Configuration(config.value).apply { uiMode = mode }
            compose.waitForIdle()
        }
        setMode(Configuration.UI_MODE_TYPE_CAR or Configuration.UI_MODE_NIGHT_YES)
        assertEquals(before, host.renderCount)
        setMode(Configuration.UI_MODE_NIGHT_UNDEFINED)
        setMode(Configuration.UI_MODE_NIGHT_NO)
        setMode(Configuration.UI_MODE_NIGHT_YES)
        assertEquals(before + 2, host.renderCount)
        assertEquals(
            listOf(NvRuntimeAbi.COLOR_SCHEME_DARK, NvRuntimeAbi.COLOR_SCHEME_LIGHT, NvRuntimeAbi.COLOR_SCHEME_DARK),
            host.values(NvAbi.EVENT_WINDOW_COLOR_SCHEME),
        )
        assertEquals(listOf(0), host.values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
    }

    @Test
    fun contrastTracksTheMountedControllerAndDisposesOnRemoval() {
        val active = mutableStateOf<NvSurfaceController?>(controller)
        val replacement = FakeRuntimeHost(TestScene())
        val resolver = context.contentResolver
        val key = "high_text_contrast_enabled"
        val uri = Settings.Secure.getUriFor(key)
        fun observers() = shadowOf(resolver).getContentObservers(uri).size
        val before = observers()
        Settings.Secure.putInt(resolver, key, 1)
        compose.setContent {
            CompositionLocalProvider(LocalConfiguration provides config.value) {
                active.value?.let { NvSurface(it) }
            }
        }
        compose.waitForIdle()
        assertEquals(listOf(1), host.values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        assertEquals(before + 1, observers())
        compose.runOnIdle { active.value = NvSurfaceController(replacement) }
        compose.waitForIdle()
        assertEquals(before + 1, observers())
        assertEquals(listOf(NvRuntimeAbi.COLOR_SCHEME_DARK), replacement.values(NvAbi.EVENT_WINDOW_COLOR_SCHEME))
        val frames = replacement.renderCount
        compose.runOnIdle {
            Settings.Secure.putInt(resolver, key, 0)
            resolver.notifyChange(uri, null)
        }
        compose.waitForIdle()
        assertEquals(frames + 1, replacement.renderCount)
        assertEquals(listOf(1, 0), replacement.values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        assertEquals(listOf(1), host.values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        compose.runOnIdle { active.value = null }
        compose.waitForIdle()
        assertEquals(before, observers())
        compose.runOnIdle { active.value = controller }
        compose.waitForIdle()
        assertEquals(listOf(1, 0), host.values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
        assertEquals(List(2) { NvRuntimeAbi.COLOR_SCHEME_DARK }, host.values(NvAbi.EVENT_WINDOW_COLOR_SCHEME))
    }

    @Test
    fun sourceChangesAndOnlyAppliedHotPatchesReplayBothTraits() {
        compose.setContent {
            CompositionLocalProvider(LocalConfiguration provides config.value) { NvSurface(controller) }
        }
        compose.runOnIdle {
            controller.start(NvSource.App("demo.so"))
            controller.start(NvSource.App("updated.so", carryState = true))
            host.startStatus = NvRuntimeAbi.STATUS_INVALID_ARG
            controller.start(NvSource.App("missing.so"))
            host.hotPatchChanged = false
            controller.applyHotPatch(byteArrayOf(1))
            assertEquals(List(2) { 0 }, host.values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
            host.hotPatchChanged = true
            controller.applyHotPatch(byteArrayOf(2))
            assertEquals(List(3) { 0 }, host.values(NvAbi.EVENT_WINDOW_HIGH_CONTRAST))
            assertEquals(List(3) { NvRuntimeAbi.COLOR_SCHEME_DARK }, host.values(NvAbi.EVENT_WINDOW_COLOR_SCHEME))
        }
    }
}
