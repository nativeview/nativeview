package io.github.nativeview.modules.blur.compose

import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicText
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvNode
import io.github.nativeview.compose.NvSceneCapture
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.blur.BlurProps
import io.github.nativeview.modules.blur.generated.NvBlurTables
import io.github.nativeview.modules.blur.generated.NvBlurTables.Values.BlurMaterial
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvBlurComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    private fun makeScene(
        frameId: Long,
        material: Int,
        intensity: Float,
        hasTint: Boolean = false,
        tintRgba: Int = 0,
        borderRadius: Float = 0f,
        cornerCurve: Int = NvTables.Values.CornerCurve.CIRCULAR,
        visible: Boolean = true,
    ): TestScene {
        val s = TestScene(capacity = 8, frameId = frameId, epoch = 1)
        val tbl = s.table(NvBlurTables.BlurSurface.KEY, NvBlurTables.BlurSurface.WORDS)
        s.node(2, 1, 0f, 0f, 120f, 80f)
        tbl.set(2, NvBlurTables.BlurSurface.MATERIAL, material)
            .set(2, NvBlurTables.BlurSurface.INTENSITY, java.lang.Float.floatToRawIntBits(intensity))
        if (hasTint) {
            tbl.set(2, NvBlurTables.BlurSurface.TINT, tintRgba)
        }
        s.primary(2, 0)
        val v = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, true)
        v.set(2, NvTables.Visual.BORDER_RADIUS, java.lang.Float.floatToRawIntBits(borderRadius))
            .set(2, NvTables.Visual.CORNER_CURVE, cornerCurve)
            .set(2, NvTables.Visual.OPACITY, java.lang.Float.floatToRawIntBits(1.0f))
            .set(
                2,
                NvTables.Visual.VISIBILITY,
                if (visible) NvTables.Values.Visibility.VISIBLE else NvTables.Values.Visibility.HIDDEN,
            )
        return s
    }

    @Test
    fun capturesMaterialIntensityTintCornersAndStructuralEquality() {
        val comp = NvBlurComposeComponent()
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()
        val tint = BlurProps.packRgba(30, 80, 180, 120)

        val f1 = makeScene(
            frameId = 1L,
            material = BlurMaterial.THICK,
            intensity = 0.5f,
            hasTint = true,
            tintRgba = tint,
            borderRadius = 16f,
            cornerCurve = NvTables.Values.CornerCurve.CONTINUOUS,
        )
        NvSceneCapture.capture(f1.reader(), { null }, state, registry)
        val node1 = state[f1.id(2)]
        assertNotNull(node1)
        val snap1 = node1!!.component as? NvBlurSnapshot
        assertNotNull(snap1)
        assertEquals(BlurMaterial.THICK, snap1!!.material)
        assertEquals(0.5f, snap1.intensity, 1e-4f)
        assertEquals(12.0f, snap1.blurRadiusDp, 1e-4f)
        assertEquals(tint, snap1.effectiveTintRgba)
        assertEquals(16f, snap1.borderRadiusDp, 1e-4f)
        assertTrue(snap1.continuousCorners)
        assertTrue(snap1.hasEffect)

        // Identical frame produces structurally equal snapshot (skips recomposition).
        val f2 = makeScene(
            frameId = 2L,
            material = BlurMaterial.THICK,
            intensity = 0.5f,
            hasTint = true,
            tintRgba = tint,
            borderRadius = 16f,
            cornerCurve = NvTables.Values.CornerCurve.CONTINUOUS,
        )
        NvSceneCapture.capture(f2.reader(), { null }, state, registry)
        assertEquals(snap1, state[f2.id(2)]?.component)

        // Zero-alpha tint and NaN intensity sanitize cleanly.
        val zeroAlpha = BlurProps.packRgba(255, 255, 255, 0)
        val f3 = makeScene(
            frameId = 3L,
            material = BlurMaterial.ULTRA_THIN,
            intensity = Float.NaN,
            hasTint = true,
            tintRgba = zeroAlpha,
            borderRadius = 0f,
            visible = false,
        )
        NvSceneCapture.capture(f3.reader(), { null }, state, registry)
        val snap3 = state[f3.id(2)]?.component as NvBlurSnapshot
        assertEquals(1.0f, snap3.intensity, 1e-4f)
        assertEquals(6.0f, snap3.blurRadiusDp, 1e-4f)
        assertEquals(0, snap3.effectiveTintRgba)
        assertFalse(snap3.hasEffect)
    }

    @Test
    fun buildsCircularAndContinuousCornerShapes() {
        assertSame(RectangleShape, buildBlurClipShape(0f, false, 2f))
        assertSame(RectangleShape, buildBlurClipShape(-5f, true, 2f))

        val circular = buildBlurClipShape(12f, false, 2f)
        val cOut = circular.createOutline(Size(100f, 100f), LayoutDirection.Ltr, Density(2f))
        assertTrue(cOut is Outline.Rounded)

        val continuous = buildBlurClipShape(12f, true, 2f)
        val gOut = continuous.createOutline(Size(100f, 100f), LayoutDirection.Ltr, Density(2f))
        assertTrue(gOut is Outline.Generic)
    }

    @Test
    fun composesBlurBackdropAndRendersChildrenCleanly() {
        val comp = NvBlurComposeComponent()
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()
        val tint = BlurProps.packRgba(255, 255, 255, 96)
        val f1 = makeScene(
            frameId = 1L,
            material = BlurMaterial.REGULAR,
            intensity = 1.0f,
            hasTint = true,
            tintRgba = tint,
            borderRadius = 14f,
            cornerCurve = NvTables.Values.CornerCurve.CONTINUOUS,
        )
        NvSceneCapture.capture(f1.reader(), { null }, state, registry)
        val node: NvNode = state[f1.id(2)]!!
        val snap = node.component!!

        compose.setContent {
            comp.Content(node = node, snapshot = snap, modifier = Modifier.size(120.dp, 80.dp)) {
                BasicText("Crisp Child")
            }
        }
        compose.onNodeWithText("Crisp Child").assertIsDisplayed()
    }
}
