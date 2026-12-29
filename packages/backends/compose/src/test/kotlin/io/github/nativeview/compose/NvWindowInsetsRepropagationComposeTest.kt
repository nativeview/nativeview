package io.github.nativeview.compose

import android.app.Activity
import android.content.res.Configuration
import android.graphics.Insets as AndroidInsets
import android.view.View
import android.view.WindowInsets
import android.view.WindowManager
import android.widget.FrameLayout
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import androidx.lifecycle.compose.LocalLifecycleOwner
import io.github.nativeview.host.WindowEvents
import io.github.nativeview.host.generated.NvAbi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Verifies Compose safe-area bottom inset re-propagation on cold relaunch, `ON_START`/`ON_RESUME`,
 * night-mode (`uiMode`) configuration changes, transient zero insets, and [setPrivacyScreenEnabled].
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvWindowInsetsRepropagationComposeTest {
    @get:Rule
    val composeRule = createComposeRule()

    private class TestLifecycleOwner : LifecycleOwner {
        val registry = LifecycleRegistry(this)
        override val lifecycle: Lifecycle get() = registry
    }

    private fun decodeSafeBottomDp(bytes: ByteArray): Float =
        ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN).getFloat(8)

    @Test
    fun helperRepropagatesFreshAndCachedBottomSafeAreaAndRequestsApplyInsets() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        var currentInsets: WindowInsets? = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, 80, 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, 64))
            .build()
        var rootApplyCalls = 0
        var viewApplyCalls = 0
        val root = object : FrameLayout(activity) {
            override fun requestApplyInsets() {
                rootApplyCalls++
                super.requestApplyInsets()
            }
        }
        val view = object : View(activity) {
            override fun getRootWindowInsets(): WindowInsets? = currentInsets
            override fun getRootView(): View = root
            override fun requestApplyInsets() {
                viewApplyCalls++
                super.requestApplyInsets()
            }
        }
        root.addView(view)
        activity.setContentView(root)

        val bottoms = ArrayList<Float>()
        val publisher = WindowEvents.InsetsPublisher { svc, event, payload ->
            if (svc == NvAbi.SERVICE_WINDOW && event == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS) {
                bottoms.add(decodeSafeBottomDp(payload))
            }
        }
        val cache = FloatArray(5)

        assertTrue(repropagateComposeSafeAreaInsets(view, 2f, publisher, cache))
        assertEquals(listOf(32f), bottoms)
        assertTrue(rootApplyCalls >= 1 && viewApplyCalls >= 1)

        // Second repropagate resets dedup and re-emits 32dp.
        assertTrue(repropagateComposeSafeAreaInsets(view, 2f, publisher, cache))
        assertEquals(listOf(32f, 32f), bottoms)

        // Transient zero insets during night-mode/relaunch transition keep cached 32dp.
        currentInsets = WindowInsets.Builder().build()
        assertTrue(repropagateComposeSafeAreaInsets(view, 2f, publisher, cache))
        assertEquals(listOf(32f, 32f, 32f), bottoms)

        // Null rootWindowInsets also keeps cached 32dp.
        currentInsets = null
        assertTrue(repropagateComposeSafeAreaInsets(view, 2f, publisher, cache))
        assertEquals(listOf(32f, 32f, 32f, 32f), bottoms)

        // Once laid out (immersive fullscreen / Freeform), authoritative zero clears cache and emits 0f.
        view.layout(0, 0, 400, 800)
        currentInsets = WindowInsets.Builder().build()
        assertFalse(repropagateComposeSafeAreaInsets(view, 2f, publisher, cache))
        assertEquals(listOf(32f, 32f, 32f, 32f, 0f), bottoms)
        assertEquals(0f, cache[4], 0.001f)
    }

    @Test
    fun observerRepropagatesBottomSafeAreaOnLifecycleResumeAndNightModeChange() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val navInsets = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), AndroidInsets.of(0, 72, 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), AndroidInsets.of(0, 0, 0, 56))
            .build()
        val hostView = object : View(activity) {
            override fun getRootWindowInsets(): WindowInsets = navInsets
        }
        activity.setContentView(hostView)

        val host = FakeRuntimeHost(TestScene())
        val controller = NvSurfaceController(host)
        val lifecycleOwner = TestLifecycleOwner()
        lifecycleOwner.registry.currentState = Lifecycle.State.CREATED

        val configState = mutableStateOf(
            Configuration(activity.resources.configuration).apply {
                uiMode = (uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or Configuration.UI_MODE_NIGHT_NO
            },
        )

        fun safeAreaBottoms(): List<Float> = host.hostPushEvents
            .filter { it.first == NvAbi.SERVICE_WINDOW && it.second == NvAbi.EVENT_WINDOW_SAFE_AREA_INSETS }
            .map { decodeSafeBottomDp(it.third!!) }

        composeRule.setContent {
            CompositionLocalProvider(
                LocalView provides hostView,
                LocalLifecycleOwner provides lifecycleOwner,
                LocalConfiguration provides configState.value,
            ) {
                NvWindowInsetsObserver(controller)
            }
        }
        composeRule.waitForIdle()

        val initial = safeAreaBottoms()
        assertTrue("initial attach must push non-zero bottom safe-area inset ($initial)", initial.any { it > 0f })
        assertTrue("initial mount must not triple-push safe-area insets ($initial)", initial.size <= 2)
        val expectedBottom = initial.last { it > 0f }

        // Simulate ON_START -> ON_RESUME (relaunch / return from background).
        val beforeResume = initial.size
        composeRule.runOnIdle {
            lifecycleOwner.registry.handleLifecycleEvent(Lifecycle.Event.ON_START)
            lifecycleOwner.registry.handleLifecycleEvent(Lifecycle.Event.ON_RESUME)
        }
        composeRule.waitForIdle()
        val afterResume = safeAreaBottoms()
        assertTrue("ON_START/ON_RESUME must re-propagate bottom safe-area inset", afterResume.size > beforeResume)
        assertEquals(expectedBottom, afterResume.last(), 0.01f)

        // Simulate night-mode configuration change (UI_MODE_NIGHT_NO -> UI_MODE_NIGHT_YES).
        val beforeNight = afterResume.size
        configState.value = Configuration(configState.value).apply {
            uiMode = (uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or Configuration.UI_MODE_NIGHT_YES
        }
        composeRule.waitForIdle()
        val afterNight = safeAreaBottoms()
        assertTrue("night-mode config change must re-propagate bottom safe-area inset", afterNight.size > beforeNight)
        assertEquals(expectedBottom, afterNight.last(), 0.01f)

        // Window focus return (notification shade / split-screen / nav-mode switch) also re-propagates.
        val beforeFocus = afterNight.size
        composeRule.runOnIdle {
            val dispatch = android.view.ViewTreeObserver::class.java
                .getDeclaredMethod("dispatchOnWindowFocusChange", Boolean::class.javaPrimitiveType)
            dispatch.isAccessible = true
            dispatch.invoke(hostView.viewTreeObserver, true)
        }
        composeRule.waitForIdle()
        val afterFocus = safeAreaBottoms()
        assertTrue("window focus return must re-propagate bottom safe-area inset", afterFocus.size > beforeFocus)
        assertEquals(expectedBottom, afterFocus.last(), 0.01f)

        controller.close()
    }

    @Test
    fun composeSetPrivacyScreenEnabledTogglesFlagSecure() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        assertFalse((activity.window.attributes.flags and WindowManager.LayoutParams.FLAG_SECURE) != 0)
        setPrivacyScreenEnabled(activity, true)
        assertTrue((activity.window.attributes.flags and WindowManager.LayoutParams.FLAG_SECURE) != 0)
        setPrivacyScreenEnabled(activity, false)
        assertFalse((activity.window.attributes.flags and WindowManager.LayoutParams.FLAG_SECURE) != 0)
        setPrivacyScreenEnabled(null, true)
    }
}
