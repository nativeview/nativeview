package dev.nve.android;

import android.content.Context;
import android.graphics.Bitmap;
import android.widget.ImageView;

import dev.nve.host.DrawList;
import dev.nve.host.FrameHost;
import dev.nve.host.ImageSource;
import dev.nve.host.SceneReader;
import dev.nve.host.SceneSemantics;
import dev.nve.host.SceneSemantics.Kind;
import dev.nve.host.generated.NveModuleTables;
import dev.nve.host.generated.NveTables;

import java.lang.ref.WeakReference;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.WeakHashMap;

/**
 * Image / canvas views and the resource ids they show: binds resource bytes into the views and,
 * indexed by resource id, rebinds a dirty id's users in O(users). Every bind stamps the
 * renderer's pass, so bytes are read and decoded at most once per node per frame. Async off-UI
 * bitmap loads hold {@code applicationContext} only and fence UI assignment via per-view monotonic
 * sequences stored in {@link #activeImageSeq} (never clobbering {@code view.setTag(testId)}).
 */
final class NveResourceViews {
    private final Context appContext;
    private float density;
    private final Map<Integer, List<NveViewNode>> byResource = new HashMap<>();
    private final WeakHashMap<ImageView, Long> activeImageSeq = new WeakHashMap<>();

    NveResourceViews(Context context) {
        this(context, context != null && context.getResources() != null
                ? context.getResources().getDisplayMetrics().density : 1f);
    }

    NveResourceViews(Context context, float density) {
        this.appContext = context != null && context.getApplicationContext() != null
                ? context.getApplicationContext() : context;
        this.density = Float.isFinite(density) && density > 0f ? density : 1f;
    }

    void setDensity(float nextDensity) {
        if (Float.isFinite(nextDensity) && nextDensity > 0f) {
            this.density = nextDensity;
        }
    }

    void clear() {
        for (List<NveViewNode> users : byResource.values()) {
            for (int k = 0; k < users.size(); k++) {
                users.get(k).imageRequestSeq++;
            }
        }
        byResource.clear();
        activeImageSeq.clear();
    }

    /** Forgets {@code n} (its view is dropped) and cancels any pending async image assignment. */
    void unbind(NveViewNode n) {
        n.imageRequestSeq++;
        if (n.view instanceof ImageView) {
            activeImageSeq.remove((ImageView) n.view);
        }
        index(n, 0);
    }

    /** Re-reads the image when its resource id changed or {@code force} (dirty bytes, new view). */
    void bindImage(NveViewNode n, SceneReader s, SceneSemantics.Tables t, int i, FrameHost surface, boolean force, int pass) {
        final ImageView view = (ImageView) n.view;
        final int row = s.rowOf(t.image, i);
        final int fit = t.image.u32(row, NveTables.Image.FIT);
        view.setScaleType(NveViewStyle.scaleType(fit));
        final String alt = s.text(t.image, row, NveTables.Image.ALT);
        if (view.getContentDescription() == null && !alt.isEmpty()) view.setContentDescription(alt);
        final int res = t.image.u32(row, NveTables.Image.SRC);
        if (res == n.resourceId && !force && !s.isResourceDirty(res)) return;
        index(n, res);
        n.boundPass = pass;
        final long reqSeq = ++n.imageRequestSeq;
        activeImageSeq.put(view, reqSeq);

        final ByteBuffer bytes = res == 0 ? null : surface.resource(res);
        if (bytes == null || !surface.resourceKind().equals(ImageSource.KIND)) {
            view.setImageBitmap(null);
            return;
        }
        final ImageSource src;
        try {
            src = ImageSource.decode(bytes);
        } catch (RuntimeException corrupt) {
            view.setImageBitmap(null);  // a malformed source renders empty, like a broken <img>
            return;
        }

        final int reqW = Math.max(0, Math.round(s.width(i) * density));
        final int reqH = Math.max(0, Math.round(s.height(i) * density));
        final byte[] inline = src.bytes();
        final String url = inline == null ? src.url : null;
        final String cacheKey = inline != null
                ? ("nve-res://enc/" + res + "/" + inline.length + "/" + Arrays.hashCode(inline))
                : url;

        // The process-wide cache retains waiters until their decode finishes: capture the view,
        // node and binder weakly so a destroyed Activity is never pinned by a pending decode.
        final WeakReference<ImageView> weakView = new WeakReference<>(view);
        final WeakReference<NveViewNode> weakNode = new WeakReference<>(n);
        final WeakReference<NveResourceViews> weakSelf = new WeakReference<>(this);
        final Bitmap immediate = NveBitmapCache.shared().lookupOrLoad(
                appContext,
                cacheKey,
                inline,
                url,
                reqW,
                reqH,
                fit,
                true,
                decoded -> {
                    final ImageView target = weakView.get();
                    final NveViewNode node = weakNode.get();
                    final NveResourceViews self = weakSelf.get();
                    if (target == null || node == null || self == null) return;
                    final Long currentSeq = self.activeImageSeq.get(target);
                    if (currentSeq != null && currentSeq == reqSeq && node.resourceId == res) {
                        target.setImageBitmap(decoded);
                    }
                });
        view.setImageBitmap(immediate);
    }

    void bindCanvas(NveViewNode n, SceneReader s, SceneSemantics.Tables t, int i, FrameHost surface, boolean force, int pass) {
        final NveCanvasView view = (NveCanvasView) n.view;
        final int res = t.canvas.u32(s.rowOf(t.canvas, i), NveModuleTables.Canvas.DRAW_LIST);
        if (res == n.resourceId && !force && !s.isResourceDirty(res)) return;
        index(n, res);
        n.boundPass = pass;
        final ByteBuffer bytes = res == 0 ? null : surface.resource(res);
        if (bytes == null || !surface.resourceKind().equals(DrawList.KIND)) {
            view.clearDrawList();
        } else {
            view.setDrawList(bytes);  // copied: the frame's buffer dies at release
        }
    }

    /**
     * Re-reads the bytes of every image / canvas showing resource {@code id}, except those this
     * pass already bound (a dirty node showing a dirty resource is decoded once, not twice).
     * Clean users keep their resource id, so {@code users} is not modified while iterated.
     */
    void rebind(SceneReader s, SceneSemantics.Tables t, FrameHost surface, int id, int pass) {
        final List<NveViewNode> users = byResource.get(id);
        if (users == null) return;
        for (int k = 0; k < users.size(); k++) {
            final NveViewNode n = users.get(k);
            if (n.boundPass == pass) continue;
            final int i = s.resolve(n.id);
            if (i <= 0) continue;
            if (n.kind == Kind.IMAGE) bindImage(n, s, t, i, surface, true, pass);
            if (n.kind == Kind.CANVAS) bindCanvas(n, s, t, i, surface, true, pass);
        }
    }

    private void index(NveViewNode n, int id) {
        if (n.resourceId == id) return;
        if (n.resourceId != 0) {
            final List<NveViewNode> users = byResource.get(n.resourceId);
            if (users != null && users.remove(n) && users.isEmpty()) byResource.remove(n.resourceId);
        }
        n.resourceId = id;
        if (id != 0) byResource.computeIfAbsent(id, k -> new ArrayList<>(1)).add(n);
    }

}
