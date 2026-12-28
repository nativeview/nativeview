package io.github.nativeview.host;

import io.github.nativeview.host.SceneSemantics.Tables;
import io.github.nativeview.host.generated.NvTables;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.function.IntFunction;

/**
 * W3C AccName 1.2 accessible-name computation over {@link SceneReader}, shared by Android Views
 * and Compose: {@code aria-labelledby} &gt; {@code aria-label} &gt; descendant text content, with
 * visited-set cycle guards and no artificial depth truncation.
 */
public final class SceneAccName {
    /** Canonical resource kind for {@code nv.res.aria_relations}. */
    public static final Key64 ARIA_RELATIONS_KIND = Key64.of("nv.res.aria_relations");

    private SceneAccName() {}

    /** Reusable scratch buffers for zero-allocation steady-state accessible-name computation. */
    public static final class Scratch {
        boolean[] visited = new boolean[64];
        boolean[] scanVisited = new boolean[64];
        final StringBuilder out = new StringBuilder(64);

        void reset(int cap) {
            if (visited.length < cap) {
                visited = new boolean[cap];
                scanVisited = new boolean[cap];
            } else {
                Arrays.fill(visited, 0, cap, false);
            }
            out.setLength(0);
        }

        boolean[] resetScan(int cap) {
            if (scanVisited.length < cap) scanVisited = new boolean[cap];
            else Arrays.fill(scanVisited, 0, cap, false);
            return scanVisited;
        }
    }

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
        return (surface == null || relationsResId == 0) ? "" : decodeLabelledByBuf(surface.resource(relationsResId));
    }

    /** Decodes {@code labelled_by} IDREFs using any raw resource buffer lookup (returns empty if none). */
    public static String decodeLabelledBy(IntFunction<ByteBuffer> resourceLookup, int relationsResId) {
        if (resourceLookup == null || relationsResId == 0) return "";
        return decodeLabelledByBuf(resourceLookup.apply(relationsResId));
    }

    private static String decodeLabelledByBuf(ByteBuffer buf) {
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

    private static boolean supportsNameFromContent(SceneReader s, Tables t, int index, int ar) {
        if (ar >= 0 && t.accessibility.isPresent(ar, NvTables.Accessibility.ROLE)) {
            final int role = t.accessibility.u32(ar, NvTables.Accessibility.ROLE);
            if (role != NvTables.Values.AriaRole.PRESENTATION) {
                return roleSupportsNameFromContent(role);
            }
            if (SceneSemantics.isEffectivePresentation(s, t, index, ar)) return false;
        }
        if (t.text != null && s.rowOf(t.text, index) >= 0) return true;
        if (s.paragraphSlot(index) >= 0) return true;
        return SceneSemantics.pressable(s, t, index);
    }

    /** Computes W3C AccName 1.2 accessible name ({@code aria-labelledby} &gt; {@code aria-label} &gt; gated children). */
    public static String computeAccessibleName(SceneReader s, Tables t, FrameHost surface, int index) {
        return computeAccessibleName(s, t, surface, index, null, true);
    }

    /** Zero-allocation overload taking {@link FrameHost} and reusable {@link Scratch} directly. */
    public static String computeAccessibleName(
            SceneReader s, Tables t, FrameHost surface, int index, Scratch scratch, boolean allowContentFallback) {
        if (s == null || t == null || index <= 0) return "";
        final int ar = t.accessibility == null ? -1 : s.rowOf(t.accessibility, index);
        final ByteBuffer relBuf = (ar >= 0 && surface != null)
                ? resolveSurfaceRelations(surface, t.accessibility.u32(ar, NvTables.Accessibility.RELATIONS))
                : null;
        return computeAccessibleName(s, t, relBuf, index, scratch, allowContentFallback);
    }

    private static ByteBuffer resolveSurfaceRelations(FrameHost surface, int relId) {
        return relId == 0 ? null : surface.resource(relId);
    }

    /**
     * Computes W3C AccName 1.2 accessible name using any resource lookup and optional reusable
     * {@link Scratch} buffers.
     */
    public static String computeAccessibleName(
            SceneReader s, Tables t, IntFunction<ByteBuffer> resourceLookup, int index, Scratch scratch) {
        if (s == null || t == null || index <= 0) return "";
        final int ar = t.accessibility == null ? -1 : s.rowOf(t.accessibility, index);
        final int relId = ar >= 0 ? t.accessibility.u32(ar, NvTables.Accessibility.RELATIONS) : 0;
        final ByteBuffer relBuf = (relId != 0 && resourceLookup != null) ? resourceLookup.apply(relId) : null;
        return computeAccessibleName(s, t, relBuf, index, scratch, true);
    }

    /**
     * Core W3C AccName 1.2 computation ({@code aria-labelledby} &gt; {@code aria-label} &gt; Step 2F
     * child content gated by {@code allowContentFallback} and {@link #roleSupportsNameFromContent}).
     */
    public static String computeAccessibleName(
            SceneReader s, Tables t, ByteBuffer relationsBuf, int index, Scratch scratch, boolean allowContentFallback) {
        if (s == null || t == null || index <= 0) return "";
        final int cap = Math.max(s.nodeCapacity(), index + 1);
        final Scratch sc = scratch != null ? scratch : new Scratch();
        sc.reset(cap);
        final boolean[] visited = sc.visited;
        final StringBuilder out = sc.out;
        final int ar = t.accessibility == null ? -1 : s.rowOf(t.accessibility, index);

        // Step 2B: `aria-labelledby` (follows directly referenced hidden targets).
        if (relationsBuf != null) {
            final String idrefs = decodeLabelledByBuf(relationsBuf);
            if (!idrefs.isEmpty()) {
                for (String tok : idrefs.trim().split("\\s+")) {
                    final int target = findByDebugId(s, t, tok);
                    if (target > 0) {
                        collectNode(s, t, target, false, isNodeHidden(s, t, target), true, visited, sc, cap, out);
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

        // Step 2F: child content (only for name-from-content roles when caller allows fallback).
        if (!allowContentFallback || !supportsNameFromContent(s, t, index, ar)) return "";
        visited[index] = true;
        final int count = s.childCount(index);
        for (int k = 0; k < count; k++) {
            final int ci = s.resolve(s.childId(index, k));
            if (ci > 0) collectNode(s, t, ci, false, false, false, visited, sc, cap, out);
        }
        return out.toString();
    }

    /** Back-compat overload without {@link FrameHost} (skips {@code aria-labelledby} resource decode). */
    public static String computeAccessibleName(SceneReader s, Tables t, int index) {
        return computeAccessibleName(s, t, (ByteBuffer) null, index, null, true);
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
            boolean isDirectRoot, boolean[] visited, Scratch scratch, int cap, StringBuilder out) {
        if (idx <= 0 || idx >= cap || visited[idx] || !s.isLive(idx)) return;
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
            if (pSlot >= 0 && !hasHiddenInlineDescendant(s, t, idx, scratch.resetScan(cap))) {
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
            if (ci > 0) collectNode(s, t, ci, visHidden, allowHidden, false, visited, scratch, cap, out);
        }
    }
}
