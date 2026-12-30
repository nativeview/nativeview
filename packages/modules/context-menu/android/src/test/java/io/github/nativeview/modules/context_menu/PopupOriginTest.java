package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.robolectric.Shadows.shadowOf;

import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.os.Looper;
import android.view.Display;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.view.WindowMetrics;
import android.widget.BaseAdapter;
import android.widget.FrameLayout;
import android.widget.ListView;

import io.github.nativeview.android.ControlAppearance;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

/** Robolectric unit tests for PopupLists pre-API 29 origin fallback, clamping, and anchor recovery. */
@RunWith(RobolectricTestRunner.class)
public final class PopupOriginTest {
    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29SubWindowOriginSurvivesClampResetAndHostMove() {
        FrameLayout activityRoot = ControlAppearance.attachedRoot();
        Context ctx = activityRoot.getContext();
        WindowManager realWm = ctx.getSystemService(WindowManager.class);
        FrameLayout panelRoot = new FrameLayout(ctx) {
            @Override public void getWindowVisibleDisplayFrame(Rect outRect) {
                outRect.set(0, 0, 360, 800);
            }
        };
        View panelAnchor = new View(ctx);
        panelRoot.addView(panelAnchor, new FrameLayout.LayoutParams(48, 48));
        WindowManager.LayoutParams panelLp = new WindowManager.LayoutParams(
                120, 100, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
        realWm.addView(panelRoot, panelLp);

        int[] hostOrigin = {100, 50};
        int[] committed = {100, 40};
        WindowManager fakeWm = new WindowManager() {
            @Deprecated @Override public Display getDefaultDisplay() { return realWm.getDefaultDisplay(); }
            @Override public WindowMetrics getMaximumWindowMetrics() { return realWm.getMaximumWindowMetrics(); }
            @Override public WindowMetrics getCurrentWindowMetrics() { return realWm.getCurrentWindowMetrics(); }
            @Override public void removeView(View view) { realWm.removeView(view); }
            @Override public void removeViewImmediate(View view) { realWm.removeViewImmediate(view); }
            @Override public void addView(View view, ViewGroup.LayoutParams params) {
                WindowManager.LayoutParams w = (WindowManager.LayoutParams) params;
                committed[0] = w.x;
                committed[1] = w.y;
                realWm.addView(view, params);
            }
            @Override public void updateViewLayout(View view, ViewGroup.LayoutParams params) {
                WindowManager.LayoutParams w = (WindowManager.LayoutParams) params;
                committed[0] = w.x;
                committed[1] = w.y;
                realWm.updateViewLayout(view, params);
            }
        };
        Context wmCtx = new ContextWrapper(ctx) {
            @Override public Object getSystemService(String name) {
                return WINDOW_SERVICE.equals(name) ? fakeWm : super.getSystemService(name);
            }
        };
        FrameLayout decor = new FrameLayout(ctx) {
            @Override public void getLocationOnScreen(int[] out) {
                out[0] = hostOrigin[0] + committed[0];
                out[1] = hostOrigin[1] + committed[1];
            }
            @Override public void getWindowVisibleDisplayFrame(Rect outRect) {
                outRect.set(-100000, -100000, 100000, 100000);
            }
        };
        ListView list = new ListView(ctx);
        list.setAdapter(new BaseAdapter() {
            @Override public int getCount() { return 1; }
            @Override public Object getItem(int pos) { return "Wide"; }
            @Override public long getItemId(int pos) { return pos; }
            @Override public View getView(int pos, View convertView, ViewGroup parent) {
                return new View(ctx) {
                    @Override protected void onMeasure(int wSpec, int hSpec) { setMeasuredDimension(360, 48); }
                };
            }
        });
        decor.addView(list, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        WindowManager.LayoutParams lp = new WindowManager.LayoutParams(
                160, 120, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL,
                WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS, PixelFormat.TRANSLUCENT);
        lp.x = 100;
        lp.y = 40;
        PopupLists popupLists = new PopupLists(wmCtx);
        try {
            popupLists.addView(decor, lp);
            decor.measure(View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY));
            decor.layout(0, 0, 160, 120);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();

            // First layout without remeasure (anchor == null) must NOT read (-100000..100000).
            // widthCap on w360dp-mdpi is 320, so right-edge clamp places lp.x at (360 - 100) - 320 = -60.
            popupLists.onGlobalLayout();
            assertEquals("initial static clamp should fit [0, 360]", -60, lp.x);
            assertEquals("initial screen right", 360, hostOrigin[0] + lp.x + lp.width);

            // Bind sub-window anchor and verify PopupWindow resetting lp.x=100 does not corrupt origin.
            popupLists.remeasure(panelAnchor);
            assertEquals("clamped after remeasure", -60, lp.x);
            lp.x = 100;
            popupLists.updateViewLayout(decor, lp);
            assertEquals("updateViewLayout clamp-reset must preserve origin=100", -60, lp.x);
            assertEquals("screen right after updateViewLayout reset", 360, hostOrigin[0] + lp.x + lp.width);

            // Move host window right while clamped (origin 100 -> 260): origin must not stay frozen at 100.
            hostOrigin[0] = 260;
            popupLists.onGlobalLayout();
            assertEquals("host move while clamped must update origin to 260", -220, lp.x);
            assertEquals("screen right after host move", 360, hostOrigin[0] + lp.x + lp.width);

            // Move host back left so naturalX=100 fits inside [0, 360]: L0 restores naturalX.
            hostOrigin[0] = -80;
            popupLists.onGlobalLayout();
            assertEquals("returning host left restores naturalX=100", 100, lp.x);
            assertEquals("screen left restored", 20, hostOrigin[0] + lp.x);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
        } finally {
            realWm.removeView(decor);
            realWm.removeView(panelRoot);
        }
    }
}
