package io.github.nativeview.modules.context_menu.compose

import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvResourceLookup
import io.github.nativeview.compose.NvRuntimeHost
import io.github.nativeview.compose.NvSceneCapture
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.compose.NvSurfaceController
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.context_menu.ContextMenuModel
import io.github.nativeview.modules.context_menu.generated.NvContextMenuTables.ContextMenu
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.lang.reflect.Proxy

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "notnight")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class MenuAppearanceTest {
    @get:Rule val compose = createComposeRule()

    private fun textColor(label: String): Color {
        val layouts = mutableListOf<TextLayoutResult>()
        compose.onNodeWithText(label, useUnmergedTree = true)
            .performSemanticsAction(SemanticsActions.GetTextLayoutResult) { it(layouts) }
        return layouts.single().layoutInput.style.color
    }

    @Test
    fun openMenuInheritsTheParentOverrideAndUpdatesBothMaterialAndDestructiveInk() {
        checkOverrides(windowDark = false)
    }

    @Test
    @Config(qualifiers = "night")
    fun aLightOverrideWinsInANightWindowAndAutoRestoresNightMode() {
        checkOverrides(windowDark = true)
    }

    @Test
    fun lightBrandColorsSurviveMatchingAndOppositeOverrides() {
        checkOverrides(windowDark = false, brandDark = false)
    }

    @Test
    fun darkBrandColorsSurviveMatchingAndOppositeOverrides() {
        checkOverrides(windowDark = false, brandDark = true)
    }

    private fun checkOverrides(windowDark: Boolean, brandDark: Boolean? = null) {
        val component = NvContextMenuComposeComponent()
        val scene = TestScene(8, 1L, 1)
            .node(2, 1, 0f, 0f, 200f, 48f)
            .node(3, 2, 0f, 0f, 160f, 28f)
        scene.table(ContextMenu.KEY, ContextMenu.WORDS, false).set(3, ContextMenu.SPEC, 1)
        scene.primary(3, 0)
        val visual = scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false)
        fun action(id: Int, label: String, flags: Int) = ContextMenuModel.MenuItem(
            ContextMenuModel.KIND_ACTION, id, flags, 0, 0, null, 0, label, "", "", emptyList(),
        )
        val items = listOf(action(1, "Save", 0), action(2, "Delete", ContextMenuModel.ATTR_DESTRUCTIVE))
        val spec = ContextMenuModel.Spec("", items, null, emptyList(), ContextMenuModel.ELEMENT_SIZE_DEFAULT)
        val registry = NvComposeComponentRegistry().register(component)
        val captured = NvSceneState()
        fun snapshot(scheme: Int, app: Int = NvRuntimeAbi.COLOR_SCHEME_LIGHT): NvContextMenuSnapshot {
            val rootScheme = when (app) {
                NvRuntimeAbi.COLOR_SCHEME_LIGHT -> NvTables.Values.ColorSchemeHint.LIGHT
                NvRuntimeAbi.COLOR_SCHEME_DARK -> NvTables.Values.ColorSchemeHint.DARK
                else -> NvTables.Values.ColorSchemeHint.AUTO
            }
            visual.set(1, NvTables.Visual.COLOR_SCHEME, rootScheme)
            visual.set(2, NvTables.Visual.COLOR_SCHEME, scheme)
            scene.dirty = if (captured.colorScheme == app) intArrayOf(2) else intArrayOf(1, 2)
            scene.colorScheme(app)
            NvSceneCapture.capture(scene.reader(), NvResourceLookup { null }, captured, registry)
            scene.frameId++
            return (captured[scene.id(3)]!!.component as NvContextMenuSnapshot).copy(spec = spec)
        }

        val state = mutableStateOf(snapshot(NvTables.Values.ColorSchemeHint.DARK, NvRuntimeAbi.COLOR_SCHEME_DARK))
        val host = Proxy.newProxyInstance(javaClass.classLoader, arrayOf(NvRuntimeHost::class.java)) { _, method, _ ->
            when (method.returnType) {
                Int::class.java -> 0
                Boolean::class.java -> false
                else -> null
            }
        } as NvRuntimeHost
        val controller = NvSurfaceController(host)
        val node = captured[scene.id(3)]!!
        val ambient = when (brandDark) {
            true -> darkColorScheme(surface = Color(0xFF101A30), onSurface = Color(0xFFB2CBFF))
            false -> lightColorScheme(surface = Color(0xFFF2F6FF), onSurface = Color(0xFF495D92))
            null -> lightColorScheme()
        }
        compose.setContent {
            MaterialTheme(colorScheme = ambient) {
                component.Content(node, state.value, Modifier.testTag("trigger").size(160.dp, 48.dp), controller, true) {}
            }
        }
        compose.onNodeWithTag("trigger").performTouchInput { longClick() }
        fun checkMenu(dark: Boolean) {
            assertEquals(Color(Rgba.toArgb(ContextMenuModel.destructiveRgba(dark))), textColor("Delete"))
            val expected = when {
                dark == brandDark -> ambient
                dark -> darkColorScheme()
                else -> lightColorScheme()
            }
            assertEquals(expected.onSurface, textColor("Save"))
        }
        checkMenu(true)
        compose.runOnIdle { state.value = snapshot(NvTables.Values.ColorSchemeHint.LIGHT) }
        checkMenu(false)
        // Invert only the provider below the window, then remove its override.
        compose.runOnIdle { state.value = snapshot(NvTables.Values.ColorSchemeHint.DARK) }
        checkMenu(true)
        compose.runOnIdle { state.value = snapshot(NvTables.Values.ColorSchemeHint.AUTO) }
        checkMenu(false)
        compose.runOnIdle { state.value = snapshot(NvTables.Values.ColorSchemeHint.AUTO, NvRuntimeAbi.COLOR_SCHEME_NONE) }
        checkMenu(windowDark)
        compose.runOnIdle { controller.close() }
    }
}
