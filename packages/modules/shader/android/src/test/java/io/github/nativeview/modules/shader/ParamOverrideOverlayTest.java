package io.github.nativeview.modules.shader;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNotSame;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertTrue;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Shader;
import android.view.View;
import android.widget.FrameLayout;
import io.github.nativeview.android.NvAndroidComponentRegistry;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestResourceHost;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.Xxh64;
import io.github.nativeview.host.generated.NvJniFrame;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.modules.shader.generated.NvShaderTables;
import io.github.nativeview.modules.shader.generated.NvShaderTables.Values.ShaderPreset;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import kotlin.Pair;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
@GraphicsMode(GraphicsMode.Mode.NATIVE)
public class ParamOverrideOverlayTest {
    private static final class OvRec {
        final int nodeId, kind, i0;
        final long key;
        final float f0, f1, f2, f3;

        OvRec(int nodeId, int kind, long key, float f0, float f1, float f2, float f3, int i0) {
            this.nodeId = nodeId;
            this.kind = kind;
            this.key = key;
            this.f0 = f0;
            this.f1 = f1;
            this.f2 = f2;
            this.f3 = f3;
            this.i0 = i0;
        }
    }

    private static SceneReader attachWithOverrides(TestScene scene, List<OvRec> recs) {
        final List<OvRec> sorted = new ArrayList<>(recs);
        sorted.sort(Comparator.<OvRec>comparingInt(r -> r.nodeId)
                .thenComparing((a, b) -> Long.compareUnsigned(a.key, b.key)));
        final Pair<long[], ByteBuffer[]> built = scene.build();
        final long[] h = built.getFirst();
        final ByteBuffer[] sl = built.getSecond();
        final ByteBuffer buf = ByteBuffer.allocateDirect(sorted.size() * NvRuntimeAbi.SIZEOF_PARAM_OVERRIDE)
                .order(ByteOrder.LITTLE_ENDIAN);
        for (int i = 0; i < sorted.size(); i++) {
            final OvRec r = sorted.get(i);
            final int at = i * NvRuntimeAbi.SIZEOF_PARAM_OVERRIDE;
            buf.putInt(at + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_NODE_ID, r.nodeId);
            buf.putInt(at + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_KIND, r.kind);
            buf.putLong(at + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_KEY, r.key);
            if (r.kind == NvRuntimeAbi.PARAM_OVERRIDE_I32) {
                buf.putInt(at + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_VALUES, r.i0);
            } else {
                buf.putFloat(at + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_VALUES, r.f0);
                buf.putFloat(at + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_VALUES + 4, r.f1);
                buf.putFloat(at + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_VALUES + 8, r.f2);
                buf.putFloat(at + NvRuntimeAbi.PARAM_OVERRIDE_OFFSET_VALUES + 12, r.f3);
            }
        }
        h[NvJniFrame.H_PARAM_OVERRIDE_COUNT] = sorted.size();
        sl[NvJniFrame.S_PARAM_OVERRIDES] = buf;
        return new SceneReader().attach(h, sl);
    }

    private static TestScene shaderScene(long frameId, int preset, int uniformsId, boolean dirtyNode) {
        final TestScene s = new TestScene(16, frameId, 1);
        s.node(2, 1, 0f, 0f, 32f, 32f);
        final PackedTable t = s.table(NvShaderTables.Shader.KEY, NvShaderTables.Shader.WORDS, false);
        s.set(t, 2, NvShaderTables.Shader.PRESET, preset)
                .set(t, 2, NvShaderTables.Shader.SOURCE, 0)
                .set(t, 2, NvShaderTables.Shader.UNIFORMS, uniformsId)
                .set(t, 2, NvShaderTables.Shader.TIME_S, 0)
                .set(t, 2, NvShaderTables.Shader.SHADER_FLAGS, ShaderFlags.CLIP_TO_BOUNDS)
                .primary(2, 0);
        if (!dirtyNode) {
            s.setDirty(new int[0]);
            t.dirtyOwners();
            t.detachedOwners();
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
    public void allSixKindsUnsignedKeyOrderKindMismatchAndZeroAllocReuse() {
        final TestScene s = shaderScene(1L, ShaderPreset.MESH_GRADIENT, 0, true);
        final int nid = s.id(2);
        final long kLow = 0x0000_0000_0000_0001L;
        final long kMidPos = 0x7FFF_FFFF_FFFF_FFFFL;
        final long kMidNeg = 0x8000_0000_0000_0000L;
        final long kMaxUnsigned = 0xFFFF_FFFF_FFFF_FFFFL;
        final long kVec3 = Xxh64.constId("uDir");
        final long kColor = Xxh64.constId("uTint");
        final long kIntMin = Xxh64.constId("uMin");
        final long kIntNeg1 = Xxh64.constId("uNeg1");
        final long kIntMax = Xxh64.constId("uMax");

        final List<OvRec> recs = List.of(
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_F32, kLow, 2.5f, 0f, 0f, 0f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_VEC2, kMidPos, 0.25f, 0.75f, 0f, 0f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_VEC4, kMidNeg, 1.5f, -2.0f, 3.0f, 4.0f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_I32, kMaxUnsigned, 0f, 0f, 0f, 0f, -37),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_VEC3, kVec3, 0.1f, 0.2f, 0.3f, 0f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_COLOR_RGBA, kColor, 1.5f, -0.25f, 0.5f, Float.NaN, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_I32, kIntMin, 0f, 0f, 0f, 0f, Integer.MIN_VALUE),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_I32, kIntNeg1, 0f, 0f, 0f, 0f, -1),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_I32, kIntMax, 0f, 0f, 0f, 0f, Integer.MAX_VALUE));

        final SceneReader reader = attachWithOverrides(s, recs);
        final ShaderUniforms.ParamOverrideOverlay ov = ShaderUniforms.ParamOverrideOverlay.copyFrom(reader, nid);
        assertFalse(ov.isEmpty());
        assertEquals(9, ov.size());
        assertNotEquals(0L, ov.contentHash());

        // Zero-alloc unchanged reuse returns the exact same instance.
        assertSame(ov, ShaderUniforms.ParamOverrideOverlay.copyFrom(reader, nid, ov));
        assertSame(ShaderUniforms.ParamOverrideOverlay.EMPTY, ShaderUniforms.ParamOverrideOverlay.copyFrom(reader, s.id(3), ov));

        // Base uniforms to verify fallback on kind mismatch and misses.
        final ShaderUniforms.View base = ShaderUniforms.View.tryDecode(new ShaderUniforms.Builder()
                .setFloat("uTint", 9.0f)
                .setInt("uDir", 77)
                .setFloat("uBaseOnly", 4.25f)
                .encode());

        // Unsigned 64-bit binary search across signed boundary.
        assertEquals(2.5f, ov.floatOr(kLow, base, 0f), 1e-6f);
        final float[] v2 = new float[2];
        ov.vec2Or(kMidPos, base, v2, 0f, 0f);
        assertArrayEquals(new float[] {0.25f, 0.75f}, v2, 1e-6f);
        final float[] v4 = new float[4];
        ov.rgbaOr(kMidNeg, base, v4, 0);
        assertArrayEquals(new float[] {1.5f, -2.0f, 3.0f, 4.0f}, v4, 1e-6f);
        assertEquals(-37, ov.intOr(kMaxUnsigned, base, 0));

        // Vec3 + ColorRgba clamp & NaN sanitize + negative/min/max I32 (incl. -1 NaN bit pattern!).
        final float[] v3 = new float[3];
        assertTrue(ov.tryVec3(kVec3, v3));
        assertArrayEquals(new float[] {0.1f, 0.2f, 0.3f}, v3, 1e-6f);
        ov.rgbaOr(kColor, base, v4, 0);
        assertArrayEquals(new float[] {1.0f, 0.0f, 0.5f, 0.0f}, v4, 1e-6f);
        assertEquals(Integer.MIN_VALUE, ov.intOr(kIntMin, base, 0));
        assertEquals(-1, ov.intOr(kIntNeg1, base, 0));
        assertEquals(Integer.MAX_VALUE, ov.intOr(kIntMax, base, 0));

        // Kind mismatch falls back cleanly to base ShaderUniforms.View!
        assertEquals(9.0f, ov.floatOr(kColor, base, -1f), 1e-6f);
        assertEquals(77, ov.intOr(kVec3, base, -1));
        assertEquals(4.25f, ov.floatOr(Xxh64.constId("uBaseOnly"), base, -1f), 1e-6f);

        // Equals/hashCode & combinedHash stability.
        final ShaderUniforms.ParamOverrideOverlay freshCopy = ShaderUniforms.ParamOverrideOverlay.copyFrom(reader, nid);
        assertNotSame(ov, freshCopy);
        assertEquals(ov, freshCopy);
        assertEquals(ov.hashCode(), freshCopy.hashCode());
        assertNotEquals(
                ShaderUniforms.ParamOverrideOverlay.combinedHash(base, null),
                ShaderUniforms.ParamOverrideOverlay.combinedHash(base, ov));
    }

    @Test
    public void customShaderSinkBindsOverridesAndFallsBackOnKindMismatch() {
        final Map<String, String> bound = new HashMap<>();
        final Shader dummy = new android.graphics.LinearGradient(
                0f, 0f, 1f, 1f, 0xFF000000, 0xFFFFFFFF, Shader.TileMode.CLAMP);
        final ShaderRuntimeCache.RuntimeShaderFactory fake = new ShaderRuntimeCache.RuntimeShaderFactory() {
            @Override public Object tryCompile(String agsl) { return dummy; }
            @Override public Shader asShader(Object compiled) { return (Shader) compiled; }
            @Override public ShaderRuntimeCache.UniformSink sinkFor(Object compiled) {
                return new ShaderRuntimeCache.UniformSink() {
                    @Override public void setFloat1(String n, float v0) { bound.put(n, "f1:" + v0); }
                    @Override public void setFloat2(String n, float v0, float v1) { bound.put(n, "f2:" + v0 + "," + v1); }
                    @Override public void setFloat3(String n, float v0, float v1, float v2) { bound.put(n, "f3:" + v0 + "," + v1 + "," + v2); }
                    @Override public void setFloat4(String n, float v0, float v1, float v2, float v3) {
                        bound.put(n, "f4:" + v0 + "," + v1 + "," + v2 + "," + v3);
                    }
                    @Override public void setInt1(String n, int v0) { bound.put(n, "i1:" + v0); }
                };
            }
        };
        final ShaderRuntimeCache cache = new ShaderRuntimeCache(8, 4, 256, 60f, true, fake);
        final ShaderSource.View src = ShaderSource.View.tryDecode(
                new ShaderSource.Builder().sksl("half4 main(float2 p) { return half4(1.0); }").encode());
        final ShaderUniforms.View base = ShaderUniforms.View.tryDecode(new ShaderUniforms.Builder()
                .setFloat("uF", 1.0f)
                .setVec2("uV2", 1f, 2f)
                .setVec3("uV3", 1f, 2f, 3f)
                .setVec4("uV4", 1f, 2f, 3f, 4f)
                .setColor("uCol", 255, 0, 0, 255)
                .setInt("uI", 5)
                .setFloat("uMismatch", 3.5f)
                .encode());

        final TestScene s = shaderScene(1L, ShaderPreset.CUSTOM, 0, true);
        final int nid = s.id(2);
        final SceneReader reader = attachWithOverrides(s, List.of(
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_F32, Xxh64.constId("uF"), 7.5f, 0f, 0f, 0f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_VEC2, Xxh64.constId("uV2"), 8f, 9f, 0f, 0f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_VEC3, Xxh64.constId("uV3"), 4f, 5f, 6f, 0f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_VEC4, Xxh64.constId("uV4"), 9f, 8f, 7f, 6f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_COLOR_RGBA, Xxh64.constId("uCol"), 0f, 1f, 0f, 1f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_I32, Xxh64.constId("uI"), 0f, 0f, 0f, 0f, -1),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_I32, Xxh64.constId("uMismatch"), 0f, 0f, 0f, 0f, 99)));
        final ShaderUniforms.ParamOverrideOverlay ov = ShaderUniforms.ParamOverrideOverlay.copyFrom(reader, nid);

        assertNotNull(cache.prepareRuntimeShader(ShaderPreset.CUSTOM, src, 32f, 32f, 0f, 1f, base, ov));
        assertEquals("f1:7.5", bound.get("uF"));
        assertEquals("f2:8.0,9.0", bound.get("uV2"));
        assertEquals("f3:4.0,5.0,6.0", bound.get("uV3"));
        assertEquals("f4:9.0,8.0,7.0,6.0", bound.get("uV4"));
        assertEquals("f4:0.0,1.0,0.0,1.0", bound.get("uCol"));
        assertEquals("i1:-1", bound.get("uI"));
        assertEquals("f1:3.5", bound.get("uMismatch"));
    }

    @Test
    public void customAgslReflectionBindsOverrideOnlyUniformsAndIgnoresComments() {
        final Map<String, String> bound = new HashMap<>();
        final Shader dummy = new android.graphics.LinearGradient(
                0f, 0f, 1f, 1f, 0xFF000000, 0xFFFFFFFF, Shader.TileMode.CLAMP);
        final ShaderRuntimeCache.RuntimeShaderFactory fake = new ShaderRuntimeCache.RuntimeShaderFactory() {
            @Override public Object tryCompile(String agsl) { return dummy; }
            @Override public Shader asShader(Object compiled) { return (Shader) compiled; }
            @Override public ShaderRuntimeCache.UniformSink sinkFor(Object compiled) {
                return new ShaderRuntimeCache.UniformSink() {
                    @Override public void setFloat1(String n, float v0) { bound.put(n, "f1:" + v0); }
                    @Override public void setFloat2(String n, float v0, float v1) { bound.put(n, "f2:" + v0 + "," + v1); }
                    @Override public void setFloat3(String n, float v0, float v1, float v2) { bound.put(n, "f3:" + v0 + "," + v1 + "," + v2); }
                    @Override public void setFloat4(String n, float v0, float v1, float v2, float v3) {
                        bound.put(n, "f4:" + v0 + "," + v1 + "," + v2 + "," + v3);
                    }
                    @Override public void setInt1(String n, int v0) { bound.put(n, "i1:" + v0); }
                };
            }
        };
        final ShaderRuntimeCache cache = new ShaderRuntimeCache(8, 4, 256, 60f, true, fake);
        final String agsl = String.join("\n",
                "uniform float2 iResolution;",
                "uniform float iTime;",
                "uniform float iScale;",
                "// uniform float fakeLine;",
                "/* uniform vec4 fakeBlock; */",
                "uniform float uGain;",
                "uniform vec2 uCenter;",
                "uniform vec3 uDir;",
                "uniform vec4 uRect;",
                "layout(color) uniform half4 uTint;",
                "uniform int uMode;",
                "uniform float uMismatch;",
                "uniform float uAuthoredOnly;",
                "half4 main(float2 p) { return uTint; }");
        final ShaderSource.View src = ShaderSource.View.tryDecode(new ShaderSource.Builder().sksl(agsl).encode());
        final TestScene s = shaderScene(1L, ShaderPreset.CUSTOM, 0, true);
        final int nid = s.id(2);
        final SceneReader r1 = attachWithOverrides(s, List.of(
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_F32, Xxh64.constId("uGain"), 3.25f, 0f, 0f, 0f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_VEC2, Xxh64.constId("uCenter"), 0.25f, 0.75f, 0f, 0f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_VEC3, Xxh64.constId("uDir"), 1f, 2f, 3f, 0f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_VEC4, Xxh64.constId("uRect"), 4f, 5f, 6f, 7f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_COLOR_RGBA, Xxh64.constId("uTint"), 0f, 0.5f, 1f, 1f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_I32, Xxh64.constId("uMode"), 0f, 0f, 0f, 0f, -9),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_I32, Xxh64.constId("uMismatch"), 0f, 0f, 0f, 0f, 42)));
        final ShaderUniforms.ParamOverrideOverlay ov1 = ShaderUniforms.ParamOverrideOverlay.copyFrom(r1, nid);

        // uniforms == null: override-only custom uniforms must bind, kind mismatch & unset resolve to 0, comments ignored.
        assertNotNull(cache.prepareRuntimeShader(ShaderPreset.CUSTOM, src, 64f, 32f, 1.5f, 2f, null, ov1));
        assertEquals(1, cache.compileAttempts());
        assertEquals("f2:64.0,32.0", bound.get("iResolution"));
        assertEquals("f1:1.5", bound.get("iTime"));
        assertEquals("f1:2.0", bound.get("iScale"));
        assertEquals("f1:3.25", bound.get("uGain"));
        assertEquals("f2:0.25,0.75", bound.get("uCenter"));
        assertEquals("f3:1.0,2.0,3.0", bound.get("uDir"));
        assertEquals("f4:4.0,5.0,6.0,7.0", bound.get("uRect"));
        assertEquals("f4:0.0,0.5,1.0,1.0", bound.get("uTint"));
        assertEquals("i1:-9", bound.get("uMode"));
        assertEquals("f1:0.0", bound.get("uMismatch"));
        assertEquals("f1:0.0", bound.get("uAuthoredOnly"));
        assertFalse(bound.containsKey("fakeLine"));
        assertFalse(bound.containsKey("fakeBlock"));

        // Second node with authored uniforms + kind-mismatched override: falls back to authored, zeroes omitted slots.
        bound.clear();
        final ShaderUniforms.View base = ShaderUniforms.View.tryDecode(new ShaderUniforms.Builder()
                .setVec3("uDir", 7f, 8f, 9f)
                .setColor("uTint", 255, 0, 0, 255)
                .setFloat("uMismatch", 2.75f)
                .setFloat("uAuthoredOnly", 6.5f)
                .encode());
        final SceneReader r2 = attachWithOverrides(shaderScene(2L, ShaderPreset.CUSTOM, 0, true), List.of(
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_F32, Xxh64.constId("uGain"), 8.0f, 0f, 0f, 0f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_I32, Xxh64.constId("uMismatch"), 0f, 0f, 0f, 0f, 99)));
        final ShaderUniforms.ParamOverrideOverlay ov2 = ShaderUniforms.ParamOverrideOverlay.copyFrom(r2, nid);
        assertNotNull(cache.prepareRuntimeShader(ShaderPreset.CUSTOM, src, 64f, 32f, 2f, 1f, base, ov2));
        assertEquals(1, cache.compileAttempts());
        assertEquals("f1:8.0", bound.get("uGain"));
        assertEquals("f2:0.0,0.0", bound.get("uCenter"));
        assertEquals("f3:7.0,8.0,9.0", bound.get("uDir"));
        assertEquals("f4:0.0,0.0,0.0,0.0", bound.get("uRect"));
        assertEquals("f4:1.0,0.0,0.0,1.0", bound.get("uTint"));
        assertEquals("i1:0", bound.get("uMode"));
        assertEquals("f1:2.75", bound.get("uMismatch"));
        assertEquals("f1:6.5", bound.get("uAuthoredOnly"));
    }

    @Test
    public void prepareBatchInvalidatesOnAppearChangeAndClearWithUnchangedTableRow() {
        final Context context = RuntimeEnvironment.getApplication();
        final FrameLayout root = new FrameLayout(context);
        final ShaderRuntimeCache cache = new ShaderRuntimeCache(8, 8, 256, 60f, false);
        final NvShaderAndroidComponent comp = new NvShaderAndroidComponent(cache);
        final NvSceneRenderer renderer = new NvSceneRenderer(
                context, root, 1f, new NvAndroidComponentRegistry().register(comp));
        final TestResourceHost host = new TestResourceHost();

        final byte[] redUniforms = new ShaderUniforms.Builder()
                .setColor("uColorA", 255, 0, 0, 255)
                .setColor("uColorB", 255, 0, 0, 255)
                .setColor("uColorC", 255, 0, 0, 255)
                .setColor("uColorD", 255, 0, 0, 255)
                .encode();
        host.put(10, ShaderUniforms.KIND, ByteBuffer.wrap(redUniforms));

        // Frame 1: red from base uniforms.
        final TestScene f1 = shaderScene(1L, ShaderPreset.MESH_GRADIENT, 10, true);
        final int nid = f1.id(2);
        renderer.apply(f1.reader(), host);
        final View view = renderer.viewOf(nid);
        assertEquals(Color.RED, renderView(view, 32, 32).getPixel(16, 16));

        // Frame 2: override uColorA..D to green with ZERO dirty nodes and ZERO dirty table rows!
        final List<OvRec> greenOvs = List.of(
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_COLOR_RGBA, ShaderPresetEvaluator.U_COLOR_A, 0f, 1f, 0f, 1f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_COLOR_RGBA, ShaderPresetEvaluator.U_COLOR_B, 0f, 1f, 0f, 1f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_COLOR_RGBA, ShaderPresetEvaluator.U_COLOR_C, 0f, 1f, 0f, 1f, 0),
                new OvRec(nid, NvRuntimeAbi.PARAM_OVERRIDE_COLOR_RGBA, ShaderPresetEvaluator.U_COLOR_D, 0f, 1f, 0f, 1f, 0));
        final List<Integer> invalidated = new ArrayList<>();
        final SceneReader r2 = attachWithOverrides(shaderScene(2L, ShaderPreset.MESH_GRADIENT, 10, false), greenOvs);
        comp.prepareBatch(r2, r2.findTable(NvShaderTables.Shader.KEY), host, 1f, false, invalidated::add);
        assertEquals("override appearance must invalidate clean shader node", List.of(nid), invalidated);
        assertEquals(Color.GREEN, renderView(view, 32, 32).getPixel(16, 16));

        // Frame 3: identical overrides -> zero spurious invalidations!
        invalidated.clear();
        final SceneReader r3 = attachWithOverrides(shaderScene(3L, ShaderPreset.MESH_GRADIENT, 10, false), greenOvs);
        comp.prepareBatch(r3, r3.findTable(NvShaderTables.Shader.KEY), host, 1f, false, invalidated::add);
        assertTrue("unchanged overrides must not spuriously invalidate", invalidated.isEmpty());

        // Frame 4: overrides cleared -> invalidates and restores base red uniforms!
        invalidated.clear();
        final SceneReader r4 = attachWithOverrides(shaderScene(4L, ShaderPreset.MESH_GRADIENT, 10, false), List.of());
        comp.prepareBatch(r4, r4.findTable(NvShaderTables.Shader.KEY), host, 1f, false, invalidated::add);
        assertEquals("clearing overrides must invalidate node", List.of(nid), invalidated);
        assertEquals("clearing overrides restores base uniforms", Color.RED, renderView(view, 32, 32).getPixel(16, 16));
    }
}
