package io.github.nativeview.modules.context_menu;

import static android.view.WindowManager.LayoutParams.*;
import static io.github.nativeview.modules.context_menu.generated.NvContextMenuPolicy.CONTEXT_MENU_MAX_WIDTH_PX;

import android.content.*;
import android.content.res.Resources;
import android.graphics.Rect;
import android.util.DisplayMetrics;
import android.view.*;
import android.widget.*;

import java.util.*;

/** Window service scoped to a single PopupMenu. Track its own lists (including submenus)
 * and apply width and position together before a framework realignment reaches the display. */
class PopupLists extends ContextWrapper implements WindowManager, View.OnAttachStateChangeListener,
        ViewTreeObserver.OnGlobalLayoutListener, ViewTreeObserver.OnPreDrawListener {
    private static final int MAX_FRAME = 65536, MAX_PENDING = 64;
    final ArrayList<ListView> lists = new ArrayList<>();
    private final WindowManager manager;
    private final OriginProbe probe;
    private final HashMap<ListView, Track> tracks = new HashMap<>();
    private final ArrayList<SubMenu> rootSubMenus = new ArrayList<>();
    private final Rect frame = new Rect();
    private final int[] tmpLoc = new int[2], rowLoc = new int[2];
    private final int widthCap;
    View originProbe;
    private View anchor;
    private ListView rootList;
    private boolean measuring;
    private int[] measured;
    private int gravity, fixes, naturalX, naturalY, naturalWidth;
    private int lastRootScreenY = Integer.MIN_VALUE, lastFrameTop, lastFrameBottom;

    static final class Track {
        long[] pending = new long[8];
        int pendingCount, lastRelX, lastRelY, initX, initY, sentX, sentY, sentWidth, ownerRowH, lastH, lastRowIdx = -1, recheck;
        Object ownerKey;
        Boolean flipAbove;
        ViewTreeObserver.OnPreDrawListener preDraw;

        Track(WindowManager.LayoutParams lp) {
            initX = sentX = lp.x;
            initY = sentY = lp.y;
            sentWidth = lp.width;
        }
    }

    PopupLists(Context base) { this(base, null, Gravity.NO_GRAVITY); }
    PopupLists(Context base, View anchor) { this(base, anchor, Gravity.NO_GRAVITY); }

    PopupLists(Context base, View anchor, int gravity) {
        super(base);
        this.anchor = anchor;
        this.gravity = gravity;
        manager = base.getSystemService(WindowManager.class);
        probe = new OriginProbe(this, manager);
        Resources res = getResources();
        DisplayMetrics dm = res.getDisplayMetrics();
        int id = res.getIdentifier("config_prefDialogWidth", "dimen", "android");
        widthCap = Math.max(dm.widthPixels / 2, id == 0 ? Math.round(dm.density * CONTEXT_MENU_MAX_WIDTH_PX) : res.getDimensionPixelSize(id));
    }

    void setGravity(int gravity) { this.gravity = gravity; }
    @Override public Object getSystemService(String name) { return WINDOW_SERVICE.equals(name) ? this : super.getSystemService(name); }
    @Deprecated @Override public Display getDefaultDisplay() { return manager.getDefaultDisplay(); }
    @Override public WindowMetrics getMaximumWindowMetrics() { return manager.getMaximumWindowMetrics(); }
    @Override public WindowMetrics getCurrentWindowMetrics() { return manager.getCurrentWindowMetrics(); }

    @Override public void removeView(View view) { removeWindow(view, false); }
    @Override public void removeViewImmediate(View view) { removeWindow(view, true); }

    private void removeWindow(View view, boolean immediate) {
        ListView list = listForWindow(view);
        if (immediate) manager.removeViewImmediate(view);
        else manager.removeView(view);
        if (list == null) return;
        list.removeOnAttachStateChangeListener(this);
        if (tracks.containsKey(list)) {
            dropTrack(list);
            if (!lists.isEmpty()) onGlobalLayout();
        }
    }

    @Override public boolean onPreDraw() { return onWindowPreDraw(null); }

    private boolean onWindowPreDraw(View sender) {
        if (probe.x == Integer.MIN_VALUE) return true;
        boolean rootExiting = rootList != null && isExiting(rootList);
        boolean isRoot = sender != null && sender == rootList && !rootExiting;
        Track rt = rootList != null ? tracks.get(rootList) : null;
        if (rootExiting || probe.pollHostMove(anchor, rootList, rt, tmpLoc, rowLoc, isRoot)) {
            if (!rootExiting) {
                if (rt != null && rt.recheck >= 4) rt.recheck = 5;
                fixes = 0;
            }
            reconcile(null, false);
        } else {
            int parentShift = 0;
            for (int i = 0; i < lists.size(); i++) {
                ListView list = lists.get(i);
                if (isExiting(list)) continue;
                WindowManager.LayoutParams lp = params(list);
                View window = list.getRootView();
                window.getLocationOnScreen(tmpLoc);
                if (list == rootList) probe.recordRoot(tmpLoc);
                Track t = tracks.get(list);
                int rx = tmpLoc[0] - probe.x, ry = tmpLoc[1] - probe.y;
                boolean atTarget = rx == lp.x && ry == lp.y;
                settlePending(t, rx, ry, list == rootList && probe.isAnchorless());
                int rc = t == rt && t != null ? t.recheck : 0;
                if (rc > 0 && atTarget) t.recheck = rc = 0;
                boolean childDrift = i > 0 && list.isLaidOut() && lists.get(i - 1).isLaidOut() && !isExiting(lists.get(i - 1)) && !frame.isEmpty() && alignedY(i, window, tmpLoc, parentShift, false) != lp.y;
                if (rc == 1 || (rc == 0 && (t == null || t.pendingCount == 0) && !atTarget && fixes < 8) || childDrift) {
                    reconcile(null, false);
                    break;
                }
                parentShift = (probe.y + lp.y) - tmpLoc[1];
            }
        }
        boolean rootActive = rootList != null && !isExiting(rootList);
        Track curRt = rootActive ? tracks.get(rootList) : null;
        if (rootActive && sender != null && sender == rootList) {
            probe.tickGrav();
            if (curRt != null && (curRt.recheck == 2 || curRt.recheck == 3)) curRt.recheck++;
        }
        scheduleRootTick(curRt);
        return true;
    }

    private void scheduleRootTick(Track rt) {
        if (rootList != null && !isExiting(rootList) && (probe.hasPendingGrav() || (rt != null && rt.recheck >= 2 && rt.recheck <= 4)))
            rootList.postInvalidateOnAnimation();
    }

    @Override public void addView(View view, ViewGroup.LayoutParams lp) {
        ListView list = findList(view);
        WindowManager.LayoutParams wlp = lp instanceof WindowManager.LayoutParams ? (WindowManager.LayoutParams) lp : null;
        boolean isNewRoot = false;
        if (list != null) {
            list.removeOnAttachStateChangeListener(this);
            isSubMenu(list);
            if (wlp != null) {
                detachPreDraw(list, tracks.get(list));
                isNewRoot = !hasLiveTrack();
                if (isNewRoot) resetSessionOrigin();
                tracks.put(list, new Track(wlp));
                if (isNewRoot) bindRoot(list, wlp);
            }
        }
        if (isNewRoot && wlp.token != null) {
            View host = anchor != null && anchor.isAttachedToWindow() ? anchor : view;
            if (probe.appWindow(host, wlp.type, wlp.token) == null) probe.ensure(anchor, view, wlp);
        }
        try {
            manager.addView(view, lp);
        } catch (RuntimeException e) {
            dropTrack(listForWindow(view));
            throw e;
        }
        if (list != null) {
            list.addOnAttachStateChangeListener(this);
            if (list.isAttachedToWindow()) onViewAttachedToWindow(list);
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
        ListView list = (ListView) view;
        measured = null;
        if (!lists.contains(list)) lists.add(list);
        ViewTreeObserver lvto = list.getViewTreeObserver();
        lvto.removeOnGlobalLayoutListener(this);
        lvto.addOnGlobalLayoutListener(this);
        Track t = tracks.get(list);
        if (t == null && list.getRootView().getLayoutParams() instanceof WindowManager.LayoutParams)
            tracks.put(list, t = new Track(params(list)));
        if (t != null) {
            detachPreDraw(list, t);
            t.preDraw = () -> onWindowPreDraw(list);
            list.getRootView().getViewTreeObserver().addOnPreDrawListener(t.preDraw);
        }
    }

    @Override public void onViewDetachedFromWindow(View view) {
        dropTrack((ListView) view);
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

    private void reconcile(View updating) { reconcile(updating, true); }

    private void reconcile(View updating, boolean schedule) {
        View host = anchor != null && anchor.isAttachedToWindow() ? anchor : (lists.isEmpty() ? null : lists.get(0));
        if (host == null || measuring || !host.isAttachedToWindow()) return;
        measuring = true;
        try { layoutCascade(updating, host, 0); } finally { measuring = false; }
        if (schedule) scheduleRootTick(rootList != null ? tracks.get(rootList) : null);
    }

    private void layoutCascade(View updating, View host, int depth) {
        // An exiting popup is still attached but has already ceded its column.
        boolean hadLists = !lists.isEmpty();
        lists.removeIf(PopupLists::isExiting);
        if (lists.isEmpty()) {
            if (hadLists && !hasLiveTrack()) resetSessionOrigin();
            return;
        }
        int previousWidth = frame.width();
        View app = probe.appWindow(host, 1, null);
        readFrame(host, app);
        if (frame.isEmpty()) return;
        // Layout and scroll callbacks only reposition columns unless the rows, window
        // width or open levels changed. Do not inflate and measure adapters per frame.
        int[] widths = measured != null && previousWidth == frame.width() && measured.length == lists.size() ? measured : new int[lists.size()];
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
        if (probe.read(app, anchor, rootWindow, root, rt, tmpLoc, rowLoc)) fixes = 0;
        if (app != null) for (Track tr : tracks.values()) tr.pendingCount = 0;
        if (probe.x == Integer.MIN_VALUE) return;
        int rootY = alignedY(0, rootWindow, tmpLoc, 0, true), rootScreenY = probe.y + rootY;
        if (rootScreenY != lastRootScreenY || frame.top != lastFrameTop || frame.bottom != lastFrameBottom) {
            if (lastRootScreenY != Integer.MIN_VALUE) for (Track tr : tracks.values()) tr.flipAbove = null;
            lastRootScreenY = rootScreenY;
            lastFrameTop = frame.top;
            lastFrameBottom = frame.bottom;
        }
        // Keep the side Android chose, shifting the chain together at either edge.
        frame.offset(-probe.x, 0);
        boolean left = widths.length > 1 && params(lists.get(1)).x < rt.sentX;
        boolean alignRight = (Gravity.getAbsoluteGravity(isSubMenu(first) ? Gravity.START : gravity, host.getLayoutDirection()) & Gravity.HORIZONTAL_GRAVITY_MASK) == Gravity.RIGHT;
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
            if (i == 0) probe.recordRoot(tmpLoc);
            Track t = tracks.get(list);
            int y = i == 0 ? rootY : alignedY(i, window, tmpLoc, parentShift, true);
            int rx = tmpLoc[0] - probe.x, ry = tmpLoc[1] - probe.y;
            settlePending(t, rx, ry, i == 0 && probe.isAnchorless());
            boolean off = (t == null || (t.pendingCount == 0 && t.recheck <= 1)) && (rx != colX || ry != y);
            if (i == 0 && t != null && !off && t.recheck == 1) t.recheck = 0;
            anyOff |= off;
            boolean targetChanged = colX != lp.x || y != lp.y || widths[i] != lp.width;
            if (targetChanged) fixes = 0;
            if (targetChanged || (off && (fixes < 8 || (i == 0 && t != null && t.recheck == 1)))) {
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
            parentShift = (probe.y + y) - tmpLoc[1];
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
        if (raw instanceof WindowManager.LayoutParams && (((WindowManager.LayoutParams) raw).flags & FLAG_LAYOUT_NO_LIMITS) != 0) frame.setEmpty();
        else source.getWindowVisibleDisplayFrame(frame);
        if (frame.isEmpty() || frame.width() > MAX_FRAME || frame.height() > MAX_FRAME) {
            DisplayMetrics dm = host.getResources().getDisplayMetrics();
            frame.set(0, 0, dm.widthPixels, dm.heightPixels);
        }
    }

    private int alignedY(int i, View window, int[] loc, int parentShift, boolean latch) {
        int h = window.getHeight(), target = probe.y + naturalY;
        if (i > 0) {
            ListView list = lists.get(i), owner = lists.get(i - 1);
            Track t = tracks.get(list);
            int rowIdx = owner.getChildCount() == 0 ? -1 : resolveOwnerRow(list, owner, t, h, loc, latch);
            if (rowIdx < 0) target = probe.y + params(list).y;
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
                int top = cached < 0 ? ownerTop : row == null ? maxTop : Math.max(ownerTop, Math.min(rowLoc[1] + parentShift, maxTop));
                int bot = cached < 0 ? minBot : row == null ? ownerBot : Math.max(minBot, Math.min(rowLoc[1] + parentShift + rowH, ownerBot));
                boolean reset = t != null && ((h > 0 && t.lastH > 0 && t.lastH != h) || (t.lastRowIdx >= 0 && t.lastRowIdx != rowIdx));
                boolean flip = t != null && t.flipAbove != null && !reset ? t.flipAbove : !(top + h <= frame.bottom || (bot - h < frame.top && frame.bottom - top >= bot - frame.top));
                if (latch && t != null && h > 0) {
                    t.flipAbove = flip;
                    if (reset) for (int j = i + 1; j < lists.size(); j++) if (tracks.containsKey(lists.get(j))) tracks.get(lists.get(j)).flipAbove = null;
                    t.lastH = h;
                    t.lastRowIdx = rowIdx;
                }
                target = flip ? bot - h : top;
            }
        }
        if (h > 0) target = frame.height() >= h ? Math.max(frame.top, Math.min(target, frame.bottom - h)) : frame.top;
        return target - probe.y;
    }

    private int resolveOwnerRow(ListView list, ListView owner, Track t, int h, int[] loc, boolean latch) {
        Object key = t != null ? t.ownerKey : null;
        ListAdapter oa = owner.getAdapter();
        if (key instanceof MenuItem && oa != null) for (int r = owner.getHeaderViewsCount(), n = oa.getCount(); r < n; r++) if (oa.getItem(r) == key) return r;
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

    View createOriginProbe() { return new View(getBaseContext()); }
    boolean forceOriginProbe() { return false; }

    private void resetSessionOrigin() {
        lastRootScreenY = Integer.MIN_VALUE;
        probe.reset();
    }

    private static void detachPreDraw(ListView list, Track t) {
        if (t == null || t.preDraw == null) return;
        ViewTreeObserver vto = list.getRootView().getViewTreeObserver();
        if (vto.isAlive()) vto.removeOnPreDrawListener(t.preDraw);
        t.preDraw = null;
    }

    private void dropTrack(ListView list) {
        if (list != null) {
            lists.remove(list);
            detachPreDraw(list, tracks.remove(list));
            ViewTreeObserver vto = list.getViewTreeObserver();
            if (vto.isAlive()) vto.removeOnGlobalLayoutListener(this);
            if (list == rootList) rootList = null;
        }
        if (!hasLiveTrack()) resetSessionOrigin();
    }

    static void settlePending(Track t, int relX, int relY, boolean anchorlessRoot) {
        if (t == null || t.pendingCount == 0 || (relX == t.lastRelX && relY == t.lastRelY)) return;
        boolean atSent = t.lastRelX == t.sentX && t.lastRelY == t.sentY;
        t.lastRelX = relX;
        t.lastRelY = relY;
        long key = pack(relX, relY);
        for (int k = 0; k < t.pendingCount; k++) if (t.pending[k] == key) {
            t.pendingCount -= k + 1;
            if (t.pendingCount > 0) System.arraycopy(t.pending, k + 1, t.pending, 0, t.pendingCount);
            return;
        }
        t.pendingCount = 0;
        if (atSent && anchorlessRoot) t.recheck = 1;
    }

    static long pack(int x, int y) { return ((long) x << 32) | (y & 0xFFFFFFFFL); }
    private static WindowManager.LayoutParams params(View list) { return (WindowManager.LayoutParams) list.getRootView().getLayoutParams(); }
    private static boolean isExiting(ListView list) { return !list.isAttachedToWindow() || (params(list).flags & FLAG_NOT_TOUCHABLE) != 0; }

    private void bindRoot(ListView list, WindowManager.LayoutParams lp) {
        rootList = list;
        probe.rootSX = Integer.MIN_VALUE;
        Track t = tracks.get(list);
        if (t != null) t.recheck = 0;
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
            if (movedCoords) t.recheck = 0;
            else if (t.recheck == 1) t.recheck = 2;
        }
        manager.updateViewLayout(window, lp);
        boolean shifted = probe.pollAfterApply(tmpLoc);
        if (t != null && movedCoords && probe.x != Integer.MIN_VALUE && !probe.fromApp) {
            window.getLocationOnScreen(tmpLoc);
            int relX = tmpLoc[0] - probe.x, relY = tmpLoc[1] - probe.y;
            if (t.pendingCount > 0 || relX != lp.x || relY != lp.y) {
                if (t.pendingCount == 0) {
                    t.lastRelX = relX;
                    t.lastRelY = relY;
                }
                if (t.pendingCount == t.pending.length)
                    if (t.pending.length < MAX_PENDING) t.pending = Arrays.copyOf(t.pending, t.pending.length * 2);
                    else System.arraycopy(t.pending, 1, t.pending, 0, --t.pendingCount);
                t.pending[t.pendingCount++] = pack(lp.x, lp.y);
            }
        }
        if (!shifted) return false;
        fixes = 0;
        if (!measuring) reconcile(null);
        return true;
    }

    private boolean hasLiveTrack() {
        for (ListView l : tracks.keySet()) {
            ViewGroup.LayoutParams raw = l.getRootView().getLayoutParams();
            if (!(raw instanceof WindowManager.LayoutParams) || (((WindowManager.LayoutParams) raw).flags & FLAG_NOT_TOUCHABLE) == 0) return true;
        }
        return false;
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
