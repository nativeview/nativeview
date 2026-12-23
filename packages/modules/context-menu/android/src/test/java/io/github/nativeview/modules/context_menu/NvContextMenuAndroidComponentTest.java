package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertSame;

import android.content.Context;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.PopupWindow;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;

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
}
