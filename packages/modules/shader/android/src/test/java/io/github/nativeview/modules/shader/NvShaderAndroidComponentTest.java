package io.github.nativeview.modules.shader;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.view.View;
import android.widget.FrameLayout;
import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvAndroidPaintView;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestResourceHost;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.shader.generated.NvShaderTables;
import io.github.nativeview.modules.shader.generated.NvShaderTables.Values.ShaderPreset;
import java.nio.ByteBuffer;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public class NvShaderAndroidComponentTest {
    private static TestScene shaderScene(
            long frameId, int preset, int sourceId, int uniformsId, float timeS, int flags, float borderRadius) {
        final TestScene s = new TestScene(16, frameId, 1);
        s.node(2, 1, 0f, 0f, 32f, 32f);
        final PackedTable t = s.table(NvShaderTables.Shader.KEY, NvShaderTables.Shader.WORDS, false);
        s.set(t, 2, NvShaderTables.Shader.PRESET, preset)
                .set(t, 2, NvShaderTables.Shader.SOURCE, sourceId)
                .set(t, 2, NvShaderTables.Shader.UNIFORMS, uniformsId)
                .set(t, 2, NvShaderTables.Shader.TIME_S, Float.floatToRawIntBits(timeS))
                .set(t, 2, NvShaderTables.Shader.SHADER_FLAGS, flags)
                .primary(2, 0);
        if (borderRadius > 0f) {
            final PackedTable v = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, true);
            s.set(v, 2, NvTables.Visual.BORDER_RADIUS, Float.floatToRawIntBits(borderRadius));
        }
        return s;
    }

    private static Bitmap renderView(View view, int w, int h) {
        view.measure(
                View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY));
        view.layout(0, 0, w, h);
        final Bitmap bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        view.draw(new Canvas(bmp));
        return bmp;
    }

    @Test
    public void rendersPresetsRebindsDirtyUniformsHonorsClipAndTrimsMemoryPressure() {
        final Context context = RuntimeEnvironment.getApplication();
        final FrameLayout root = new FrameLayout(context);
        final ShaderRuntimeCache cache = new ShaderRuntimeCache(8, 4, 256, 60f, true);
        final NvShaderAndroidComponent comp = new NvShaderAndroidComponent(cache);
        final NvAndroidComponentRegistry registry = new NvAndroidComponentRegistry().register(comp);
        final NvSceneRenderer renderer = new NvSceneRenderer(context, root, 1f, registry);
        final TestResourceHost host = new TestResourceHost();

        final byte[] redUniforms = new ShaderUniforms.Builder()
                .setColor("uColorA", 255, 0, 0, 255)
                .setColor("uColorB", 255, 0, 0, 255)
                .setColor("uColorC", 255, 0, 0, 255)
                .setColor("uColorD", 255, 0, 0, 255)
                .encode();
        final byte[] blueUniforms = new ShaderUniforms.Builder()
                .setColor("uColorA", 0, 0, 255, 255)
                .setColor("uColorB", 0, 0, 255, 255)
                .setColor("uColorC", 0, 0, 255, 255)
                .setColor("uColorD", 0, 0, 255, 255)
                .encode();
        host.put(10, ShaderUniforms.KIND, ByteBuffer.wrap(redUniforms));

        final TestScene f1 = shaderScene(1L, ShaderPreset.MESH_GRADIENT, 0, 10, 0f, ShaderFlags.CLIP_TO_BOUNDS, 12f);
        renderer.apply(f1.reader(), host);
        final View view = renderer.viewOf(f1.id(2));
        assertTrue("nv.shader realizes NvAndroidPaintView", view instanceof NvAndroidPaintView);

        final Bitmap bmp1 = renderView(view, 32, 32);
        assertEquals("center painted red from uniforms", Color.RED, bmp1.getPixel(16, 16));
        assertEquals("corner clipped by borderRadius when CLIP_TO_BOUNDS is set", 0, Color.alpha(bmp1.getPixel(0, 0)));

        // Frame 2: dirty uniforms only (no dirty nodes) -> rebinds to blue!
        host.bytes.put(10, ByteBuffer.wrap(blueUniforms));
        final TestScene f2 = shaderScene(2L, ShaderPreset.MESH_GRADIENT, 0, 10, 0f, ShaderFlags.CLIP_TO_BOUNDS, 12f);
        f2.setDirty(new int[0]);
        f2.getDirtyResources().add(10);
        renderer.apply(f2.reader(), host);
        final Bitmap bmp2 = renderView(view, 32, 32);
        assertEquals("dirty uniforms rebind shader to blue", Color.BLUE, bmp2.getPixel(16, 16));

        // Frame 3: custom shader + API 34 RuntimeShader compilation & negative-caching verification.
        final ShaderUniforms.View blueView = ShaderUniforms.View.tryDecode(blueUniforms);
        final android.graphics.Shader compiledPreset = cache.prepareRuntimeShader(
                ShaderPreset.MESH_GRADIENT, null, 32f, 32f, 0.5f, 1f, blueView);
        assertNotNull("API 34 compiles built-in AGSL into RuntimeShader", compiledPreset);

        final byte[] badCustom = new ShaderSource.Builder()
                .sksl("half4 main(float2 p) { return INVALID_SYMBOL_XYZ; }")
                .encode();
        final ShaderSource.View badView = ShaderSource.View.tryDecode(badCustom);
        assertNull(cache.prepareRuntimeShader(ShaderPreset.CUSTOM, badView, 32f, 32f, 0f, 1f, null));
        final int attemptsAfterFirst = cache.compileAttempts();
        assertNull(cache.prepareRuntimeShader(ShaderPreset.CUSTOM, badView, 32f, 32f, 0f, 1f, null));
        assertEquals("negative-cached failed AGSL must not recompile on retry", attemptsAfterFirst, cache.compileAttempts());

        host.put(20, ShaderSource.KIND, ByteBuffer.wrap(badCustom));
        final TestScene f3 = shaderScene(3L, ShaderPreset.CUSTOM, 20, 0, 0f, ShaderFlags.CLIP_TO_BOUNDS, 0f);
        f3.setDirty(new int[] {2});
        renderer.apply(f3.reader(), host);
        final Bitmap bmp3 = renderView(view, 32, 32);
        assertEquals(ShaderPresetEvaluator.CUSTOM_FALLBACK_ARGB, bmp3.getPixel(16, 16));

        // Memory pressure via registry trims caches cleanly.
        assertTrue(cache.shaderCacheSize() > 0 && cache.bitmapCacheSize() > 0);
        registry.notifyMemoryPressure(NvAbi.MEMORY_PRESSURE_CRITICAL);
        assertEquals(0, cache.shaderCacheSize());
        assertEquals(0, cache.bitmapCacheSize());
    }

    @Test
    @Config(sdk = {29})
    public void api29FallsBackToCpuPresetBitmapAndRespectsLruAndMemoryPressure() {
        final Context context = RuntimeEnvironment.getApplication();
        final FrameLayout root = new FrameLayout(context);
        final ShaderRuntimeCache cache = new ShaderRuntimeCache(8, 3, 256, 60f, true);
        final NvShaderAndroidComponent comp = new NvShaderAndroidComponent(cache);
        final NvSceneRenderer renderer = new NvSceneRenderer(
                context, root, 1f, new NvAndroidComponentRegistry().register(comp));
        final TestResourceHost host = new TestResourceHost();

        final int[] presets = {
            ShaderPreset.MESH_GRADIENT,
            ShaderPreset.AURORA_GLOW,
            ShaderPreset.RIPPLE_WAVE,
            ShaderPreset.NOISE_GRAIN,
            ShaderPreset.CHROMATIC_GLASS,
        };
        for (int i = 0; i < presets.length; i++) {
            final int preset = presets[i];
            final TestScene s = shaderScene(i + 1L, preset, 0, 0, 0.5f, ShaderFlags.CLIP_TO_BOUNDS, 0f);
            if (i > 0) s.setDirty(new int[] {2});
            renderer.apply(s.reader(), host);
            final Bitmap bmp = renderView(renderer.viewOf(s.id(2)), 32, 32);
            final int expected = ShaderPresetEvaluator.evalArgb(preset, 16.5f / 32f, 16.5f / 32f, 0.5f, null);
            assertEquals("API 29 CPU fallback pixel parity for preset " + preset, expected, bmp.getPixel(16, 16));
            assertNotEquals(0, Color.alpha(bmp.getPixel(16, 16)));
        }

        assertEquals("API 29 never invokes RuntimeShader compile", 0, cache.compileAttempts());
        assertEquals("Bitmap LRU bounded at 3", 3, cache.bitmapCacheSize());

        comp.onMemoryPressure(NvAbi.MEMORY_PRESSURE_MODERATE);
        assertEquals(1, cache.bitmapCacheSize());

        comp.onMemoryPressure(NvAbi.MEMORY_PRESSURE_CRITICAL);
        assertEquals(0, cache.bitmapCacheSize());
    }
}
