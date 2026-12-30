package io.github.nativeview.modules.context_menu.compose

import android.view.inspector.WindowInspector
import androidx.compose.foundation.layout.size
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.FakeFrameHost
import io.github.nativeview.android.TestScene
import io.github.nativeview.host.FrameHost
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvResource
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
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.lang.reflect.Proxy
import java.nio.ByteBuffer
import java.nio.ByteOrder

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

    @Test
    fun pastelSurfaceWithDarkInkIsLight() {
        checkOverrides(false, false, lightColorScheme(surface = Color(0xFFF48FB1), onSurface = Color(0xFF200010)))
    }

    @Test
    fun midToneSurfaceWithWhiteInkIsDark() {
        checkOverrides(false, true, darkColorScheme(surface = Color(0xFF808080), onSurface = Color.White))
    }

    @Test
    fun scrolledMenuKeepsItsWindowAndOffsetAcrossPolarityChanges() {
        checkOverrides(false, false, longMenu = true)
    }

    private fun runtime(recording: FakeFrameHost): NvRuntimeHost {
        return Proxy.newProxyInstance(javaClass.classLoader, arrayOf(NvRuntimeHost::class.java)) { _, method, args ->
            if (method.name == "send") return@newProxyInstance recording.send(args[0] as FrameHost.EventWriter)
            when (method.returnType) {
                Int::class.java -> 0
                Boolean::class.java -> false
                else -> null
            }
        } as NvRuntimeHost
    }

    @Test
    fun liveSpecRequestsEachUnresolvedIdOncePerOpeningEvenInSubmenus() {
        val recording = FakeFrameHost()
        val controller = NvSurfaceController(runtime(recording))
        val component = NvContextMenuComposeComponent()
        val scene = TestScene().node(2, 1, 0f, 0f, 160f, 48f)
        scene.table(ContextMenu.KEY, ContextMenu.WORDS, false).set(2, ContextMenu.SPEC, 1)
        scene.primary(2, 0)
        NvSceneCapture.capture(scene.reader(), NvResourceLookup { null }, controller.scene,
            NvComposeComponentRegistry().register(component))
        val node = requireNotNull(controller.scene[scene.id(2)])
        fun pending(id: Int) = ContextMenuModel.MenuItem(
            ContextMenuModel.KIND_DEFERRED, id, 0, 0, 0, null, 0, "", "", "", emptyList(),
        )
        fun spec(vararg ids: Int): ContextMenuModel.Spec {
            val more = ContextMenuModel.MenuItem(
                ContextMenuModel.KIND_SUBMENU, 1, 0, 0, 0, null, 0, "More", "", "", ids.map(::pending),
            )
            return ContextMenuModel.Spec("", listOf(pending(7), more), null, emptyList(), 0)
        }
        val state = mutableStateOf((node.component as NvContextMenuSnapshot).copy(spec = spec(7)))
        compose.setContent {
            component.Content(node, state.value, Modifier.testTag("trigger").size(160.dp, 48.dp), controller, true) {}
        }
        fun open() = compose.onNodeWithTag("trigger").performTouchInput { longClick() }
        fun requests() = compose.runOnIdle {
            recording.rings.filter { it.table(0) == ContextMenu.KEY && it.event(0) == ContextMenu.Event.DEFERRED_REQUEST }
                .map { it.payloadU32(0, 0) }
        }
        open()
        assertEquals(listOf(7), requests())
        val answers = ContextMenuModel.Deferred(1, mapOf(9 to emptyList()))
        compose.runOnIdle { state.value = state.value.copy(spec = spec(8, 8, 9), deferred = answers) }
        assertEquals(listOf(7, 8), requests())
        compose.runOnIdle { state.value = state.value.copy(spec = spec(8, 7, 9)) }
        assertEquals(listOf(7, 8), requests())
        compose.runOnIdle { state.value = state.value.copy(deferred = ContextMenuModel.Deferred.EMPTY) }
        assertEquals(listOf(7, 8, 9), requests())
        compose.runOnIdle { state.value = state.value.copy(dismissRevision = 1, spec = spec(10)) }
        assertEquals(listOf(7, 8, 9), requests())
        open()
        assertEquals(listOf(7, 8, 9, 7, 10), requests())
        compose.runOnIdle { controller.close() }
    }

    @Test
    fun replacingOnlyTheAnswerBytesRecapturesTheLiveSnapshot() {
        val scene = TestScene().node(2, 1, 0f, 0f, 160f, 48f)
        scene.table(ContextMenu.KEY, ContextMenu.WORDS, false).set(2, ContextMenu.DEFERRED_RESOLUTION, 9)
        scene.primary(2, 0)
        val captured = NvSceneState()
        val registry = NvComposeComponentRegistry().register(NvContextMenuComposeComponent())
        fun capture(revision: Int) {
            val answer = ByteBuffer.allocate(12).order(ByteOrder.LITTLE_ENDIAN)
                .putInt(ContextMenuModel.WIRE_VERSION).putInt(revision).putInt(0)
            answer.flip()
            NvSceneCapture.capture(scene.reader(), NvResourceLookup {
                if (it == 9) NvResource(ContextMenu.DEFERRED_RESOLUTION_RESOURCE_KIND, answer) else null
            }, captured, registry)
            val snapshot = requireNotNull(captured[scene.id(2)]).component as NvContextMenuSnapshot
            assertEquals(revision, snapshot.deferred.revision)
        }
        capture(1)
        scene.frameId++
        scene.dirty = intArrayOf()
        scene.dirtyResources.add(9)
        capture(2)
    }

    private fun checkOverrides(
        windowDark: Boolean,
        brandDark: Boolean? = null,
        colors: ColorScheme? = null,
        longMenu: Boolean = false,
    ) {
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
        val items = buildList {
            if (longMenu) for (id in 3..40) add(action(id, "Item $id", 0))
            add(action(1, "Save", 0))
            add(action(2, "Delete", ContextMenuModel.ATTR_DESTRUCTIVE))
        }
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
        val host = runtime(FakeFrameHost())
        val controller = NvSurfaceController(host)
        val node = captured[scene.id(3)]!!
        val ambient = colors ?: when (brandDark) {
            true -> darkColorScheme(surface = Color(0xFF101A30), onSurface = Color(0xFFB2CBFF))
            false -> lightColorScheme(surface = Color(0xFFF2F6FF), onSurface = Color(0xFF495D92))
            null -> lightColorScheme()
        }
        compose.setContent {
            MaterialTheme(colorScheme = ambient) {
                component.Content(node, state.value, Modifier.testTag("trigger").size(160.dp, 48.dp), controller, true) {}
            }
        }
        val activityWindows = compose.runOnIdle { WindowInspector.getGlobalWindowViews() }
        compose.onNodeWithTag("trigger").performTouchInput { longClick() }
        fun popup() = compose.runOnIdle { (WindowInspector.getGlobalWindowViews() - activityWindows.toSet()).single() }
        fun offset() = compose.onNode(hasScrollAction()).fetchSemanticsNode()
            .config[SemanticsProperties.VerticalScrollAxisRange].value()
        val window = popup()
        val scroll = if (longMenu) {
            compose.onNodeWithText("Delete").performScrollTo().assertIsDisplayed()
            offset().also { assertTrue(it > 0f) }
        } else 0f
        fun checkMenu(dark: Boolean) {
            if (longMenu) {
                assertSame("same popup window", window, popup())
                assertEquals("same scroll offset", scroll, offset(), 0f)
                compose.onNodeWithText("Delete").assertIsDisplayed()
            }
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
