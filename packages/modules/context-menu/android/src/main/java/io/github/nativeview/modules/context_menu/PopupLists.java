package io.github.nativeview.modules.context_menu;

import static io.github.nativeview.modules.context_menu.generated.NvContextMenuPolicy.CONTEXT_MENU_MAX_WIDTH_PX;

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
    private static final int MAX_FRAME = 65536;
    final ArrayList<ListView> lists = new ArrayList<>();
    private final WindowManager manager;
    private final HashMap<ListView, Object> alignedOwners = new HashMap<>();
    private final HashMap<ListView, Long> childPending = new HashMap<>();
    private final Rect frame = new Rect();
    private final int[] tmpLoc = new int[2], rowLoc = new int[2];
    private final int widthCap;
    private long[] inFlight = new long[8];
    private View anchor;
    private ListView initialRoot, rootList;
    private boolean measuring, usingFallback;
    private int[] measured;
    private int gravity, inFlightCount, fixes;
    private int origin = Integer.MIN_VALUE, originY;
    private int appliedX = Integer.MIN_VALUE, appliedY;
    private int sentX = Integer.MIN_VALUE, sentY, sentWidth;
    private int naturalX, naturalY, naturalWidth;
    private int pendingLocX = Integer.MIN_VALUE, pendingLocY;
    private final ViewTreeObserver.OnPreDrawListener followHost = () -> {
        if (origin == Integer.MIN_VALUE) return true;
        boolean skipRoot = false;
        if (inFlightCount > 0) {
            if (rootList == null || !rootList.isAttachedToWindow()) inFlightCount = 0;
            else {
                rootList.getRootView().getLocationOnScreen(tmpLoc);
                if (checkInFlight(tmpLoc[0], tmpLoc[1])) {
                    origin = tmpLoc[0] - appliedX;
                    originY = tmpLoc[1] - appliedY;
                    fixes = 0;
                    reconcile(null);
                    return true;
                }
                skipRoot = inFlightCount > 0;
            }
        }
        for (int i = skipRoot ? 1 : 0; i < lists.size(); i++) {
            ListView list = lists.get(i);
            if (isExiting(list)) continue;
            WindowManager.LayoutParams lp = params(list);
            View window = list.getRootView();
            window.getLocationOnScreen(tmpLoc);
            if (i > 0 && tmpLoc[0] == origin + lp.x && tmpLoc[1] == originY + lp.y) childPending.remove(list);
            boolean childDrift = i > 0 && list.isLaidOut() && lists.get(i - 1).isLaidOut()
                    && !isExiting(lists.get(i - 1)) && !frame.isEmpty()
                    && alignedY(i, window, tmpLoc, 0) != lp.y;
            if (tmpLoc[0] != origin + lp.x || tmpLoc[1] != originY + lp.y || childDrift) {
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

    @Override public Object getSystemService(String name) {
        return WINDOW_SERVICE.equals(name) ? this : super.getSystemService(name);
    }

    @Deprecated @Override public Display getDefaultDisplay() { return manager.getDefaultDisplay(); }
    @Override public WindowMetrics getMaximumWindowMetrics() { return manager.getMaximumWindowMetrics(); }
    @Override public WindowMetrics getCurrentWindowMetrics() { return manager.getCurrentWindowMetrics(); }
    @Override public void removeView(View view) { manager.removeView(view); }
    @Override public void removeViewImmediate(View view) { manager.removeViewImmediate(view); }

    @Override public void addView(View view, ViewGroup.LayoutParams lp) {
        ListView list = findList(view);
        if (list != null) {
            list.addOnAttachStateChangeListener(this);
            if (initialRoot == null) initialRoot = list;
            if (lp instanceof WindowManager.LayoutParams && !hasActiveList())
                initRoot(list, (WindowManager.LayoutParams) lp);
        }
        manager.addView(view, lp);
    }

    @Override public void updateViewLayout(View view, ViewGroup.LayoutParams lp) {
        // PopupWindow mutates its existing LayoutParams on every anchor layout and scroll.
        // Adjust the in-flight params synchronously. Posting here shows the old offset for a frame.
        boolean isRoot = lp instanceof WindowManager.LayoutParams && rootList != null && view == rootList.getRootView();
        if (isRoot) {
            WindowManager.LayoutParams wlp = (WindowManager.LayoutParams) lp;
            if (wlp.x != sentX || wlp.width != sentWidth) {
                naturalX = wlp.x;
                naturalWidth = wlp.width;
            }
            if (wlp.y != sentY) naturalY = wlp.y;
        }
        reconcile(view);
        if (isRoot && rootList != null && view == rootList.getRootView()) {
            view.getLocationOnScreen(tmpLoc);
            applyRootLayout(view, (WindowManager.LayoutParams) lp, tmpLoc[0], tmpLoc[1]);
        } else {
            manager.updateViewLayout(view, lp);
        }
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
        alignedOwners.remove(view);
        childPending.remove(view);
        if (view == rootList) {
            rootList = null;
            inFlightCount = 0;
        }
        view.getViewTreeObserver().removeOnGlobalLayoutListener(this);
        view.getRootView().getViewTreeObserver().removeOnPreDrawListener(followHost);
        onGlobalLayout();
    }

    void remeasure(View anchor) {
        this.anchor = anchor;
        measured = null;
        onGlobalLayout();
    }

    @Override public void onGlobalLayout() { reconcile(null); }

    private void reconcile(View updating) {
        View host = anchor != null && anchor.isAttachedToWindow() ? anchor : (lists.isEmpty() ? null : lists.get(0));
        if (host == null || measuring || !host.isAttachedToWindow()) return;
        measuring = true;
        try { layoutCascade(updating, host); } finally { measuring = false; }
    }

    private void layoutCascade(View updating, View host) {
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
        if (first != rootList) initRoot(first, root);
        if (naturalWidth <= 0) naturalWidth = root.width > 0 ? root.width : rootWindow.getWidth();
        readOrigin(updating, app, rootWindow);
        if (origin == Integer.MIN_VALUE) return;
        // Keep the side Android chose, shifting the chain together at either edge.
        frame.offset(-origin, 0);
        boolean left = widths.length > 1 && params(lists.get(1)).x < sentX;
        int effectiveGravity = first == initialRoot ? gravity : Gravity.START;
        boolean alignRight = (Gravity.getAbsoluteGravity(effectiveGravity, host.getLayoutDirection())
                & Gravity.HORIZONTAL_GRAVITY_MASK) == Gravity.RIGHT;
        int x = naturalX + (alignRight ? naturalWidth - widths[0] : 0) - (left ? total - widths[0] : 0);
        x = Math.max(frame.left, Math.min(x, frame.right - total));
        int cursor = left ? x + total : x;
        int parentShift = 0;
        boolean anyOff = false;
        for (int i = 0; i < widths.length; i++) {
            int colX = left ? (cursor -= widths[i]) : cursor;
            if (!left) cursor += widths[i];
            ListView list = lists.get(i);
            WindowManager.LayoutParams lp = params(list);
            View window = list.getRootView();
            window.getLocationOnScreen(tmpLoc);
            if (i > 0 && usingFallback && tmpLoc[0] == origin + lp.x && tmpLoc[1] == originY + lp.y)
                childPending.remove(list);
            int y = alignedY(i, window, tmpLoc, parentShift);
            parentShift = (originY + y) - tmpLoc[1];
            boolean off = (i > 0 || inFlightCount == 0) && (tmpLoc[0] != origin + colX || tmpLoc[1] != originY + y);
            if (colX != lp.x || y != lp.y || widths[i] != lp.width || (off && fixes < 8)) {
                anyOff |= off;
                if (i > 0 && usingFallback && window != updating && (colX != lp.x || y != lp.y))
                    childPending.putIfAbsent(list, pack(tmpLoc[0] - origin, tmpLoc[1] - originY));
                lp.x = colX;
                lp.y = y;
                lp.width = widths[i];
                if (window != updating) {
                    if (i == 0) applyRootLayout(window, lp, tmpLoc[0], tmpLoc[1]);
                    else manager.updateViewLayout(window, lp);
                }
            }
        }
        fixes = anyOff ? fixes + 1 : 0;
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

    private int alignedY(int i, View window, int[] loc, int parentShift) {
        int h = window.getHeight();
        int target = originY + naturalY;
        if (i > 0) {
            ListView list = lists.get(i), owner = lists.get(i - 1);
            if (owner.getChildCount() == 0) return params(list).y;
            int rowIdx = resolveOwnerRow(list, owner, h, loc);
            if (rowIdx < 0) return params(list).y;
            owner.getLocationOnScreen(rowLoc);
            int ownerTop = rowLoc[1] + parentShift, ownerBot = ownerTop + owner.getHeight();
            int cached = rowIdx - owner.getFirstVisiblePosition();
            int top, bot;
            if (cached < 0) top = bot = ownerTop;
            else if (cached >= owner.getChildCount()) top = bot = ownerBot;
            else {
                View row = owner.getChildAt(cached);
                row.getLocationOnScreen(rowLoc);
                top = Math.max(ownerTop, Math.min(rowLoc[1] + parentShift, ownerBot));
                bot = Math.max(ownerTop, Math.min(rowLoc[1] + parentShift + row.getHeight(), ownerBot));
            }
            boolean preferTop = top + h <= frame.bottom
                    || (bot - h < frame.top && frame.bottom - top >= bot - frame.top);
            target = preferTop ? top : bot - h;
        }
        if (h > 0) target = frame.height() >= h ? Math.max(frame.top, Math.min(target, frame.bottom - h)) : frame.top;
        return target - originY;
    }

    private int resolveOwnerRow(ListView list, ListView owner, int h, int[] loc) {
        Object key = alignedOwners.get(list);
        ListAdapter oa = owner.getAdapter();
        if (key instanceof MenuItem && oa != null) {
            for (int r = owner.getHeaderViewsCount(), n = oa.getCount(); r < n; r++)
                if (oa.getItem(r) == key) return r;
        }
        if (key instanceof Integer) return (Integer) key;
        ListAdapter la = list.getAdapter();
        int childStart = list.getHeaderViewsCount();
        Object firstChild = la != null && la.getCount() > childStart ? la.getItem(childStart) : null;
        if (oa != null && firstChild instanceof MenuItem) {
            for (int r = owner.getHeaderViewsCount(), n = oa.getCount(); r < n; r++) {
                Object item = oa.getItem(r);
                if (item instanceof MenuItem && ((MenuItem) item).hasSubMenu()) {
                    SubMenu sub = ((MenuItem) item).getSubMenu();
                    for (int s = 0, sc = sub.size(); s < sc; s++) {
                        if (sub.getItem(s) == firstChild) {
                            alignedOwners.put(list, item);
                            return r;
                        }
                    }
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
        alignedOwners.put(list, bestIdx);
        return bestIdx;
    }

    private void readOrigin(View updating, View app, View rootWindow) {
        int prevX = origin, prevY = originY;
        usingFallback = app == null;
        if (app != null) {
            inFlightCount = 0;
            childPending.clear();
            appliedX = sentX;
            appliedY = sentY;
            app.getLocationOnScreen(tmpLoc);
            origin = tmpLoc[0];
            originY = tmpLoc[1];
        } else if ((origin == Integer.MIN_VALUE || updating != rootWindow) && appliedX != Integer.MIN_VALUE) {
            rootWindow.getLocationOnScreen(tmpLoc);
            if (inFlightCount == 0 || checkInFlight(tmpLoc[0], tmpLoc[1])) {
                origin = tmpLoc[0] - appliedX;
                originY = tmpLoc[1] - appliedY;
            }
        }
        if (origin != prevX || originY != prevY) fixes = 0;
    }

    private boolean checkInFlight(int locX, int locY) {
        if (locX != pendingLocX || locY != pendingLocY) return settleInFlight(locX, locY);
        if (origin != Integer.MIN_VALUE && locX == origin + sentX && locY == originY + sentY) {
            appliedX = sentX;
            appliedY = sentY;
            inFlightCount = 0;
        }
        return origin == Integer.MIN_VALUE;
    }

    private boolean settleInFlight(int locX, int locY) {
        int baseX = origin == Integer.MIN_VALUE ? pendingLocX - appliedX : origin;
        int baseY = origin == Integer.MIN_VALUE ? pendingLocY - appliedY : originY;
        for (int k = 0; k < inFlightCount; k++) {
            int cx = (int) (inFlight[k] >> 32), cy = (int) inFlight[k];
            if (baseX + cx == locX && baseY + cy == locY) {
                appliedX = cx;
                appliedY = cy;
                inFlightCount -= k + 1;
                System.arraycopy(inFlight, k + 1, inFlight, 0, inFlightCount);
                pendingLocX = locX;
                pendingLocY = locY;
                return origin == Integer.MIN_VALUE;
            }
        }
        if (origin == Integer.MIN_VALUE) {
            appliedX = sentX;
            appliedY = sentY;
            inFlightCount = 0;
            return true;
        }
        pendingLocX = locX;
        pendingLocY = locY;
        return locX != origin + appliedX || locY != originY + appliedY;
    }

    private void initRoot(ListView list, WindowManager.LayoutParams lp) {
        rootList = list;
        inFlightCount = 0;
        sentX = naturalX = appliedX = lp.x;
        sentY = naturalY = appliedY = lp.y;
        sentWidth = naturalWidth = lp.width;
        Long prev = childPending.remove(list);
        if (usingFallback && origin != Integer.MIN_VALUE && prev != null && list.isAttachedToWindow()) {
            list.getRootView().getLocationOnScreen(tmpLoc);
            long p = prev;
            int prevX = (int) (p >> 32), prevY = (int) p;
            if (tmpLoc[0] == origin + prevX && tmpLoc[1] == originY + prevY) {
                sentX = appliedX = prevX;
                sentY = appliedY = prevY;
                recordCommit(lp, tmpLoc[0], tmpLoc[1]);
            }
        }
    }

    private void applyRootLayout(View window, WindowManager.LayoutParams lp, int locX, int locY) {
        recordCommit(lp, locX, locY);
        manager.updateViewLayout(window, lp);
        if (inFlightCount > 0) {
            window.getLocationOnScreen(tmpLoc);
            if (tmpLoc[0] != pendingLocX || tmpLoc[1] != pendingLocY) settleInFlight(tmpLoc[0], tmpLoc[1]);
        }
    }

    private void recordCommit(WindowManager.LayoutParams lp, int locX, int locY) {
        if (lp.x != sentX || lp.y != sentY) {
            if (usingFallback || origin == Integer.MIN_VALUE) {
                if (inFlightCount == 0) {
                    pendingLocX = locX;
                    pendingLocY = locY;
                }
                if (inFlightCount == inFlight.length) inFlight = Arrays.copyOf(inFlight, inFlight.length * 2);
                inFlight[inFlightCount++] = pack(lp.x, lp.y);
            } else {
                appliedX = lp.x;
                appliedY = lp.y;
            }
        }
        sentX = lp.x;
        sentY = lp.y;
        sentWidth = lp.width;
    }

    private static long pack(int x, int y) { return ((long) x << 32) | (y & 0xFFFFFFFFL); }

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
        if (Build.VERSION.SDK_INT >= 29 && token != null) {
            for (View window : WindowInspector.getGlobalWindowViews())
                if (window.getWindowToken() == token) return window;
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
