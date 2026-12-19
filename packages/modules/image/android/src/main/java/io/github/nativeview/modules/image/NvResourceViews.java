package io.github.nativeview.modules.image;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.PorterDuff;
import android.graphics.drawable.BitmapDrawable;
import android.graphics.drawable.Drawable;
import android.widget.ImageView;

import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.mediafit.MediaFitPlacement;
import io.github.nativeview.mediafit.generated.NvMediaFitValues;
import io.github.nativeview.modules.image.generated.NvImageTables;

import java.lang.ref.WeakReference;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.WeakHashMap;
import java.util.function.Consumer;

/**
 * Image views and the resource ids they show: binds resource bytes into {@link ImageView}s and,
 * indexed by resource id, rebinds a dirty id's users in O(users). Every bind stamps the frame's
 * monotonic pass, so bytes are read and decoded at most once per node per frame. Async off-UI
 * bitmap loads hold {@code applicationContext} only and fence UI assignment via per-view monotonic
 * sequences stored in {@link #activeImageSeq} (never clobbering {@code view.setTag(testId)}).
 */
final class NvResourceViews {
    /** Per-node retained image binding state owned by this resource binder. */
    static final class ImageSlot {
        final int nodeId;
        final ImageView view;
        int resourceId;
        long requestSeq;
        long boundFrameId;
        int boundEpoch;
        float boundDensity;
        int boundBucket = -1;
        boolean filterBitmap = true;
        String appliedAlt;

        ImageSlot(int nodeId, ImageView view) {
            this.nodeId = nodeId;
            this.view = view;
        }
    }

    private final Context appContext;
    private final NvBitmapCache cache;
    private final Map<Integer, ImageSlot> slotsByNode = new HashMap<>();
    private final Map<Integer, List<ImageSlot>> byResource = new HashMap<>();
    private final WeakHashMap<ImageView, Long> activeImageSeq = new WeakHashMap<>();

    NvResourceViews(Context context) {
        this(context, NvBitmapCache.shared());
    }

    NvResourceViews(Context context, NvBitmapCache cache) {
        this.appContext = context != null && context.getApplicationContext() != null
                ? context.getApplicationContext() : context;
        this.cache = cache != null ? cache : NvBitmapCache.shared();
    }

    void clear() {
        for (ImageSlot slot : slotsByNode.values()) {
            slot.requestSeq++;
        }
        slotsByNode.clear();
        byResource.clear();
        activeImageSeq.clear();
    }

    /** Registers {@code view} for {@code nodeId} and binds its initial image row. */
    void mount(int nodeId, ImageView view, SceneReader s, TableReader table, FrameHost surface, float density) {
        unbind(nodeId);
        final ImageSlot slot = new ImageSlot(nodeId, view);
        slotsByNode.put(nodeId, slot);
        bindImage(slot, s, table, surface, density, true);
    }

    /** Re-syncs an existing mounted {@link ImageView} from {@code nv.image}. */
    void sync(int nodeId, ImageView view, SceneReader s, TableReader table, FrameHost surface, float density, boolean full) {
        ImageSlot slot = slotsByNode.get(nodeId);
        if (slot == null || slot.view != view) {
            mount(nodeId, view, s, table, surface, density);
            return;
        }
        bindImage(slot, s, table, surface, density, full);
    }

    /** Forgets {@code nodeId} (its view is dropped) and cancels any pending async image assignment. */
    void unbind(int nodeId) {
        final ImageSlot slot = slotsByNode.remove(nodeId);
        if (slot == null) return;
        slot.requestSeq++;
        activeImageSeq.remove(slot.view);
        index(slot, 0);
    }

    private static boolean hasExplicitAccessibilityLabel(SceneReader s, int nodeIndex) {
        final TableReader a11y = s.findTable(NvTables.Accessibility.KEY);
        if (a11y == null) return false;
        final int row = s.rowOf(a11y, nodeIndex);
        return row >= 0 && !s.text(a11y, row, NvTables.Accessibility.LABEL).isEmpty();
    }

    /** Re-reads the image when its resource id, density, or size bucket changed, or {@code force}. */
    void bindImage(ImageSlot slot, SceneReader s, TableReader table, FrameHost surface, float density, boolean force) {
        final int i = s.resolve(slot.nodeId);
        if (i <= 0) return;
        final int row = s.rowOf(table, i);
        if (row < 0) return;
        final ImageView view = slot.view;
        final MediaFitPlacement.Framing framing = ImageFraming.read(table, row);
        final int fit = framing.fit;
        if (view instanceof FramedImageView) ((FramedImageView) view).setFraming(framing);
        final int sampling = table.u32(row, NvImageTables.Image.SAMPLING);
        final boolean filterBitmap = sampling != NvMediaFitValues.ImageSampling.NEAREST;
        slot.filterBitmap = filterBitmap;
        applyFilterBitmap(view, filterBitmap);
        if (table.isPresent(row, NvImageTables.Image.TINT)) {
            view.setColorFilter(Rgba.toArgb(table.color(row, NvImageTables.Image.TINT)), PorterDuff.Mode.SRC_IN);
        } else {
            view.clearColorFilter();
        }
        final String alt = s.text(table, row, NvImageTables.Image.ALT);
        final CharSequence currentDesc = view.getContentDescription();
        if (!hasExplicitAccessibilityLabel(s, i)
                && (currentDesc == null || Objects.equals(currentDesc, slot.appliedAlt))) {
            final String nextAlt = alt.isEmpty() ? null : alt;
            if (!Objects.equals(currentDesc, nextAlt)) view.setContentDescription(nextAlt);
            slot.appliedAlt = nextAlt;
        } else {
            slot.appliedAlt = null;
        }
        final float d = Float.isFinite(density) && density > 0f ? density : 1f;
        // A zoomed-in view box is shown larger than the box, so decode for its displayed size.
        final float[] target = framing.decodeTarget(s.width(i) * d, s.height(i) * d);
        final int reqW = Math.max(0, Math.round(target[0]));
        final int reqH = Math.max(0, Math.round(target[1]));
        final int bucket = NvBitmapCache.requestedBucket(reqW, reqH, fit);
        final int res = table.u32(row, NvImageTables.Image.SRC);
        if (res == slot.resourceId && !force && !s.isResourceDirty(res)
                && slot.boundDensity == d && slot.boundBucket == bucket) {
            return;
        }
        index(slot, res);
        slot.boundFrameId = s.frameId();
        slot.boundEpoch = s.sceneEpoch();
        slot.boundDensity = d;
        slot.boundBucket = bucket;
        final long reqSeq = ++slot.requestSeq;
        activeImageSeq.put(view, reqSeq);

        final ByteBuffer bytes = res == 0 ? null : surface.resource(res);
        if (bytes == null || !surface.resourceKind().equals(ImageSource.KIND)) {
            view.setImageDrawable(null);
            return;
        }
        final ImageSource src;
        try {
            src = ImageSource.decode(bytes);
        } catch (RuntimeException corrupt) {
            view.setImageDrawable(null);  // a malformed source renders empty, like a broken <img>
            return;
        }

        // Fast zero-copy cache hit path for inline encoded bytes: compute the cache key directly
        // over the DirectByteBuffer slice and skip `src.bytes()` copy whenever already cached.
        if (src.encoded != null) {
            final String fastKey = NvBitmapCache.encodedKey(res, src.encoded);
            final Bitmap hit = cache.getSync(fastKey, reqW, reqH, fit);
            if (hit != null) {
                setImageBitmapWithSampling(view, hit, slot.filterBitmap);
                return;
            }
            final byte[] inline = src.bytes();
            final ImageRequest request = new ImageRequest(this, view, slot, fastKey, inline, null, reqW, reqH, fit, res, reqSeq);
            final Bitmap immediate = request.issue();
            if (immediate != null) setImageBitmapWithSampling(view, immediate, slot.filterBitmap);
            else view.setImageDrawable(null);
            return;
        }

        final byte[] inline = src.bytes();
        final String url = inline == null ? src.url : null;
        final String cacheKey = inline != null ? NvBitmapCache.encodedKey(res, inline) : url;
        final ImageRequest request = new ImageRequest(this, view, slot, cacheKey, inline, url, reqW, reqH, fit, res, reqSeq);
        final Bitmap immediate = request.issue();
        if (immediate != null) setImageBitmapWithSampling(view, immediate, slot.filterBitmap);
        else view.setImageDrawable(null);
    }

    private static void applyFilterBitmap(ImageView view, boolean filterBitmap) {
        final Drawable drawable = view.getDrawable();
        if (drawable instanceof BitmapDrawable) {
            final BitmapDrawable bd = (BitmapDrawable) drawable;
            if (bd.getPaint().isFilterBitmap() != filterBitmap) {
                bd.setFilterBitmap(filterBitmap);
            }
        }
    }

    private static void setImageBitmapWithSampling(ImageView view, Bitmap bitmap, boolean filterBitmap) {
        view.setImageBitmap(bitmap);
        applyFilterBitmap(view, filterBitmap);
    }

    /**
     * One pending image assignment. The process-wide cache retains it until its decode finishes,
     * so the view, slot and binder are held weakly (a destroyed Activity is never pinned). It
     * applies a delivered bitmap only while its sequence is still the view's current one, and on
     * the cache's {@code null} "request again" signal (fenced by a purge, or deferred by a full
     * queue) it re-issues itself: retained-mode nodes are not rebound until they change.
     */
    static final class ImageRequest implements Consumer<Bitmap> {
        private final WeakReference<NvResourceViews> owner;
        private final WeakReference<ImageView> view;
        private final WeakReference<ImageSlot> slot;
        private final String key;
        private final byte[] inline;
        private final String url;
        private final int reqW;
        private final int reqH;
        private final int fit;
        private final int res;
        private final long seq;

        ImageRequest(NvResourceViews owner, ImageView view, ImageSlot slot, String key, byte[] inline,
                String url, int reqW, int reqH, int fit, int res, long seq) {
            this.owner = new WeakReference<>(owner);
            this.view = new WeakReference<>(view);
            this.slot = new WeakReference<>(slot);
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
            final NvResourceViews self = owner.get();
            if (self == null) return null;
            return self.cache.lookupOrLoad(self.appContext, key, inline, url, reqW, reqH, fit, true, this);
        }

        @Override
        public void accept(Bitmap decoded) {
            final ImageView target = view.get();
            final ImageSlot s = slot.get();
            final NvResourceViews self = owner.get();
            if (target == null || s == null || self == null) return;
            final Long currentSeq = self.activeImageSeq.get(target);
            if (currentSeq == null || currentSeq != seq || s.resourceId != res) return;
            final Bitmap bitmap = decoded != null ? decoded : issue();
            if (bitmap != null) setImageBitmapWithSampling(target, bitmap, s.filterBitmap);
        }
    }

    /**
     * Re-reads the bytes of every image view showing resource {@code id}, except those this frame
     * already bound (a dirty node showing a dirty resource is decoded once, not twice).
     */
    void rebind(SceneReader s, TableReader table, FrameHost surface, int id, float density) {
        final List<ImageSlot> users = byResource.get(id);
        if (users == null) return;
        final long frameId = s.frameId();
        final int epoch = s.sceneEpoch();
        for (int k = 0; k < users.size(); k++) {
            final ImageSlot slot = users.get(k);
            if (slot.boundFrameId == frameId && slot.boundEpoch == epoch) continue;
            bindImage(slot, s, table, surface, density, true);
        }
    }

    private void index(ImageSlot slot, int id) {
        if (slot.resourceId == id) return;
        if (slot.resourceId != 0) {
            final List<ImageSlot> users = byResource.get(slot.resourceId);
            if (users != null && users.remove(slot) && users.isEmpty()) byResource.remove(slot.resourceId);
        }
        slot.resourceId = id;
        if (id != 0) byResource.computeIfAbsent(id, k -> new ArrayList<>(1)).add(slot);
    }
}
