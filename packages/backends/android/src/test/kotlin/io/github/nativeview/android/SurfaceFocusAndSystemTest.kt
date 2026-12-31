package io.github.nativeview.android

import android.content.res.Configuration
import android.view.KeyEvent
import android.view.View.MeasureSpec
import android.widget.FrameLayout
import android.widget.TextView
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** Robolectric unit tests for focus traversal, memory pressure, reduced motion, and font scale on [NvAndroidViewSurface]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class SurfaceFocusAndSystemTest {
    @Test
    fun tabKeyDelegatesToRendererFocusNodeHonorsNoWrapModalTrapAndDestroyGuard() {
        val context = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend()
        val customKey = Key64.of("nv.test.focus_component")
        var componentFocusCalls = 0
        val comp = object : NvAndroidNativeViewComponent {
            override fun tableKey(): Key64 = customKey
            override fun clear() = Unit
            override fun mount(
                ctx: android.content.Context,
                nodeId: Int,
                subtag: Int,
                scene: io.github.nativeview.host.SceneReader,
                table: io.github.nativeview.host.TableReader,
                host: FrameHost,
                density: Float,
            ): android.view.View = FrameLayout(ctx)
            override fun sync(
                view: android.view.View,
                nodeId: Int,
                scene: io.github.nativeview.host.SceneReader,
                table: io.github.nativeview.host.TableReader,
                host: FrameHost,
                density: Float,
                full: Boolean,
            ) = Unit
            override fun unmount(view: android.view.View, nodeId: Int) = Unit
            override fun focus(view: android.view.View): Boolean {
                componentFocusCalls++
                return true
            }
        }
        val scene = TestScene(frameId = 1L).node(2, 1, 0f, 0f, 120f, 40f)
        val t = scene.table(customKey, 1)
        val tagField = io.github.nativeview.host.FieldSpec(
            0, 0, 32, io.github.nativeview.host.FieldKind.U32,
            io.github.nativeview.host.OptEncoding.REQUIRED,
            io.github.nativeview.host.FieldSpec.NO_WORD,
            io.github.nativeview.host.FieldSpec.NO_WORD, false,
        )
        scene.set(t, 2, tagField, 1).primary(2, 0)
        backend.nextScene = scene
        val view = NvAndroidViewSurface(context, 8, backend)
        view.registerComponent(comp)
        assertTrue(view.render())

        val node2 = scene.id(2)
        // 1. Tab delegates to NvAndroidNativeViewComponent.focus via renderer.focusNode.
        backend.focusTraverseHandler = { _, _, _ -> node2 to 0 }
        assertTrue(view.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)))
        assertEquals(
            NvRuntimeAbi.FOCUS_TRAVERSE_NO_WRAP or NvRuntimeAbi.FOCUS_TRAVERSE_SCROLL_INTO_VIEW,
            backend.lastFocusTraverseFlags,
        )
        assertEquals(1, componentFocusCalls)

        // 2. Boundary exit (target == 0, !trapped) returns false so Android moves focus outside.
        backend.focusTraverseHandler = { _, _, _ -> 0 to 0 }
        assertFalse(view.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)))

        // 3. Modal trap (target == 0, TRAPPED) consumes Tab.
        backend.focusTraverseHandler = { _, _, _ -> 0 to NvRuntimeAbi.FOCUS_TRAVERSE_OUT_TRAPPED }
        assertTrue(view.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)))

        // 3b. Inline focusable node (no dedicated native view) gets virtual focus and feeds its id into next Tab.
        val inlineNodeId = (7 shl 8) or 1
        var seenCurrent = -1
        backend.focusTraverseHandler = { cur, _, _ ->
            seenCurrent = cur
            if (cur == 0) inlineNodeId to 0 else node2 to 0
        }
        assertTrue(view.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)))
        assertEquals(0, seenCurrent)
        assertTrue(view.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)))
        assertEquals(inlineNodeId, seenCurrent)
        assertEquals(2, componentFocusCalls)

        // 4. Destroy triggered during sendKey aborts before focusTraverse.
        val callsBefore = backend.focusTraverseCalls
        backend.onSendHook = { view.destroy() }
        assertFalse(view.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)))
        assertTrue(view.isDestroyed)
        assertEquals(callsBefore, backend.focusTraverseCalls)
    }

    @Test
    fun memoryPressureForwardsToBackendAndComponents() {
        val context = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend()
        val surface = NvAndroidViewSurface(context, 9, backend)
        val received = ArrayList<Int>()
        surface.registerComponent(object : NvAndroidComponent {
            override fun tableKey(): Key64 = Key64.of(0x5044_0001L)
            override fun clear() = Unit
            override fun onMemoryPressure(level: Int) {
                received.add(level)
            }
        })

        // Direct canonical level forwards to both runtime backend and registered components.
        assertEquals(NvRuntimeAbi.STATUS_OK, surface.notifyMemoryPressure(NvAbi.MEMORY_PRESSURE_MODERATE))
        assertEquals(listOf(NvAbi.MEMORY_PRESSURE_MODERATE), backend.memoryPressureLevels)
        assertEquals(listOf(NvAbi.MEMORY_PRESSURE_MODERATE), received)

        // Android ComponentCallbacks2 trim constants map cleanly; below-threshold is ignored.
        assertEquals(NvRuntimeAbi.STATUS_OK, surface.onTrimMemory(0))
        assertEquals(NvRuntimeAbi.STATUS_OK, surface.onTrimMemory(40))
        assertEquals(NvRuntimeAbi.STATUS_OK, surface.onTrimMemory(80))
        assertEquals(
            listOf(
                NvAbi.MEMORY_PRESSURE_MODERATE,
                NvAbi.MEMORY_PRESSURE_BACKGROUND,
                NvAbi.MEMORY_PRESSURE_CRITICAL,
            ),
            backend.memoryPressureLevels,
        )
        assertEquals(backend.memoryPressureLevels, received)

        // Destroyed surface rejects pressure notifications without touching components.
        surface.destroy()
        assertEquals(NvRuntimeAbi.STATUS_INVALID_ARG, surface.notifyMemoryPressure(NvAbi.MEMORY_PRESSURE_CRITICAL))
        assertEquals(3, received.size)
    }

    @Test
    fun nativeControlFocusableWithoutTouchModeReceivesTabFocusNodeAndTalkBackFocusInTouchMode() {
        val activity = Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val customKey = Key64.of("nv.test.touch_mode_native_btn")
        val nativeBtnRef = arrayOfNulls<android.widget.Button>(1)
        val comp = object : NvAndroidNativeViewComponent {
            override fun tableKey(): Key64 = customKey
            override fun clear() {}
            override fun mount(
                context: android.content.Context,
                nodeId: Int,
                subtag: Int,
                scene: io.github.nativeview.host.SceneReader,
                table: io.github.nativeview.host.TableReader,
                host: FrameHost,
                density: Float,
            ): android.view.View {
                val b = android.widget.Button(context)
                b.text = "NativeBtn"
                b.isFocusable = true
                b.isFocusableInTouchMode = false
                nativeBtnRef[0] = b
                return b
            }
            override fun sync(
                view: android.view.View,
                nodeId: Int,
                scene: io.github.nativeview.host.SceneReader,
                table: io.github.nativeview.host.TableReader,
                host: FrameHost,
                density: Float,
                full: Boolean,
            ) {}
            override fun unmount(view: android.view.View, nodeId: Int) {}
        }
        val scene = TestScene(frameId = 1L)
            .node(2, 1, 0f, 0f, 200f, 100f)
            .node(3, 2, 10f, 10f, 120f, 40f)
        val compTable = scene.table(customKey, 1)
        val tagField = io.github.nativeview.host.FieldSpec(
            0, 0, 32, io.github.nativeview.host.FieldKind.U32,
            io.github.nativeview.host.OptEncoding.REQUIRED,
            io.github.nativeview.host.FieldSpec.NO_WORD,
            io.github.nativeview.host.FieldSpec.NO_WORD, false,
        )
        scene.set(compTable, 3, tagField, 1).primary(3, 0)
        val node3 = scene.id(3)
        val backend = FakeSurfaceBackend().apply {
            nextScene = scene
            focusTraverseHandler = { _, _, _ -> node3 to 0 }
        }

        val surface = NvAndroidViewSurface(activity, 11, backend)
        surface.registerComponent(comp)
        activity.setContentView(surface)
        surface.attachApp("/libnv_app.so", false)
        surface.measure(MeasureSpec.makeMeasureSpec(200, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(100, MeasureSpec.EXACTLY))
        surface.layout(0, 0, 200, 100)
        shadowOf(android.os.Looper.getMainLooper()).idle()

        fun enterTouchMode(v: android.view.View) {
            val attachField = android.view.View::class.java.getDeclaredField("mAttachInfo").apply { isAccessible = true }
            val attachInfo = attachField.get(v)!!
            val inTouchField = attachInfo.javaClass.getDeclaredField("mInTouchMode").apply { isAccessible = true }
            inTouchField.setBoolean(attachInfo, true)
        }

        val nativeBtn = nativeBtnRef[0]!!
        assertTrue(nativeBtn.isFocusable)
        assertFalse(nativeBtn.isFocusableInTouchMode)
        enterTouchMode(nativeBtn)
        assertTrue(nativeBtn.isInTouchMode)
        assertFalse("plain requestFocus() fails in touch mode when focusableInTouchMode=false", nativeBtn.requestFocus())

        // Programmatic focusNode & Tab key navigation must succeed via requestFocusFromTouch() fallback.
        assertTrue(surface.renderer().focusNode(node3))
        assertTrue(nativeBtn.hasFocus())
        enterTouchMode(nativeBtn)
        nativeBtn.clearFocus()
        assertFalse(nativeBtn.hasFocus())

        assertTrue(surface.handleKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_TAB)))
        assertTrue(nativeBtn.hasFocus())
        enterTouchMode(nativeBtn)
        nativeBtn.clearFocus()
        assertFalse(nativeBtn.hasFocus())

        // TalkBack ACTION_FOCUS must also focus the native control in touch mode.
        assertTrue(nativeBtn.performAccessibilityAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_FOCUS, null))
        assertTrue(nativeBtn.hasFocus())
        surface.destroy()
    }

    @Test
    fun liveReducedMotionContentObserverUpdatesAndUnregistersCleanly() {
        val activity = Robolectric.buildActivity(android.app.Activity::class.java).setup().get()
        val cr = activity.contentResolver
        val uri = android.provider.Settings.Global.getUriFor(android.provider.Settings.Global.ANIMATOR_DURATION_SCALE)
        android.provider.Settings.Global.putFloat(cr, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
        val backend = FakeSurfaceBackend()
        val surface = NvAndroidViewSurface(activity, 1, backend)
        activity.setContentView(surface)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(false, backend.reducedMotionHistory.last())

        android.provider.Settings.Global.putFloat(cr, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 0f)
        cr.notifyChange(uri, null)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(true, backend.reducedMotionHistory.last())

        android.provider.Settings.Global.putFloat(cr, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
        cr.notifyChange(uri, null)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals(false, backend.reducedMotionHistory.last())

        val countBeforeDestroy = backend.reducedMotionHistory.size
        surface.destroy()
        android.provider.Settings.Global.putFloat(cr, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 0f)
        cr.notifyChange(uri, null)
        shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals("observer must unregister on destroy", countBeforeDestroy, backend.reducedMotionHistory.size)
        android.provider.Settings.Global.putFloat(cr, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
    }

    @Test
    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    fun liveFontScaleAndMemoryPressureInvalidateTextCachesInputsAndTopLayerModals() {
        val context = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend()
        val surface = NvAndroidViewSurface(context, 14, backend)
        var textInputSyncCalls = 0
        val inputKey = Key64.of("nv.test.font_scale_input")
        surface.registerComponent(object : NvAndroidNativeViewComponent {
            override fun tableKey(): Key64 = inputKey
            override fun watchesTypography(): Boolean = true
            override fun clear() = Unit
            override fun mount(
                ctx: android.content.Context, nodeId: Int, subtag: Int,
                scene: io.github.nativeview.host.SceneReader, table: io.github.nativeview.host.TableReader,
                host: FrameHost, density: Float,
            ): android.view.View = android.widget.EditText(ctx)
            override fun sync(
                view: android.view.View, nodeId: Int,
                scene: io.github.nativeview.host.SceneReader, table: io.github.nativeview.host.TableReader,
                host: FrameHost, density: Float, full: Boolean,
            ) { textInputSyncCalls++ }
            override fun unmount(view: android.view.View, nodeId: Int) = Unit
        })

        // Mount text, text input, and an open top-layer modal containing text.
        val scene = TestScene(capacity = 8, frameId = 1L)
            .node(1, 0, 0f, 0f, 360f, 640f)
            .node(2, 1, 10f, 10f, 120f, 32f)
            .node(3, 1, 10f, 50f, 200f, 40f)
            .node(4, 1, 20f, 100f, 240f, 140f)
            .node(5, 4, 30f, 120f, 160f, 32f)
        val txt = scene.table(NvTables.Text.KEY, NvTables.Text.WORDS)
        scene.set(txt, 2, NvTables.Text.TEXT, "Body copy")
            .set(txt, 5, NvTables.Text.TEXT, "Modal title")
        val inp = scene.table(inputKey, 1)
        val tagField = io.github.nativeview.host.FieldSpec(
            0, 0, 32, io.github.nativeview.host.FieldKind.U32,
            io.github.nativeview.host.OptEncoding.REQUIRED,
            io.github.nativeview.host.FieldSpec.NO_WORD,
            io.github.nativeview.host.FieldSpec.NO_WORD, false,
        )
        scene.set(inp, 3, tagField, 1).primary(3, 1)
        scene.overlay(4, 20f, 100f, 240f, 140f, NvRuntimeAbi.OVERLAY_FLAG_MODAL, 1)
            .facts(closeTarget = 4, topmostModal = 4)
        backend.nextScene = scene
        assertTrue(surface.render())

        // Populate measurer cache & handoff, then verify memory pressure clears caches & pinned layouts.
        val measurer = surface.textMeasurer()
        val out = FloatArray(2)
        measurer.measure("Body copy", 16f, 400, 120f, out)
        measurer.measure("Modal title", 16f, 400, 160f, out)
        assertTrue(measurer.measureCacheSize() >= 2)
        val epochBeforeTrim = measurer.cacheEpoch()
        surface.notifyMemoryPressure(NvAbi.MEMORY_PRESSURE_MODERATE)
        assertEquals("memory pressure clears NvTextMeasurer cache", 0, measurer.measureCacheSize())
        assertTrue(measurer.cacheEpoch() > epochBeforeTrim)

        // Repopulate cache and capture 1.0x measured text metrics + rendered TextView size before fontScale change.
        val metrics1x = FloatArray(2)
        measurer.measure("Body copy", 16f, 400, 240f, metrics1x)
        assertEquals(1, measurer.measureCacheSize())
        val bodyTv = surface.findNativeViewForNodeId(scene.id(2)) as TextView
        val textSize1x = bodyTv.textSize
        val syncsBefore = textInputSyncCalls
        val rendersBefore = backend.renderCalls
        val epochBeforeScale = measurer.cacheEpoch()
        val cfg = Configuration(context.resources.configuration).apply { fontScale = 1.5f }
        surface.onConfigurationChanged(cfg)

        assertEquals("live fontScale change flushes stale text measurement cache", 0, measurer.measureCacheSize())
        assertTrue("cacheEpoch advances on live fontScale change", measurer.cacheEpoch() > epochBeforeScale)
        // OS text scale propagates to the app via `EVENT_WINDOW_TEXT_SCALE` (`TextScale`) while
        // the backend stays at 1.0x logical dp to prevent double-scaling.
        assertEquals(1.0f, measurer.fontScale(), 1e-4f)
        val pushedScales = backend.hostEvents.windowFloats(NvAbi.EVENT_WINDOW_TEXT_SCALE)
        assertTrue("EVENT_WINDOW_TEXT_SCALE pushed on config change: $pushedScales", pushedScales.size >= 2)
        assertTrue("pushed text scale grows above 1.0: ${pushedScales.last()}", pushedScales.last() > 1.3f)
        assertTrue("backend.render() triggered on fontScale change", backend.renderCalls > rendersBefore)
        assertTrue("mounted text input re-synced on fontScale change", textInputSyncCalls > syncsBefore)
        assertEquals(
            "mounted TextView textSize stays 1.0x scene dp (no backend double-scaling)",
            textSize1x,
            bodyTv.textSize,
            1e-3f,
        )
        val metricsAfter = FloatArray(2)
        measurer.measure("Body copy", 16f, 400, 240f, metricsAfter)
        assertEquals("measurer stays 1.0x for fixed scene fontSize", metrics1x[0], metricsAfter[0], 1e-3f)
        assertNotNull("top-layer modal remains mounted and re-placed", surface.findNativeViewForNodeId(scene.id(4)))
        assertNotNull("text inside top-layer modal remains mounted", surface.findNativeViewForNodeId(scene.id(5)))
        surface.destroy()
    }
}
