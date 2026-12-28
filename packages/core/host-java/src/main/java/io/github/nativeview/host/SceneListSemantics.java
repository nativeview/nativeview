package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvTables;

/**
 * Zero-allocation list item set position ({@code posinset}) and set size ({@code setsize}) helpers
 * shared by Android Views and Jetpack Compose.
 *
 * <p>Reads {@code SceneFacts::box_kinds} via {@link SceneSemantics#displayNone} so {@code @media},
 * {@code show_on}, state-hidden, and {@code Display::None} items are excluded consistently with
 * core layout and AccessKit.
 */
public final class SceneListSemantics {
    private SceneListSemantics() {}

    /** {@code true} when {@code index} is a live, displayed node with explicit {@code ListItem} role. */
    public static boolean isCountedListItem(SceneReader s, TableReader a11y, int index) {
        if (s == null || a11y == null || index <= 0 || SceneSemantics.displayNone(s, index)) return false;
        final int r = s.rowOf(a11y, index);
        return r >= 0 && a11y.u32Or(r, NvTables.Accessibility.ROLE, -1) == NvTables.Values.AriaRole.LIST_ITEM;
    }

    /**
     * Packed 1-based {@code (posInSet << 32) | setSize} of list item {@code index} among its
     * parent's counted list items, or {@code 0L} when not a counted list item.
     */
    public static long listItemSetPosition(SceneReader s, TableReader a11y, int index) {
        if (!isCountedListItem(s, a11y, index)) return 0L;
        final int parentId = s.parent(index);
        if (parentId == 0) return 0L;
        final int parent = s.resolve(parentId);
        if (parent <= 0 || parent == index) return 0L;
        final int n = s.childCount(parent);
        int count = 0;
        int pos = 0;
        for (int k = 0; k < n; k++) {
            final int ci = s.resolve(s.childId(parent, k));
            if (!isCountedListItem(s, a11y, ci)) continue;
            count++;
            if (ci == index) pos = count;
        }
        return pos == 0 ? 0L : (((long) pos) << 32) | (count & 0xFFFF_FFFFL);
    }

    public static int unpackPosInSet(long packed) { return (int) (packed >>> 32); }

    public static int unpackSetSize(long packed) { return (int) packed; }

    /** Number of counted (non-hidden) {@code ListItem} direct children of {@code listIndex}. */
    public static int listItemCount(SceneReader s, TableReader a11y, int listIndex) {
        if (s == null || a11y == null || listIndex <= 0) return 0;
        final int n = s.childCount(listIndex);
        int count = 0;
        for (int k = 0; k < n; k++) {
            if (isCountedListItem(s, a11y, s.resolve(s.childId(listIndex, k)))) count++;
        }
        return count;
    }
}
