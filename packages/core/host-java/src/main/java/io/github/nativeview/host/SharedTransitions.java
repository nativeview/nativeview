package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvTables;

import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;

/**
 * Extracts active native {@code nv.shared_transition} sources and matched zoom destinations from a
 * published {@link SceneReader}, and computes predictive-back container-zoom scrub transforms.
 *
 * <p>Shared by Android Views and Jetpack Compose so both toolkits enforce identical hidden-subtree
 * filtering, source/destination matching, and predictive-back scrub geometry.
 */
public final class SharedTransitions {
    private SharedTransitions() {}

    /** Swipe edge constant matching {@code android.window.BackEvent.EDGE_LEFT}. */
    public static final int EDGE_LEFT = 0;
    /** Swipe edge constant matching {@code android.window.BackEvent.EDGE_RIGHT}. */
    public static final int EDGE_RIGHT = 1;

    /** One visible native {@code nv.shared_transition} element anchor in surface dp coordinates. */
    public static final class Source {
        public final int id;
        public final String tag;
        public final float x;
        public final float y;
        public final float width;
        public final float height;

        public Source(int id, String tag, float x, float y, float width, float height) {
            this.id = id;
            this.tag = tag;
            this.x = x;
            this.y = y;
            this.width = width;
            this.height = height;
        }

        @Override public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Source)) return false;
            final Source s = (Source) o;
            return id == s.id && Float.compare(s.x, x) == 0 && Float.compare(s.y, y) == 0
                    && Float.compare(s.width, width) == 0 && Float.compare(s.height, height) == 0
                    && Objects.equals(tag, s.tag);
        }

        @Override public int hashCode() {
            return Objects.hash(id, tag, x, y, width, height);
        }
    }

    /** Active {@code SharedTransitionRole.ZOOM_DESTINATION} container and its matched source (if any). */
    public static final class Destination {
        public final int id;
        public final String tag;
        public final float x;
        public final float y;
        public final float width;
        public final float height;
        /** Matching visible non-descendant source element, or {@code null} when absent. */
        public final Source source;

        public Destination(int id, String tag, float x, float y, float width, float height, Source source) {
            this.id = id;
            this.tag = tag;
            this.x = x;
            this.y = y;
            this.width = width;
            this.height = height;
            this.source = source;
        }

        @Override public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Destination)) return false;
            final Destination d = (Destination) o;
            return id == d.id && Float.compare(d.x, x) == 0 && Float.compare(d.y, y) == 0
                    && Float.compare(d.width, width) == 0 && Float.compare(d.height, height) == 0
                    && Objects.equals(tag, d.tag) && Objects.equals(source, d.source);
        }

        @Override public int hashCode() {
            return Objects.hash(id, tag, x, y, width, height, source);
        }
    }

    /** Frame snapshot of all visible native shared-transition nodes. */
    public static final class Snapshot {
        public static final Snapshot EMPTY = new Snapshot(
                Collections.emptyList(), null, Collections.emptyMap());

        public final List<Source> sources;
        public final Destination destination;
        /** Maps every visible native {@code SharedTransition} node id (sources + destination) to its tag. */
        public final Map<Integer, String> nativeTagsById;

        public Snapshot(List<Source> sources, Destination destination, Map<Integer, String> nativeTagsById) {
            this.sources = sources;
            this.destination = destination;
            this.nativeTagsById = nativeTagsById;
        }

        public boolean isEmpty() {
            return sources.isEmpty() && destination == null && nativeTagsById.isEmpty();
        }

        @Override public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Snapshot)) return false;
            final Snapshot s = (Snapshot) o;
            return Objects.equals(sources, s.sources)
                    && Objects.equals(destination, s.destination)
                    && Objects.equals(nativeTagsById, s.nativeTagsById);
        }

        @Override public int hashCode() {
            return Objects.hash(sources, destination, nativeTagsById);
        }
    }

    /** Reusable 4-float output for container-zoom / predictive-back scrub transforms (dp). */
    public static final class ScrubTransform {
        public float scale = 1f;
        public float translationXDp;
        public float translationYDp;
        public float cornerRadiusDp;
        public float alpha = 1f;
    }

    /**
     * Extracts visible native {@code nv.shared_transition} sources and the active zoom destination.
     * Fast-paths in O(1) to {@link Snapshot#EMPTY} when the table is absent or has zero rows.
     */
    public static Snapshot extract(SceneReader scene, TableReader stTable) {
        if (scene == null || stTable == null || stTable.rowCount() == 0) return Snapshot.EMPTY;

        final int rows = stTable.rowCount();
        final List<int[]> rawSources = new ArrayList<>();
        final List<String> rawSourceTags = new ArrayList<>();
        int destId = 0;
        int destIdx = -1;
        String destTag = null;
        final Map<Integer, String> tagsById = new HashMap<>(rows);

        for (int r = 0; r < rows; r++) {
            final int ownerId = stTable.owner(r);
            if (ownerId == 0) continue;
            final int idx = scene.resolve(ownerId);
            if (idx <= SceneSemantics.ROOT_INDEX || isSubtreeHidden(scene, idx)) continue;
            if (stTable.u32(r, NvTables.SharedTransition.MODE) != NvTables.Values.HeroTransitionMode.NATIVE) {
                continue;
            }
            final String tag = scene.text(stTable, r, NvTables.SharedTransition.TAG);
            if (tag == null || tag.isEmpty()) continue;

            tagsById.put(ownerId, tag);
            final int role = stTable.u32(r, NvTables.SharedTransition.ROLE);
            if (role == NvTables.Values.SharedTransitionRole.ZOOM_DESTINATION) {
                destId = ownerId;
                destIdx = idx;
                destTag = tag;
            } else if (role == NvTables.Values.SharedTransitionRole.ELEMENT) {
                rawSources.add(new int[] { ownerId, idx });
                rawSourceTags.add(tag);
            }
        }

        if (tagsById.isEmpty()) return Snapshot.EMPTY;

        final List<Source> sources = new ArrayList<>(rawSources.size());
        final Map<String, Source> sourceByTag = new HashMap<>(rawSources.size());
        for (int k = 0; k < rawSources.size(); k++) {
            final int sid = rawSources.get(k)[0];
            final int sIdx = rawSources.get(k)[1];
            final String tag = rawSourceTags.get(k);
            if (destId != 0 && isDescendantOf(scene, sIdx, destId)) continue;
            if (sourceByTag.containsKey(tag)) continue;
            final float w = Math.max(0f, SceneSemantics.finite(scene.width(sIdx), 0f));
            final float h = Math.max(0f, SceneSemantics.finite(scene.height(sIdx), 0f));
            if (w <= 0f || h <= 0f) continue;
            final Source src = new Source(
                    sid, tag,
                    SceneSemantics.finite(scene.x(sIdx), 0f),
                    SceneSemantics.finite(scene.y(sIdx), 0f),
                    w, h);
            sources.add(src);
            sourceByTag.put(tag, src);
        }

        Destination destination = null;
        if (destId != 0 && destTag != null) {
            final float dw = Math.max(0f, SceneSemantics.finite(scene.width(destIdx), 0f));
            final float dh = Math.max(0f, SceneSemantics.finite(scene.height(destIdx), 0f));
            destination = new Destination(
                    destId, destTag,
                    SceneSemantics.finite(scene.x(destIdx), 0f),
                    SceneSemantics.finite(scene.y(destIdx), 0f),
                    dw, dh,
                    sourceByTag.get(destTag));
        }

        return new Snapshot(
                Collections.unmodifiableList(sources),
                destination,
                Collections.unmodifiableMap(tagsById));
    }

    /**
     * Computes a container-zoom entry start state (at {@code fraction == 0}: collapsed onto
     * {@code src}, at {@code fraction == 1}: full {@code dest} at identity).
     */
    public static void computeZoomEntry(Destination dest, float fraction, ScrubTransform out) {
        final float t = clamp01(fraction);
        if (dest == null || dest.source == null || dest.width <= 0f || dest.height <= 0f) {
            out.scale = 1f;
            out.translationXDp = 0f;
            out.translationYDp = 0f;
            out.cornerRadiusDp = 0f;
            out.alpha = 1f;
            return;
        }
        final Source src = dest.source;
        final float startScale = clamp(
                Math.max(src.width / dest.width, src.height / dest.height), 0.15f, 1f);
        final float destCx = dest.x + dest.width * 0.5f;
        final float destCy = dest.y + dest.height * 0.5f;
        final float srcCx = src.x + src.width * 0.5f;
        final float srcCy = src.y + src.height * 0.5f;
        final float inv = 1f - t;
        out.scale = startScale + (1f - startScale) * t;
        out.translationXDp = (srcCx - destCx) * inv;
        out.translationYDp = (srcCy - destCy) * inv;
        out.cornerRadiusDp = 24f * inv;
        out.alpha = 0.85f + 0.15f * t;
    }

    /**
     * Computes live Material predictive-back container-zoom scrub geometry for {@code progress} in
     * {@code [0, 1]} and {@code swipeEdge} ({@link #EDGE_LEFT} or {@link #EDGE_RIGHT}).
     *
     * <p>Pulls the active destination screen smoothly toward its matched source thumbnail when
     * present (max shrink 0.82x with gentle center pull + 28dp rounded corners), or follows
     * Material 3 predictive-back 0.90x edge-shifted shrink when no source anchor is matched.
     */
    public static void computePredictiveBackScrub(
            Destination dest, float progress, int swipeEdge, ScrubTransform out) {
        final float p = clamp01(progress);
        if (p <= 0f || dest == null || dest.width <= 0f || dest.height <= 0f) {
            out.scale = 1f;
            out.translationXDp = 0f;
            out.translationYDp = 0f;
            out.cornerRadiusDp = 0f;
            out.alpha = 1f;
            return;
        }
        // Decelerated ease-out curve matching Material 3 predictive-back feel.
        final float eased = 1f - (1f - p) * (1f - p);
        final float edgeSign = swipeEdge == EDGE_RIGHT ? -1f : 1f;
        if (dest.source != null) {
            final Source src = dest.source;
            final float minScale = clamp(
                    Math.max(src.width / dest.width, src.height / dest.height), 0.35f, 0.85f);
            final float targetScale = Math.max(0.72f, minScale);
            final float destCx = dest.x + dest.width * 0.5f;
            final float destCy = dest.y + dest.height * 0.5f;
            final float srcCx = src.x + src.width * 0.5f;
            final float srcCy = src.y + src.height * 0.5f;
            out.scale = 1f - (1f - targetScale) * eased;
            // Pull 35% of the way toward the source thumbnail plus subtle edge drift.
            out.translationXDp = (srcCx - destCx) * 0.35f * eased + edgeSign * 8f * eased;
            out.translationYDp = (srcCy - destCy) * 0.35f * eased;
            out.cornerRadiusDp = 28f * eased;
            out.alpha = 1f - 0.08f * eased;
        } else {
            out.scale = 1f - 0.10f * eased;
            out.translationXDp = edgeSign * Math.min(24f, dest.width * 0.05f) * eased;
            out.translationYDp = 0f;
            out.cornerRadiusDp = 24f * eased;
            out.alpha = 1f;
        }
    }

    private static boolean isSubtreeHidden(SceneReader s, int startIdx) {
        int cur = startIdx;
        final int cap = s.nodeCapacity();
        for (int hop = 0; hop <= cap && cur > 0; hop++) {
            if (!s.isLive(cur) || SceneSemantics.displayNone(s, cur)) return true;
            final int p = s.parent(cur);
            if (p == 0) break;
            final int pIdx = s.resolve(p);
            if (pIdx <= 0 || pIdx == cur) break;
            cur = pIdx;
        }
        return false;
    }

    private static boolean isDescendantOf(SceneReader s, int startIdx, int ancestorId) {
        int cur = startIdx;
        final int cap = s.nodeCapacity();
        for (int hop = 0; hop <= cap && cur > 0; hop++) {
            if (!s.isLive(cur)) return false;
            if (s.nodeId(cur) == ancestorId) return true;
            final int p = s.parent(cur);
            if (p == 0) break;
            final int pIdx = s.resolve(p);
            if (pIdx <= 0 || pIdx == cur) break;
            cur = pIdx;
        }
        return false;
    }

    private static float clamp01(float v) {
        if (!Float.isFinite(v) || v <= 0f) return 0f;
        return Math.min(1f, v);
    }

    private static float clamp(float v, float lo, float hi) {
        if (!Float.isFinite(v)) return lo;
        return Math.max(lo, Math.min(hi, v));
    }
}
