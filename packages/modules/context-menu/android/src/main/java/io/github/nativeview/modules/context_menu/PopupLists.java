package io.github.nativeview.modules.context_menu;

import static android.view.WindowManager.LayoutParams.*;
import static io.github.nativeview.modules.context_menu.generated.NvContextMenuPolicy.CONTEXT_MENU_MAX_WIDTH_PX;

import android.app.Activity;
import android.content.*;
import android.content.res.Resources;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.os.*;
import android.util.DisplayMetrics;
import android.view.*;
import android.view.inspector.WindowInspector;
import android.widget.*;

import java.util.*;

/** Window service scoped to a single PopupMenu. Track its own lists (including submenus)
 * and apply width and position together before a framework realignment reaches the display. */
class PopupLists extends ContextWrapper implements WindowManager, View.OnAttachStateChangeListener,
        ViewTreeObserver.OnGlobalLayoutListener {
    private static final int MAX_FRAME = 65536, MAX_PENDING = 64;
    @SuppressWarnings("deprecation")
    private static final int PROBE_COORD_FLAGS = FLAG_LAYOUT_IN_SCREEN
            | FLAG_LAYOUT_INSET_DECOR | FLAG_LAYOUT_ATTACHED_IN_DECOR;
    final ArrayList<ListView> lists = new ArrayList<>();
    private final WindowManager manager;
    private final HashMap<ListView, Track> tracks = new HashMap<>();
    private final ArrayList<SubMenu> rootSubMenus = new ArrayList<>();
    private final Rect frame = new Rect();
    private final int[] tmpLoc = new int[2], rowLoc = new int[2];
    private final int widthCap;
    View originProbe;
    private View anchor;
    private IBinder probeToken;
    private ListView rootList;
    private boolean measuring, fromApp, probeAttached, probeFailed;
    private int[] measured;
    private int gravity, fixes, origin = Integer.MIN_VALUE, originY, naturalX, naturalY, naturalWidth;
    private int lastRootScreenY = Integer.MIN_VALUE, lastFrameTop, lastFrameBottom, probeType;
    private long probeKey;

    private static final class Track {
        long[] pending = new long[8];
        int pendingCount, lastRelX, lastRelY, initX, initY, sentX, sentY, sentWidth, ownerRowH, lastH, lastRowIdx = -1;
        Object ownerKey;
        Boolean flipAbove;

        Track(WindowManager.LayoutParams lp) {
            initX = sentX = lp.x;
            initY = sentY = lp.y;
            sentWidth = lp.width;
        }
    }

    private final ViewTreeObserver.OnPreDrawListener followHost = () -> {
        if (origin == Integer.MIN_VALUE) return true;
        if (probeReady()) {
            originProbe.getLocationOnScreen(tmpLoc);
            if (tmpLoc[0] != origin || tmpLoc[1] != originY) {
                fixes = 0;
                reconcile(null);
                return true;
            }
        }
        for (int i = 0; i < lists.size(); i++) {
            ListView list = lists.get(i);
            if (isExiting(list)) continue;
            WindowManager.LayoutParams lp = params(list);
            View window = list.getRootView();
            window.getLocationOnScreen(tmpLoc);
            Track t = tracks.get(list);
            boolean atTarget = settlePending(t, tmpLoc[0] - origin, tmpLoc[1] - originY, lp.x, lp.y, originProbe == null);
            boolean childDrift = i > 0 && list.isLaidOut() && lists.get(i - 1).isLaidOut()
                    && !isExiting(lists.get(i - 1)) && !frame.isEmpty()
                    && alignedY(i, window, tmpLoc, 0, false) != lp.y;
            if (((t == null || t.pendingCount == 0) && !atTarget && fixes < 8) || childDrift) {
                reconcile(null);
                break;
            }
        }
        return true;
    };

    PopupLists(Context base) { this(base, null, Gravity.NO_GRAVITY); }
    PopupLists(Context base, View anchor) { this(base, anchor, Gravity.NO_GRAVITY); }

    PopupLists(Context base, View anchor, int gravity) {
        super(base);
        this.anchor = anchor;
        this.gravity = gravity;
        manager = base.getSystemService(WindowManager.class);
        Resources res = getResources();
        DisplayMetrics dm = res.getDisplayMetrics();
        int id = res.getIdentifier("config_prefDialogWidth", "dimen", "android");
        widthCap = Math.max(dm.widthPixels / 2,
                id == 0 ? Math.round(dm.density * CONTEXT_MENU_MAX_WIDTH_PX) : res.getDimensionPixelSize(id));
    }

    void setGravity(int gravity) { this.gravity = gravity; }
    @Override public Object getSystemService(String name) { return WINDOW_SERVICE.equals(name) ? this : super.getSystemService(name); }
    @Deprecated @Override public Display getDefaultDisplay() { return manager.getDefaultDisplay(); }
    @Override public WindowMetrics getMaximumWindowMetrics() { return manager.getMaximumWindowMetrics(); }
    @Override public WindowMetrics getCurrentWindowMetrics() { return manager.getCurrentWindowMetrics(); }
    @Override public void removeView(View view) {
        manager.removeView(view);
        pruneProbe(view);
    }

    @Override public void removeViewImmediate(View view) {
        manager.removeViewImmediate(view);
        pruneProbe(view);
    }

    @Override public void addView(View view, ViewGroup.LayoutParams lp) {
        ListView list = findList(view);
        boolean isNewRoot = false;
        if (list != null) {
            list.addOnAttachStateChangeListener(this);
            isSubMenu(list);
            if (lp instanceof WindowManager.LayoutParams) {
                WindowManager.LayoutParams wlp = (WindowManager.LayoutParams) lp;
                tracks.put(list, new Track(wlp));
                if (!hasActiveList()) {
                    bindRoot(list, wlp);
                    isNewRoot = true;
                }
            }
        }
        if (isNewRoot && lp instanceof WindowManager.LayoutParams) {
            WindowManager.LayoutParams wlp = (WindowManager.LayoutParams) lp;
            View host = anchor != null && anchor.isAttachedToWindow() ? anchor : view;
            if (wlp.token != null && appWindow(host, wlp.type, wlp.token) == null) ensureProbe(view, wlp);
        }
        try {
            manager.addView(view, lp);
        } catch (RuntimeException e) {
            if (list != null) list.removeOnAttachStateChangeListener(this);
            pruneProbe(view);
            throw e;
        }
    }

    @Override public void updateViewLayout(View view, ViewGroup.LayoutParams lp) {
        // PopupWindow mutates its existing LayoutParams on every anchor layout and scroll.
        // Adjust the in-flight params synchronously. Posting here shows the old offset for a frame.
        ListView list = lp instanceof WindowManager.LayoutParams ? listForWindow(view) : null;
        WindowManager.LayoutParams wlp = list != null ? (WindowManager.LayoutParams) lp : null;
        if (wlp != null && list == rootList) {
            Track t = tracks.get(list);
            if (t == null || wlp.x != t.sentX || wlp.width != t.sentWidth) {
                naturalX = wlp.x;
                naturalWidth = wlp.width;
                fixes = 0;
            }
            if (t == null || wlp.y != t.sentY) {
                naturalY = wlp.y;
                fixes = 0;
            }
        }
        reconcile(view);
        if (wlp != null) applyLayout(list, view, wlp);
        else manager.updateViewLayout(view, lp);
    }

    private ListView listForWindow(View window) {
        for (ListView l : tracks.keySet()) if (l.getRootView() == window) return l;
        return null;
    }

    private static ListView findList(View view) {
        if (view instanceof ListView) return (ListView) view;
        if (view instanceof ViewGroup) for (int i = 0; i < ((ViewGroup) view).getChildCount(); i++) {
            ListView list = findList(((ViewGroup) view).getChildAt(i));
            if (list != null) return list;
        }
        return null;
    }

    @Override public void onViewAttachedToWindow(View view) {
        measured = null;
        lists.add((ListView) view);
        view.getViewTreeObserver().addOnGlobalLayoutListener(this);
        view.getRootView().getViewTreeObserver().addOnPreDrawListener(followHost);
    }

    @Override public void onViewDetachedFromWindow(View view) {
        lists.remove(view);
        tracks.remove(view);
        if (view == rootList) rootList = null;
        if (lists.isEmpty() && tracks.isEmpty()) resetSessionOrigin();
        view.getViewTreeObserver().removeOnGlobalLayoutListener(this);
        view.getRootView().getViewTreeObserver().removeOnPreDrawListener(followHost);
        onGlobalLayout();
    }

    void remeasure(View anchor) {
        this.anchor = anchor;
        measured = null;
        fixes = 0;
        for (Track tr : tracks.values()) tr.flipAbove = null;
        onGlobalLayout();
    }

    @Override public void onGlobalLayout() { reconcile(null); }

    private void reconcile(View updating) {
        View host = anchor != null && anchor.isAttachedToWindow() ? anchor : (lists.isEmpty() ? null : lists.get(0));
        if (host == null || measuring || !host.isAttachedToWindow()) return;
        measuring = true;
        try { layoutCascade(updating, host, 0); } finally { measuring = false; }
    }

    private void layoutCascade(View updating, View host, int depth) {
        // An exiting popup is still attached but has already ceded its column.
        boolean hadLists = !lists.isEmpty();
        lists.removeIf(PopupLists::isExiting);
        if (lists.isEmpty()) {
            if (hadLists) resetSessionOrigin();
            return;
        }
        int previousWidth = frame.width();
        View app = appWindow(host);
        readFrame(host, app);
        if (frame.isEmpty()) return;
        // Layout and scroll callbacks only reposition columns unless the rows, window
        // width or open levels changed. Do not inflate and measure adapters per frame.
        int[] widths = measured != null && previousWidth == frame.width() && measured.length == lists.size()
                ? measured : new int[lists.size()];
        int total = 0;
        for (int i = 0; i < widths.length; i++) {
            ListView list = lists.get(i);
            if (!list.isLaidOut() || list.getAdapter() == null) return;
            if (widths != measured) widths[i] = Math.min(frame.width(), measure(list, widthCap));
            total += widths[i];
        }
        measured = widths;
        // A deep cascade may not fit even when every individual menu meets the cap.
        if (total > frame.width()) {
            int scaled = 0;
            for (int i = 0; i < widths.length; i++) {
                widths[i] = (int) ((long) widths[i] * frame.width() / total);
                scaled += widths[i];
            }
            total = scaled;
        }
        ListView first = lists.get(0);
        View rootWindow = first.getRootView();
        WindowManager.LayoutParams root = params(first);
        Track rt = tracks.computeIfAbsent(first, k -> new Track(root));
        if (first != rootList) bindRoot(first, root);
        if (naturalWidth <= 0) naturalWidth = root.width > 0 ? root.width : rootWindow.getWidth();
        readOrigin(app, rootWindow, root, rt);
        if (origin == Integer.MIN_VALUE) return;
        int rootY = alignedY(0, rootWindow, tmpLoc, 0, true), rootScreenY = originY + rootY;
        if (rootScreenY != lastRootScreenY || frame.top != lastFrameTop || frame.bottom != lastFrameBottom) {
            if (lastRootScreenY != Integer.MIN_VALUE) for (Track tr : tracks.values()) tr.flipAbove = null;
            lastRootScreenY = rootScreenY;
            lastFrameTop = frame.top;
            lastFrameBottom = frame.bottom;
        }
        // Keep the side Android chose, shifting the chain together at either edge.
        frame.offset(-origin, 0);
        boolean left = widths.length > 1 && params(lists.get(1)).x < rt.sentX;
        boolean alignRight = (Gravity.getAbsoluteGravity(isSubMenu(first) ? Gravity.START : gravity,
                host.getLayoutDirection()) & Gravity.HORIZONTAL_GRAVITY_MASK) == Gravity.RIGHT;
        int x = naturalX + (alignRight ? naturalWidth - widths[0] : 0) - (left ? total - widths[0] : 0);
        x = Math.max(frame.left, Math.min(x, frame.right - total));
        int cursor = left ? x + total : x, parentShift = 0;
        boolean anyOff = false;
        for (int i = 0; i < widths.length; i++) {
            int colX = left ? (cursor -= widths[i]) : cursor;
            if (!left) cursor += widths[i];
            ListView list = lists.get(i);
            WindowManager.LayoutParams lp = params(list);
            View window = list.getRootView();
            window.getLocationOnScreen(tmpLoc);
            Track t = tracks.get(list);
            int y = i == 0 ? rootY : alignedY(i, window, tmpLoc, parentShift, true);
            boolean atTarget = settlePending(t, tmpLoc[0] - origin, tmpLoc[1] - originY, colX, y, originProbe == null);
            boolean off = (t == null || t.pendingCount == 0) && !atTarget;
            anyOff |= off;
            boolean targetChanged = colX != lp.x || y != lp.y || widths[i] != lp.width;
            if (targetChanged) fixes = 0;
            if (targetChanged || (off && fixes < 8)) {
                lp.x = colX;
                lp.y = y;
                lp.width = widths[i];
                if (window != updating) {
                    if (applyLayout(list, window, lp)) {
                        if (depth < 7) layoutCascade(updating, host, depth + 1);
                        return;
                    }
                    if (i + 1 < widths.length) window.getLocationOnScreen(tmpLoc);
                }
            }
            parentShift = (originY + y) - tmpLoc[1];
        }
        fixes = anyOff ? Math.min(fixes + 1, 8) : 0;
    }

    private boolean isSubMenu(ListView list) {
        ListAdapter la = list.getAdapter();
        int start = list.getHeaderViewsCount();
        Object firstChild = la != null && la.getCount() > start ? la.getItem(start) : null;
        if (!(firstChild instanceof MenuItem)) return false;
        for (int i = 0; i < rootSubMenus.size(); i++) if (inSubMenu(rootSubMenus.get(i), firstChild)) return true;
        for (int r = start, n = la.getCount(); r < n; r++) {
            Object item = la.getItem(r);
            if (!(item instanceof MenuItem) || !((MenuItem) item).hasSubMenu()) continue;
            SubMenu sub = ((MenuItem) item).getSubMenu();
            if (!rootSubMenus.contains(sub)) rootSubMenus.add(sub);
        }
        return false;
    }

    private static boolean inSubMenu(SubMenu sub, Object target) {
        for (int i = 0, n = sub.size(); i < n; i++) {
            MenuItem item = sub.getItem(i);
            if (item == target || (item.hasSubMenu() && inSubMenu(item.getSubMenu(), target))) return true;
        }
        return false;
    }

    private void readFrame(View host, View app) {
        View source = app != null ? app : host;
        ViewGroup.LayoutParams raw = source.getRootView().getLayoutParams();
        if (raw instanceof WindowManager.LayoutParams
                && (((WindowManager.LayoutParams) raw).flags & FLAG_LAYOUT_NO_LIMITS) != 0) frame.setEmpty();
        else source.getWindowVisibleDisplayFrame(frame);
        if (frame.isEmpty() || frame.width() > MAX_FRAME || frame.height() > MAX_FRAME) {
            DisplayMetrics dm = host.getResources().getDisplayMetrics();
            frame.set(0, 0, dm.widthPixels, dm.heightPixels);
        }
    }

    private int alignedY(int i, View window, int[] loc, int parentShift, boolean latch) {
        int h = window.getHeight(), target = originY + naturalY;
        if (i > 0) {
            ListView list = lists.get(i), owner = lists.get(i - 1);
            Track t = tracks.get(list);
            int rowIdx = owner.getChildCount() == 0 ? -1 : resolveOwnerRow(list, owner, t, h, loc, latch);
            if (rowIdx < 0) target = originY + params(list).y;
            else {
                owner.getLocationOnScreen(rowLoc);
                int ownerTop = rowLoc[1] + parentShift, ownerBot = ownerTop + owner.getHeight();
                int cached = rowIdx - owner.getFirstVisiblePosition();
                View row = cached >= 0 && cached < owner.getChildCount() ? owner.getChildAt(cached) : null;
                int rowH = row != null ? row.getHeight() : 0;
                if (rowH <= 0) rowH = t != null && t.ownerRowH > 0 ? t.ownerRowH : owner.getChildAt(0).getHeight();
                else if (latch && t != null) t.ownerRowH = rowH;
                int overlap = Math.min(rowH > 0 ? rowH : h, Math.min(h, owner.getHeight()));
                int maxTop = Math.max(ownerTop, ownerBot - overlap), minBot = Math.min(ownerBot, ownerTop + overlap);
                if (row != null) row.getLocationOnScreen(rowLoc);
                int top = cached < 0 ? ownerTop : row == null ? maxTop
                        : Math.max(ownerTop, Math.min(rowLoc[1] + parentShift, maxTop));
                int bot = cached < 0 ? minBot : row == null ? ownerBot
                        : Math.max(minBot, Math.min(rowLoc[1] + parentShift + rowH, ownerBot));
                boolean reset = t != null && ((h > 0 && t.lastH > 0 && t.lastH != h)
                        || (t.lastRowIdx >= 0 && t.lastRowIdx != rowIdx));
                boolean flip = t != null && t.flipAbove != null && !reset ? t.flipAbove
                        : !(top + h <= frame.bottom || (bot - h < frame.top && frame.bottom - top >= bot - frame.top));
                if (latch && t != null && h > 0) {
                    t.flipAbove = flip;
                    if (reset) for (int j = i + 1; j < lists.size(); j++) {
                        Track dt = tracks.get(lists.get(j));
                        if (dt != null) dt.flipAbove = null;
                    }
                    t.lastH = h;
                    t.lastRowIdx = rowIdx;
                }
                target = flip ? bot - h : top;
            }
        }
        if (h > 0) target = frame.height() >= h ? Math.max(frame.top, Math.min(target, frame.bottom - h)) : frame.top;
        return target - originY;
    }

    private int resolveOwnerRow(ListView list, ListView owner, Track t, int h, int[] loc, boolean latch) {
        Object key = t != null ? t.ownerKey : null;
        ListAdapter oa = owner.getAdapter();
        if (key instanceof MenuItem && oa != null)
            for (int r = owner.getHeaderViewsCount(), n = oa.getCount(); r < n; r++)
                if (oa.getItem(r) == key) return r;
        if (key instanceof Integer) return (Integer) key;
        ListAdapter la = list.getAdapter();
        int childStart = list.getHeaderViewsCount();
        Object firstChild = la != null && la.getCount() > childStart ? la.getItem(childStart) : null;
        if (oa != null && firstChild instanceof MenuItem) for (int r = owner.getHeaderViewsCount(), n = oa.getCount(); r < n; r++) {
            Object item = oa.getItem(r);
            if (!(item instanceof MenuItem) || !((MenuItem) item).hasSubMenu()) continue;
            SubMenu sub = ((MenuItem) item).getSubMenu();
            for (int s = 0; s < sub.size(); s++) if (sub.getItem(s) == firstChild) {
                if (latch && t != null) t.ownerKey = item;
                return r;
            }
        }
        if (key instanceof MenuItem) return -1;
        int first = owner.getFirstVisiblePosition(), best = Integer.MAX_VALUE, bestIdx = first;
        for (int r = 0; r < owner.getChildCount(); r++) {
            View row = owner.getChildAt(r);
            row.getLocationOnScreen(rowLoc);
            int d = Math.min(Math.abs(rowLoc[1] - loc[1]), Math.abs(rowLoc[1] + row.getHeight() - (loc[1] + h)));
            if (d < best) {
                best = d;
                bestIdx = first + r;
            }
        }
        if (latch && t != null) t.ownerKey = bestIdx;
        return bestIdx;
    }

    private void readOrigin(View app, View rootWindow, WindowManager.LayoutParams rootLp, Track t) {
        int prevX = origin, prevY = originY;
        if (app != null) {
            fromApp = true;
            removeProbe();
            for (Track tr : tracks.values()) tr.pendingCount = 0;
            app.getLocationOnScreen(tmpLoc);
            origin = tmpLoc[0];
            originY = tmpLoc[1];
        } else {
            ensureProbe(rootWindow, rootLp);
            if (probeReady()) {
                originProbe.getLocationOnScreen(tmpLoc);
                origin = tmpLoc[0];
                originY = tmpLoc[1];
            } else {
                rootWindow.getLocationOnScreen(tmpLoc);
                if (originProbe == null && origin != Integer.MIN_VALUE)
                    settlePending(t, tmpLoc[0] - origin, tmpLoc[1] - originY, t.sentX, t.sentY, true);
                if (origin == Integer.MIN_VALUE || fromApp || (originProbe == null && t.pendingCount == 0)) {
                    origin = tmpLoc[0] - (origin == Integer.MIN_VALUE && !fromApp ? t.initX : t.sentX);
                    originY = tmpLoc[1] - (origin == Integer.MIN_VALUE && !fromApp ? t.initY : t.sentY);
                }
            }
            fromApp = false;
        }
        if (origin != prevX || originY != prevY) fixes = 0;
    }

    View createOriginProbe() { return new View(getBaseContext()); }
    boolean forceOriginProbe() { return false; }

    private boolean probeReady() {
        if (originProbe == null) return false;
        boolean attached = originProbe.isAttachedToWindow();
        if (attached) probeAttached = true;
        return attached && originProbe.isLaidOut();
    }

    private static long probeLayoutKey(WindowManager.LayoutParams lp, int coordFlags) {
        long hi = 0;
        if ((coordFlags & FLAG_LAYOUT_IN_SCREEN) != 0) {
            if (Build.VERSION.SDK_INT >= 28) hi |= lp.layoutInDisplayCutoutMode & 3L;
            if (Build.VERSION.SDK_INT >= 30) hi |= ((lp.getFitInsetsTypes() & 0x7FFL) << 2)
                    | ((lp.getFitInsetsSides() & 0xFL) << 13) | (lp.isFitInsetsIgnoringVisibility() ? 1L << 17 : 0L);
        }
        return (hi << 32) | (coordFlags & 0xFFFFFFFFL);
    }

    private void ensureProbe(View rootWindow, WindowManager.LayoutParams rootLp) {
        IBinder token = rootLp.token != null ? rootLp.token
                : anchor != null && anchor.isAttachedToWindow() ? anchor.getApplicationWindowToken()
                : rootWindow.getApplicationWindowToken();
        if (token == null) {
            removeProbe();
            return;
        }
        int coordFlags = rootLp.flags & PROBE_COORD_FLAGS;
        long key = probeLayoutKey(rootLp, coordFlags);
        if (originProbe != null) {
            if (originProbe.isAttachedToWindow()) probeAttached = true;
            else if (probeAttached) removeProbe();
        }
        if ((originProbe != null || probeFailed) && token == probeToken && rootLp.type == probeType && key == probeKey) return;
        removeProbe();
        View probe = createOriginProbe();
        probe.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        probe.setClickable(false);
        probe.setFocusable(false);
        probe.setVisibility(View.VISIBLE);
        WindowManager.LayoutParams slp = new WindowManager.LayoutParams(
                0, 0, rootLp.type,
                FLAG_NOT_FOCUSABLE | FLAG_NOT_TOUCHABLE | FLAG_LAYOUT_NO_LIMITS | coordFlags,
                PixelFormat.TRANSPARENT);
        slp.token = token;
        slp.gravity = Gravity.TOP | Gravity.LEFT;
        slp.x = 0;
        slp.y = 0;
        if ((coordFlags & FLAG_LAYOUT_IN_SCREEN) != 0) {
            if (Build.VERSION.SDK_INT >= 28) slp.layoutInDisplayCutoutMode = rootLp.layoutInDisplayCutoutMode;
            if (Build.VERSION.SDK_INT >= 30) {
                slp.setFitInsetsTypes(rootLp.getFitInsetsTypes());
                slp.setFitInsetsSides(rootLp.getFitInsetsSides());
                slp.setFitInsetsIgnoringVisibility(rootLp.isFitInsetsIgnoringVisibility());
            }
        }
        probeToken = token;
        probeType = rootLp.type;
        probeKey = key;
        try {
            manager.addView(probe, slp);
        } catch (WindowManager.BadTokenException | IllegalArgumentException e) {
            probeFailed = true;
            return;
        }
        originProbe = probe;
        probeAttached = probe.isAttachedToWindow();
        probe.getViewTreeObserver().addOnPreDrawListener(followHost);
    }

    private void removeProbe() {
        View probe = originProbe;
        originProbe = null;
        probeToken = null;
        probeAttached = probeFailed = false;
        if (probe == null) return;
        ViewTreeObserver vto = probe.getViewTreeObserver();
        if (vto.isAlive()) vto.removeOnPreDrawListener(followHost);
        try { manager.removeViewImmediate(probe); } catch (IllegalArgumentException ignored) {}
    }

    private void resetSessionOrigin() {
        origin = lastRootScreenY = Integer.MIN_VALUE;
        fromApp = false;
        removeProbe();
    }

    private void pruneProbe(View removed) {
        ListView list = listForWindow(removed);
        if (list != null && !list.isAttachedToWindow()) {
            lists.remove(list);
            tracks.remove(list);
            if (list == rootList) rootList = null;
        }
        if (!hasActiveList() && (tracks.isEmpty() || list != null)) resetSessionOrigin();
    }

    private static boolean settlePending(Track t, int relX, int relY, int targetX, int targetY, boolean fallback) {
        boolean atTarget = relX == targetX && relY == targetY;
        if (t != null && t.pendingCount > 0 && (relX != t.lastRelX || relY != t.lastRelY)) {
            t.lastRelX = relX;
            t.lastRelY = relY;
            if (fallback) t.pendingCount = 0;
            else {
                long key = pack(relX, relY);
                for (int k = 0; k < t.pendingCount; k++) if (t.pending[k] == key) {
                    t.pendingCount -= k + 1;
                    System.arraycopy(t.pending, k + 1, t.pending, 0, t.pendingCount);
                    break;
                }
            }
        }
        return atTarget;
    }

    private static long pack(int x, int y) { return ((long) x << 32) | (y & 0xFFFFFFFFL); }
    private static WindowManager.LayoutParams params(View list) { return (WindowManager.LayoutParams) list.getRootView().getLayoutParams(); }
    private static boolean isExiting(ListView list) {
        return !list.isAttachedToWindow() || (params(list).flags & FLAG_NOT_TOUCHABLE) != 0;
    }

    private void bindRoot(ListView list, WindowManager.LayoutParams lp) {
        rootList = list;
        naturalX = lp.x;
        naturalY = lp.y;
        naturalWidth = lp.width;
    }

    private boolean applyLayout(ListView list, View window, WindowManager.LayoutParams lp) {
        Track t = tracks.get(list);
        boolean movedCoords = t != null && (lp.x != t.sentX || lp.y != t.sentY);
        if (t != null) {
            if (!window.isLaidOut() && window.getWidth() == 0 && window.getHeight() == 0) {
                t.initX = lp.x;
                t.initY = lp.y;
            }
            t.sentX = lp.x;
            t.sentY = lp.y;
            t.sentWidth = lp.width;
        }
        manager.updateViewLayout(window, lp);
        if (t != null && movedCoords && origin != Integer.MIN_VALUE && (originProbe != null || probeFailed)) {
            window.getLocationOnScreen(tmpLoc);
            int relX = tmpLoc[0] - origin, relY = tmpLoc[1] - originY;
            if (t.pendingCount > 0 || relX != lp.x || relY != lp.y) {
                if (t.pendingCount == 0) {
                    t.lastRelX = relX;
                    t.lastRelY = relY;
                }
                if (t.pendingCount == t.pending.length) {
                    if (t.pending.length < MAX_PENDING) t.pending = Arrays.copyOf(t.pending, t.pending.length * 2);
                    else System.arraycopy(t.pending, 1, t.pending, 0, --t.pendingCount);
                }
                t.pending[t.pendingCount++] = pack(lp.x, lp.y);
            }
        }
        if (origin == Integer.MIN_VALUE || !probeReady()) return false;
        originProbe.getLocationOnScreen(tmpLoc);
        if (tmpLoc[0] == origin && tmpLoc[1] == originY) return false;
        origin = tmpLoc[0];
        originY = tmpLoc[1];
        fixes = 0;
        if (!measuring) reconcile(null);
        return true;
    }

    private boolean hasActiveList() {
        for (ListView l : lists) if (!isExiting(l)) return true;
        return false;
    }

    private View appWindow(View host) { return appWindow(host, 1, null); }

    private View appWindow(View host, int defaultType, IBinder fallbackToken) {
        if (forceOriginProbe()) return null;
        View root = host.getRootView();
        ViewGroup.LayoutParams raw = root.getLayoutParams();
        int type = raw instanceof WindowManager.LayoutParams ? ((WindowManager.LayoutParams) raw).type : defaultType;
        if (type < FIRST_SUB_WINDOW || type > LAST_SUB_WINDOW) return root;
        IBinder token = host.getApplicationWindowToken();
        if (token == null) token = fallbackToken;
        if (token == null) return null;
        if (Build.VERSION.SDK_INT >= 29) {
            for (View window : WindowInspector.getGlobalWindowViews())
                if (window.getWindowToken() == token) return window;
        } else for (Context c = host.getContext(); c instanceof ContextWrapper; c = ((ContextWrapper) c).getBaseContext()) {
            if (!(c instanceof Activity)) continue;
            Window w = ((Activity) c).getWindow();
            View decor = w != null ? w.getDecorView() : null;
            return decor != null && decor.getWindowToken() == token ? decor : null;
        }
        return null;
    }

    private static int measure(ListView list, int cap) {
        ListAdapter adapter = list.getAdapter();
        int width = 0;
        View row = null;
        for (int i = list.getHeaderViewsCount(); i < adapter.getCount() && width < cap; i++) {
            row = adapter.getView(i, row, list);
            row.measure(View.MeasureSpec.UNSPECIFIED, View.MeasureSpec.UNSPECIFIED);
            width = Math.max(width, row.getMeasuredWidth());
        }
        return Math.min(cap, Math.max(width, list.getWidth())) + list.getRootView().getWidth() - list.getWidth();
    }
}
