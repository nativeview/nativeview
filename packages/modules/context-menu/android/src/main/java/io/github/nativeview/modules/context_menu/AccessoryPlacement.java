package io.github.nativeview.modules.context_menu;

import java.util.ArrayList;
import java.util.List;

/**
 * Pure-Java accessory placement solver shared by Android Views and Jetpack Compose context-menu
 * leaves: anchors accessories to the preview/target or menu rect, mirrors RTL edges/alignments,
 * stacks siblings sharing the same {@code (location, edge)}, and clamps inside viewport bounds.
 */
public final class AccessoryPlacement {
    public static final float STACK_GAP_DP = 8.0f;
    public static final float FALLBACK_WIDTH_DP = 120.0f;
    public static final float FALLBACK_HEIGHT_DP = 36.0f;

    private AccessoryPlacement() {}

    public static final class Rect {
        public final float x;
        public final float y;
        public final float width;
        public final float height;

        public Rect(float x, float y, float width, float height) {
            this.x = x;
            this.y = y;
            this.width = width;
            this.height = height;
        }

        public float right() {
            return x + width;
        }

        public float bottom() {
            return y + height;
        }

        public boolean isEmpty() {
            return !(width > 0f && height > 0f);
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Rect)) return false;
            final Rect r = (Rect) o;
            return Float.compare(r.x, x) == 0
                    && Float.compare(r.y, y) == 0
                    && Float.compare(r.width, width) == 0
                    && Float.compare(r.height, height) == 0;
        }

        @Override
        public int hashCode() {
            int h = Float.floatToIntBits(x);
            h = 31 * h + Float.floatToIntBits(y);
            h = 31 * h + Float.floatToIntBits(width);
            h = 31 * h + Float.floatToIntBits(height);
            return h;
        }

        @Override
        public String toString() {
            return "Rect(" + x + ", " + y + ", " + width + ", " + height + ")";
        }
    }

    public static final class Size {
        public final float width;
        public final float height;

        public Size(float width, float height) {
            this.width = width;
            this.height = height;
        }
    }

    private static float alignHorizontal(float start, float targetW, float itemW, int align, boolean rtl) {
        if (align == ContextMenuModel.ACCESSORY_ALIGNMENT_START) {
            return rtl ? (start + targetW - itemW) : start;
        }
        if (align == ContextMenuModel.ACCESSORY_ALIGNMENT_END) {
            return rtl ? start : (start + targetW - itemW);
        }
        return start + (targetW - itemW) * 0.5f;
    }

    private static float alignVertical(float start, float targetH, float itemH, int align) {
        if (align == ContextMenuModel.ACCESSORY_ALIGNMENT_START) {
            return start;
        }
        if (align == ContextMenuModel.ACCESSORY_ALIGNMENT_END) {
            return start + targetH - itemH;
        }
        return start + (targetH - itemH) * 0.5f;
    }

    /**
     * Computes positioned and viewport-clamped rects for {@code accessories}. Pass {@code scale = 1f}
     * when rects and sizes are in logical dp, or {@code scale = density} when rects and sizes are
     * in physical screen pixels (offsets, margin, stack gap, and fallback sizes are scaled by
     * {@code scale}).
     */
    public static List<Rect> place(
            List<ContextMenuModel.MenuAccessory> accessories,
            List<Size> sizes,
            Rect previewRect,
            Rect menuRect,
            Rect viewport,
            float viewportMarginDp,
            boolean rtl,
            float scale) {
        final float s = (Float.isFinite(scale) && scale > 0f) ? scale : 1f;
        final float margin = Math.max(0f, Float.isFinite(viewportMarginDp) ? viewportMarginDp : 0f) * s;
        final float gap = STACK_GAP_DP * s;
        final float fallbackW = FALLBACK_WIDTH_DP * s;
        final float fallbackH = FALLBACK_HEIGHT_DP * s;
        final boolean hasPreview = previewRect != null && !previewRect.isEmpty();
        final boolean hasMenu = menuRect != null && !menuRect.isEmpty();
        final float[] edgeStacks = new float[8];
        final List<Rect> out = new ArrayList<>(accessories.size());

        for (int i = 0; i < accessories.size(); i++) {
            final ContextMenuModel.MenuAccessory acc = accessories.get(i);
            final Size sz = (sizes != null && i < sizes.size()) ? sizes.get(i) : null;
            final float w = (sz != null && Float.isFinite(sz.width) && sz.width > 0f) ? sz.width : fallbackW;
            final float h = (sz != null && Float.isFinite(sz.height) && sz.height > 0f) ? sz.height : fallbackH;
            final float ox = Float.isFinite(acc.offsetX) ? acc.offsetX * s : 0f;
            final float oy = Float.isFinite(acc.offsetY) ? acc.offsetY * s : 0f;

            final int effLoc;
            final Rect target;
            if (acc.location == ContextMenuModel.ACCESSORY_LOCATION_PREVIEW && hasPreview) {
                effLoc = ContextMenuModel.ACCESSORY_LOCATION_PREVIEW;
                target = previewRect;
            } else if (hasMenu) {
                effLoc = ContextMenuModel.ACCESSORY_LOCATION_MENU;
                target = menuRect;
            } else if (hasPreview) {
                effLoc = ContextMenuModel.ACCESSORY_LOCATION_PREVIEW;
                target = previewRect;
            } else {
                effLoc = ContextMenuModel.ACCESSORY_LOCATION_MENU;
                target = menuRect != null ? menuRect : new Rect(0f, 0f, 0f, 0f);
            }

            final int edge = Math.max(0, Math.min(acc.edge, 3));
            final int slot = effLoc * 4 + edge;
            final float stack = edgeStacks[slot];
            float x;
            float y;
            if (edge == ContextMenuModel.ACCESSORY_EDGE_TOP) {
                x = alignHorizontal(target.x, target.width, w, acc.alignment, rtl) + ox;
                y = target.y - h + oy - stack;
                edgeStacks[slot] = stack + h + gap;
            } else if (edge == ContextMenuModel.ACCESSORY_EDGE_BOTTOM) {
                x = alignHorizontal(target.x, target.width, w, acc.alignment, rtl) + ox;
                y = target.bottom() + oy + stack;
                edgeStacks[slot] = stack + h + gap;
            } else if (edge == ContextMenuModel.ACCESSORY_EDGE_LEADING) {
                x = rtl ? (target.right() - ox + stack) : (target.x - w + ox - stack);
                y = alignVertical(target.y, target.height, h, acc.alignment) + oy;
                edgeStacks[slot] = stack + w + gap;
            } else {
                x = rtl ? (target.x - w - ox - stack) : (target.right() + ox + stack);
                y = alignVertical(target.y, target.height, h, acc.alignment) + oy;
                edgeStacks[slot] = stack + w + gap;
            }

            if (viewport != null && !viewport.isEmpty()) {
                final float minX = viewport.x + margin;
                final float maxX = Math.max(minX, viewport.right() - margin - w);
                final float minY = viewport.y + margin;
                final float maxY = Math.max(minY, viewport.bottom() - margin - h);
                x = Math.max(minX, Math.min(maxX, x));
                y = Math.max(minY, Math.min(maxY, y));
            }
            out.add(new Rect(x, y, w, h));
        }
        return out;
    }

    /** Estimates popup menu height in dp for accessory anchor calculations. */
    public static float estimateMenuHeightDp(List<ContextMenuModel.MenuItem> items, String title) {
        float h = ContextMenuModel.paddingYDp() * 2f;
        if (title != null && !title.isEmpty()) h += 28f;
        if (items != null) {
            for (ContextMenuModel.MenuItem it : items) {
                if (it.kind == ContextMenuModel.KIND_SEPARATOR) {
                    h += ContextMenuModel.separatorHeightDp();
                } else if (!it.isHidden()) {
                    h += ContextMenuModel.itemHeightDp();
                }
            }
        }
        return Math.max(h, ContextMenuModel.itemHeightDp());
    }
}
