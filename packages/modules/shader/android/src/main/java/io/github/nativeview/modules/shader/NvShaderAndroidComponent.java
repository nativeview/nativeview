package io.github.nativeview.modules.shader;

import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.Shader;
import io.github.nativeview.android.NvAndroidPaintComponent;
import io.github.nativeview.android.NvPaintLayer;
import io.github.nativeview.android.ResourcePaintTableCache;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.shader.generated.NvShaderTables;
import io.github.nativeview.modules.shader.generated.NvShaderTables.Values.ShaderPreset;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NvAndroidPaintComponent} for {@code nv.shader}:
 * renders via {@code android.graphics.RuntimeShader} on API >= 33 (with negative-cached compile
 * failure handling) and automatically falls back to a bounded-LRU CPU preset {@link Bitmap} cache
 * on API < 33 or environments lacking hardware {@code RuntimeShader}.
 */
public final class NvShaderAndroidComponent implements NvAndroidPaintComponent {
    private static final class Entry extends ResourcePaintTableCache.Entry {
        int preset = ShaderPreset.MESH_GRADIENT;
        float timeS;
        int shaderFlags = ShaderFlags.DEFAULT;
        float borderRadiusDp;
        byte[] sourceBytes;
        ShaderSource.View source;
        int uniformsResourceId;
        long uniformsBoundPass;
        byte[] uniformsBytes;
        ShaderUniforms.View uniforms;
    }

    private final ShaderRuntimeCache runtimeCache;
    private final Map<Integer, List<Integer>> byUniformsResource = new HashMap<>();
    private final ResourcePaintTableCache<Entry> cache = new ResourcePaintTableCache<>(Entry::new, this::bindRow);
    private final Paint shaderPaint = NvAndroidPaintComponent.newFillPaint();
    private final Paint bitmapPaint = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final Rect srcRect = new Rect();
    private final RectF dstRect = new RectF();
    private final Path clipPath = new Path();

    private TableReader activeVisualTable;
    private boolean inFullSync;
    private long uniformsPass;

    public NvShaderAndroidComponent() {
        this(new ShaderRuntimeCache());
    }

    public NvShaderAndroidComponent(ShaderRuntimeCache runtimeCache) {
        this.runtimeCache = runtimeCache != null ? runtimeCache : new ShaderRuntimeCache();
    }

    public ShaderRuntimeCache runtimeCache() {
        return runtimeCache;
    }

    @Override
    public Key64 tableKey() {
        return NvShaderTables.Shader.KEY;
    }

    @Override
    public NvPaintLayer paintLayer() {
        return NvPaintLayer.BEFORE_BORDERS;
    }

    @Override
    public void clear() {
        cache.clear();
        byUniformsResource.clear();
        runtimeCache.clear();
        uniformsPass = 0L;
    }

    @Override
    public void onMemoryPressure(int level) {
        runtimeCache.onMemoryPressure(level);
    }

    @Override
    public void prepareBatch(
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean fullSync,
            IntConsumer invalidateNode) {
        uniformsPass++;
        activeVisualTable = scene.findTable(NvTables.Visual.KEY);
        try {
            if (fullSync) {
                byUniformsResource.clear();
                inFullSync = true;
                try {
                    cache.prepareBatch(scene, table, host, true, invalidateNode);
                } finally {
                    inFullSync = false;
                }
                return;
            }

            for (int k = 0; k < scene.removedCount(); k++) {
                final int id = scene.removedId(k);
                final Entry e = cache.get(id);
                if (e != null) indexUniforms(e, id, 0);
            }
            for (int k = 0; k < table.detachedCount(); k++) {
                final int id = table.detachedOwner(k);
                final Entry e = cache.get(id);
                if (e != null) indexUniforms(e, id, 0);
            }

            cache.prepareBatch(scene, table, host, false, invalidateNode);

            // Secondary reverse index: dirty uniforms resource whose source stayed clean.
            for (int k = 0; k < scene.dirtyResourceCount(); k++) {
                final int resId = scene.dirtyResource(k);
                final List<Integer> users = byUniformsResource.get(resId);
                if (users == null) continue;
                for (int u = users.size() - 1; u >= 0; u--) {
                    if (u >= users.size()) continue;
                    final int nodeId = users.get(u);
                    final Entry entry = cache.get(nodeId);
                    if (entry == null) {
                        users.remove(u);
                        continue;
                    }
                    if (entry.uniformsBoundPass == uniformsPass) continue;
                    entry.uniformsBoundPass = uniformsPass;
                    if (reloadUniforms(entry, resId, host)) {
                        invalidateNode.accept(nodeId);
                    }
                }
                if (users.isEmpty()) byUniformsResource.remove(resId);
            }
        } finally {
            activeVisualTable = null;
        }
    }

    private boolean bindRow(
            Entry entry,
            int nodeId,
            TableReader table,
            int row,
            SceneReader scene,
            FrameHost host,
            boolean force) {
        if (inFullSync) {
            entry.uniformsResourceId = 0;
        }
        boolean changed = false;

        final int preset = table.u32(row, NvShaderTables.Shader.PRESET);
        final float timeS = ShaderUniforms.sanitizeF32(table.f32(row, NvShaderTables.Shader.TIME_S));
        final int flags = table.u32(row, NvShaderTables.Shader.SHADER_FLAGS);
        final float radiusDp = readBorderRadiusDp(scene, nodeId);

        if (entry.preset != preset
                || Float.floatToRawIntBits(entry.timeS) != Float.floatToRawIntBits(timeS)
                || entry.shaderFlags != flags
                || Float.floatToRawIntBits(entry.borderRadiusDp) != Float.floatToRawIntBits(radiusDp)) {
            entry.preset = preset;
            entry.timeS = timeS;
            entry.shaderFlags = flags;
            entry.borderRadiusDp = radiusDp;
            changed = true;
        }

        final int sourceId = table.u32(row, NvShaderTables.Shader.SOURCE);
        if (sourceId != entry.resourceId() || force || (sourceId != 0 && scene.isResourceDirty(sourceId))) {
            cache.indexResource(entry, nodeId, sourceId);
            final byte[] nextSrc = copyResource(host, sourceId, NvShaderTables.Shader.SOURCE_RESOURCE_KIND);
            if (!Arrays.equals(nextSrc, entry.sourceBytes)) {
                entry.sourceBytes = nextSrc;
                entry.source = nextSrc == null ? null : ShaderSource.View.tryDecode(nextSrc);
                changed = true;
            }
        }

        final int uniformsId = table.u32(row, NvShaderTables.Shader.UNIFORMS);
        final boolean uniformsIdChanged = uniformsId != entry.uniformsResourceId;
        indexUniforms(entry, nodeId, uniformsId);
        if (uniformsIdChanged || force || (uniformsId != 0 && scene.isResourceDirty(uniformsId))) {
            entry.uniformsBoundPass = uniformsPass;
            if (reloadUniforms(entry, uniformsId, host)) {
                changed = true;
            }
        }
        return changed;
    }

    private float readBorderRadiusDp(SceneReader scene, int nodeId) {
        final TableReader visual = activeVisualTable;
        if (visual == null) return 0f;
        final int idx = scene.resolve(nodeId);
        if (idx < 0) return 0f;
        final int vRow = scene.rowOf(visual, idx);
        if (vRow < 0) return 0f;
        final float r = visual.f32(vRow, NvTables.Visual.BORDER_RADIUS);
        return Float.isFinite(r) && r > 0f ? r : 0f;
    }

    private boolean reloadUniforms(Entry entry, int uniformsId, FrameHost host) {
        final byte[] nextBytes = copyResource(host, uniformsId, NvShaderTables.Shader.UNIFORMS_RESOURCE_KIND);
        if (Arrays.equals(nextBytes, entry.uniformsBytes)) return false;
        entry.uniformsBytes = nextBytes;
        entry.uniforms = nextBytes == null ? null : ShaderUniforms.View.tryDecode(nextBytes);
        return true;
    }

    private static byte[] copyResource(FrameHost host, int resId, Key64 expectedKind) {
        if (resId == 0 || host == null) return null;
        final ByteBuffer buf = host.resource(resId);
        if (buf == null || !expectedKind.equals(host.resourceKind())) return null;
        final byte[] out = new byte[buf.remaining()];
        buf.duplicate().get(out);
        return out;
    }

    private void indexUniforms(Entry entry, int nodeId, int nextId) {
        if (entry.uniformsResourceId == nextId) return;
        if (entry.uniformsResourceId != 0) {
            final List<Integer> users = byUniformsResource.get(entry.uniformsResourceId);
            if (users != null && users.remove(Integer.valueOf(nodeId)) && users.isEmpty()) {
                byUniformsResource.remove(entry.uniformsResourceId);
            }
        }
        entry.uniformsResourceId = nextId;
        if (nextId != 0) {
            byUniformsResource.computeIfAbsent(nextId, k -> new ArrayList<>(1)).add(nodeId);
        }
    }

    @Override
    public void paint(int nodeId, Canvas canvas, int widthPx, int heightPx, float density) {
        final Entry entry = cache.get(nodeId);
        if (entry == null || widthPx <= 0 || heightPx <= 0) return;
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        final boolean clip = ShaderFlags.isClipToBounds(entry.shaderFlags);
        final float radiusPx = clip && entry.borderRadiusDp > 0f
                ? Math.min(entry.borderRadiusDp * d, Math.min(widthPx, heightPx) * 0.5f)
                : 0f;

        dstRect.set(0f, 0f, widthPx, heightPx);
        final int saveCount = clip ? canvas.save() : -1;
        if (clip) {
            if (radiusPx > 0f) {
                clipPath.rewind();
                clipPath.addRoundRect(dstRect, radiusPx, radiusPx, Path.Direction.CW);
                canvas.clipPath(clipPath);
            } else {
                canvas.clipRect(dstRect);
            }
        }
        try {
            if (canvas.isHardwareAccelerated()) {
                final Shader runtime = runtimeCache.prepareRuntimeShader(
                        entry.preset, entry.source, widthPx, heightPx, entry.timeS, d, entry.uniforms);
                if (runtime != null) {
                    shaderPaint.setShader(runtime);
                    try {
                        canvas.drawRect(dstRect, shaderPaint);
                        return;
                    } catch (IllegalArgumentException | UnsupportedOperationException ignored) {
                        // Fall back to CPU preset bitmap if the Canvas rejects hardware RuntimeShader.
                    } finally {
                        shaderPaint.setShader(null);
                    }
                }
            }
            final Bitmap fallback = runtimeCache.getOrRenderFallbackBitmap(
                    entry.preset, widthPx, heightPx, entry.timeS, entry.uniforms);
            if (fallback != null) {
                srcRect.set(0, 0, fallback.getWidth(), fallback.getHeight());
                canvas.drawBitmap(fallback, srcRect, dstRect, bitmapPaint);
            }
        } finally {
            if (clip) {
                canvas.restoreToCount(saveCount);
            }
        }
    }
}
