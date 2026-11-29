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
import dev.nve.host.SvgPicture;
import dev.nve.host.generated.NveModuleTables;
import dev.nve.host.generated.NveTables;

import java.lang.ref.WeakReference;
import java.util.function.Consumer;
import java.nio.ByteBuffer;
import java.util.ArrayList;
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
        final String cacheKey = inline != null ? NveBitmapCache.encodedKey(res, inline) : url;
        final ImageRequest request = new ImageRequest(this, view, n, cacheKey, inline, url, reqW, reqH, fit, res, reqSeq);
        view.setImageBitmap(request.issue());
    }

    /**
     * One pending image assignment. The process-wide cache retains it until its decode finishes,
     * so the view, node and binder are held weakly (a destroyed Activity is never pinned). It
     * applies a delivered bitmap only while its sequence is still the view's current one, and on
     * the cache's {@code null} "request again" signal (fenced by a purge, or deferred by a full
     * queue) it re-issues itself: retained-mode nodes are not rebound until they change.
     */
    static final class ImageRequest implements Consumer<Bitmap> {
        private final WeakReference<NveResourceViews> owner;
        private final WeakReference<ImageView> view;
        private final WeakReference<NveViewNode> node;
        private final String key;
        private final byte[] inline;
        private final String url;
        private final int reqW;
        private final int reqH;
        private final int fit;
        private final int res;
        private final long seq;

        ImageRequest(NveResourceViews owner, ImageView view, NveViewNode node, String key, byte[] inline,
                String url, int reqW, int reqH, int fit, int res, long seq) {
            this.owner = new WeakReference<>(owner);
            this.view = new WeakReference<>(view);
            this.node = new WeakReference<>(node);
            this.key = key;
            this.inline = inline;
            this.url = url;
            this.reqW = reqW;
            this.reqH = reqH;
            this.fit = fit;
            this.res = res;
            this.seq = seq;
        }

        /** Requests the bitmap; returns it immediately on a cache hit / tiny decode, else {@code null}. */
        Bitmap issue() {
            final NveResourceViews self = owner.get();
            if (self == null) return null;
            return NveBitmapCache.shared().lookupOrLoad(self.appContext, key, inline, url, reqW, reqH, fit, true, this);
        }

        @Override
        public void accept(Bitmap decoded) {
            final ImageView target = view.get();
            final NveViewNode n = node.get();
            final NveResourceViews self = owner.get();
            if (target == null || n == null || self == null) return;
            final Long currentSeq = self.activeImageSeq.get(target);
            if (currentSeq == null || currentSeq != seq || n.resourceId != res) return;
            final Bitmap bitmap = decoded != null ? decoded : issue();
            if (bitmap != null) target.setImageBitmap(bitmap);
        }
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

    void bindSvg(NveViewNode n, SceneReader s, SceneSemantics.Tables t, int i, FrameHost surface, boolean force, int pass) {
        final NveSvgView view = (NveSvgView) n.view;
        final int row = s.rowOf(t.svg, i);
        view.setTint(t.svg.isPresent(row, NveModuleTables.Svg.TINT), t.svg.color(row, NveModuleTables.Svg.TINT));
        final int res = t.svg.u32(row, NveModuleTables.Svg.PICTURE);
        if (res == n.resourceId && !force && !s.isResourceDirty(res)) return;
        index(n, res);
        n.boundPass = pass;
        final ByteBuffer bytes = res == 0 ? null : surface.resource(res);
        view.setPicture(bytes != null && surface.resourceKind().equals(SvgPicture.KIND) ? bytes : null);
    }

    /**
     * Re-reads the bytes of every image / canvas / svg showing resource {@code id}, except those this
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
            if (n.kind == Kind.SVG) bindSvg(n, s, t, i, surface, true, pass);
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
