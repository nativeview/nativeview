package io.github.nativeview.modules.context_menu;

import static io.github.nativeview.modules.context_menu.generated.NvContextMenuPolicy.CONTEXT_MENU_MAX_WIDTH_PX;

import android.app.Activity;
import android.content.Context;
import android.content.ContextWrapper;
import android.content.res.Resources;
import android.graphics.Rect;
import android.os.Build;
import android.os.IBinder;
import android.util.DisplayMetrics;
import android.view.Display;
import android.view.Gravity;
import android.view.MenuItem;
import android.view.SubMenu;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewTreeObserver;
import android.view.Window;
import android.view.WindowManager;
import android.view.WindowMetrics;
import android.view.inspector.WindowInspector;
import android.widget.ListAdapter;
import android.widget.ListView;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;

/** Window service scoped to a single PopupMenu. Track its own lists (including submenus)
 * and apply width and position together before a framework realignment reaches the display. */
final class PopupLists extends ContextWrapper implements WindowManager, View.OnAttachStateChangeListener,
        ViewTreeObserver.OnGlobalLayoutListener {
    private static final int MAX_FRAME = 65536, MAX_IN_FLIGHT = 64;
    final ArrayList<ListView> lists = new ArrayList<>();
    private final WindowManager manager;
    private final HashMap<ListView, Track> tracks = new HashMap<>();
    private final ArrayList<SubMenu> rootSubMenus = new ArrayList<>();
    private final Rect frame = new Rect();
    private final int[] tmpLoc = new int[2], rowLoc = new int[2];
    private final int widthCap;
    private View anchor;
    private ListView rootList;
    private boolean measuring, usingFallback;
    private int[] measured;
    private int gravity, fixes, origin = Integer.MIN_VALUE, originY, naturalX, naturalY, naturalWidth;
    private int lastRootScreenY = Integer.MIN_VALUE, lastFrameTop, lastFrameBottom;

    private static final class Track {
        long[] inFlight = new long[8];
        int inFlightCount, appliedX, appliedY, sentX, sentY, sentWidth;
        int pendingLocX = Integer.MIN_VALUE, pendingLocY, prevDx, prevDy, pendingK = -1, ownerRowH, lastH, lastRowIdx = -1;
        boolean uncertain;
        Object ownerKey;
        Boolean flipAbove;

        Track(WindowManager.LayoutParams lp) {
            sentX = appliedX = lp.x;
            sentY = appliedY = lp.y;
            sentWidth = lp.width;
        }
    }

    private final ViewTreeObserver.OnPreDrawListener followHost = () -> {
        if (origin == Integer.MIN_VALUE) return true;
        boolean skipRoot = false;
        Track rt = tracks.get(rootList);
        if (rt != null && rt.inFlightCount > 0) {
            if (rootList == null || !rootList.isAttachedToWindow()) rt.inFlightCount = 0;
            else {
                rootList.getRootView().getLocationOnScreen(tmpLoc);
                if (checkInFlight(rt, tmpLoc[0], tmpLoc[1])) {
                    origin = tmpLoc[0] - rt.appliedX;
                    originY = tmpLoc[1] - rt.appliedY;
                    fixes = 0;
                    reconcile(null);
                    return true;
                }
                skipRoot = rt.inFlightCount > 0;
            }
        }
        for (int i = skipRoot ? 1 : 0; i < lists.size(); i++) {
            ListView list = lists.get(i);
            if (isExiting(list)) continue;
            WindowManager.LayoutParams lp = params(list);
            View window = list.getRootView();
            window.getLocationOnScreen(tmpLoc);
            Track t = tracks.get(list);
            if (i > 0 && t != null && t.inFlightCount > 0) checkInFlight(t, tmpLoc[0], tmpLoc[1]);
            boolean pending = t != null && t.inFlightCount > 0;
            boolean childDrift = i > 0 && list.isLaidOut() && lists.get(i - 1).isLaidOut()
                    && !isExiting(lists.get(i - 1)) && !frame.isEmpty()
                    && alignedY(i, window, tmpLoc, 0, false) != lp.y;
            if ((!pending && (tmpLoc[0] != origin + lp.x || tmpLoc[1] != originY + lp.y)) || childDrift) {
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
        int dialog = id == 0 ? Math.round(dm.density * CONTEXT_MENU_MAX_WIDTH_PX) : res.getDimensionPixelSize(id);
        widthCap = Math.max(dm.widthPixels / 2, dialog);
    }

    void setGravity(int gravity) { this.gravity = gravity; }
    @Override public Object getSystemService(String name) { return WINDOW_SERVICE.equals(name) ? this : super.getSystemService(name); }
    @Deprecated @Override public Display getDefaultDisplay() { return manager.getDefaultDisplay(); }
    @Override public WindowMetrics getMaximumWindowMetrics() { return manager.getMaximumWindowMetrics(); }
    @Override public WindowMetrics getCurrentWindowMetrics() { return manager.getCurrentWindowMetrics(); }
    @Override public void removeView(View view) { manager.removeView(view); }
    @Override public void removeViewImmediate(View view) { manager.removeViewImmediate(view); }

    @Override public void addView(View view, ViewGroup.LayoutParams lp) {
        ListView list = findList(view);
        if (list != null) {
            list.addOnAttachStateChangeListener(this);
            isSubMenu(list);
            if (lp instanceof WindowManager.LayoutParams) {
                WindowManager.LayoutParams wlp = (WindowManager.LayoutParams) lp;
                tracks.put(list, new Track(wlp));
                if (!hasActiveList()) bindRoot(list, wlp);
            }
        }
        manager.addView(view, lp);
    }

    @Override public void updateViewLayout(View view, ViewGroup.LayoutParams lp) {
        // PopupWindow mutates its existing LayoutParams on every anchor layout and scroll.
        // Adjust the in-flight params synchronously. Posting here shows the old offset for a frame.
        ListView list = listForWindow(view);
        if (lp instanceof WindowManager.LayoutParams && list != null && list == rootList) {
            WindowManager.LayoutParams wlp = (WindowManager.LayoutParams) lp;
            Track t = tracks.get(list);
            if (t == null || wlp.x != t.sentX || wlp.width != t.sentWidth) {
                naturalX = wlp.x;
                naturalWidth = wlp.width;
            }
            if (t == null || wlp.y != t.sentY) naturalY = wlp.y;
        }
        reconcile(view);
        if (lp instanceof WindowManager.LayoutParams && list != null) {
            view.getLocationOnScreen(tmpLoc);
            applyLayout(list, view, (WindowManager.LayoutParams) lp, tmpLoc[0], tmpLoc[1]);
        } else manager.updateViewLayout(view, lp);
    }

    private ListView listForWindow(View window) {
        if (rootList != null && rootList.getRootView() == window) return rootList;
        for (ListView l : tracks.keySet()) if (l.getRootView() == window) return l;
        return null;
    }

    private static ListView findList(View view) {
        if (view instanceof ListView) return (ListView) view;
        if (!(view instanceof ViewGroup)) return null;
        ViewGroup group = (ViewGroup) view;
        for (int i = 0; i < group.getChildCount(); i++) {
            ListView list = findList(group.getChildAt(i));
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
        if (lists.isEmpty() && tracks.isEmpty()) origin = lastRootScreenY = Integer.MIN_VALUE;
        view.getViewTreeObserver().removeOnGlobalLayoutListener(this);
        view.getRootView().getViewTreeObserver().removeOnPreDrawListener(followHost);
        onGlobalLayout();
    }

    void remeasure(View anchor) {
        this.anchor = anchor;
        measured = null;
        for (Track tr : tracks.values()) tr.flipAbove = null;
        onGlobalLayout();
    }

    @Override public void onGlobalLayout() { reconcile(null); }

    private void reconcile(View updating) {
        View host = anchor != null && anchor.isAttachedToWindow() ? anchor : (lists.isEmpty() ? null : lists.get(0));
        if (host == null || measuring || !host.isAttachedToWindow()) return;
        measuring = true;
        int prevX = origin, prevY = originY;
        try { layoutCascade(updating, host, 0); } finally { measuring = false; }
        if (origin != prevX || originY != prevY) fixes = 0;
    }

    private void layoutCascade(View updating, View host, int depth) {
        // An exiting popup is still attached but has already ceded its column.
        lists.removeIf(PopupLists::isExiting);
        if (lists.isEmpty()) return;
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
        readOrigin(app, rootWindow, rt);
        if (origin == Integer.MIN_VALUE) return;
        int rootY = alignedY(0, rootWindow, tmpLoc, 0, true);
        int rootScreenY = originY + rootY;
        if (rootScreenY != lastRootScreenY || frame.top != lastFrameTop || frame.bottom != lastFrameBottom) {
            if (lastRootScreenY != Integer.MIN_VALUE) for (Track tr : tracks.values()) tr.flipAbove = null;
            lastRootScreenY = rootScreenY;
            lastFrameTop = frame.top;
            lastFrameBottom = frame.bottom;
        }
        // Keep the side Android chose, shifting the chain together at either edge.
        frame.offset(-origin, 0);
        boolean left = widths.length > 1 && params(lists.get(1)).x < rt.sentX;
        int effGravity = isSubMenu(first) ? Gravity.START : gravity;
        boolean alignRight = (Gravity.getAbsoluteGravity(effGravity, host.getLayoutDirection())
                & Gravity.HORIZONTAL_GRAVITY_MASK) == Gravity.RIGHT;
        int x = naturalX + (alignRight ? naturalWidth - widths[0] : 0) - (left ? total - widths[0] : 0);
        x = Math.max(frame.left, Math.min(x, frame.right - total));
        int cursor = left ? x + total : x, parentShift = 0;
        boolean anyOff = false, recheck = false;
        for (int i = 0; i < widths.length; i++) {
            int colX = left ? (cursor -= widths[i]) : cursor;
            if (!left) cursor += widths[i];
            ListView list = lists.get(i);
            WindowManager.LayoutParams lp = params(list);
            View window = list.getRootView();
            window.getLocationOnScreen(tmpLoc);
            Track t = tracks.get(list);
            if (i > 0 && usingFallback && t != null && t.inFlightCount > 0) checkInFlight(t, tmpLoc[0], tmpLoc[1]);
            int y = i == 0 ? rootY : alignedY(i, window, tmpLoc, parentShift, true);
            parentShift = (originY + y) - tmpLoc[1];
            boolean off = (t == null || t.inFlightCount == 0) && (tmpLoc[0] != origin + colX || tmpLoc[1] != originY + y);
            if (colX != lp.x || y != lp.y || widths[i] != lp.width || (off && fixes < 8)) {
                anyOff |= off;
                lp.x = colX;
                lp.y = y;
                lp.width = widths[i];
                if (window != updating && applyLayout(list, window, lp, tmpLoc[0], tmpLoc[1])) {
                    recheck = true;
                    break;
                }
            }
        }
        if (recheck) {
            if (depth < 7) layoutCascade(updating, host, depth + 1);
            return;
        }
        fixes = anyOff ? fixes + 1 : 0;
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
        int flags = raw instanceof WindowManager.LayoutParams ? ((WindowManager.LayoutParams) raw).flags : 0;
        if ((flags & WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS) != 0) frame.setEmpty();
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
                    if (t.flipAbove == null || reset) t.flipAbove = flip;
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
        if (oa != null && firstChild instanceof MenuItem) {
            for (int r = owner.getHeaderViewsCount(), n = oa.getCount(); r < n; r++) {
                Object item = oa.getItem(r);
                if (!(item instanceof MenuItem) || !((MenuItem) item).hasSubMenu()) continue;
                SubMenu sub = ((MenuItem) item).getSubMenu();
                for (int s = 0, sc = sub.size(); s < sc; s++) {
                    if (sub.getItem(s) != firstChild) continue;
                    if (latch && t != null) t.ownerKey = item;
                    return r;
                }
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

    private void readOrigin(View app, View rootWindow, Track t) {
        int prevX = origin, prevY = originY;
        usingFallback = app == null;
        if (app != null) {
            for (Track tr : tracks.values()) {
                tr.inFlightCount = 0;
                tr.appliedX = tr.sentX;
                tr.appliedY = tr.sentY;
            }
            app.getLocationOnScreen(tmpLoc);
            origin = tmpLoc[0];
            originY = tmpLoc[1];
        } else {
            rootWindow.getLocationOnScreen(tmpLoc);
            if (t.inFlightCount == 0 || checkInFlight(t, tmpLoc[0], tmpLoc[1])) {
                origin = tmpLoc[0] - t.appliedX;
                originY = tmpLoc[1] - t.appliedY;
            }
        }
        if (origin != prevX || originY != prevY) fixes = 0;
    }

    private boolean checkInFlight(Track t, int locX, int locY) {
        return locX != t.pendingLocX || locY != t.pendingLocY ? settleInFlight(t, locX, locY) : origin == Integer.MIN_VALUE;
    }

    private boolean settleInFlight(Track t, int locX, int locY) {
        int baseX = origin == Integer.MIN_VALUE ? t.pendingLocX - t.appliedX : origin;
        int baseY = origin == Integer.MIN_VALUE ? t.pendingLocY - t.appliedY : originY;
        for (int k = 0; k < t.inFlightCount; k++) {
            int cx = (int) (t.inFlight[k] >> 32), cy = (int) t.inFlight[k];
            if (baseX + cx == locX && baseY + cy == locY) {
                popTo(t, k, cx, cy, locX, locY);
                return origin == Integer.MIN_VALUE;
            }
        }
        int dx = locX - t.pendingLocX, dy = locY - t.pendingLocY;
        t.pendingLocX = locX;
        t.pendingLocY = locY;
        if (origin != Integer.MIN_VALUE && t.uncertain) {
            boolean ambig = (dx == t.prevDx && dy == t.prevDy) || (dx == -t.prevDx && dy == -t.prevDy);
            int nextPending = -1;
            for (int k = 1; k < t.inFlightCount; k++) {
                int cx = (int) (t.inFlight[k] >> 32), cy = (int) t.inFlight[k];
                for (int j = 0; j < k; j++) {
                    if (dx != cx - (int) (t.inFlight[j] >> 32) || dy != cy - (int) t.inFlight[j]) continue;
                    if (!ambig || j == t.pendingK) {
                        popTo(t, k, cx, cy, locX, locY);
                        return locX != origin + cx || locY != originY + cy;
                    }
                    if (nextPending < 0) nextPending = k;
                }
            }
            t.pendingK = nextPending;
        }
        boolean shifted = origin == Integer.MIN_VALUE || locX != origin + t.appliedX || locY != originY + t.appliedY;
        if (shifted) {
            t.uncertain = true;
            t.prevDx = dx;
            t.prevDy = dy;
        }
        return shifted;
    }

    private static void popTo(Track t, int k, int cx, int cy, int locX, int locY) {
        t.appliedX = cx;
        t.appliedY = cy;
        t.inFlightCount -= k + 1;
        System.arraycopy(t.inFlight, k + 1, t.inFlight, 0, t.inFlightCount);
        t.pendingLocX = locX;
        t.pendingLocY = locY;
        t.uncertain = false;
        t.pendingK = -1;
    }

    private void bindRoot(ListView list, WindowManager.LayoutParams lp) {
        rootList = list;
        naturalX = lp.x;
        naturalY = lp.y;
        naturalWidth = lp.width;
    }

    private boolean applyLayout(ListView list, View window, WindowManager.LayoutParams lp, int locX, int locY) {
        Track t = tracks.get(list);
        if (t != null) recordCommit(t, window, lp, locX, locY);
        manager.updateViewLayout(window, lp);
        if (t != null && t.inFlightCount > 0) {
            window.getLocationOnScreen(tmpLoc);
            if ((tmpLoc[0] != t.pendingLocX || tmpLoc[1] != t.pendingLocY)
                    && settleInFlight(t, tmpLoc[0], tmpLoc[1])
                    && list == rootList && origin != Integer.MIN_VALUE) {
                origin = tmpLoc[0] - t.appliedX;
                originY = tmpLoc[1] - t.appliedY;
                if (!measuring) {
                    fixes = 0;
                    reconcile(null);
                }
                return true;
            }
        }
        return false;
    }

    private void recordCommit(Track t, View window, WindowManager.LayoutParams lp, int locX, int locY) {
        if (lp.x != t.sentX || lp.y != t.sentY) {
            if ((usingFallback || origin == Integer.MIN_VALUE)
                    && (window.isLaidOut() || window.getWidth() > 0 || window.getHeight() > 0 || locX != 0 || locY != 0)) {
                if (t.inFlightCount == 0) {
                    t.pendingLocX = locX;
                    t.pendingLocY = locY;
                }
                if (t.inFlightCount == t.inFlight.length) {
                    if (t.inFlight.length < MAX_IN_FLIGHT) t.inFlight = Arrays.copyOf(t.inFlight, t.inFlight.length * 2);
                    else {
                        System.arraycopy(t.inFlight, 1, t.inFlight, 0, --t.inFlightCount);
                        if (t.pendingK >= 0) t.pendingK--;
                    }
                }
                t.inFlight[t.inFlightCount++] = ((long) lp.x << 32) | (lp.y & 0xFFFFFFFFL);
            } else {
                t.appliedX = lp.x;
                t.appliedY = lp.y;
            }
        }
        t.sentX = lp.x;
        t.sentY = lp.y;
        t.sentWidth = lp.width;
    }

    private boolean hasActiveList() {
        for (int i = 0; i < lists.size(); i++) if (!isExiting(lists.get(i))) return true;
        return false;
    }

    private static boolean isExiting(ListView list) {
        return !list.isAttachedToWindow()
                || (params(list).flags & WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE) != 0;
    }

    private View appWindow(View host) {
        View root = host.getRootView();
        ViewGroup.LayoutParams raw = root.getLayoutParams();
        int type = raw instanceof WindowManager.LayoutParams ? ((WindowManager.LayoutParams) raw).type : 1;
        if (type < WindowManager.LayoutParams.FIRST_SUB_WINDOW
                || type > WindowManager.LayoutParams.LAST_SUB_WINDOW) return root;
        IBinder token = host.getApplicationWindowToken();
        if (token == null) return null;
        if (Build.VERSION.SDK_INT >= 29) {
            for (View window : WindowInspector.getGlobalWindowViews())
                if (window.getWindowToken() == token) return window;
        } else {
            for (Context c = host.getContext(); c instanceof ContextWrapper; c = ((ContextWrapper) c).getBaseContext()) {
                if (!(c instanceof Activity)) continue;
                Window w = ((Activity) c).getWindow();
                View decor = w != null ? w.getDecorView() : null;
                return decor != null && decor.getWindowToken() == token ? decor : null;
            }
        }
        return null;
    }

    private static WindowManager.LayoutParams params(View list) {
        return (WindowManager.LayoutParams) list.getRootView().getLayoutParams();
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
        View window = list.getRootView();
        return Math.min(cap, Math.max(width, list.getWidth())) + window.getWidth() - list.getWidth();
    }
}
