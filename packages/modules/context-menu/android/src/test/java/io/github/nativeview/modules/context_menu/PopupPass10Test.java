package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.os.Binder;
import android.os.IBinder;
import android.os.Looper;
import android.view.Display;
import android.view.MenuItem;
import android.view.SubMenu;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.view.WindowMetrics;
import android.widget.BaseAdapter;
import android.widget.FrameLayout;
import android.widget.ListView;
import android.widget.PopupMenu;

import io.github.nativeview.android.ControlAppearance;
import io.github.nativeview.modules.context_menu.PopupOriginTest.AsyncWmHarness;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

/** Pass 10 adversarial regression tests for PopupLists pre-API 29 tracking & vertical alignment. */
@RunWith(RobolectricTestRunner.class)
public final class PopupPass10Test {
    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29HostReversalAndMonotonicDragDoNotFalsePopInFlight() {
        // P1-1a: Clamped +50 / -50 host reversal must not false-pop post-uncertain entry [-110].
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h.addMenu(100, 40, 160, 360, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("initial clamp", -60, lp.x);
            h.hostOrigin[0] = 150;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("clamped for hostOrigin=150", -110, lp.x);
            // Reverse host back to 100 (dx = -50 == (-110) - (-60)) without any commit landing.
            h.hostOrigin[0] = 100;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("reversal back to 100 must clamp to -60, not corrupt origin=310/-270", -60, lp.x);
            h.commitAsync();
            decor.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("final screen left on-screen", 40, pos[0]);
            assertEquals("final screen right fits 360", 360, pos[0] + lp.width);
        } finally {
            h.close();
        }

        // P1-1b: Monotonic +20, +20 host drag with pre-existing inFlight=[50, 70] must not false-pop.
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h2.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h2.popupLists.remeasure(h2.panelAnchor);
            lp.x = 50;
            h2.popupLists.updateViewLayout(decor, lp);
            lp.x = 70;
            h2.popupLists.updateViewLayout(decor, lp);
            h2.hostOrigin[0] = 120;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h2.hostOrigin[0] = 140;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Probe origin=140: 140 + 200 + 120 = 460 -> clamps to 100 (corrupted origin=70 clamps to 170).
            lp.x = 200;
            h2.popupLists.updateViewLayout(decor, lp);
            assertEquals("monotonic +20,+20 drag must preserve origin=140", 100, lp.x);
        } finally {
            h2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29PureHostMovesWithoutCommitDoNotFalsePopTier3() {
        // P2-1a: inFlight=[18] + pure host move +15 (no commit) must keep origin=115 and [18] intact.
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h.addMenu(0, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor);
            lp.x = 18;
            h.popupLists.updateViewLayout(decor, lp);
            h.hostOrigin[0] = 115;
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Probe origin=115: 115 + 200 + 120 = 435 -> clamps to 125 (corrupted origin=97 clamps to 143).
            lp.x = 200;
            h.popupLists.updateViewLayout(decor, lp);
            assertEquals("inFlight=[18] + host +15 must preserve origin=115", 125, lp.x);
        } finally {
            h.close();
        }

        // P2-1b: inFlight=[-60, -20] + pure host move -119 (no commit) must not pop k=1 (-20).
        AsyncWmHarness h2 = new AsyncWmHarness(360, 800, 100, 50, true, true);
        try {
            FrameLayout decor = h2.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            h2.popupLists.remeasure(h2.panelAnchor);
            lp.x = -60;
            h2.popupLists.updateViewLayout(decor, lp);
            lp.x = -20;
            h2.popupLists.updateViewLayout(decor, lp);
            h2.hostOrigin[0] = -19; // screen moves 200 -> 81 (1px from oldOrigin + (-20) = 80).
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h2.commitOne(decor); // Commit #1 (-60) lands at -19 + (-60) = -79; must pop cleanly with origin=-19!
            decor.getViewTreeObserver().dispatchOnPreDraw();
            // Probe origin=-19: -19 + 300 + 120 = 401 -> clamps to 259 (corrupted origin=-59 clamps to 299).
            lp.x = 300;
            h2.popupLists.updateViewLayout(decor, lp);
            assertEquals("inFlight=[-60,-20] + host -119 then Commit #1 must preserve origin=-19", 259, lp.x);
        } finally {
            h2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preApi29ReenteringHostShiftInUpdateViewLayoutStopsAtRecursionCap() {
        // P1-2: WindowManager.updateViewLayout shifting hostOrigin[0] += 10 must terminate cleanly <= 9 calls.
        FrameLayout activityRoot = ControlAppearance.attachedRoot();
        Context ctx = activityRoot.getContext();
        WindowManager realWm = ctx.getSystemService(WindowManager.class);
        IBinder subToken = new Binder();
        int[] hostOrigin = {100, 50};
        int[] calls = {0};
        FrameLayout panelRoot = new FrameLayout(ctx) {
            @Override public void getWindowVisibleDisplayFrame(Rect r) { r.set(0, 0, 360, 800); }
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        View panelAnchor = new View(ctx) {
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        panelRoot.addView(panelAnchor, new FrameLayout.LayoutParams(48, 48));
        realWm.addView(panelRoot, new WindowManager.LayoutParams(
                120, 100, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT));
        WindowManager shiftingWm = new WindowManager() {
            @Deprecated @Override public Display getDefaultDisplay() { return realWm.getDefaultDisplay(); }
            @Override public WindowMetrics getMaximumWindowMetrics() { return realWm.getMaximumWindowMetrics(); }
            @Override public WindowMetrics getCurrentWindowMetrics() { return realWm.getCurrentWindowMetrics(); }
            @Override public void addView(View v, ViewGroup.LayoutParams p) {
                realWm.addView(v, p);
                if (!(v instanceof FrameLayout)) v.layout(0, 0, 0, 0);
            }
            @Override public void removeView(View v) { realWm.removeView(v); }
            @Override public void removeViewImmediate(View v) { realWm.removeViewImmediate(v); }
            @Override public void updateViewLayout(View v, ViewGroup.LayoutParams p) {
                if (++calls[0] > 20) throw new AssertionError("unbounded recursion: calls=" + calls[0]);
                hostOrigin[0] += 10; // Async host shift during updateViewLayout!
            }
        };
        Context wmCtx = new ContextWrapper(ctx) {
            @Override public Object getSystemService(String n) {
                return WINDOW_SERVICE.equals(n) ? shiftingWm : super.getSystemService(n);
            }
        };
        PopupLists popupLists = new PopupLists(wmCtx) {
            @Override View createOriginProbe() {
                return new View(getBaseContext()) {
                    @Override public boolean isAttachedToWindow() {
                        return super.isAttachedToWindow() || isLaidOut();
                    }
                    @Override public void getLocationOnScreen(int[] out) {
                        out[0] = hostOrigin[0];
                        out[1] = hostOrigin[1];
                    }
                };
            }
        };
        FrameLayout decor = new FrameLayout(ctx) {
            @Override public void getLocationOnScreen(int[] out) { out[0] = hostOrigin[0] + 100; out[1] = hostOrigin[1] + 40; }
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        ListView list = new ListView(ctx) {
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        list.setAdapter(new BaseAdapter() {
            @Override public int getCount() { return 1; }
            @Override public Object getItem(int p) { return "Wide"; }
            @Override public long getItemId(int p) { return p; }
            @Override public View getView(int p, View cv, ViewGroup parent) {
                return new View(ctx) {
                    @Override protected void onMeasure(int w, int h) { setMeasuredDimension(360, 48); }
                };
            }
        });
        decor.addView(list, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        WindowManager.LayoutParams lp = new WindowManager.LayoutParams(
                160, 120, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
        lp.token = subToken;
        lp.x = 100;
        lp.y = 40;
        try {
            popupLists.addView(decor, lp);
            decor.measure(View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY));
            decor.layout(0, 0, 160, 120);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            assertTrue("initial onGlobalLayout must cap <= 8 calls, got " + calls[0], calls[0] <= 8);
            calls[0] = 0;
            popupLists.remeasure(panelAnchor);
            assertTrue("remeasure recursion must terminate <= 8 calls, got " + calls[0], calls[0] <= 8);
        } finally {
            realWm.removeView(decor);
            realWm.removeView(panelRoot);
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w1280dp-h800dp-mdpi")
    public void preApi29VerticalHostMoveInFollowHostClearsLatchedFlipAbove() {
        // P1-3: hostOrigin[1] changes 520 -> 40 while L0 has in-flight update -> followHost updates originY,
        // so flipAbove must still clear and un-flip L1 from above L0 to top-aligned with Row 0.
        AsyncWmHarness h = new AsyncWmHarness(1280, 800, 40, 520, true, true);
        try {
            PopupMenu pm = new PopupMenu(h.ctx, h.panelAnchor);
            SubMenu sub = pm.getMenu().addSubMenu(0, 1, 0, "More");
            MenuItem leaf = sub.add("Leaf");
            IBinder tok = h.panelAnchor.getApplicationWindowToken();
            FrameLayout l0 = new FrameLayout(h.ctx) {
                @Override public void getLocationOnScreen(int[] o) {
                    int[] c = h.committed.get(this);
                    o[0] = h.hostOrigin[0] + (c != null ? c[0] : 0);
                    o[1] = h.hostOrigin[1] + (c != null ? c[1] : 0);
                }
                @Override public IBinder getApplicationWindowToken() { return tok; }
            };
            ListView lv0 = new ListView(h.ctx) {
                @Override public void getLocationOnScreen(int[] o) { l0.getLocationOnScreen(o); }
                @Override public IBinder getApplicationWindowToken() { return tok; }
            };
            lv0.setAdapter(new BaseAdapter() {
                @Override public int getCount() { return 1; }
                @Override public Object getItem(int p) { return sub.getItem(); }
                @Override public long getItemId(int p) { return p; }
                @Override public View getView(int p, View cv, ViewGroup parent) {
                    return new View(h.ctx) {
                        @Override protected void onMeasure(int w, int hh) { setMeasuredDimension(160, 48); }
                        @Override public void getLocationOnScreen(int[] o) { l0.getLocationOnScreen(o); }
                    };
                }
            });
            l0.addView(lv0, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp0 = new WindowManager.LayoutParams(
                    160, 48, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp0.x = 0;
            lp0.y = 40;
            h.popupLists.addView(l0, lp0);
            h.added.add(l0);
            h.layoutMenu(l0, 160, 48);

            FrameLayout l1 = new FrameLayout(h.ctx) {
                @Override public void getLocationOnScreen(int[] o) {
                    int[] c = h.committed.get(this);
                    o[0] = h.hostOrigin[0] + (c != null ? c[0] : 0);
                    o[1] = h.hostOrigin[1] + (c != null ? c[1] : 0);
                }
                @Override public IBinder getApplicationWindowToken() { return tok; }
            };
            ListView lv1 = new ListView(h.ctx) {
                @Override public IBinder getApplicationWindowToken() { return tok; }
            };
            lv1.setAdapter(new BaseAdapter() {
                @Override public int getCount() { return 1; }
                @Override public Object getItem(int p) { return leaf; }
                @Override public long getItemId(int p) { return p; }
                @Override public View getView(int p, View cv, ViewGroup parent) {
                    return new View(h.ctx) {
                        @Override protected void onMeasure(int w, int hh) { setMeasuredDimension(160, 300); }
                    };
                }
            });
            l1.addView(lv1, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp1 = new WindowManager.LayoutParams(
                    160, 300, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp1.x = 160;
            lp1.y = 40;
            h.popupLists.addView(l1, lp1);
            h.added.add(l1);
            h.layoutMenu(l1, 160, 300);
            h.popupLists.remeasure(h.panelAnchor);
            h.commitAsync();
            assertEquals("initially flipped above at y=520+40+48-300=308 -> lp1.y=-212", -212, lp1.y);

            // Queue L0 in-flight update, move host vertically 520 -> 40, dispatch preDraw!
            lp0.x = 20;
            h.popupLists.updateViewLayout(l0, lp0);
            h.hostOrigin[1] = 40;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            h.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("vertical host move via followHost must un-flip L1 to Row 0 (lp1.y=40)", 40, lp1.y);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = 35, qualifiers = "w1280dp-h800dp-mdpi")
    public void movingFixedWindowAnchorUpClearsLatchedFlipAboveAndPreservesVariableRowH() {
        // P2-2 (originY stays 0, L0 moves 580 -> 200 -> un-flips L1) + P3-1 (96px Row 10 recycled off-bottom).
        AsyncWmHarness h = new AsyncWmHarness(1280, 800, 0, 0, false, false);
        try {
            PopupMenu pm = new PopupMenu(h.ctx, h.panelAnchor);
            MenuItem topRow = pm.getMenu().add(0, 1, 0, "Row 0");
            SubMenu sub = pm.getMenu().addSubMenu(0, 2, 0, "Tall Branch");
            MenuItem leaf = sub.add("Leaf");
            int[] rootY = {580};
            boolean[] row1OffBottom = {false};
            FrameLayout l0 = new FrameLayout(h.ctx) {
                @Override public void getLocationOnScreen(int[] o) { o[0] = 40; o[1] = rootY[0]; }
            };
            ListView lv0 = new ListView(h.ctx) {
                @Override public void getLocationOnScreen(int[] o) { o[0] = 40; o[1] = rootY[0]; }
                @Override public int getChildCount() { return row1OffBottom[0] ? 1 : super.getChildCount(); }
            };
            lv0.setAdapter(new BaseAdapter() {
                @Override public int getCount() { return 2; }
                @Override public Object getItem(int p) { return p == 0 ? topRow : sub.getItem(); }
                @Override public long getItemId(int p) { return p; }
                @Override public View getView(int p, View cv, ViewGroup parent) {
                    int rowH = p == 0 ? 48 : 96;
                    return new View(h.ctx) {
                        @Override protected void onMeasure(int w, int hh) { setMeasuredDimension(160, rowH); }
                        @Override public void getLocationOnScreen(int[] o) {
                            o[0] = 40;
                            o[1] = rootY[0] + (p == 0 ? 0 : 104); // Row 1 sits at [104..200] inside 200px L0.
                        }
                    };
                }
            });
            l0.addView(lv0, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp0 = new WindowManager.LayoutParams(
                    160, 200, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp0.x = 40;
            lp0.y = 580;
            h.popupLists.addView(l0, lp0);
            h.added.add(l0);
            h.layoutMenu(l0, 160, 200);

            FrameLayout l1 = new FrameLayout(h.ctx) {
                @Override public void getLocationOnScreen(int[] o) {
                    int[] c = h.committed.get(this);
                    o[0] = c != null ? c[0] : 200;
                    o[1] = c != null ? c[1] : 580;
                }
            };
            ListView lv1 = new ListView(h.ctx);
            lv1.setAdapter(new BaseAdapter() {
                @Override public int getCount() { return 1; }
                @Override public Object getItem(int p) { return leaf; }
                @Override public long getItemId(int p) { return p; }
                @Override public View getView(int p, View cv, ViewGroup parent) {
                    return new View(h.ctx) {
                        @Override protected void onMeasure(int w, int hh) { setMeasuredDimension(160, 300); }
                    };
                }
            });
            l1.addView(lv1, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp1 = new WindowManager.LayoutParams(
                    160, 300, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp1.x = 200;
            lp1.y = 580;
            h.popupLists.addView(l1, lp1);
            h.added.add(l1);
            h.layoutMenu(l1, 160, 300);
            h.popupLists.remeasure(h.panelAnchor);
            assertEquals("initially flipped above at 580+200-300=480", 480, lp1.y);

            // P2-2: Move L0 up 580 -> 200 inside fixed Activity window (originY stays 0).
            rootY[0] = 200;
            lp0.y = 200;
            h.popupLists.updateViewLayout(l0, lp0);
            assertEquals("moving fixed-window anchor up must un-flip L1 to Row 1 top (304)", 304, lp1.y);

            // P3-1: Recycle 96px Row 1 off-bottom (getChildCount()=1 -> Row 0=48px): must keep 96px overlap (304), not jump +48px to 352!
            row1OffBottom[0] = true;
            h.popupLists.onGlobalLayout();
            assertEquals("recycled 96px parent row must keep cached 96px overlap (304), not jump +48px", 304, lp1.y);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void preLayoutUpdateFromGenuineZeroOriginPreservesInFlightOnHostMove() {
        // P3-2: Genuine (0, 0) laid-out window before origin calibration + update (0 -> 20) + host moves 0 -> 150.
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 0, 0, true, true);
        try {
            FrameLayout decor = h.addMenu(0, 0, 160, 360, false);
            ListView lv = (ListView) decor.getChildAt(0);
            android.widget.ListAdapter saved = lv.getAdapter();
            lv.setAdapter(null);
            h.layoutMenu(decor, 160, 120); // Laid out at genuine (0, 0) while origin is still uncalibrated.
            WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
            lp.x = 20;
            h.popupLists.updateViewLayout(decor, lp);
            lv.setAdapter(saved);
            h.hostOrigin[0] = 150;
            h.popupLists.onGlobalLayout();
            assertEquals("genuine (0,0) laid-out update + host move must calibrate origin=150 -> lp.x=-110", -110, lp.x);
            h.commitOne(decor); // Commit #1 (20) lands at 170 -> must pop cleanly without corrupting origin!
            decor.getViewTreeObserver().dispatchOnPreDraw();
            h.commitOne(decor); // Commit #2 (-110) lands at 40.
            decor.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            decor.getLocationOnScreen(pos);
            assertEquals("final screen right fits 360", 360, pos[0] + lp.width);
        } finally {
            h.close();
        }
    }
}
