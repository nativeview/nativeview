package io.github.nativeview.modules.context_menu;

import java.util.ArrayList;
import java.util.List;

/**
 * Pure-Java accessory placement solver shared by Android Views and Jetpack Compose context-menu
 * leaves: anchors accessories to the preview/target or menu rect, resolves {@code Auto} edges and
 * {@code StretchTarget}/{@code StretchScreen} alignments, mirrors RTL, stacks siblings sharing the
 * same {@code (location, edge)}, and clamps inside viewport bounds.
 */
public final class AccessoryPlacement {
    public static final float STACK_GAP_DP = 8.0f;
    public static final float FALLBACK_WIDTH_DP = 120.0f;
    public static final float FALLBACK_HEIGHT_DP = 36.0f;

    private AccessoryPlacement() {}

    public static final class Rect {
        public final float x, y, width, height;

        public Rect(float x, float y, float width, float height) {
            this.x = x;
            this.y = y;
            this.width = width;
            this.height = height;
        }

        public float right() { return x + width; }
        public float bottom() { return y + height; }
        public boolean isEmpty() { return !(width > 0f && height > 0f); }

        @Override public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Rect)) return false;
            Rect r = (Rect) o;
            return Float.compare(r.x, x) == 0 && Float.compare(r.y, y) == 0
                    && Float.compare(r.width, width) == 0 && Float.compare(r.height, height) == 0;
        }

        @Override public int hashCode() {
            int h = Float.floatToIntBits(x);
            h = 31 * h + Float.floatToIntBits(y);
            h = 31 * h + Float.floatToIntBits(width);
            return 31 * h + Float.floatToIntBits(height);
        }

        @Override public String toString() {
            return "Rect(" + x + ", " + y + ", " + width + ", " + height + ")";
        }
    }

    public static final class Size {
        public final float width, height;

        public Size(float width, float height) {
            this.width = width;
            this.height = height;
        }
    }

    private static int resolveAutoEdge(int edge, Rect target, Rect viewport, float margin) {
        if (edge != ContextMenuModel.ACCESSORY_EDGE_AUTO) return edge;
        if (viewport != null && !viewport.isEmpty()) {
            float spaceAbove = target.y - (viewport.y + margin);
            float spaceBelow = (viewport.bottom() - margin) - target.bottom();
            return spaceBelow > spaceAbove
                    ? ContextMenuModel.ACCESSORY_EDGE_BOTTOM : ContextMenuModel.ACCESSORY_EDGE_TOP;
        }
        return ContextMenuModel.ACCESSORY_EDGE_TOP;
    }

    /** Resolves {@code ACCESSORY_EDGE_AUTO} into {@code TOP} or {@code BOTTOM} using viewport space. */
    public static int resolveEdge(int edge, Rect target, Rect viewport, float viewportMarginDp, float scale) {
        float s = Float.isFinite(scale) && scale > 0f ? scale : 1f;
        float margin = Math.max(0f, Float.isFinite(viewportMarginDp) ? viewportMarginDp : 0f) * s;
        return resolveAutoEdge(edge, target != null ? target : new Rect(0f, 0f, 0f, 0f), viewport, margin);
    }

    private static float[] alignCrossAxis(float targetStart, float targetLen, float itemLen, float offset,
            int align, boolean flip, boolean hasVp, float vpStart, float vpLen, float margin) {
        if (align == ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_TARGET) {
            return new float[] {targetStart + offset, targetLen > 0f ? targetLen : itemLen};
        }
        if (align == ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_SCREEN) {
            if (!hasVp) return new float[] {targetStart + offset, targetLen > 0f ? targetLen : itemLen};
            float avail = Math.max(0f, vpLen - 2f * margin);
            return new float[] {vpStart + margin + offset, avail > 0f ? avail : itemLen};
        }
        int eff = align;
        if (flip) {
            if (align == ContextMenuModel.ACCESSORY_ALIGNMENT_START) eff = ContextMenuModel.ACCESSORY_ALIGNMENT_END;
            else if (align == ContextMenuModel.ACCESSORY_ALIGNMENT_END) eff = ContextMenuModel.ACCESSORY_ALIGNMENT_START;
        }
        float pos = eff == ContextMenuModel.ACCESSORY_ALIGNMENT_START ? targetStart
                : eff == ContextMenuModel.ACCESSORY_ALIGNMENT_END ? targetStart + targetLen - itemLen
                : targetStart + (targetLen - itemLen) * 0.5f;
        return new float[] {pos + offset, itemLen};
    }

    /**
     * Computes positioned and viewport-clamped rects for {@code accessories}. Pass {@code scale = 1f}
     * when rects and sizes are in logical dp, or {@code scale = density} when rects and sizes are
     * in physical screen pixels (offsets, margin, stack gap, and fallback sizes are scaled by
     * {@code scale}).
     */
    public static List<Rect> place(List<ContextMenuModel.MenuAccessory> accessories, List<Size> sizes,
            Rect previewRect, Rect menuRect, Rect viewport, float viewportMarginDp, boolean rtl, float scale) {
        float s = Float.isFinite(scale) && scale > 0f ? scale : 1f;
        float margin = Math.max(0f, Float.isFinite(viewportMarginDp) ? viewportMarginDp : 0f) * s;
        float gap = STACK_GAP_DP * s, fallbackW = FALLBACK_WIDTH_DP * s, fallbackH = FALLBACK_HEIGHT_DP * s;
        boolean hasPreview = previewRect != null && !previewRect.isEmpty();
        boolean hasMenu = menuRect != null && !menuRect.isEmpty();
        boolean hasVp = viewport != null && !viewport.isEmpty();
        float[] edgeStacks = new float[8];
        List<Rect> out = new ArrayList<>(accessories.size());

        for (int i = 0; i < accessories.size(); i++) {
            ContextMenuModel.MenuAccessory acc = accessories.get(i);
            Size sz = sizes != null && i < sizes.size() ? sizes.get(i) : null;
            float baseW = sz != null && Float.isFinite(sz.width) && sz.width > 0f ? sz.width : fallbackW;
            float baseH = sz != null && Float.isFinite(sz.height) && sz.height > 0f ? sz.height : fallbackH;
            float ox = Float.isFinite(acc.offsetX) ? acc.offsetX * s : 0f;
            float oy = Float.isFinite(acc.offsetY) ? acc.offsetY * s : 0f;

            boolean usePreview = hasPreview && (acc.location == ContextMenuModel.ACCESSORY_LOCATION_PREVIEW || !hasMenu);
            int effLoc = usePreview ? ContextMenuModel.ACCESSORY_LOCATION_PREVIEW : ContextMenuModel.ACCESSORY_LOCATION_MENU;
            Rect target = usePreview ? previewRect : (menuRect != null ? menuRect : new Rect(0f, 0f, 0f, 0f));

            int edge = Math.max(0, Math.min(resolveAutoEdge(acc.edge, target, viewport, margin), 3));
            int slot = effLoc * 4 + edge;
            float stack = edgeStacks[slot], x, y, w = baseW, h = baseH;
            if (edge == ContextMenuModel.ACCESSORY_EDGE_TOP || edge == ContextMenuModel.ACCESSORY_EDGE_BOTTOM) {
                float[] cx = alignCrossAxis(target.x, target.width, baseW, ox, acc.alignment, rtl, hasVp,
                        hasVp ? viewport.x : 0f, hasVp ? viewport.width : 0f, margin);
                x = cx[0];
                w = cx[1];
                y = edge == ContextMenuModel.ACCESSORY_EDGE_TOP
                        ? target.y - h + oy - stack : target.bottom() + oy + stack;
                edgeStacks[slot] = stack + h + gap;
            } else {
                float[] cy = alignCrossAxis(target.y, target.height, baseH, oy, acc.alignment, false, hasVp,
                        hasVp ? viewport.y : 0f, hasVp ? viewport.height : 0f, margin);
                boolean lead = edge == ContextMenuModel.ACCESSORY_EDGE_LEADING;
                x = (lead ^ rtl)
                        ? target.x - w + (lead ? ox : -ox) - stack
                        : target.right() + (lead ? -ox : ox) + stack;
                y = cy[0];
                h = cy[1];
                edgeStacks[slot] = stack + w + gap;
            }
            if (hasVp) {
                float minX = viewport.x + margin, minY = viewport.y + margin;
                x = Math.max(minX, Math.min(Math.max(minX, viewport.right() - margin - w), x));
                y = Math.max(minY, Math.min(Math.max(minY, viewport.bottom() - margin - h), y));
            }
            out.add(new Rect(x, y, w, h));
        }
        return out;
    }

    /** Estimates popup menu height in dp for accessory anchor calculations. */
    public static float estimateMenuHeightDp(List<ContextMenuModel.MenuItem> items, String title) {
        float h = ContextMenuModel.paddingYDp() * 2f + (title != null && !title.isEmpty() ? 28f : 0f);
        if (items != null) {
            for (ContextMenuModel.MenuItem it : items) {
                if (it.kind == ContextMenuModel.KIND_SEPARATOR) h += ContextMenuModel.separatorHeightDp();
                else if (!it.isHidden()) h += ContextMenuModel.itemHeightDp();
            }
        }
        return Math.max(h, ContextMenuModel.itemHeightDp());
    }
}
