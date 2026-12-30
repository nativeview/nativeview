package io.github.nativeview.android

import android.app.Activity
import android.content.Context
import android.util.TypedValue
import android.view.View
import android.widget.FrameLayout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertSame
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import java.util.function.ToIntFunction

/** Runs the same window transition against real module views without a backend dependency on modules. */
object ControlAppearance {
    @JvmStatic
    fun accent(context: Context): Int {
        val accent = TypedValue()
        check(context.theme.resolveAttribute(android.R.attr.colorAccent, accent, true))
        return accent.data
    }

    @JvmStatic
    fun assertTheme(context: Context, dark: Boolean) {
        val light = TypedValue()
        check(context.theme.resolveAttribute(android.R.attr.isLightTheme, light, true))
        assertEquals("native surface uses the resolved scheme", !dark, light.data != 0)
    }

    @JvmStatic
    fun attachedRoot(): FrameLayout {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        return FrameLayout(activity).also { activity.setContentView(it) }
    }

    @JvmStatic
    fun assertFollowsNightMode(
        component: NvAndroidNativeViewComponent,
        scene: TestScene,
        index: Int,
        color: ToIntFunction<View>,
    ) {
        RuntimeEnvironment.setQualifiers("+notnight")
        val context = RuntimeEnvironment.getApplication()
        val backend = FakeSurfaceBackend().apply { nextScene = scene }
        val surface = NvAndroidViewSurface(context, 1, backend)
        try {
            surface.registerComponent(component)
            surface.attachApp("demo.so", false)
            backend.sceneChanged = false
            val id = scene.id(index)
            val control = requireNotNull(surface.findNativeViewForNodeId(id))
            val light = color.applyAsInt(control)
            fun change(qualifier: String): Int {
                RuntimeEnvironment.setQualifiers(qualifier)
                surface.dispatchConfigurationChanged(context.resources.configuration)
                assertSame(control, surface.findNativeViewForNodeId(id))
                return color.applyAsInt(control)
            }
            assertNotEquals(light, change("+night"))
            assertEquals(light, change("+notnight"))
        } finally {
            surface.destroy()
        }
    }
}
