package io.github.nativeview.modules.context_menu;

import static android.view.WindowManager.LayoutParams.*;

import android.app.Activity;
import android.content.*;
import android.graphics.PixelFormat;
import android.os.*;
import android.view.*;
import android.view.inspector.WindowInspector;

/**
 * Resolves the parent window's screen origin across Android versions: live {@code appWindow} on
 * API 29+ / Activity hosts, a fixed {@code (0, 0)} invisible sub-window probe on pre-API 29
 * Dialog panels, and host-root delta tracking when probe creation is unavailable.
 */
final class OriginProbe implements View.OnAttachStateChangeListener {
    @SuppressWarnings("deprecation")
    private static final int COORD_FLAGS = FLAG_LAYOUT_IN_SCREEN | FLAG_LAYOUT_INSET_DECOR | FLAG_LAYOUT_ATTACHED_IN_DECOR;

    private final PopupLists owner;
    private final WindowManager manager;
    View view;
    boolean fromApp;
    int x = Integer.MIN_VALUE, y, rootSX = Integer.MIN_VALUE, rootSY;
    private View appWindow, fbHost;
    private IBinder token;
    private int type, fbGravity, fbPendCount, fbGravPend;
    private long key, fbLoc, fbLp, fbCommLp, fbSize;
    private final long[] fbPend = new long[64];
    private boolean failed, detached, hadParent;

    OriginProbe(PopupLists owner, WindowManager manager) {
        this.owner = owner;
        this.manager = manager;
    }

    @Override public void onViewAttachedToWindow(View v) {}
    @Override public void onViewDetachedFromWindow(View v) { if (v == view) detached = true; }
    boolean isDead() { return view != null && (detached || (hadParent && view.getParent() == null)); }
    boolean isReady() { return view != null && !isDead() && view.isAttachedToWindow() && view.isLaidOut(); }
    boolean isAnchorless() { return !fromApp && view == null && fbHost == null; }

    void recordRoot(int[] loc) {
        rootSX = loc[0];
        rootSY = loc[1];
    }

    private void setOrigin(int nx, int ny) {
        x = nx;
        y = ny;
    }

    private static boolean moved(View v, int[] loc, int bx, int by) {
        v.getLocationOnScreen(loc);
        return loc[0] != bx || loc[1] != by;
    }

    private void clearFallbackHost() {
        fbHost = null;
        fbPendCount = fbGravPend = 0;
    }

    private void resetFallbackLp(long lp) {
        fbCommLp = lp;
        fbPendCount = 0;
    }

    void reset() {
        x = rootSX = Integer.MIN_VALUE;
        fromApp = false;
        appWindow = null;
        clearFallbackHost();
        remove();
    }

    boolean hasPendingGrav() { return fbGravPend != 0; }
    void tickGrav() { if (fbGravPend != 0) fbGravPend -= Integer.signum(fbGravPend); }

    boolean pollHostMove(View anchor, View rootList, PopupLists.Track rt, int[] loc, int[] aux, boolean isRoot) {
        if (isDead()) return true;
        View ref = fromApp ? (appWindow != null && appWindow.isAttachedToWindow() ? appWindow : null) : (isReady() ? view : null);
        if (ref != null) {
            if (rt != null) rt.recheck = 0;
            return moved(ref, loc, x, y);
        }
        if (fromApp || view != null || rootList == null || !rootList.isAttachedToWindow()) return false;
        View rw = rootList.getRootView();
        if (syncFallbackHost(anchor, rw, aux, true)) return true;
        if (fbHost != null && rt != null) rt.recheck = 0;
        return fbHost == null && (rt == null || rt.pendingCount == 0) && rootSX != Integer.MIN_VALUE && (rt != null && rt.recheck > 0 ? isRoot && rt.recheck >= 4 : moved(rw, loc, rootSX, rootSY));
    }

    boolean pollAfterApply(int[] loc) {
        if (x == Integer.MIN_VALUE || !isReady() || !moved(view, loc, x, y)) return false;
        setOrigin(loc[0], loc[1]);
        return true;
    }

    boolean read(View app, View anchor, View rootWindow, WindowManager.LayoutParams rootLp,
            PopupLists.Track rt, int[] loc, int[] aux) {
        int prevX = x, prevY = y;
        boolean wasFromApp = fromApp;
        fromApp = app != null;
        appWindow = app;
        if (app != null) remove();
        else ensure(anchor, rootWindow, rootLp);
        View ref = app != null ? app : isReady() ? view : null;
        if (ref != null) {
            clearFallbackHost();
            rt.recheck = 0;
            ref.getLocationOnScreen(loc);
            setOrigin(loc[0], loc[1]);
        } else if (x != Integer.MIN_VALUE && !wasFromApp && view == null) {
            syncFallbackHost(anchor, rootWindow, aux, true);
            rootWindow.getLocationOnScreen(loc);
            boolean hadPending = rt.pendingCount > 0, retry = !hadPending && rt.recheck == 5;
            if (hadPending || retry || fbHost != null) rt.recheck = 0;
            PopupLists.settlePending(rt, loc[0] - x, loc[1] - y, fbHost == null);
            if (fbHost == null && !hadPending && rt.recheck == 0 && (retry || rootSX == Integer.MIN_VALUE || loc[0] != rootSX || loc[1] != rootSY))
                setOrigin(loc[0] - rt.sentX, loc[1] - rt.sentY);
        } else {
            if (view != null) clearFallbackHost();
            rt.recheck = 0;
            rootWindow.getLocationOnScreen(loc);
            boolean init = x == Integer.MIN_VALUE && !wasFromApp;
            if (init || wasFromApp) setOrigin(loc[0] - (init ? rt.initX : rt.sentX), loc[1] - (init ? rt.initY : rt.sentY));
            if (view == null) syncFallbackHost(anchor, rootWindow, aux, false);
        }
        return x != prevX || y != prevY;
    }

    private static long layoutKey(WindowManager.LayoutParams lp, int coordFlags) {
        long hi = 0;
        if ((coordFlags & FLAG_LAYOUT_IN_SCREEN) != 0) {
            if (Build.VERSION.SDK_INT >= 28) hi |= lp.layoutInDisplayCutoutMode & 3L;
            if (Build.VERSION.SDK_INT >= 30) hi |= ((lp.getFitInsetsTypes() & 0x7FFL) << 2) | ((lp.getFitInsetsSides() & 0xFL) << 13) | (lp.isFitInsetsIgnoringVisibility() ? 1L << 17 : 0L);
        }
        return (hi << 32) | (coordFlags & 0xFFFFFFFFL);
    }

    void ensure(View anchor, View rootWindow, WindowManager.LayoutParams rootLp) {
        IBinder tok = rootLp.token != null ? rootLp.token : anchor != null && anchor.isAttachedToWindow()
                ? anchor.getApplicationWindowToken() : rootWindow.getApplicationWindowToken();
        if (tok == null) {
            remove();
            return;
        }
        int coordFlags = rootLp.flags & COORD_FLAGS;
        long k = layoutKey(rootLp, coordFlags);
        if (isDead()) remove();
        if ((view != null || failed) && tok == token && rootLp.type == type && k == key) return;
        remove();
        View probe = owner.createOriginProbe();
        probe.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        WindowManager.LayoutParams slp = new WindowManager.LayoutParams(0, 0, rootLp.type,
                FLAG_NOT_FOCUSABLE | FLAG_NOT_TOUCHABLE | FLAG_LAYOUT_NO_LIMITS | coordFlags, PixelFormat.TRANSPARENT);
        slp.token = tok;
        slp.gravity = Gravity.TOP | Gravity.LEFT;
        if ((coordFlags & FLAG_LAYOUT_IN_SCREEN) != 0) {
            if (Build.VERSION.SDK_INT >= 28) slp.layoutInDisplayCutoutMode = rootLp.layoutInDisplayCutoutMode;
            if (Build.VERSION.SDK_INT >= 30) {
                slp.setFitInsetsTypes(rootLp.getFitInsetsTypes());
                slp.setFitInsetsSides(rootLp.getFitInsetsSides());
                slp.setFitInsetsIgnoringVisibility(rootLp.isFitInsetsIgnoringVisibility());
            }
        }
        token = tok;
        type = rootLp.type;
        key = k;
        try {
            manager.addView(probe, slp);
        } catch (WindowManager.BadTokenException | IllegalArgumentException e) {
            failed = true;
            return;
        }
        view = owner.originProbe = probe;
        hadParent = probe.getParent() != null;
        probe.addOnAttachStateChangeListener(this);
        probe.getViewTreeObserver().addOnPreDrawListener(owner);
    }

    void remove() {
        View probe = view;
        view = owner.originProbe = null;
        token = null;
        failed = detached = hadParent = false;
        if (probe == null) return;
        probe.removeOnAttachStateChangeListener(this);
        ViewTreeObserver vto = probe.getViewTreeObserver();
        if (vto.isAlive()) vto.removeOnPreDrawListener(owner);
        try { manager.removeViewImmediate(probe); } catch (IllegalArgumentException ignored) {}
    }

    private static boolean matchesDelta(int dx, int dy, long target, long base, int grav) {
        int sdx = (int) (target >> 32) - (int) (base >> 32), sdy = (int) target - (int) base;
        return dx == ((grav & Gravity.HORIZONTAL_GRAVITY_MASK) == Gravity.RIGHT ? -sdx : sdx)
                && dy == ((grav & Gravity.VERTICAL_GRAVITY_MASK) == Gravity.BOTTOM ? -sdy : sdy);
    }

    private boolean syncFallbackHost(View anchor, View rootWindow, int[] loc, boolean apply) {
        View hr = anchor != null && anchor.isAttachedToWindow() ? anchor.getRootView() : null;
        ViewGroup.LayoutParams raw = hr != null && hr != rootWindow ? hr.getLayoutParams() : null;
        if (!(raw instanceof WindowManager.LayoutParams)) {
            clearFallbackHost();
            return false;
        }
        WindowManager.LayoutParams hlp = (WindowManager.LayoutParams) raw;
        hr.getLocationOnScreen(loc);
        long lp = PopupLists.pack(hlp.x, hlp.y), sz = PopupLists.pack(hr.getWidth(), hr.getHeight());
        int ag = Gravity.getAbsoluteGravity(hlp.gravity, hr.getLayoutDirection());
        int gh = ag & Gravity.HORIZONTAL_GRAVITY_MASK, gv = ag & Gravity.VERTICAL_GRAVITY_MASK;
        int grav = (gh != 0 ? gh : Gravity.CENTER_HORIZONTAL) | (gv != 0 ? gv : Gravity.CENTER_VERTICAL);
        int dx = loc[0] - (int) (fbLoc >> 32), dy = loc[1] - (int) fbLoc;
        boolean locChanged = dx != 0 || dy != 0, moved = false;
        if (hr != fbHost || grav != fbGravity) {
            resetFallbackLp(lp);
            fbGravPend = hr == fbHost && !locChanged ? 2 : 0;
        } else {
            boolean szChanged = sz != fbSize, lpChanged = lp != fbLp;
            if (fbGravPend != 0) fbGravPend = locChanged ? 0 : lpChanged && fbGravPend > 0 ? -2 : fbGravPend;
            else if (locChanged && !szChanged) {
                int hit = -1;
                for (int k = 0; k < fbPendCount && hit < 0; k++) if (matchesDelta(dx, dy, fbPend[k], fbCommLp, grav)) hit = k;
                if (hit >= 0) {
                    fbCommLp = fbPend[hit];
                    fbPendCount -= hit + 1;
                    if (fbPendCount > 0) System.arraycopy(fbPend, hit + 1, fbPend, 0, fbPendCount);
                } else if (lpChanged && matchesDelta(dx, dy, lp, fbCommLp, grav)) {
                    resetFallbackLp(lp);
                    lpChanged = false;
                } else if (apply) {
                    setOrigin(x + dx, y + dy);
                    moved = true;
                }
            } else if (szChanged && locChanged) {
                resetFallbackLp(lp);
                lpChanged = false;
            }
            if (lpChanged) {
                if (fbPendCount == fbPend.length) System.arraycopy(fbPend, 1, fbPend, 0, --fbPendCount);
                fbPend[fbPendCount++] = lp;
            }
        }
        fbHost = hr;
        fbLoc = PopupLists.pack(loc[0], loc[1]);
        fbLp = lp;
        fbSize = sz;
        fbGravity = grav;
        return moved;
    }

    View appWindow(View host, int defaultType, IBinder fallbackToken) {
        if (owner.forceOriginProbe()) return null;
        View root = host.getRootView();
        ViewGroup.LayoutParams raw = root.getLayoutParams();
        int t = raw instanceof WindowManager.LayoutParams ? ((WindowManager.LayoutParams) raw).type : defaultType;
        if (t < FIRST_SUB_WINDOW || t > LAST_SUB_WINDOW) return root;
        IBinder tok = host.getApplicationWindowToken() != null ? host.getApplicationWindowToken() : fallbackToken;
        if (tok == null) return null;
        if (Build.VERSION.SDK_INT >= 29) {
            for (View w : WindowInspector.getGlobalWindowViews()) if (w.getWindowToken() == tok) return w;
        } else for (Context c = host.getContext(); c instanceof ContextWrapper; c = ((ContextWrapper) c).getBaseContext()) {
            if (!(c instanceof Activity)) continue;
            View decor = ((Activity) c).getWindow() != null ? ((Activity) c).getWindow().getDecorView() : null;
            return decor != null && decor.getWindowToken() == tok ? decor : null;
        }
        return null;
    }
}
