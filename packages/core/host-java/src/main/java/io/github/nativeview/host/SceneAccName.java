package io.github.nativeview.host;

import io.github.nativeview.host.SceneSemantics.Tables;
import io.github.nativeview.host.generated.NvTables;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;

/**
 * W3C AccName 1.2 accessible-name computation over {@link SceneReader}, shared by Android Views
 * and Compose: {@code aria-labelledby} &gt; {@code aria-label} &gt; descendant text content, with
 * visited-set cycle guards and no artificial depth truncation.
 */
public final class SceneAccName {
    private SceneAccName() {}

    /** True when {@code index} or any ancestor sets {@code nv.interaction.inert}. */
    public static boolean inert(SceneReader s, Tables t, int index) {
        if (s == null || t == null || t.interaction == null || index <= 0) return false;
        for (int i = index, steps = 0; i > 0 && steps < s.nodeCapacity(); steps++) {
            final int r = s.rowOf(t.interaction, i);
            if (r >= 0 && t.interaction.bool(r, NvTables.Interaction.INERT)) return true;
            final int parent = s.parent(i);
            i = parent == 0 ? 0 : s.resolve(parent);
        }
        return false;
    }

    /** True when {@code role} derives its accessible name from child content (W3C AccName 1.2). */
    public static boolean roleSupportsNameFromContent(int role) {
        switch (role) {
            case NvTables.Values.AriaRole.BUTTON:
            case NvTables.Values.AriaRole.LINK:
            case NvTables.Values.AriaRole.HEADING:
            case NvTables.Values.AriaRole.TEXT:
            case NvTables.Values.AriaRole.CHECKBOX:
            case NvTables.Values.AriaRole.SWITCH:
            case NvTables.Values.AriaRole.RADIO:
            case NvTables.Values.AriaRole.TAB:
            case NvTables.Values.AriaRole.MENU_ITEM:
            case NvTables.Values.AriaRole.OPTION:
            case NvTables.Values.AriaRole.LIST_ITEM:
            case NvTables.Values.AriaRole.TREE_ITEM:
            case NvTables.Values.AriaRole.CELL:
            case NvTables.Values.AriaRole.GRID_CELL:
            case NvTables.Values.AriaRole.COLUMN_HEADER:
            case NvTables.Values.AriaRole.ROW_HEADER:
            case NvTables.Values.AriaRole.TOOLTIP:
            case NvTables.Values.AriaRole.CODE:
            case NvTables.Values.AriaRole.CODE_BLOCK:
                return true;
            default:
                return false;
        }
    }

    /** Decodes {@code labelled_by} IDREFs from {@code nv.res.aria_relations} (returns empty if none). */
    public static String decodeLabelledBy(FrameHost surface, int relationsResId) {
        if (surface == null || relationsResId == 0) return "";
        final ByteBuffer buf = surface.resource(relationsResId);
        if (buf == null || buf.remaining() < 16) return "";
        final ByteBuffer le = buf.duplicate().order(ByteOrder.LITTLE_ENDIAN);
        final int nControls = le.getInt();
        final int nLabelled = le.getInt();
        final int nDescribed = le.getInt();
        final int nActive = le.getInt();
        if (nControls < 0 || nLabelled <= 0 || nDescribed < 0 || nActive < 0) return "";
        final long start = (long) le.position() + nControls;
        if (start + nLabelled > le.limit()) return "";
        final byte[] bytes = new byte[nLabelled];
        le.position((int) start);
        le.get(bytes);
        return new String(bytes, StandardCharsets.UTF_8);
    }

    /** Computes W3C AccName 1.2 accessible name ({@code aria-labelledby} &gt; {@code aria-label} &gt; children). */
    public static String computeAccessibleName(SceneReader s, Tables t, FrameHost surface, int index) {
        if (s == null || t == null || index <= 0) return "";
        final int cap = Math.max(s.nodeCapacity(), index + 1);
        final boolean[] visited = new boolean[cap];
        final StringBuilder out = new StringBuilder();
        final int ar = t.accessibility == null ? -1 : s.rowOf(t.accessibility, index);

        // Step 2B: `aria-labelledby` (follows directly referenced hidden targets).
        if (ar >= 0 && surface != null) {
            final int relId = t.accessibility.u32(ar, NvTables.Accessibility.RELATIONS);
            final String idrefs = decodeLabelledBy(surface, relId);
            if (!idrefs.isEmpty()) {
                for (String tok : idrefs.trim().split("\\s+")) {
                    final int target = findByDebugId(s, t, tok);
                    if (target > 0) {
                        collectNode(s, t, target, false, isNodeHidden(s, t, target), true, visited, out);
                    }
                }
                if (out.length() > 0) return out.toString();
            }
        }

        // Step 2C: explicit `aria-label`.
        if (ar >= 0) {
            final String lbl = s.text(t.accessibility, ar, NvTables.Accessibility.LABEL).trim();
            if (!lbl.isEmpty()) return lbl;
        }

        // Step 2F: child content.
        visited[index] = true;
        final int count = s.childCount(index);
        for (int k = 0; k < count; k++) {
            final int ci = s.resolve(s.childId(index, k));
            if (ci > 0) collectNode(s, t, ci, false, false, false, visited, out);
        }
        return out.toString();
    }

    /** Back-compat overload without {@link FrameHost} (skips {@code aria-labelledby} resource decode). */
    public static String computeAccessibleName(SceneReader s, Tables t, int index) {
        return computeAccessibleName(s, t, null, index);
    }

    private static int findByDebugId(SceneReader s, Tables t, String id) {
        if (id == null || id.isEmpty() || t.debugId == null) return 0;
        final int cap = s.nodeCapacity();
        for (int i = 1; i < cap; i++) {
            if (!s.isLive(i)) continue;
            final int dr = s.rowOf(t.debugId, i);
            if (dr >= 0 && id.equals(s.text(t.debugId, dr, NvTables.DebugId.ID))) return i;
        }
        return 0;
    }

    private static boolean isNodeHidden(SceneReader s, Tables t, int idx) {
        if (SceneSemantics.displayNone(s, idx)) return true;
        if (t.interaction != null) {
            final int ir = s.rowOf(t.interaction, idx);
            if (ir >= 0 && t.interaction.bool(ir, NvTables.Interaction.INERT)) return true;
        }
        if (t.accessibility != null) {
            final int ar = s.rowOf(t.accessibility, idx);
            if (ar >= 0 && (t.accessibility.bool(ar, NvTables.Accessibility.HIDDEN)
                    || t.accessibility.bool(ar, NvTables.Accessibility.UNTIL_FOUND))) return true;
        }
        if (t.visual != null) {
            final int vr = s.rowOf(t.visual, idx);
            if (vr >= 0 && t.visual.u32(vr, NvTables.Visual.VISIBILITY) == NvTables.Values.Visibility.HIDDEN) {
                return true;
            }
        }
        return false;
    }

    private static boolean hasHiddenInlineDescendant(
            SceneReader s, Tables t, int paraIdx, boolean[] scanVisited) {
        if (paraIdx <= 0 || paraIdx >= scanVisited.length || scanVisited[paraIdx]) return false;
        scanVisited[paraIdx] = true;
        final int count = s.childCount(paraIdx);
        for (int k = 0; k < count; k++) {
            final int ci = s.resolve(s.childId(paraIdx, k));
            if (ci <= 0 || ci >= scanVisited.length || scanVisited[ci] || !s.isLive(ci)) continue;
            if (isNodeHidden(s, t, ci) || hasHiddenInlineDescendant(s, t, ci, scanVisited)) {
                return true;
            }
        }
        return false;
    }

    private static void collectNode(
            SceneReader s, Tables t, int idx, boolean parentVisHidden, boolean allowHidden,
            boolean isDirectRoot, boolean[] visited, StringBuilder out) {
        if (idx <= 0 || idx >= visited.length || visited[idx] || !s.isLive(idx)) return;
        visited[idx] = true;
        if (!allowHidden) {
            if (SceneSemantics.displayNone(s, idx)) return;
            if (t.interaction != null) {
                final int ir = s.rowOf(t.interaction, idx);
                if (ir >= 0 && t.interaction.bool(ir, NvTables.Interaction.INERT)) return;
            }
        } else if (!isDirectRoot && t.interaction != null) {
            final int ir = s.rowOf(t.interaction, idx);
            if (ir >= 0 && t.interaction.bool(ir, NvTables.Interaction.INERT)) return;
        }
        final int ar = t.accessibility == null ? -1 : s.rowOf(t.accessibility, idx);
        if ((!allowHidden || !isDirectRoot) && ar >= 0
                && (t.accessibility.bool(ar, NvTables.Accessibility.HIDDEN)
                        || t.accessibility.bool(ar, NvTables.Accessibility.UNTIL_FOUND))) return;
        boolean visHidden = parentVisHidden;
        if (!allowHidden && t.visual != null) {
            final int vr = s.rowOf(t.visual, idx);
            if (vr >= 0) {
                final int vis = t.visual.u32(vr, NvTables.Visual.VISIBILITY);
                if (vis == NvTables.Values.Visibility.HIDDEN) visHidden = true;
                else if (vis == NvTables.Values.Visibility.VISIBLE) visHidden = false;
            }
        } else if (allowHidden) {
            visHidden = false;
        }
        if (!visHidden) {
            if (ar >= 0) {
                final String lbl = s.text(t.accessibility, ar, NvTables.Accessibility.LABEL).trim();
                if (!lbl.isEmpty()) {
                    if (out.length() > 0) out.append(' ');
                    out.append(lbl);
                    return;
                }
            }
            final int pSlot = s.paragraphSlot(idx);
            if (pSlot >= 0 && !hasHiddenInlineDescendant(s, t, idx, new boolean[visited.length])) {
                final String pt = s.paragraphFullText(pSlot).trim();
                if (!pt.isEmpty()) {
                    if (out.length() > 0) out.append(' ');
                    out.append(pt);
                }
                return;
            }
            if (t.text != null) {
                final int tr = s.rowOf(t.text, idx);
                if (tr >= 0) {
                    final String txt = s.text(t.text, tr, NvTables.Text.TEXT).trim();
                    if (!txt.isEmpty()) {
                        if (out.length() > 0) out.append(' ');
                        out.append(txt);
                    }
                }
            }
        }
        final int count = s.childCount(idx);
        for (int k = 0; k < count; k++) {
            final int ci = s.resolve(s.childId(idx, k));
            if (ci > 0) collectNode(s, t, ci, visHidden, allowHidden, false, visited, out);
        }
    }
}
