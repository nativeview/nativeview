package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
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
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowManager;
import android.view.WindowMetrics;
import android.widget.BaseAdapter;
import android.widget.FrameLayout;
import android.widget.ListView;

import io.github.nativeview.android.ControlAppearance;
import io.github.nativeview.modules.context_menu.PopupOriginTest.AsyncWmHarness;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.annotation.Config;

import java.util.HashSet;

/** Pass 21 adversarial regressions covering P1-1, P2-1, P2-2, and P2-3. */
@RunWith(RobolectricTestRunner.class)
public final class PopupPass21Test {
    private static final class ScheduledFixture {
        final WindowManager realWm;
        final Context ctx;
        final IBinder subToken = new Binder();
        final FrameLayout panelRoot, l0;
        final ListView lv0;
        final View panelAnchor;
        final WindowManager.LayoutParams plp, lp0;
        final PopupLists popupLists;
        final int[] hostOrigin = {100, 50}, panelCommitted = {0, 0}, l0Committed = {100, 40}, l1Committed = {220, 40};
        final int[] l0Invalidates = {0}, l1Invalidates = {0}, l0Queued = {100, 40};
        boolean commitL0Async = false;
        FrameLayout l1;
        WindowManager.LayoutParams lp1;

        ScheduledFixture(int initialGravity, int l0RowW, boolean withChild, boolean bindAnchor) {
            FrameLayout activityRoot = ControlAppearance.attachedRoot();
            ctx = activityRoot.getContext();
            realWm = ctx.getSystemService(WindowManager.class);
            panelRoot = new FrameLayout(ctx) {
                @Override public void getWindowVisibleDisplayFrame(Rect r) { r.set(0, 0, 360, 800); }
                @Override public void getLocationOnScreen(int[] o) {
                    o[0] = hostOrigin[0] + panelCommitted[0];
                    o[1] = hostOrigin[1] + panelCommitted[1];
                }
                @Override public IBinder getApplicationWindowToken() { return subToken; }
            };
            panelAnchor = new View(ctx) {
                @Override public IBinder getApplicationWindowToken() { return subToken; }
            };
            panelRoot.addView(panelAnchor, new FrameLayout.LayoutParams(48, 48));
            plp = new WindowManager.LayoutParams(
                    120, 100, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            plp.gravity = initialGravity;
            realWm.addView(panelRoot, plp);
            panelRoot.measure(View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(100, View.MeasureSpec.EXACTLY));
            panelRoot.layout(0, 0, 120, 100);
            WindowManager wm = new WindowManager() {
                @Deprecated @Override public Display getDefaultDisplay() { return realWm.getDefaultDisplay(); }
                @Override public WindowMetrics getMaximumWindowMetrics() { return realWm.getMaximumWindowMetrics(); }
                @Override public WindowMetrics getCurrentWindowMetrics() { return realWm.getCurrentWindowMetrics(); }
                @Override public void removeView(View v) { realWm.removeView(v); }
                @Override public void removeViewImmediate(View v) { realWm.removeViewImmediate(v); }
                @Override public void addView(View v, ViewGroup.LayoutParams p) {
                    if (!(v instanceof FrameLayout)) throw new WindowManager.BadTokenException("fallback");
                    realWm.addView(v, p);
                }
                @Override public void updateViewLayout(View v, ViewGroup.LayoutParams p) {
                    if (p instanceof WindowManager.LayoutParams) {
                        WindowManager.LayoutParams wp = (WindowManager.LayoutParams) p;
                        if (v == l0) {
                            l0Queued[0] = wp.x;
                            l0Queued[1] = wp.y;
                            if (!commitL0Async) {
                                l0Committed[0] = wp.x;
                                l0Committed[1] = wp.y;
                            }
                        } else if (v == l1) {
                            l1Committed[0] = wp.x;
                            l1Committed[1] = wp.y;
                        }
                    }
                }
            };
            Context wmCtx = new ContextWrapper(ctx) {
                @Override public Object getSystemService(String n) {
                    return WINDOW_SERVICE.equals(n) ? wm : super.getSystemService(n);
                }
            };
            popupLists = bindAnchor ? new PopupLists(wmCtx, panelAnchor) : new PopupLists(wmCtx);
            ListView[] lvOut = new ListView[1];
            l0 = makeMenu(l0Committed, 100, 40, bindAnchor ? 160 : 120, l0RowW, l0Invalidates, true, lvOut);
            lv0 = lvOut[0];
            lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            if (withChild) {
                l1 = makeMenu(l1Committed, 220, 40, 80, 80, l1Invalidates, true, new ListView[1]);
                lp1 = (WindowManager.LayoutParams) l1.getLayoutParams();
            }
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            if (bindAnchor) popupLists.remeasure(panelAnchor);
            else popupLists.onGlobalLayout();
            l0Invalidates[0] = l1Invalidates[0] = 0;
        }

        FrameLayout makeMenu(int[] committed, int x, int y, int initW, int rowW,
                int[] invalidateCounter, boolean layoutNow, ListView[] out) {
            FrameLayout decor = new FrameLayout(ctx) {
                @Override public void getWindowVisibleDisplayFrame(Rect r) { r.set(0, 0, 360, 800); }
                @Override public void getLocationOnScreen(int[] o) {
                    o[0] = hostOrigin[0] + committed[0];
                    o[1] = hostOrigin[1] + committed[1];
                }
                @Override public IBinder getApplicationWindowToken() { return subToken; }
            };
            ListView lv = new ListView(ctx) {
                @Override public IBinder getApplicationWindowToken() { return subToken; }
                @Override public void postInvalidateOnAnimation() {
                    if (invalidateCounter != null) invalidateCounter[0]++;
                    super.postInvalidateOnAnimation();
                }
            };
            lv.setAdapter(new BaseAdapter() {
                @Override public int getCount() { return 1; }
                @Override public Object getItem(int p) { return "Item"; }
                @Override public long getItemId(int p) { return p; }
                @Override public View getView(int p, View cv, ViewGroup parent) {
                    return new View(ctx) {
                        @Override protected void onMeasure(int w, int h) { setMeasuredDimension(rowW, 48); }
                    };
                }
            });
            decor.addView(lv, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
            WindowManager.LayoutParams lp = new WindowManager.LayoutParams(
                    initW, 120, WindowManager.LayoutParams.TYPE_APPLICATION_SUB_PANEL, 0, PixelFormat.TRANSLUCENT);
            lp.token = subToken;
            lp.x = x;
            lp.y = y;
            popupLists.addView(decor, lp);
            if (layoutNow) {
                decor.measure(View.MeasureSpec.makeMeasureSpec(initW, View.MeasureSpec.EXACTLY),
                        View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY));
                decor.layout(0, 0, initW, 120);
            }
            out[0] = lv;
            return decor;
        }

        int pumpScheduledFrames(int maxFrames) {
            int pumped = 0;
            while (l0Invalidates[0] > 0 && pumped < maxFrames) {
                l0Invalidates[0] = 0;
                pumped++;
                l0.getViewTreeObserver().dispatchOnPreDraw();
                if (commitL0Async) {
                    l0Committed[0] = l0Queued[0];
                    l0Committed[1] = l0Queued[1];
                }
            }
            return pumped;
        }

        void close() {
            if (l1 != null && l1.isAttachedToWindow()) popupLists.removeView(l1);
            if (l0.isAttachedToWindow()) popupLists.removeView(l0);
            realWm.removeView(panelRoot);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p1_1_idleRootSchedulesBoundedNextVsyncTraversalForRecheckAndFbGravPend() {
        // Case A: Single-step host move (100 -> 200) in anchorless fallback must schedule next VSync
        // on idle rootList until recheck advances to 4 -> 5 -> 0 and clamps lp0.x = 40!
        ScheduledFixture fa = new ScheduledFixture(Gravity.TOP | Gravity.LEFT, 120, false, false);
        try {
            fa.commitL0Async = true;
            fa.l0.getViewTreeObserver().dispatchOnPreDraw();
            fa.lp0.x = -60;
            fa.popupLists.updateViewLayout(fa.l0, fa.lp0);
            fa.lp0.x = 100;
            fa.popupLists.updateViewLayout(fa.l0, fa.lp0); // Coalesced A->B->A
            fa.l0Committed[0] = 100;
            fa.l0.getViewTreeObserver().dispatchOnPreDraw();
            fa.l0Invalidates[0] = 0;
            // Single-step host move 100 -> 200; Frame 1 triggers retry, then ONLY scheduled frames run!
            fa.hostOrigin[0] = 200;
            fa.l0.getViewTreeObserver().dispatchOnPreDraw();
            fa.l0Committed[0] = fa.l0Queued[0];
            assertTrue("P1-1A Frame 1 must schedule next VSync on idle rootList", fa.l0Invalidates[0] > 0);
            int pumped = fa.pumpScheduledFrames(6);
            assertTrue("P1-1A bounded wakeups expected (1..3), got " + pumped, pumped >= 1 && pumped <= 3);
            assertEquals("P1-1A zero steady-state wakeups after settle", 0, fa.l0Invalidates[0]);
            assertEquals("P1-1A single-step host move must clamp lp0.x=40 without external pump", 40, fa.lp0.x);
            int[] pos = new int[2];
            fa.l0.getLocationOnScreen(pos);
            assertEquals("P1-1A L0 right edge back inside [0, 360]", 360, pos[0] + fa.lp0.width);
        } finally {
            fa.close();
        }

        // Case B1: Zero-delta gravity change on single idle L0 schedules its own expiry frame.
        ScheduledFixture fb1 = new ScheduledFixture(Gravity.TOP | Gravity.LEFT, 320, false, true);
        try {
            fb1.plp.gravity = Gravity.TOP | Gravity.RIGHT;
            fb1.l0.getViewTreeObserver().dispatchOnPreDraw();
            assertTrue("P1-1B1 Frame 1 must schedule next VSync to expire fbGravPend", fb1.l0Invalidates[0] > 0);
            int pumped = fb1.pumpScheduledFrames(4);
            assertEquals("P1-1B1 exactly 1 scheduled idle frame expires fbGravPend", 1, pumped);
            assertEquals("P1-1B1 zero steady-state wakeups after expiry", 0, fb1.l0Invalidates[0]);
            fb1.hostOrigin[0] = 260;
            fb1.l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-1B1 later host move +160 must NOT be swallowed", -220, fb1.lp0.x);
        } finally {
            fb1.close();
        }

        // Case B2: Zero-delta gravity change armed on L1 while L0 is completely idle schedules L0!
        ScheduledFixture fb2 = new ScheduledFixture(Gravity.TOP | Gravity.LEFT, 240, true, true);
        try {
            fb2.l0Invalidates[0] = 0;
            fb2.plp.gravity = Gravity.TOP | Gravity.RIGHT;
            fb2.l1.getViewTreeObserver().dispatchOnPreDraw(); // ONLY L1 fires; L0 is idle!
            assertTrue("P1-1B2 L1 arming fbGravPend must schedule rootList VSync", fb2.l0Invalidates[0] > 0);
            int pumped = fb2.pumpScheduledFrames(4);
            assertEquals("P1-1B2 exactly 2 scheduled root frames expire fbGravPend (2->1->0)", 2, pumped);
            assertEquals("P1-1B2 zero steady-state wakeups after expiry", 0, fb2.l0Invalidates[0]);
            fb2.hostOrigin[0] = 260;
            fb2.l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P1-1B2 later host move +160 must NOT be swallowed", -220, fb2.lp0.x);
        } finally {
            fb2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_1_anchorReattachWithoutRemeasureClearsRecheckInsidePollHostMove() {
        AsyncWmHarness h = new AsyncWmHarness(360, 800, 100, 50, true, true);
        h.failProbeAdd = true;
        try {
            FrameLayout l0 = h.addMenu(100, 40, 120, 120, true);
            WindowManager.LayoutParams lp0 = (WindowManager.LayoutParams) l0.getLayoutParams();
            h.popupLists.remeasure(h.panelAnchor); // anchored: fbHost = panelRoot
            h.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            // Temporarily detach panelAnchor -> becomes anchorless (fbHost == null).
            h.panelRoot.removeView(h.panelAnchor);
            h.popupLists.onGlobalLayout();
            // Coalesced A->B->A + drift to 60 -> arms recheck = 2; retry dropped.
            lp0.x = -60;
            h.popupLists.updateViewLayout(l0, lp0);
            lp0.x = 100;
            h.popupLists.updateViewLayout(l0, lp0);
            h.queued.clear();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            h.committed.get(l0)[0] = 60;
            h.popupLists.onGlobalLayout();
            h.queued.clear();
            // Re-attach panelAnchor WITHOUT calling remeasure()!
            h.panelRoot.addView(h.panelAnchor, new FrameLayout.LayoutParams(48, 48));
            l0.getViewTreeObserver().dispatchOnPreDraw();
            h.commitAsync();
            l0.getViewTreeObserver().dispatchOnPreDraw();
            int[] pos = new int[2];
            l0.getLocationOnScreen(pos);
            assertEquals("P2-1 Frame 1 after anchor re-attach must recover drift (not deadlock at 160)", 200, pos[0]);
            h.hostOrigin[0] = 200;
            l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-1 anchored host move 100->200 clamps lp0.x=40", 40, lp0.x);
        } finally {
            h.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_2_reAddDeduplicatesListenersAndDetachReattachPreservesIsRoot() {
        // Case A: removeView + re-add same ListView/decor must not duplicate lists or double-tick fbGravPend!
        ScheduledFixture fa = new ScheduledFixture(Gravity.TOP | Gravity.LEFT, 320, false, true);
        try {
            fa.popupLists.removeView(fa.l0);
            fa.popupLists.addView(fa.l0, fa.lp0);
            fa.l0.measure(View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY));
            fa.l0.layout(0, 0, 160, 120);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            fa.popupLists.remeasure(fa.panelAnchor);
            assertEquals("P2-2A re-added ListView must appear once in lists", 1, fa.popupLists.lists.size());
            assertEquals("P2-2A clamped after re-add", -60, fa.lp0.x);
            fa.plp.gravity = Gravity.TOP | Gravity.RIGHT;
            fa.l0.getViewTreeObserver().dispatchOnPreDraw(); // Frame 1: must tick 2->1 (NOT 2->0 from double listener!)
            fa.panelCommitted[0] = 120; // Frame 2: grav commit lands.
            fa.l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-2A Frame 2 grav commit must be absorbed (zero double-tick)", -60, fa.lp0.x);
        } finally {
            fa.close();
        }

        // Case B: Detach + re-attach without addView must preserve Track.preDraw (isRoot == true)!
        ScheduledFixture fb = new ScheduledFixture(Gravity.TOP | Gravity.LEFT, 320, false, true);
        try {
            fb.realWm.removeView(fb.l0); // Triggers onViewDetachedFromWindow without removeView on PopupLists.
            fb.realWm.addView(fb.l0, fb.lp0); // Triggers onViewAttachedToWindow without addView on PopupLists!
            fb.l0.measure(View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY));
            fb.l0.layout(0, 0, 160, 120);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            fb.popupLists.remeasure(fb.panelAnchor);
            fb.plp.gravity = Gravity.TOP | Gravity.RIGHT;
            fb.l0.getViewTreeObserver().dispatchOnPreDraw(); // Frame 1: ticks 2->1
            fb.l0.getViewTreeObserver().dispatchOnPreDraw(); // Frame 2 idle: ticks 1->0 (requires isRoot == true!)
            fb.hostOrigin[0] = 260;
            fb.l0.getViewTreeObserver().dispatchOnPreDraw(); // Frame 3: host move +160 must NOT be swallowed!
            assertEquals("P2-2B detach+re-attach without addView must keep isRoot active", -220, fb.lp0.x);
        } finally {
            fb.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p2_3_nullRootListAndExitingRootDoNotDoubleTickFbGravPend() {
        // Case A: rootList == null (L0 detached while pending-attach L1 keeps hasLiveTrack()==true) + onPreDraw() (sender == null)!
        ScheduledFixture fa = new ScheduledFixture(Gravity.TOP | Gravity.LEFT, 240, false, true);
        try {
            fa.plp.gravity = Gravity.TOP | Gravity.RIGHT;
            fa.l0.getViewTreeObserver().dispatchOnPreDraw(); // Frame 1: fbGravPend 2 -> 1
            fa.l1 = fa.makeMenu(fa.l1Committed, 220, 40, 80, 80, null, false, new ListView[1]);
            fa.lp1 = (WindowManager.LayoutParams) fa.l1.getLayoutParams();
            // Detach L0 -> rootList becomes null while pending-attach L1 keeps hasLiveTrack() == true!
            fa.realWm.removeView(fa.l0);
            fa.popupLists.onPreDraw(); // sender == null && rootList == null: must NOT tick 1 -> 0!
            // Deliver Frame 2 grav commit (+120), then attach & lay out L1.
            fa.panelCommitted[0] = 120;
            fa.l1.measure(View.MeasureSpec.makeMeasureSpec(80, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY));
            fa.l1.layout(0, 0, 80, 120);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            fa.popupLists.onGlobalLayout();
            // L1 (width=80) at naturalX=220 with origin=100 -> 100+220+80=400>360 -> clamps lp1.x to 180!
            // If sender==null ticked 1->0, grav commit (+120) corrupts origin to 220 -> clamps lp1.x to 60!
            assertEquals("P2-3A sender==null with rootList==null must NOT tick fbGravPend", 180, fa.lp1.x);
        } finally {
            fa.close();
        }

        // Case B: Exiting L0 (FLAG_NOT_TOUCHABLE) promotes already-at-target L1 in l0.onPreDraw(),
        // schedules L1, does not double-tick on Frame 1, and lets idle expiry track later host moves.
        ScheduledFixture fb = new ScheduledFixture(Gravity.TOP | Gravity.LEFT, 240, true, true);
        try {
            assertEquals("L1 settled at target 180 before L0 exits", 180, fb.l1Committed[0]);
            fb.plp.gravity = Gravity.TOP | Gravity.RIGHT;
            fb.popupLists.onGlobalLayout(); // fbGravPend = 2
            fb.lp0.flags |= WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE; // L0 is now exiting!
            fb.l0Invalidates[0] = fb.l1Invalidates[0] = 0;
            fb.l0.getViewTreeObserver().dispatchOnPreDraw(); // Must promote already-at-target L1 without ticking!
            assertEquals("P2-3B exiting L0 must be purged and L1 promoted immediately", 1, fb.popupLists.lists.size());
            assertTrue("P2-3B promoted L1 must be scheduled for VSync", fb.l1Invalidates[0] > 0);
            fb.l1.getViewTreeObserver().dispatchOnPreDraw(); // Frame 1: new root L1 ticks ONCE (2 -> 1).
            fb.panelCommitted[0] = 120; // Frame 2: grav commit lands!
            fb.l1.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-3B exiting L0 + promoted L1 must not double-tick fbGravPend on Frame 1", 180, fb.lp1.x);
        } finally {
            fb.close();
        }

        // Case B2: Same exiting L0 + already-at-target L1, zero-delta gravity change expires on idle L1 so host move tracks!
        ScheduledFixture fb2 = new ScheduledFixture(Gravity.TOP | Gravity.LEFT, 240, true, true);
        try {
            fb2.plp.gravity = Gravity.TOP | Gravity.RIGHT;
            fb2.popupLists.onGlobalLayout(); // fbGravPend = 2
            fb2.lp0.flags |= WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE;
            fb2.l0Invalidates[0] = fb2.l1Invalidates[0] = 0;
            fb2.l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-3B2 L1 promoted", 1, fb2.popupLists.lists.size());
            int pumped = 0;
            while (fb2.l1Invalidates[0] > 0 && pumped < 4) {
                fb2.l1Invalidates[0] = 0;
                pumped++;
                fb2.l1.getViewTreeObserver().dispatchOnPreDraw();
            }
            assertEquals("P2-3B2 exactly 2 scheduled L1 frames expire fbGravPend (2->1->0)", 2, pumped);
            assertEquals("P2-3B2 zero steady-state wakeups after expiry", 0, fb2.l1Invalidates[0]);
            fb2.hostOrigin[0] = 180; // Genuine host move +80 must track on L1!
            fb2.l1.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P2-3B2 host move +80 after idle expiry clamps lp1.x=100", 100, fb2.lp1.x);
        } finally {
            fb2.close();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p22_1_reAddWithDeferredDoDieInsideManagerAddViewPreservesTrackRootAndOriginProbe() {
        FrameLayout activityRoot = ControlAppearance.attachedRoot();
        Context ctx = activityRoot.getContext();
        WindowManager realWm = ctx.getSystemService(WindowManager.class);
        IBinder subToken = new Binder();
        int[] hostOrigin = {100, 50}, committed = {100, 40};
        HashSet<View> dying = new HashSet<>();
        WindowManager deferredWm = new WindowManager() {
            @Deprecated @Override public Display getDefaultDisplay() { return realWm.getDefaultDisplay(); }
            @Override public WindowMetrics getMaximumWindowMetrics() { return realWm.getMaximumWindowMetrics(); }
            @Override public WindowMetrics getCurrentWindowMetrics() { return realWm.getCurrentWindowMetrics(); }
            @Override public void removeView(View v) {
                // Model AOSP WindowManagerGlobal.mDyingViews: defer detach until MSG_DIE or re-add doDie()!
                if (v instanceof FrameLayout) dying.add(v);
                else realWm.removeView(v);
            }
            @Override public void removeViewImmediate(View v) {
                dying.remove(v);
                realWm.removeViewImmediate(v);
            }
            @Override public void addView(View v, ViewGroup.LayoutParams p) {
                if (dying.remove(v)) realWm.removeView(v); // Synchronous doDie() -> dispatchDetachedFromWindow()!
                realWm.addView(v, p);
            }
            @Override public void updateViewLayout(View v, ViewGroup.LayoutParams p) {
                if (p instanceof WindowManager.LayoutParams) {
                    committed[0] = ((WindowManager.LayoutParams) p).x;
                    committed[1] = ((WindowManager.LayoutParams) p).y;
                }
            }
        };
        Context wmCtx = new ContextWrapper(ctx) {
            @Override public Object getSystemService(String n) {
                return WINDOW_SERVICE.equals(n) ? deferredWm : super.getSystemService(n);
            }
        };
        PopupLists popupLists = new PopupLists(wmCtx) {
            @Override View createOriginProbe() {
                return new View(ctx) {
                    @Override public void getLocationOnScreen(int[] o) {
                        o[0] = hostOrigin[0];
                        o[1] = hostOrigin[1];
                    }
                };
            }
        };
        FrameLayout decor = new FrameLayout(ctx) {
            @Override public void getWindowVisibleDisplayFrame(Rect r) { r.set(0, 0, 360, 800); }
            @Override public void getLocationOnScreen(int[] o) {
                o[0] = hostOrigin[0] + committed[0];
                o[1] = hostOrigin[1] + committed[1];
            }
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        ListView lv = new ListView(ctx) {
            @Override public IBinder getApplicationWindowToken() { return subToken; }
        };
        lv.setAdapter(new BaseAdapter() {
            @Override public int getCount() { return 1; }
            @Override public Object getItem(int p) { return "Wide"; }
            @Override public long getItemId(int p) { return p; }
            @Override public View getView(int p, View cv, ViewGroup parent) {
                return new View(ctx) {
                    @Override protected void onMeasure(int w, int h) { setMeasuredDimension(320, 48); }
                };
            }
        });
        decor.addView(lv, new FrameLayout.LayoutParams(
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
            popupLists.onGlobalLayout();
            assertEquals("initial clamp", -60, lp.x);
            // Remove (deferred in dying) then re-add same decor before MSG_DIE runs!
            popupLists.removeView(decor);
            lp.x = 100;
            committed[0] = 100;
            popupLists.addView(decor, lp);
            assertNotNull("P22-1 originProbe must survive deferred doDie() inside addView",
                    popupLists.originProbe);
            decor.measure(View.MeasureSpec.makeMeasureSpec(160, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(120, View.MeasureSpec.EXACTLY));
            decor.layout(0, 0, 160, 120);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
            assertNotNull("P22-1 originProbe stays attached after attach traversal", popupLists.originProbe);
            assertEquals("P22-1 re-added list must be tracked exactly once", 1, popupLists.lists.size());
            popupLists.onGlobalLayout();
            assertEquals("P22-1 re-added menu must still clamp cleanly to -60", -60, lp.x);
        } finally {
            popupLists.removeViewImmediate(decor);
            shadowOf(Looper.getMainLooper()).runToEndOfTasks();
        }
    }

    @Test @Config(sdk = {24, 27, 28}, qualifiers = "w360dp-h800dp-mdpi")
    public void p22_3_onWindowPreDrawDoesNotScheduleRedundantPostInvalidateBeforeExpiryTick() {
        ScheduledFixture f = new ScheduledFixture(Gravity.TOP | Gravity.LEFT, 320, false, true);
        try {
            f.plp.gravity = Gravity.TOP | Gravity.RIGHT;
            f.l0.getViewTreeObserver().dispatchOnPreDraw(); // Frame 1: fbGravPend 2 -> 1
            f.l0Invalidates[0] = 0;
            // Frame 2: fbGravPend == 1 AND minor drift triggers reconcile(null) inside onWindowPreDraw BEFORE tickGrav() 1 -> 0!
            f.l0Committed[0] = -50;
            f.l0.getViewTreeObserver().dispatchOnPreDraw();
            assertEquals("P22-3 no redundant postInvalidateOnAnimation when fbGravPend expires 1->0 on this frame",
                    0, f.l0Invalidates[0]);
        } finally {
            f.close();
        }
    }
}
