package io.github.nativeview.modules.shader;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Shader;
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
import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicLong;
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
        return shaderScene(frameId, preset, sourceId, uniformsId, timeS, flags, borderRadius, NvTables.Values.CornerCurve.CIRCULAR);
    }

    private static TestScene shaderScene(
            long frameId,
            int preset,
            int sourceId,
            int uniformsId,
            float timeS,
            int flags,
            float borderRadius,
            int cornerCurve) {
        final TestScene s = new TestScene(16, frameId, 1);
        s.node(2, 1, 0f, 0f, 32f, 32f);
        final PackedTable t = s.table(NvShaderTables.Shader.KEY, NvShaderTables.Shader.WORDS, false);
        s.set(t, 2, NvShaderTables.Shader.PRESET, preset)
                .set(t, 2, NvShaderTables.Shader.SOURCE, sourceId)
                .set(t, 2, NvShaderTables.Shader.UNIFORMS, uniformsId)
                .set(t, 2, NvShaderTables.Shader.TIME_S, Float.floatToRawIntBits(timeS))
                .set(t, 2, NvShaderTables.Shader.SHADER_FLAGS, flags)
                .primary(2, 0);
        if (borderRadius > 0f || cornerCurve != NvTables.Values.CornerCurve.CIRCULAR) {
            final PackedTable v = s.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, true);
            s.set(v, 2, NvTables.Visual.BORDER_RADIUS, Float.floatToRawIntBits(borderRadius))
                    .set(v, 2, NvTables.Visual.CORNER_CURVE, cornerCurve);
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
    public void standaloneViewPaintsUniformsClipsCornersAndIgnoresMalformedBytes() {
        final NvShaderView view = new NvShaderView(
                RuntimeEnvironment.getApplication(), new ShaderRuntimeCache(8, 4, 256, 60f, false));
        view.setPreset(ShaderPreset.MESH_GRADIENT);
        view.setUniformsBytes(new ShaderUniforms.Builder()
                .setColor("uColorA", 255, 0, 0, 255)
                .setColor("uColorB", 255, 0, 0, 255)
                .setColor("uColorC", 255, 0, 0, 255)
                .setColor("uColorD", 255, 0, 0, 255)
                .encode());
        view.setClipToBounds(true);
        view.setCornerRadiusDp(12f, false);
        final Bitmap red = renderView(view, 32, 32);
        assertEquals("center painted from the uniforms", Color.RED, red.getPixel(16, 16));
        assertEquals("corner clipped by the radius", 0, Color.alpha(red.getPixel(0, 0)));

        view.setClipToBounds(false);
        assertEquals("no clip, no cut corner", Color.RED, renderView(view, 32, 32).getPixel(0, 0));

        view.setUniformsBytes(new byte[] {1, 2, 3});
        view.setSourceBytes(new byte[] {1, 2, 3});
        assertNotEquals("malformed uniforms fall back to the preset's colors",
                Color.RED, renderView(view, 32, 32).getPixel(16, 16));

        view.setPreset(ShaderPreset.CUSTOM);
        assertEquals("a custom shader without RuntimeShader paints the fallback color",
                ShaderPresetEvaluator.CUSTOM_FALLBACK_ARGB, renderView(view, 32, 32).getPixel(16, 16));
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

    @Test
    public void customUniformIsolationAndFailedSentinelNonPoisoning() {
        final Map<String, String> state = new HashMap<>();
        final AtomicBoolean failNextBind = new AtomicBoolean(false);
        final Shader sentinelShader = new android.graphics.LinearGradient(
                0f, 0f, 1f, 1f, 0xFF000000, 0xFFFFFFFF, Shader.TileMode.CLAMP);
        final ShaderRuntimeCache.RuntimeShaderFactory fakeFactory = new ShaderRuntimeCache.RuntimeShaderFactory() {
            @Override public Object tryCompile(String agsl) { return sentinelShader; }
            @Override public Shader asShader(Object compiled) { return (Shader) compiled; }
            @Override public ShaderRuntimeCache.UniformSink sinkFor(Object compiled) {
                if (failNextBind.getAndSet(false)) {
                    throw new RuntimeException("simulated transient bind failure");
                }
                return new ShaderRuntimeCache.UniformSink() {
                    @Override public void setFloat1(String n, float v0) { state.put(n, "f1:" + v0); }
                    @Override public void setFloat2(String n, float v0, float v1) { state.put(n, "f2:" + v0 + "," + v1); }
                    @Override public void setFloat3(String n, float v0, float v1, float v2) { state.put(n, "f3:" + v0 + "," + v1 + "," + v2); }
                    @Override public void setFloat4(String n, float v0, float v1, float v2, float v3) {
                        state.put(n, "f4:" + v0 + "," + v1 + "," + v2 + "," + v3);
                    }
                    @Override public void setInt1(String n, int v0) { state.put(n, "i1:" + v0); }
                };
            }
        };

        final ShaderRuntimeCache cache = new ShaderRuntimeCache(8, 4, 256, 60f, true, fakeFactory);
        final ShaderSource.View customSrc = ShaderSource.View.tryDecode(
                new ShaderSource.Builder().sksl("half4 main(float2 p) { return half4(1.0); }").encode());
        final ShaderUniforms.View nodeAUniforms = ShaderUniforms.View.tryDecode(
                new ShaderUniforms.Builder()
                        .setFloat("uGain", 0.75f)
                        .setColor("uTint", 255, 0, 0, 255)
                        .setInt("uMode", 42)
                        .encode());
        final ShaderUniforms.View nodeBUniforms = ShaderUniforms.View.tryDecode(
                new ShaderUniforms.Builder()
                        .setFloat("uGain", 0.25f)
                        .encode());

        // Node A sets uGain, uTint, uMode.
        assertNotNull(cache.prepareRuntimeShader(ShaderPreset.CUSTOM, customSrc, 32f, 32f, 0f, 1f, nodeAUniforms));
        assertEquals(1, cache.compileAttempts());
        assertEquals("f1:0.75", state.get("uGain"));
        assertEquals("f4:1.0,0.0,0.0,1.0", state.get("uTint"));
        assertEquals("i1:42", state.get("uMode"));

        // P0 #7: Node B omits uTint and uMode -> both MUST be zero-reset so Node B never inherits Node A's stale values!
        assertNotNull(cache.prepareRuntimeShader(ShaderPreset.CUSTOM, customSrc, 32f, 32f, 0f, 1f, nodeBUniforms));
        assertEquals(1, cache.compileAttempts());
        assertEquals("f1:0.25", state.get("uGain"));
        assertEquals("f4:0.0,0.0,0.0,0.0", state.get("uTint"));
        assertEquals("i1:0", state.get("uMode"));

        // P1 #22: Transient bind failure MUST NOT poison cached shader with FAILED_SENTINEL!
        failNextBind.set(true);
        assertNull(cache.prepareRuntimeShader(ShaderPreset.CUSTOM, customSrc, 32f, 32f, 0f, 1f, nodeAUniforms));
        assertNotNull(cache.prepareRuntimeShader(ShaderPreset.CUSTOM, customSrc, 32f, 32f, 0f, 1f, nodeAUniforms));
        assertEquals("valid compiled shader must remain cached without recompiling", 1, cache.compileAttempts());

        // P1 #15: 64-bit time quantization clamps huge values safely & raster dims preserve aspect ratio.
        assertEquals((long) 1e15, ShaderRuntimeCache.quantizeTimeS(1e30f, 60.0));
        assertEquals((long) -1e15, ShaderRuntimeCache.quantizeTimeS(-1e30f, 60.0));
        assertEquals(0L, ShaderRuntimeCache.quantizeTimeS(Float.NaN, 60.0));
        final int[] dims = new int[2];
        assertTrue(ShaderRuntimeCache.resolveRasterDimensions(1e20, 5e19, 2048, dims));
        assertEquals(2048, dims[0]);
        assertEquals(1024, dims[1]);
    }

    @Test
    public void monotonicAnimatePauseResetAndContinuousCorners() {
        final Context context = RuntimeEnvironment.getApplication();
        final FrameLayout root = new FrameLayout(context);
        final AtomicLong fakeClockMs = new AtomicLong(1000L);
        final ShaderRuntimeCache cache = new ShaderRuntimeCache(8, 8, 256, 60f, false);
        final NvShaderAndroidComponent comp = new NvShaderAndroidComponent(cache, fakeClockMs::get, false);
        final NvSceneRenderer renderer = new NvSceneRenderer(
                context, root, 1f, new NvAndroidComponentRegistry().register(comp));
        final TestResourceHost host = new TestResourceHost();

        // Start running at t=1000ms with base timeS=1.0 and continuous corner curve.
        final int animClip = ShaderFlags.CLIP_TO_BOUNDS | ShaderFlags.ANIMATE;
        final TestScene f1 = shaderScene(
                1L, ShaderPreset.MESH_GRADIENT, 0, 0, 1.0f, animClip, 12f, NvTables.Values.CornerCurve.CONTINUOUS);
        renderer.apply(f1.reader(), host);
        final int nid = f1.id(2);
        assertTrue(comp.hasLiveNodes());
        assertEquals(1.0f, comp.resolvedTimeForTesting(nid), 1e-4f);

        // Advance clock by 500ms -> resolved time advances to 1.5s.
        fakeClockMs.set(1500L);
        assertEquals(1.5f, comp.resolvedTimeForTesting(nid), 1e-4f);

        // Render with CONTINUOUS corners: corner (0, 0) clipped, center (16, 16) opaque.
        final Bitmap bmp = renderView(renderer.viewOf(nid), 32, 32);
        assertEquals(0, Color.alpha(bmp.getPixel(0, 0)));
        assertEquals(255, Color.alpha(bmp.getPixel(16, 16)));

        // Pause at t=2250ms -> accumulates 1.25s, stops live nodes, freezes at 2.25s.
        fakeClockMs.set(2250L);
        final TestScene f2 = shaderScene(
                2L, ShaderPreset.MESH_GRADIENT, 0, 0, 1.0f, animClip | ShaderFlags.PAUSED, 12f, NvTables.Values.CornerCurve.CONTINUOUS);
        f2.setDirty(new int[] {2});
        renderer.apply(f2.reader(), host);
        assertFalse(comp.hasLiveNodes());
        fakeClockMs.set(9000L);
        assertEquals(2.25f, comp.resolvedTimeForTesting(nid), 1e-4f);

        // Resume at t=9000ms, advance to 9500ms -> 2.75s.
        final TestScene f3 = shaderScene(
                3L, ShaderPreset.MESH_GRADIENT, 0, 0, 1.0f, animClip, 12f, NvTables.Values.CornerCurve.CONTINUOUS);
        f3.setDirty(new int[] {2});
        renderer.apply(f3.reader(), host);
        assertTrue(comp.hasLiveNodes());
        fakeClockMs.set(9500L);
        assertEquals(2.75f, comp.resolvedTimeForTesting(nid), 1e-4f);

        renderer.components().setReducedMotion(true);
        assertFalse(comp.hasLiveNodes());
        fakeClockMs.set(9600L);
        assertEquals(2.75f, comp.resolvedTimeForTesting(nid), 1e-4f);
        renderer.components().setReducedMotion(false);
        assertTrue(comp.hasLiveNodes());
        fakeClockMs.set(9700L);
        assertEquals(2.85f, comp.resolvedTimeForTesting(nid), 1e-4f);
        fakeClockMs.set(9750L);

        // Change base timeS to 5.0 -> resets accumulated elapsed time.
        final TestScene f4 = shaderScene(
                4L, ShaderPreset.MESH_GRADIENT, 0, 0, 5.0f, animClip, 12f, NvTables.Values.CornerCurve.CONTINUOUS);
        f4.setDirty(new int[] {2});
        renderer.apply(f4.reader(), host);
        fakeClockMs.set(10000L);
        assertEquals(5.25f, comp.resolvedTimeForTesting(nid), 1e-4f);
    }
}
