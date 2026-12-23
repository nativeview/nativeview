package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;

import android.content.Context;
import android.graphics.Color;
import android.graphics.drawable.ColorDrawable;
import android.view.MenuItem;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.PopupMenu;
import android.widget.PopupWindow;

import io.github.nativeview.host.Rgba;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

import java.util.Arrays;
import java.util.Collections;
import java.util.List;

@RunWith(RobolectricTestRunner.class)
@Config(sdk = {34})
public final class NvContextMenuAndroidComponentTest {
    @Test
    public void mountedAccessoryRestoreReturnsLiveViewAndNeverResurrectsUnmountedView() {
        final Context context = RuntimeEnvironment.getApplication();
        final FrameLayout originalParent = new FrameLayout(context);
        final View sibling = new View(context);
        final View accView = new View(context);
        final ViewGroup.LayoutParams origLp = new FrameLayout.LayoutParams(48, 24);
        originalParent.addView(sibling);
        originalParent.addView(accView, origLp);

        // Hoist `accView` into a PopupWindow's slotContainer.
        originalParent.removeView(accView);
        accView.setVisibility(View.VISIBLE);
        accView.setAlpha(1.0f);
        final FrameLayout slotContainer = new FrameLayout(context);
        slotContainer.addView(accView);
        final PopupWindow pw = new PopupWindow(slotContainer, 48, 24, false);
        final NvContextMenuAndroidComponent.MountedAccessory mounted =
                new NvContextMenuAndroidComponent.MountedAccessory(
                        pw, slotContainer, accView, originalParent, 1, origLp, View.INVISIBLE, 0.25f, 3f, 4f);

        // Normal restore: view is still inside slotContainer -> restored to originalParent.
        mounted.restore();
        assertSame(originalParent, accView.getParent());
        assertEquals(1, originalParent.indexOfChild(accView));
        assertEquals(View.INVISIBLE, accView.getVisibility());
        assertEquals(0.25f, accView.getAlpha(), 0.001f);
        assertEquals(3f, accView.getTranslationX(), 0.001f);
        assertEquals(4f, accView.getTranslationY(), 0.001f);

        // Unmount while open: host removes accView from slotContainer -> restore must NOT resurrect it.
        originalParent.removeView(accView);
        final FrameLayout slotContainer2 = new FrameLayout(context);
        slotContainer2.addView(accView);
        final PopupWindow pw2 = new PopupWindow(slotContainer2, 48, 24, false);
        final NvContextMenuAndroidComponent.MountedAccessory mounted2 =
                new NvContextMenuAndroidComponent.MountedAccessory(
                        pw2, slotContainer2, accView, originalParent, 1, origLp, View.VISIBLE, 1f, 0f, 0f);

        slotContainer2.removeView(accView);
        mounted2.restore();
        assertNull("unmounted accessory must not be resurrected into originalParent", accView.getParent());
        assertEquals(1, originalParent.getChildCount());
    }

    @Test
    public void applyIconTintUnpacksPackedRgbaOntoMenuItemAndDrawable() {
        final Context context = RuntimeEnvironment.getApplication();
        final PopupMenu popup = new PopupMenu(context, new FrameLayout(context));
        final MenuItem mi = popup.getMenu().add(0, 1, 0, "Pin");
        final ColorDrawable icon = new ColorDrawable(Color.WHITE);
        // Engine packed Rgba: r=0x25, g=0x63, b=0xEB, a=0xFF -> ARGB 0xFF2563EB.
        final int packedBlue = 0x25 | (0x63 << 8) | (0xEB << 16) | (0xFF << 24);
        final int destructiveArgb = Rgba.toArgb(ContextMenuModel.destructiveRgba(false));

        MenuCustomizationHelper.applyIconTint(mi, icon, packedBlue, false, destructiveArgb);
        assertNotNull(mi.getIcon());
        assertNotNull(mi.getIconTintList());
        assertEquals(0xFF2563EB, mi.getIconTintList().getDefaultColor());

        final MenuItem del = popup.getMenu().add(0, 2, 0, "Delete");
        MenuCustomizationHelper.applyIconTint(del, new ColorDrawable(Color.WHITE), null, true, destructiveArgb);
        assertNotNull(del.getIconTintList());
        assertEquals(destructiveArgb, del.getIconTintList().getDefaultColor());
    }

    @Test
    public void startAccessoryTransitionConfiguresInitialStateAndDelayPerMode() {
        final Context context = RuntimeEnvironment.getApplication();
        final View target = new View(context);

        final ContextMenuModel.MenuAccessory none = new ContextMenuModel.MenuAccessory(
                10, ContextMenuModel.ACCESSORY_LOCATION_PREVIEW, ContextMenuModel.ACCESSORY_EDGE_TOP,
                ContextMenuModel.ACCESSORY_ALIGNMENT_CENTER, 0f, 0f, true,
                ContextMenuModel.ACCESSORY_TRANSITION_NONE, 120);
        target.setAlpha(0.2f);
        MenuCustomizationHelper.startAccessoryTransition(
                target, none, ContextMenuModel.ACCESSORY_EDGE_TOP, false, 2f);
        assertEquals(1f, target.getAlpha(), 0.001f);
        assertEquals(1f, target.getScaleX(), 0.001f);
        assertEquals(0f, target.getTranslationY(), 0.001f);

        final ContextMenuModel.MenuAccessory fadeScale = new ContextMenuModel.MenuAccessory(
                11, ContextMenuModel.ACCESSORY_LOCATION_PREVIEW, ContextMenuModel.ACCESSORY_EDGE_TOP,
                ContextMenuModel.ACCESSORY_ALIGNMENT_CENTER, 0f, 0f, true,
                ContextMenuModel.ACCESSORY_TRANSITION_FADE_SCALE, 60);
        MenuCustomizationHelper.startAccessoryTransition(
                target, fadeScale, ContextMenuModel.ACCESSORY_EDGE_TOP, false, 2f);
        assertEquals(0f, target.getAlpha(), 0.001f);
        assertEquals(MenuCustomizationHelper.FADE_SCALE_INITIAL, target.getScaleX(), 0.001f);
        assertEquals(60L, target.animate().getStartDelay());

        final ContextMenuModel.MenuAccessory slideBottom = new ContextMenuModel.MenuAccessory(
                12, ContextMenuModel.ACCESSORY_LOCATION_PREVIEW, ContextMenuModel.ACCESSORY_EDGE_BOTTOM,
                ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_TARGET, 0f, 0f, true,
                ContextMenuModel.ACCESSORY_TRANSITION_SLIDE, 45);
        MenuCustomizationHelper.startAccessoryTransition(
                target, slideBottom, ContextMenuModel.ACCESSORY_EDGE_BOTTOM, false, 2f);
        assertEquals(0f, target.getAlpha(), 0.001f);
        assertEquals(-20f, target.getTranslationY(), 0.001f);
        assertEquals(45L, target.animate().getStartDelay());
        target.animate().cancel();
    }

    @Test
    public void stretchedPlacementDimensionsPropagateToPopupBounds() {
        final ContextMenuModel.MenuAccessory stretchTarget = new ContextMenuModel.MenuAccessory(
                20, ContextMenuModel.ACCESSORY_LOCATION_PREVIEW, ContextMenuModel.ACCESSORY_EDGE_TOP,
                ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_TARGET, 0f, 0f, true,
                ContextMenuModel.ACCESSORY_TRANSITION_NONE, 0);
        final ContextMenuModel.MenuAccessory stretchScreen = new ContextMenuModel.MenuAccessory(
                21, ContextMenuModel.ACCESSORY_LOCATION_MENU, ContextMenuModel.ACCESSORY_EDGE_BOTTOM,
                ContextMenuModel.ACCESSORY_ALIGNMENT_STRETCH_SCREEN, 0f, 0f, true,
                ContextMenuModel.ACCESSORY_TRANSITION_FADE, 0);
        final List<AccessoryPlacement.Rect> rects = AccessoryPlacement.place(
                Arrays.asList(stretchTarget, stretchScreen),
                Arrays.asList(new AccessoryPlacement.Size(80f, 36f), new AccessoryPlacement.Size(90f, 40f)),
                new AccessoryPlacement.Rect(40f, 120f, 260f, 80f),
                new AccessoryPlacement.Rect(40f, 200f, 180f, 120f),
                new AccessoryPlacement.Rect(0f, 0f, 400f, 800f),
                8f,
                false,
                1f);
        assertEquals(260f, rects.get(0).width, 0.01f);
        assertEquals(36f, rects.get(0).height, 0.01f);
        assertEquals(384f, rects.get(1).width, 0.01f);
        assertEquals(40f, rects.get(1).height, 0.01f);
        assertEquals(
                ContextMenuModel.ACCESSORY_EDGE_BOTTOM,
                AccessoryPlacement.resolveEdge(
                        ContextMenuModel.ACCESSORY_EDGE_AUTO,
                        new AccessoryPlacement.Rect(40f, 20f, 100f, 40f),
                        new AccessoryPlacement.Rect(0f, 0f, 400f, 800f),
                        8f,
                        1f));
    }
}
