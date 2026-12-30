package io.github.nativeview.modules.context_menu;

import android.content.Context;
import android.content.res.ColorStateList;
import android.content.res.Resources;
import android.graphics.PorterDuff;
import android.graphics.drawable.Drawable;
import android.os.Build;
import android.view.MenuItem;
import android.view.View;
import android.view.animation.DecelerateInterpolator;

import io.github.nativeview.host.Rgba;

import java.util.List;

/**
 * Package-private wire-v3 customization helpers for Android Views {@code nv.context_menu}:
 * packed engine {@code Rgba} icon tinting and {@link ContextMenuModel.MenuAccessory} entrance
 * transitions.
 */
final class MenuCustomizationHelper {
    static final long FADE_DURATION_MS = 180L;
    static final long MOTION_DURATION_MS = 200L;
    static final float FADE_SCALE_INITIAL = 0.88f;
    static final float SLIDE_DISTANCE_DP = 10f;

    private MenuCustomizationHelper() {}

    static Integer resolveIconTintArgb(Integer iconColorRgba, boolean destructive, int destructiveArgb) {
        if (iconColorRgba != null) {
            return Rgba.toArgb(iconColorRgba);
        }
        return destructive ? destructiveArgb : null;
    }

    static Drawable resolveDrawable(Context context, String iconName) {
        if (context == null || iconName == null || iconName.isEmpty()) return null;
        final Resources res = context.getResources();
        if (res == null) return null;
        final String pkg = context.getPackageName();
        int id = res.getIdentifier(iconName, "drawable", pkg);
        if (id == 0) {
            final String normalized = iconName.replace('.', '_').replace('-', '_');
            if (!normalized.equals(iconName)) {
                id = res.getIdentifier(normalized, "drawable", pkg);
            }
        }
        return id != 0 ? context.getDrawable(id) : null;
    }

    static void applyMenuItemIcon(
            Context context,
            MenuItem menuItem,
            ContextMenuModel.MenuItem item,
            int destructiveArgb) {
        if (menuItem == null || item == null) return;
        if (menuItem.getIcon() != null) menuItem.setIcon(null);
        if (Build.VERSION.SDK_INT >= 26 && menuItem.getIconTintList() != null) menuItem.setIconTintList(null);
        final Drawable icon = resolveDrawable(context, item.icon);
        applyIconTint(menuItem, icon, item.iconColor, item.isDestructive(), destructiveArgb);
    }

    static void applyIconTint(
            MenuItem menuItem,
            Drawable icon,
            Integer iconColorRgba,
            boolean destructive,
            int destructiveArgb) {
        if (menuItem == null) return;
        final Integer tintArgb = resolveIconTintArgb(iconColorRgba, destructive, destructiveArgb);
        if (icon != null) {
            final Drawable mutated = icon.mutate();
            if (tintArgb != null) {
                mutated.setTint(tintArgb);
            }
            menuItem.setIcon(mutated);
        } else if (tintArgb != null && menuItem.getIcon() != null) {
            menuItem.getIcon().mutate().setTint(tintArgb);
        }
        if (tintArgb != null && Build.VERSION.SDK_INT >= 26) {
            menuItem.setIconTintList(ColorStateList.valueOf(tintArgb));
            menuItem.setIconTintMode(PorterDuff.Mode.SRC_IN);
        }
    }

    static boolean hasAnyIcon(List<ContextMenuModel.MenuItem> items, int depth) {
        if (items == null || depth > ContextMenuModel.MAX_DEPTH) return false;
        for (ContextMenuModel.MenuItem it : items) {
            if (it.kind == ContextMenuModel.KIND_ACTION && !it.isHidden()) {
                if (it.icon != null && !it.icon.isEmpty()) return true;
            } else if (it.kind == ContextMenuModel.KIND_SUBMENU) {
                if (!it.isDisplayInline() && it.icon != null && !it.icon.isEmpty()) return true;
                if (hasAnyIcon(it.children, depth + 1)) return true;
            }
        }
        return false;
    }

    static void startAccessoryTransition(
            View target,
            ContextMenuModel.MenuAccessory acc,
            int resolvedEdge,
            boolean rtl,
            float density) {
        if (target == null || acc == null) return;
        target.animate().cancel();
        if (acc.transition == ContextMenuModel.ACCESSORY_TRANSITION_NONE) {
            target.setAlpha(1f);
            target.setScaleX(1f);
            target.setScaleY(1f);
            target.setTranslationX(0f);
            target.setTranslationY(0f);
            return;
        }
        final long delayMs =
                Math.max(0L, Math.min(acc.transitionDelayMs, ContextMenuModel.MAX_TRANSITION_DELAY_MS));
        final float d = (Float.isFinite(density) && density > 0f) ? density : 1f;
        if (acc.transition == ContextMenuModel.ACCESSORY_TRANSITION_FADE) {
            target.setAlpha(0f);
            target.setScaleX(1f);
            target.setScaleY(1f);
            target.setTranslationX(0f);
            target.setTranslationY(0f);
            target.animate()
                    .alpha(1f)
                    .setStartDelay(delayMs)
                    .setDuration(FADE_DURATION_MS)
                    .setInterpolator(new DecelerateInterpolator())
                    .start();
            return;
        }
        if (acc.transition == ContextMenuModel.ACCESSORY_TRANSITION_SLIDE) {
            final float slidePx = SLIDE_DISTANCE_DP * d;
            float startTx = 0f;
            float startTy = 0f;
            if (resolvedEdge == ContextMenuModel.ACCESSORY_EDGE_BOTTOM) {
                startTy = -slidePx;
            } else if (resolvedEdge == ContextMenuModel.ACCESSORY_EDGE_LEADING) {
                startTx = rtl ? -slidePx : slidePx;
            } else if (resolvedEdge == ContextMenuModel.ACCESSORY_EDGE_TRAILING) {
                startTx = rtl ? slidePx : -slidePx;
            } else {
                startTy = slidePx;
            }
            target.setAlpha(0f);
            target.setScaleX(1f);
            target.setScaleY(1f);
            target.setTranslationX(startTx);
            target.setTranslationY(startTy);
            target.animate()
                    .alpha(1f)
                    .translationX(0f)
                    .translationY(0f)
                    .setStartDelay(delayMs)
                    .setDuration(MOTION_DURATION_MS)
                    .setInterpolator(new DecelerateInterpolator())
                    .start();
            return;
        }
        target.setAlpha(0f);
        target.setScaleX(FADE_SCALE_INITIAL);
        target.setScaleY(FADE_SCALE_INITIAL);
        target.setTranslationX(0f);
        target.setTranslationY(0f);
        target.animate()
                .alpha(1f)
                .scaleX(1f)
                .scaleY(1f)
                .setStartDelay(delayMs)
                .setDuration(MOTION_DURATION_MS)
                .setInterpolator(new DecelerateInterpolator())
                .start();
    }
}
