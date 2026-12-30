package io.github.nativeview.modules.context_menu;

import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.PopupWindow;

import io.github.nativeview.android.NvAndroidViewSurface;

/** An accessory's live view, moved into a popup window beside the open menu, and the way back. */
final class MountedAccessory {
    /** Null outside a surface (tests). */
    final NvAndroidViewSurface surface;
    final PopupWindow window;
    final FrameLayout slotContainer;
    private final ContextMenuModel.MenuAccessory spec;
    private final AccessoryPlacement.Rect rect;
    private final int edge;
    private final View view;
    private final ViewGroup originalParent;
    private final int originalIndex, originalVisibility;
    private final ViewGroup.LayoutParams originalLayoutParams;
    private final float originalAlpha, originalTranslationX, originalTranslationY;

    MountedAccessory(NvAndroidViewSurface surface, View view, ContextMenuModel.MenuAccessory spec,
            AccessoryPlacement.Rect rect, int edge) {
        this.surface = surface;
        this.view = view;
        this.spec = spec;
        this.rect = rect;
        this.edge = edge;
        originalParent = view.getParent() instanceof ViewGroup ? (ViewGroup) view.getParent() : null;
        originalIndex = originalParent == null ? -1 : originalParent.indexOfChild(view);
        originalLayoutParams = view.getLayoutParams();
        originalVisibility = view.getVisibility();
        originalAlpha = view.getAlpha();
        originalTranslationX = view.getTranslationX();
        originalTranslationY = view.getTranslationY();

        if (surface != null) surface.setHostedElsewhere(spec.nodeId, true);
        if (originalParent != null) originalParent.removeView(view);
        view.setVisibility(View.VISIBLE);
        view.setAlpha(1f);
        view.setTranslationX(0f);
        view.setTranslationY(0f);
        int width = Math.max(1, Math.round(rect.width)), height = Math.max(1, Math.round(rect.height));
        slotContainer = new FrameLayout(view.getContext());
        slotContainer.addView(view, new FrameLayout.LayoutParams(width, height));
        window = new PopupWindow(slotContainer, width, height, false);
        window.setAnimationStyle(0);
        window.setTouchable(spec.interactive);
        window.setClippingEnabled(false);
    }

    void show(View anchor, float density) {
        window.setElevation(8f * density);
        window.showAtLocation(anchor, Gravity.NO_GRAVITY, Math.round(rect.x), Math.round(rect.y));
        MenuCustomizationHelper.startAccessoryTransition(slotContainer, spec, edge,
                anchor.getLayoutDirection() == View.LAYOUT_DIRECTION_RTL, density);
    }

    void restore() {
        if (surface != null) surface.setHostedElsewhere(spec.nodeId, false);
        slotContainer.animate().cancel();
        final boolean stillInSlot = view.getParent() == slotContainer;
        window.dismiss();
        if (!stillInSlot) {
            return;
        }
        if (view.getParent() == slotContainer) {
            slotContainer.removeView(view);
        }
        view.setAlpha(originalAlpha);
        view.setVisibility(originalVisibility);
        view.setTranslationX(originalTranslationX);
        view.setTranslationY(originalTranslationY);
        if (originalLayoutParams != null) {
            view.setLayoutParams(originalLayoutParams);
        }
        if (originalParent != null && view.getParent() == null) {
            final int idx = Math.max(0, Math.min(originalIndex, originalParent.getChildCount()));
            originalParent.addView(view, idx, originalLayoutParams);
        }
    }
}
