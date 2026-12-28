package io.github.nativeview.modules.shader.compose

import android.graphics.Bitmap
import android.graphics.Color
import android.view.View
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import io.github.nativeview.android.TestScene
import io.github.nativeview.compose.NvComposeComponentRegistry
import io.github.nativeview.compose.NvResource
import io.github.nativeview.compose.NvSceneCapture
import io.github.nativeview.compose.NvSceneState
import io.github.nativeview.host.SceneReader
import io.github.nativeview.host.generated.NvAbi
import io.github.nativeview.host.generated.NvJniFrame
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.shader.ShaderFlags
import io.github.nativeview.modules.shader.ShaderPresetEvaluator
import io.github.nativeview.modules.shader.ShaderRuntimeCache
import io.github.nativeview.modules.shader.ShaderUniforms
import io.github.nativeview.modules.shader.generated.NvShaderTables
import io.github.nativeview.modules.shader.generated.NvShaderTables.Values.ShaderPreset
import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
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
class NvShaderComposeComponentTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun standaloneShaderPaintsTheCurrentUniformsAndClipsItsCorners() {
        fun uniforms(r: Int, g: Int, b: Int) = ShaderUniforms.Builder().apply {
            for (name in listOf("uColorA", "uColorB", "uColorC", "uColorD")) setColor(name, r, g, b, 255)
        }.encode()

        var bytes by mutableStateOf(uniforms(255, 0, 0))
        var radius by mutableFloatStateOf(12f)
        var host: View? = null
        compose.setContent {
            host = LocalView.current
            CompositionLocalProvider(LocalDensity provides Density(1f)) {
                NvShader(
                    Modifier.layout { measurable, _ ->
                        val placeable = measurable.measure(Constraints.fixed(32, 32))
                        layout(32, 32) { placeable.place(0, 0) }
                    },
                    uniformsBytes = bytes,
                    cornerRadiusDp = radius,
                    runtimeCache = ShaderRuntimeCache(8, 4, 256, 60f, false),
                )
            }
        }
        fun pixel(x: Int, y: Int) = compose.runOnIdle {
            val bitmap = Bitmap.createBitmap(32, 32, Bitmap.Config.ARGB_8888)
            host!!.draw(android.graphics.Canvas(bitmap))
            bitmap.getPixel(x, y)
        }

        assertEquals(Color.RED, pixel(16, 16))
        assertNotEquals("the corner is clipped", Color.RED, pixel(0, 0))

        radius = Float.NaN
        assertEquals("no radius, no cut corner", Color.RED, pixel(0, 0))

        bytes = uniforms(0, 0, 255)
        assertEquals("new uniforms repaint", Color.BLUE, pixel(16, 16))

        bytes = byteArrayOf(1, 2, 3)
        assertNotEquals("malformed uniforms fall back to the preset's colors", Color.BLUE, pixel(16, 16))
    }

    private fun makeScene(
        frameId: Long,
        preset: Int,
        uniformsId: Int = 0,
        timeS: Float = 0f,
        flags: Int = ShaderFlags.CLIP_TO_BOUNDS,
        borderRadius: Float = 0f,
        cornerCurve: Int = NvTables.Values.CornerCurve.CIRCULAR,
    ): TestScene {
        val s = TestScene(capacity = 8, frameId = frameId, epoch = 1)
        val tbl = s.table(NvShaderTables.Shader.KEY, NvShaderTables.Shader.WORDS)
        s.node(2, 1, 0f, 0f, 32f, 32f)
        tbl.set(2, NvShaderTables.Shader.PRESET, preset)
            .set(2, NvShaderTables.Shader.SOURCE, 0)
            .set(2, NvShaderTables.Shader.UNIFORMS, uniformsId)
            .set(2, NvShaderTables.Shader.TIME_S, java.lang.Float.floatToRawIntBits(timeS))
            .set(2, NvShaderTables.Shader.SHADER_FLAGS, flags)
        s.primary(2, 0)
        if (borderRadius > 0f || cornerCurve != NvTables.Values.CornerCurve.CIRCULAR) {
            val v = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, true)
            v.set(2, NvTables.Visual.BORDER_RADIUS, java.lang.Float.floatToRawIntBits(borderRadius))
                .set(2, NvTables.Visual.CORNER_CURVE, cornerCurve)
        }
        return s
    }

    private fun render(
        painter: NvShaderComposeComponent.ShaderComposePainter,
        snap: NvShaderSnapshot,
        canvasW: Int = 32,
        canvasH: Int = 32,
        drawW: Float = canvasW.toFloat(),
        drawH: Float = canvasH.toFloat(),
    ): ImageBitmap {
        val img = ImageBitmap(canvasW, canvasH)
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(img), Size(drawW, drawH)) {
            painter.draw(this, snap)
        }
        return img
    }

    @Test
    fun capturesReusesUniformsInvalidatesDirtyResourceHonorsClipAndTrimsMemory() {
        val cache = ShaderRuntimeCache(8, 4, 256, 60f, true)
        val comp = NvShaderComposeComponent(cache)
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()

        var uniformsBytes = ShaderUniforms.Builder()
            .setColor("uColorA", 255, 0, 0, 255)
            .setColor("uColorB", 255, 0, 0, 255)
            .setColor("uColorC", 255, 0, 0, 255)
            .setColor("uColorD", 255, 0, 0, 255)
            .encode()
        var uniformReads = 0
        val lookup = { id: Int ->
            if (id == 10) {
                uniformReads++
                NvResource(ShaderUniforms.KIND, ByteBuffer.wrap(uniformsBytes))
            } else {
                null
            }
        }

        val f1 = makeScene(1L, ShaderPreset.MESH_GRADIENT, uniformsId = 10, borderRadius = 12f)
        NvSceneCapture.capture(f1.reader(), lookup, state, registry)
        assertEquals(1, uniformReads)
        val snap1 = state[f1.id(2)]?.component as? NvShaderSnapshot
        assertNotNull(snap1)
        assertEquals(10, snap1!!.secondaryResourceId)

        val painter = comp.createPainter() as NvShaderComposeComponent.ShaderComposePainter
        val img1 = render(painter, snap1)
        val pm1 = img1.toPixelMap()
        assertEquals(Color.RED, pm1[16, 16].toArgb())
        assertEquals(0, Color.alpha(pm1[0, 0].toArgb()))
        assertEquals(1, painter.uniformsDecodeCount)

        // Frame 2: only timeS changes -> uniformsBytes reused without re-reading or re-decoding.
        val f2 = makeScene(2L, ShaderPreset.MESH_GRADIENT, uniformsId = 10, timeS = 0.5f, borderRadius = 12f)
            .also { it.dirty = intArrayOf(2) }
        NvSceneCapture.capture(f2.reader(), lookup, state, registry)
        assertEquals(1, uniformReads)
        val snap2 = state[f2.id(2)]?.component as NvShaderSnapshot
        assertSame(snap1.uniformsBytes, snap2.uniformsBytes)
        render(painter, snap2)
        assertEquals(1, painter.uniformsDecodeCount)

        // Frame 3: dirty secondary resource (uniformsId = 10) with zero dirty nodes -> re-captured to green!
        uniformsBytes = ShaderUniforms.Builder()
            .setColor("uColorA", 0, 255, 0, 255)
            .setColor("uColorB", 0, 255, 0, 255)
            .setColor("uColorC", 0, 255, 0, 255)
            .setColor("uColorD", 0, 255, 0, 255)
            .encode()
        val f3 = makeScene(3L, ShaderPreset.MESH_GRADIENT, uniformsId = 10, timeS = 0.5f, borderRadius = 12f)
            .also {
                it.dirty = intArrayOf()
                it.dirtyResources.add(10)
            }
        NvSceneCapture.capture(f3.reader(), lookup, state, registry)
        assertEquals(2, uniformReads)
        val snap3 = state[f3.id(2)]?.component as NvShaderSnapshot
        assertNotEquals(snap2.uniformsBytes, snap3.uniformsBytes)
        val img3 = render(painter, snap3)
        assertEquals(Color.GREEN, img3.toPixelMap()[16, 16].toArgb())
        assertEquals(2, painter.uniformsDecodeCount)

        // Verify API 34 RuntimeShader compilation and negative-caching through the shared cache.
        val compiled = cache.prepareRuntimeShader(
            ShaderPreset.AURORA_GLOW,
            null,
            32f,
            32f,
            0.5f,
            1f,
            ShaderUniforms.View.tryDecode(uniformsBytes),
        )
        assertNotNull("API 34 compiles AGSL preset into RuntimeShader", compiled)

        // Memory pressure via registry trims cache cleanly.
        assertTrue(cache.shaderCacheSize() > 0 && cache.bitmapCacheSize() > 0)
        registry.notifyMemoryPressure(NvAbi.MEMORY_PRESSURE_CRITICAL)
        assertEquals(0, cache.shaderCacheSize())
        assertEquals(0, cache.bitmapCacheSize())
    }

    @Test
    @Config(sdk = [29])
    fun api29ComposeFallbackRendersAllBuiltInPresetsAndTrimsMemory() {
        val cache = ShaderRuntimeCache(8, 3, 256, 60f, true)
        val comp = NvShaderComposeComponent(cache)
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()
        val painter = comp.createPainter() as NvShaderComposeComponent.ShaderComposePainter

        val presets = intArrayOf(
            ShaderPreset.MESH_GRADIENT,
            ShaderPreset.AURORA_GLOW,
            ShaderPreset.RIPPLE_WAVE,
            ShaderPreset.NOISE_GRAIN,
            ShaderPreset.CHROMATIC_GLASS,
        )
        presets.forEachIndexed { idx, preset ->
            val s = makeScene(idx + 1L, preset, timeS = 0.5f).also {
                if (idx > 0) it.dirty = intArrayOf(2)
            }
            NvSceneCapture.capture(s.reader(), { null }, state, registry)
            val snap = state[s.id(2)]?.component as NvShaderSnapshot
            val img = render(painter, snap)
            val expected = ShaderPresetEvaluator.evalArgb(preset, 16.5f / 32f, 16.5f / 32f, 0.5f, null)
            assertEquals("API 29 Compose fallback parity for preset $preset", expected, img.toPixelMap()[16, 16].toArgb())
        }

        assertEquals(0, cache.compileAttempts())
        assertEquals(3, cache.bitmapCacheSize())
        comp.onMemoryPressure(NvAbi.MEMORY_PRESSURE_CRITICAL)
        assertEquals(0, cache.bitmapCacheSize())
    }

    @Test
    fun composeAnimatePauseContinuousClipFractionalBoundsAndHugeRect() {
        var nowMs = 1000L
        val cache = ShaderRuntimeCache(8, 8, 128, 60f, false)
        val comp = NvShaderComposeComponent(cache, nowUptimeMillis = { nowMs }, liveTickerEnabled = false)
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()
        val painter = comp.createPainter() as NvShaderComposeComponent.ShaderComposePainter

        val animClip = ShaderFlags.CLIP_TO_BOUNDS or ShaderFlags.ANIMATE
        val f1 = makeScene(
            1L, ShaderPreset.MESH_GRADIENT, timeS = 1.0f, flags = animClip, borderRadius = 12f,
            cornerCurve = NvTables.Values.CornerCurve.CONTINUOUS,
        )
        NvSceneCapture.capture(f1.reader(), { null }, state, registry)
        val snap1 = state[f1.id(2)]?.component as NvShaderSnapshot
        assertTrue(snap1.continuousCorners)

        // Draw at t=1000ms (resolved 1.0s); continuous corner clips (0, 0) and paints (16, 16).
        val img1 = render(painter, snap1)
        assertEquals(1.0f, painter.lastResolvedTimeS, 1e-4f)
        assertEquals(0, Color.alpha(img1.toPixelMap()[0, 0].toArgb()))
        assertEquals(255, Color.alpha(img1.toPixelMap()[16, 16].toArgb()))

        // Advance monotonic clock -> 1.75s; pause -> freezes at 1.75s even at t=8000ms.
        nowMs = 1750L
        render(painter, snap1)
        assertEquals(1.75f, painter.lastResolvedTimeS, 1e-4f)

        val snapPaused = snap1.copy(shaderFlags = animClip or ShaderFlags.PAUSED)
        render(painter, snapPaused)
        nowMs = 8000L
        render(painter, snapPaused)
        assertEquals(1.75f, painter.lastResolvedTimeS, 1e-4f)

        // Base timeS change resets accumulated clock cleanly.
        val snapReset = snap1.copy(timeS = 4.0f)
        render(painter, snapReset)
        nowMs = 8250L
        render(painter, snapReset)
        assertEquals(4.25f, painter.lastResolvedTimeS, 1e-4f)

        painter.setReducedMotion(true)
        nowMs = 18000L
        render(painter, snapReset)
        assertEquals(4.25f, painter.lastResolvedTimeS, 1e-4f)
        painter.setReducedMotion(false)
        nowMs += 250L
        render(painter, snapReset)
        assertEquals(4.5f, painter.lastResolvedTimeS, 1e-4f)

        // P1 #16: Unclipped fractional draw (20.25 x 20.25 on 32x32 canvas) must NOT overflow pixel (22, 22).
        val snapUnclipped = snap1.copy(shaderFlags = 0, borderRadiusDp = 0f)
        val imgFrac = render(painter, snapUnclipped, canvasW = 32, canvasH = 32, drawW = 20.25f, drawH = 20.25f)
        assertEquals(255, Color.alpha(imgFrac.toPixelMap()[10, 10].toArgb()))
        assertEquals(0, Color.alpha(imgFrac.toPixelMap()[22, 22].toArgb()))

        // P1 #16: Huge finite rect (1e20 x 5e19) must clamp safely in Double with aspect preservation (no crash).
        val hugeImg = render(painter, snapUnclipped, canvasW = 32, canvasH = 32, drawW = 1e20f, drawH = 5e19f)
        assertEquals(255, Color.alpha(hugeImg.toPixelMap()[16, 16].toArgb()))
    }

    @Test
    fun capturesParamOverridesUpdatesSnapshotEqualityReusesUnchangedAndRestoresOnClear() {
        val cache = ShaderRuntimeCache(8, 8, 256, 60f, false)
        val comp = NvShaderComposeComponent(cache)
        val registry = NvComposeComponentRegistry().register(comp)
        val state = NvSceneState()
        val painter = comp.createPainter() as NvShaderComposeComponent.ShaderComposePainter

        val redUniforms = ShaderUniforms.Builder()
            .setColor("uColorA", 255, 0, 0, 255)
            .setColor("uColorB", 255, 0, 0, 255)
            .setColor("uColorC", 255, 0, 0, 255)
            .setColor("uColorD", 255, 0, 0, 255)
            .encode()
        val lookup = { id: Int ->
            if (id == 10) NvResource(ShaderUniforms.KIND, ByteBuffer.wrap(redUniforms)) else null
        }

        fun readerWithColorOverrides(scene: TestScene, r: Float, g: Float, b: Float, include: Boolean): SceneReader {
            val (h, sl) = scene.build()
            if (!include) return SceneReader().attach(h, sl)
            val nid = scene.id(2)
            val keys = longArrayOf(
                ShaderPresetEvaluator.U_COLOR_A,
                ShaderPresetEvaluator.U_COLOR_B,
                ShaderPresetEvaluator.U_COLOR_C,
                ShaderPresetEvaluator.U_COLOR_D,
            ).sortedWith { x, y -> java.lang.Long.compareUnsigned(x, y) }
            val buf = ByteBuffer.allocateDirect(keys.size * NvRuntimeAbi.SIZEOF_PARAM_OVERRIDE)
                .order(ByteOrder.LITTLE_ENDIAN)
            keys.forEachIndexed { idx, key ->
                val at = idx * NvRuntimeAbi.SIZEOF_PARAM_OVERRIDE
                buf.putInt(at + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_NODE_ID, nid)
                buf.putInt(at + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_KIND, NvRuntimeAbi.PARAM_OVERRIDE_COLOR_RGBA)
                buf.putLong(at + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_KEY, key)
                buf.putFloat(at + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_VALUES, r)
                buf.putFloat(at + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_VALUES + 4, g)
                buf.putFloat(at + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_VALUES + 8, b)
                buf.putFloat(at + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_VALUES + 12, 1f)
            }
            h[NvJniFrame.H_PARAM_OVERRIDE_COUNT] = keys.size.toLong()
            sl[NvJniFrame.S_PARAM_OVERRIDES] = buf
            return SceneReader().attach(h, sl)
        }

        val f1 = makeScene(1L, ShaderPreset.MESH_GRADIENT, uniformsId = 10)
        NvSceneCapture.capture(readerWithColorOverrides(f1, 0f, 0f, 0f, false), lookup, state, registry)
        val snap1 = state[f1.id(2)]?.component as NvShaderSnapshot
        assertTrue(snap1.paramOverrides.isEmpty)
        assertEquals(Color.RED, render(painter, snap1).toPixelMap()[16, 16].toArgb())

        val f2 = makeScene(2L, ShaderPreset.MESH_GRADIENT, uniformsId = 10).also { it.dirty = intArrayOf(2) }
        NvSceneCapture.capture(readerWithColorOverrides(f2, 0f, 0f, 1f, true), lookup, state, registry)
        val snap2 = state[f2.id(2)]?.component as NvShaderSnapshot
        assertNotEquals(snap1, snap2)
        assertEquals(Color.BLUE, render(painter, snap2).toPixelMap()[16, 16].toArgb())

        // Unchanged overrides reuse the exact same ParamOverrideOverlay instance.
        val f3 = makeScene(3L, ShaderPreset.MESH_GRADIENT, uniformsId = 10).also { it.dirty = intArrayOf(2) }
        NvSceneCapture.capture(readerWithColorOverrides(f3, 0f, 0f, 1f, true), lookup, state, registry)
        val snap3 = state[f3.id(2)]?.component as NvShaderSnapshot
        assertEquals(snap2, snap3)
        assertSame(snap2.paramOverrides, snap3.paramOverrides)

        // Clearing overrides updates snapshot and restores base red uniforms.
        val f4 = makeScene(4L, ShaderPreset.MESH_GRADIENT, uniformsId = 10).also { it.dirty = intArrayOf(2) }
        NvSceneCapture.capture(readerWithColorOverrides(f4, 0f, 0f, 0f, false), lookup, state, registry)
        val snap4 = state[f4.id(2)]?.component as NvShaderSnapshot
        assertTrue(snap4.paramOverrides.isEmpty)
        assertNotEquals(snap3, snap4)
        assertEquals(Color.RED, render(painter, snap4).toPixelMap()[16, 16].toArgb())
    }
}
