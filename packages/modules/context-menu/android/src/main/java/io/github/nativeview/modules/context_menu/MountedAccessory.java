package io.github.nativeview.modules.context_menu;

import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.PopupWindow;

import io.github.nativeview.android.NvAndroidViewSurface;

/** An accessory's live view, moved into a popup window beside the open menu, and the way back. */
final class MountedAccessory {
    /** Null outside a surface (tests). */
    final NvAndroidViewSurface surface;
    final int nodeId;
    final PopupWindow window;
    final FrameLayout slotContainer;
    final View view;
    final ViewGroup originalParent;
    final int originalIndex;
    final ViewGroup.LayoutParams originalLayoutParams;
    final int originalVisibility;
    final float originalAlpha;
    final float originalTranslationX;
    final float originalTranslationY;

    MountedAccessory(
            NvAndroidViewSurface surface,
            int nodeId,
            PopupWindow window,
            FrameLayout slotContainer,
            View view,
            ViewGroup originalParent,
            int originalIndex,
            ViewGroup.LayoutParams originalLayoutParams,
            int originalVisibility,
            float originalAlpha,
            float originalTranslationX,
            float originalTranslationY) {
        this.surface = surface;
        this.nodeId = nodeId;
        this.window = window;
        this.slotContainer = slotContainer;
        this.view = view;
        this.originalParent = originalParent;
        this.originalIndex = originalIndex;
        this.originalLayoutParams = originalLayoutParams;
        this.originalVisibility = originalVisibility;
        this.originalAlpha = originalAlpha;
        this.originalTranslationX = originalTranslationX;
        this.originalTranslationY = originalTranslationY;
    }

    void restore() {
        if (surface != null) surface.setHostedElsewhere(nodeId, false);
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
