package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvTables;

/**
 * Zero-allocation list item set position ({@code posinset}), set size ({@code setsize}), and
 * explicit {@code nv.set_semantics} override helpers shared by Android Views and Jetpack Compose.
 *
 * <p>Reads {@code SceneFacts::box_kinds} via {@link SceneSemantics#displayNone}, CSS
 * {@code visibility: hidden}, {@code aria-hidden}, {@code hidden="until-found"}, and {@code inert}
 * so excluded items are skipped consistently with core layout and AccessKit.
 */
public final class SceneListSemantics {
    private SceneListSemantics() {}

    /** Sparse table key for {@code nativeview_accessibility::SetSemantics} ({@code nv.set_semantics}). */
    public static final Key64 SET_SEMANTICS_KEY = Key64.of("nv.set_semantics");
    /** Word 0: 1-based ARIA {@code pos_in_set} ({@code 0} = unset). */
    public static final FieldSpec POS_IN_SET = FieldSpec.word(0, FieldKind.U32);
    /** Word 1: ARIA {@code set_size} ({@code 0} = unset). */
    public static final FieldSpec SET_SIZE = FieldSpec.word(1, FieldKind.U32);

    /** Finds the published {@code nv.set_semantics} table for this frame ({@code null} when absent). */
    public static TableReader findSetSemanticsTable(SceneReader s) {
        return s == null ? null : s.findTable(SET_SEMANTICS_KEY);
    }

    /** {@code true} when {@code role} is an ARIA role that carries {@code aria-posinset}/{@code aria-setsize}. */
    public static boolean isSetItemRole(int role) {
        return role == NvTables.Values.AriaRole.LIST_ITEM
                || role == NvTables.Values.AriaRole.OPTION
                || role == NvTables.Values.AriaRole.TREE_ITEM
                || role == NvTables.Values.AriaRole.MENU_ITEM
                || role == NvTables.Values.AriaRole.TAB
                || role == NvTables.Values.AriaRole.RADIO;
    }

    /**
     * Packed explicit 1-based {@code (posInSet << 32) | setSize} from {@code nv.set_semantics},
     * or {@code 0L} when absent / both fields are zero.
     */
    public static long explicitSetPosition(SceneReader s, TableReader setSem, int index) {
        if (s == null || setSem == null || index <= 0 || setSem.words() < 2) return 0L;
        final int r = s.rowOf(setSem, index);
        if (r < 0) return 0L;
        final int pos = setSem.u32(r, POS_IN_SET);
        final int size = setSem.u32(r, SET_SIZE);
        return (pos == 0 && size == 0) ? 0L : (((long) pos) << 32) | (size & 0xFFFF_FFFFL);
    }

    /** {@code true} when {@code index} is a live, displayed node with explicit {@code ListItem} role. */
    public static boolean isCountedListItem(SceneReader s, TableReader a11y, int index) {
        return isCountedVisibleListItem(s, null, a11y, index);
    }

    /**
     * {@code true} when {@code index} is a live, accessible (non-display-none, non-aria-hidden,
     * non-until-found, non-visibility-hidden, non-inert) {@code ListItem}.
     */
    public static boolean isCountedVisibleListItem(
            SceneReader s, SceneSemantics.Tables t, TableReader a11y, int index) {
        if (s == null || a11y == null || index <= 0 || SceneSemantics.displayNone(s, index)) return false;
        if (t != null && (SceneSemantics.effectiveVisibilityHidden(s, t, index) || SceneAccName.inert(s, t, index))) {
            return false;
        }
        final int r = s.rowOf(a11y, index);
        if (r < 0) return false;
        if (a11y.bool(r, NvTables.Accessibility.HIDDEN) || a11y.bool(r, NvTables.Accessibility.UNTIL_FOUND)) {
            return false;
        }
        return a11y.u32Or(r, NvTables.Accessibility.ROLE, -1) == NvTables.Values.AriaRole.LIST_ITEM;
    }

    /**
     * Packed 1-based {@code (posInSet << 32) | setSize} of list item {@code index} among its
     * parent's counted list items, or {@code 0L} when not a counted list item.
     */
    public static long listItemSetPosition(SceneReader s, TableReader a11y, int index) {
        return visibleListItemSetPosition(s, null, a11y, index);
    }

    private static boolean ownInert(SceneReader s, TableReader inter, int index) {
        if (inter == null) return false;
        final int r = s.rowOf(inter, index);
        return r >= 0 && inter.bool(r, NvTables.Interaction.INERT);
    }

    private static boolean childVisHidden(SceneReader s, TableReader visual, int index, boolean parentVisHidden) {
        if (visual != null) {
            final int r = s.rowOf(visual, index);
            if (r >= 0) {
                final int v = visual.u32(r, NvTables.Visual.VISIBILITY);
                if (v == NvTables.Values.Visibility.HIDDEN) return true;
                if (v == NvTables.Values.Visibility.VISIBLE) return false;
            }
        }
        return parentVisHidden;
    }

    private static boolean isCountedSiblingItem(
            SceneReader s, SceneSemantics.Tables t, TableReader a11y, int index, boolean parentVisHidden) {
        if (index <= 0 || SceneSemantics.displayNone(s, index)) return false;
        if (t != null && (childVisHidden(s, t.visual, index, parentVisHidden) || ownInert(s, t.interaction, index))) {
            return false;
        }
        final int r = s.rowOf(a11y, index);
        if (r < 0) return false;
        if (a11y.bool(r, NvTables.Accessibility.HIDDEN) || a11y.bool(r, NvTables.Accessibility.UNTIL_FOUND)) {
            return false;
        }
        return a11y.u32Or(r, NvTables.Accessibility.ROLE, -1) == NvTables.Values.AriaRole.LIST_ITEM;
    }

    /**
     * Packed 1-based {@code (posInSet << 32) | setSize} of accessible list item {@code index}
     * among its parent's visible counted list items (supports root-level lists), or {@code 0L}.
     */
    public static long visibleListItemSetPosition(
            SceneReader s, SceneSemantics.Tables t, TableReader a11y, int index) {
        if (!isCountedVisibleListItem(s, t, a11y, index)) return 0L;
        final int parentId = s.parent(index);
        if (parentId == 0) return 0L;
        final int parent = s.resolve(parentId);
        if (parent < SceneSemantics.ROOT_INDEX || parent == index) return 0L;
        final boolean parentVisHidden = t != null && SceneSemantics.effectiveVisibilityHidden(s, t, parent);
        final int n = s.childCount(parent);
        int count = 0;
        int pos = 0;
        for (int k = 0; k < n; k++) {
            final int ci = s.resolve(s.childId(parent, k));
            if (!isCountedSiblingItem(s, t, a11y, ci, parentVisHidden)) continue;
            count++;
            if (ci == index) pos = count;
        }
        return pos == 0 ? 0L : (((long) pos) << 32) | (count & 0xFFFF_FFFFL);
    }

    /**
     * Resolves 1-based packed {@code (posInSet << 32) | setSize} for {@code index}: reads explicit
     * {@code nv.set_semantics} overrides first (for any role), then fills any missing ({@code 0})
     * field on a {@code ListItem} from its implicit visible sibling position and count.
     */
    public static long resolveSetPosition(
            SceneReader s, SceneSemantics.Tables t, TableReader a11y, TableReader setSem, int index, int role) {
        final long explicit = explicitSetPosition(s, setSem, index);
        int pos = unpackPosInSet(explicit);
        int size = unpackSetSize(explicit);
        if (role == NvTables.Values.AriaRole.LIST_ITEM && (pos == 0 || size == 0)) {
            final long implicit = visibleListItemSetPosition(s, t, a11y, index);
            if (pos == 0) pos = unpackPosInSet(implicit);
            if (size == 0) size = unpackSetSize(implicit);
        }
        return (pos == 0 && size == 0) ? 0L : (((long) pos) << 32) | (size & 0xFFFF_FFFFL);
    }

    public static int unpackPosInSet(long packed) { return (int) (packed >>> 32); }

    public static int unpackSetSize(long packed) { return (int) packed; }

    /** Number of counted (non-hidden) {@code ListItem} direct children of {@code listIndex}. */
    public static int listItemCount(SceneReader s, TableReader a11y, int listIndex) {
        return visibleListItemCount(s, null, a11y, listIndex);
    }

    /** Number of accessible (non-hidden, non-inert, visible) {@code ListItem} direct children of {@code listIndex}. */
    public static int visibleListItemCount(
            SceneReader s, SceneSemantics.Tables t, TableReader a11y, int listIndex) {
        if (s == null || a11y == null || listIndex < SceneSemantics.ROOT_INDEX) return 0;
        if (t != null && SceneAccName.inert(s, t, listIndex)) return 0;
        final boolean parentVisHidden = t != null && SceneSemantics.effectiveVisibilityHidden(s, t, listIndex);
        final int n = s.childCount(listIndex);
        int count = 0;
        for (int k = 0; k < n; k++) {
            if (isCountedSiblingItem(s, t, a11y, s.resolve(s.childId(listIndex, k)), parentVisHidden)) count++;
        }
        return count;
    }
}
