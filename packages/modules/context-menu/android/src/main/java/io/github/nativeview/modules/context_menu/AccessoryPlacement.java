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

    private static int resolveAutoEdge(int edge, Rect target, Rect viewport, float margin) {
        if (edge != ContextMenuModel.ACCESSORY_EDGE_AUTO) return edge;
        if (viewport != null && !viewport.isEmpty()) {
            final float spaceAbove = target.y - (viewport.y + margin);
            final float spaceBelow = (viewport.bottom() - margin) - target.bottom();
            return (spaceBelow > spaceAbove)
                    ? ContextMenuModel.ACCESSORY_EDGE_BOTTOM
                    : ContextMenuModel.ACCESSORY_EDGE_TOP;
        }
        return ContextMenuModel.ACCESSORY_EDGE_TOP;
    }

    /** Resolves {@code ACCESSORY_EDGE_AUTO} into {@code TOP} or {@code BOTTOM} using viewport space. */
    public static int resolveEdge(int edge, Rect target, Rect viewport, float viewportMarginDp, float scale) {
        final float s = (Float.isFinite(scale) && scale > 0f) ? scale : 1f;
        final float margin = Math.max(0f, Float.isFinite(viewportMarginDp) ? viewportMarginDp : 0f) * s;
        return resolveAutoEdge(edge, target != null ? target : new Rect(0f, 0f, 0f, 0f), viewport, margin);
    }

    private static float[] alignCrossAxis(
            float targetStart,
            float targetLen,
            float itemLen,
            float offset,
            int align,
            boolean flip,
            boolean hasVp,
            float vpStart,
            float vpLen,
            float margin) {
        if (align == ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_TARGET) {
            final float len = (targetLen > 0f) ? targetLen : itemLen;
            return new float[] {targetStart + offset, len};
        }
        if (align == ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_SCREEN) {
            if (hasVp) {
                final float avail = Math.max(0f, vpLen - 2f * margin);
                final float len = (avail > 0f) ? avail : itemLen;
                return new float[] {vpStart + margin + offset, len};
            }
            final float len = (targetLen > 0f) ? targetLen : itemLen;
            return new float[] {targetStart + offset, len};
        }
        int eff = align;
        if (flip) {
            if (align == ContextMenuModel.ACCESSORY_ALIGNMENT_START) {
                eff = ContextMenuModel.ACCESSORY_ALIGNMENT_END;
            } else if (align == ContextMenuModel.ACCESSORY_ALIGNMENT_END) {
                eff = ContextMenuModel.ACCESSORY_ALIGNMENT_START;
            }
        }
        final float pos;
        if (eff == ContextMenuModel.ACCESSORY_ALIGNMENT_START) {
            pos = targetStart;
        } else if (eff == ContextMenuModel.ACCESSORY_ALIGNMENT_END) {
            pos = targetStart + targetLen - itemLen;
        } else {
            pos = targetStart + (targetLen - itemLen) * 0.5f;
        }
        return new float[] {pos + offset, itemLen};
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
        final boolean hasVp = viewport != null && !viewport.isEmpty();
        final float[] edgeStacks = new float[8];
        final List<Rect> out = new ArrayList<>(accessories.size());

        for (int i = 0; i < accessories.size(); i++) {
            final ContextMenuModel.MenuAccessory acc = accessories.get(i);
            final Size sz = (sizes != null && i < sizes.size()) ? sizes.get(i) : null;
            final float baseW = (sz != null && Float.isFinite(sz.width) && sz.width > 0f) ? sz.width : fallbackW;
            final float baseH = (sz != null && Float.isFinite(sz.height) && sz.height > 0f) ? sz.height : fallbackH;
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

            final int resolvedEdge = resolveAutoEdge(acc.edge, target, viewport, margin);
            final int edge = Math.max(0, Math.min(resolvedEdge, 3));
            final int slot = effLoc * 4 + edge;
            final float stack = edgeStacks[slot];
            float x;
            float y;
            float w = baseW;
            float h = baseH;
            if (edge == ContextMenuModel.ACCESSORY_EDGE_TOP) {
                final float[] cx = alignCrossAxis(
                        target.x, target.width, baseW, ox, acc.alignment, rtl, hasVp,
                        hasVp ? viewport.x : 0f, hasVp ? viewport.width : 0f, margin);
                x = cx[0];
                w = cx[1];
                y = target.y - h + oy - stack;
                edgeStacks[slot] = stack + h + gap;
            } else if (edge == ContextMenuModel.ACCESSORY_EDGE_BOTTOM) {
                final float[] cx = alignCrossAxis(
                        target.x, target.width, baseW, ox, acc.alignment, rtl, hasVp,
                        hasVp ? viewport.x : 0f, hasVp ? viewport.width : 0f, margin);
                x = cx[0];
                w = cx[1];
                y = target.bottom() + oy + stack;
                edgeStacks[slot] = stack + h + gap;
            } else if (edge == ContextMenuModel.ACCESSORY_EDGE_LEADING) {
                final float[] cy = alignCrossAxis(
                        target.y, target.height, baseH, oy, acc.alignment, false, hasVp,
                        hasVp ? viewport.y : 0f, hasVp ? viewport.height : 0f, margin);
                x = rtl ? (target.right() - ox + stack) : (target.x - w + ox - stack);
                y = cy[0];
                h = cy[1];
                edgeStacks[slot] = stack + w + gap;
            } else {
                final float[] cy = alignCrossAxis(
                        target.y, target.height, baseH, oy, acc.alignment, false, hasVp,
                        hasVp ? viewport.y : 0f, hasVp ? viewport.height : 0f, margin);
                x = rtl ? (target.x - w - ox - stack) : (target.right() + ox + stack);
                y = cy[0];
                h = cy[1];
                edgeStacks[slot] = stack + w + gap;
            }

            if (hasVp) {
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
