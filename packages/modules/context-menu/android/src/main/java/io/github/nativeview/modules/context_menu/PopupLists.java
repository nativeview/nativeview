package io.github.nativeview.modules.context_menu;

import static android.view.WindowManager.LayoutParams.*;
import static io.github.nativeview.modules.context_menu.generated.NvContextMenuPolicy.CONTEXT_MENU_MAX_WIDTH_PX;

import android.app.Activity;
import android.content.*;
import android.content.res.Resources;
import android.graphics.Rect;
import android.os.*;
import android.util.DisplayMetrics;
import android.view.*;
import android.view.inspector.WindowInspector;
import android.widget.*;

import java.util.*;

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
    private final int[] tmpLoc = new int[2], rowLoc = new int[2], hostCand = new int[2];
    private final int widthCap;
    private View anchor, trackedHost, lastHost;
    private ListView rootList;
    private boolean measuring, usingFallback, hostPending;
    private int[] measured;
    private int gravity, fixes, origin = Integer.MIN_VALUE, originY, naturalX, naturalY, naturalWidth;
    private int lastRootScreenY = Integer.MIN_VALUE, lastFrameTop, lastFrameBottom;
    private long hostLoc, hostOffset, hostLp, hostSize, hostAttr;

    private static final class Track {
        long[] inFlight = new long[8];
        long reactiveMask, pendingMask, seenHost = Long.MIN_VALUE;
        int inFlightCount, appliedX, appliedY, sentX, sentY, sentWidth;
        int pendingLocX = Integer.MIN_VALUE, pendingLocY, prevDx, prevDy, revCount, ownerRowH, lastH, lastRowIdx = -1;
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
        boolean hasHost = usingFallback && syncHost(hostCand), skipRoot = false;
        Track rt = tracks.get(rootList);
        if (rt != null && !rootList.isAttachedToWindow()) rt.inFlightCount = 0;
        if (rt != null && rt.inFlightCount > 0) {
            rootList.getRootView().getLocationOnScreen(tmpLoc);
            if (checkInFlight(rt, tmpLoc[0], tmpLoc[1], hasHost)) {
                origin = tmpLoc[0] - rt.appliedX;
                originY = tmpLoc[1] - rt.appliedY;
                fixes = 0;
                reconcile(null);
                return true;
            }
            skipRoot = rt.inFlightCount > 0;
        }
        syncHost(null);
        for (int i = skipRoot ? 1 : 0; i < lists.size(); i++) {
            ListView list = lists.get(i);
            if (isExiting(list)) continue;
            WindowManager.LayoutParams lp = params(list);
            View window = list.getRootView();
            window.getLocationOnScreen(tmpLoc);
            Track t = tracks.get(list);
            if (i > 0 && t != null && t.inFlightCount > 0) checkInFlight(t, tmpLoc[0], tmpLoc[1], false);
            boolean childDrift = i > 0 && list.isLaidOut() && lists.get(i - 1).isLaidOut()
                    && !isExiting(lists.get(i - 1)) && !frame.isEmpty()
                    && alignedY(i, window, tmpLoc, 0, false) != lp.y;
            if (((t == null || t.inFlightCount == 0) && (tmpLoc[0] != origin + lp.x || tmpLoc[1] != originY + lp.y))
                    || childDrift) {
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
        ListView list = lp instanceof WindowManager.LayoutParams ? listForWindow(view) : null;
        WindowManager.LayoutParams wlp = list != null ? (WindowManager.LayoutParams) lp : null;
        if (wlp != null && list == rootList) {
            Track t = tracks.get(list);
            if (t == null || wlp.x != t.sentX || wlp.width != t.sentWidth) {
                naturalX = wlp.x;
                naturalWidth = wlp.width;
            }
            if (t == null || wlp.y != t.sentY) naturalY = wlp.y;
        }
        reconcile(view);
        if (wlp != null) {
            view.getLocationOnScreen(tmpLoc);
            applyLayout(list, view, wlp, tmpLoc[0], tmpLoc[1]);
        } else manager.updateViewLayout(view, lp);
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
        if (lists.isEmpty() && tracks.isEmpty()) {
            origin = lastRootScreenY = Integer.MIN_VALUE;
            resetHost(false);
        }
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
        try { layoutCascade(updating, host, 0); } finally { measuring = false; }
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
            if (i > 0 && usingFallback && t != null && t.inFlightCount > 0) checkInFlight(t, tmpLoc[0], tmpLoc[1], false);
            int y = i == 0 ? rootY : alignedY(i, window, tmpLoc, parentShift, true);
            boolean off = (t == null || t.inFlightCount == 0) && (tmpLoc[0] != origin + colX || tmpLoc[1] != originY + y);
            if (colX != lp.x || y != lp.y || widths[i] != lp.width || (off && fixes < 8)) {
                anyOff |= off;
                lp.x = colX;
                lp.y = y;
                lp.width = widths[i];
                if (window != updating) {
                    if (applyLayout(list, window, lp, tmpLoc[0], tmpLoc[1])) {
                        if (depth < 7) layoutCascade(updating, host, depth + 1);
                        return;
                    }
                    if (i + 1 < widths.length) window.getLocationOnScreen(tmpLoc);
                }
            }
            parentShift = (originY + y) - tmpLoc[1];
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

    private void readOrigin(View app, View rootWindow, Track t) {
        int prevX = origin, prevY = originY;
        usingFallback = app == null;
        if (app != null) {
            resetHost(false);
            for (Track tr : tracks.values()) {
                tr.inFlightCount = 0;
                tr.reactiveMask = 0L;
                tr.appliedX = tr.sentX;
                tr.appliedY = tr.sentY;
                clearUncertain(tr, tr.pendingLocX, tr.pendingLocY);
            }
            app.getLocationOnScreen(tmpLoc);
            origin = tmpLoc[0];
            originY = tmpLoc[1];
        } else {
            boolean hasHost = syncHost(hostCand);
            rootWindow.getLocationOnScreen(tmpLoc);
            if (t.inFlightCount == 0 || checkInFlight(t, tmpLoc[0], tmpLoc[1], hasHost)) {
                origin = tmpLoc[0] - t.appliedX;
                originY = tmpLoc[1] - t.appliedY;
            }
            if (t.inFlightCount == 0 && hasHost && (hostCand[0] != origin || hostCand[1] != originY)) resetHost(true);
            syncHost(null);
        }
        if (origin != prevX || originY != prevY) fixes = 0;
    }

    private void resetHost(boolean pending) {
        trackedHost = null;
        if (!pending) lastHost = null;
        hostPending = pending;
    }

    private boolean syncHost(int[] out) {
        Track rt = tracks.get(rootList);
        if (out == null && (!usingFallback || origin == Integer.MIN_VALUE || hostPending || trackedHost != null
                || (rt != null && rt.uncertain))) return false;
        View root = anchor != null && anchor.isAttachedToWindow() ? anchor.getRootView() : null;
        if (root == null || !(root.getLayoutParams() instanceof WindowManager.LayoutParams)
                || listForWindow(root) != null) {
            if (out != null) resetHost(false);
            return false;
        }
        WindowManager.LayoutParams hlp = (WindowManager.LayoutParams) root.getLayoutParams();
        root.getLocationOnScreen(rowLoc);
        long locKey = pack(rowLoc[0], rowLoc[1]), lpKey = pack(hlp.x, hlp.y);
        long sizeKey = pack(root.getWidth(), root.getHeight());
        long attrKey = pack(hlp.gravity, (hlp.width & 0xFFFF) | (hlp.height << 16));
        boolean same = lpKey == hostLp && sizeKey == hostSize && attrKey == hostAttr;
        if (out == null) {
            trackedHost = root;
            hostOffset = pack(origin - rowLoc[0], originY - rowLoc[1]);
        } else if (root == trackedHost && same) {
            hostLoc = locKey;
            out[0] = rowLoc[0] + (int) (hostOffset >> 32);
            out[1] = rowLoc[1] + (int) hostOffset;
            return true;
        } else if (root == trackedHost) resetHost(locKey == hostLoc);
        else if (hostPending && root == lastHost && same) {
            hostPending = locKey == hostLoc;
            hostLoc = locKey;
            return false;
        } else if (!hostPending) return false;
        lastHost = root;
        hostLoc = locKey;
        hostLp = lpKey;
        hostSize = sizeKey;
        hostAttr = attrKey;
        return false;
    }

    private boolean checkInFlight(Track t, int locX, int locY, boolean hasHost) {
        if (locX != t.pendingLocX || locY != t.pendingLocY) return settleInFlight(t, locX, locY, hasHost);
        if (origin == Integer.MIN_VALUE) return true;
        if (hasHost && t.uncertain) {
            if (matchInFlight(t, hostCand[0], hostCand[1], locX, locY)) return true;
            if (matchesApplied(t, hostCand[0], hostCand[1], locX, locY)) return hostCand[0] != origin || hostCand[1] != originY;
        } else if (hasHost && (hostCand[0] != origin || hostCand[1] != originY)) {
            long hk = pack(hostCand[0], hostCand[1]);
            if (hk == t.seenHost && matchInFlight(t, hostCand[0], hostCand[1], locX, locY)) return true;
            t.seenHost = hk;
        }
        return false;
    }

    private boolean settleInFlight(Track t, int locX, int locY, boolean hasHost) {
        t.seenHost = Long.MIN_VALUE;
        int baseX = origin == Integer.MIN_VALUE ? t.pendingLocX - t.appliedX : origin;
        int baseY = origin == Integer.MIN_VALUE ? t.pendingLocY - t.appliedY : originY;
        if (hasHost && (hostCand[0] != baseX || hostCand[1] != baseY)
                && (matchesApplied(t, hostCand[0], hostCand[1], locX, locY)
                        || matchInFlight(t, hostCand[0], hostCand[1], locX, locY))) return true;
        if (matchInFlight(t, baseX, baseY, locX, locY)) return origin == Integer.MIN_VALUE;
        int dx = locX - t.pendingLocX, dy = locY - t.pendingLocY;
        t.pendingLocX = locX;
        t.pendingLocY = locY;
        if (origin != Integer.MIN_VALUE && t.uncertain) {
            boolean rev = dx == -t.prevDx && dy == -t.prevDy;
            t.revCount = rev ? t.revCount + 1 : 0;
            boolean ambig = rev || (dx == t.prevDx && dy == t.prevDy), breakCycle = t.revCount >= 3;
            int matchK = -1;
            long nextPending = 0L;
            for (int k = 1; k < t.inFlightCount; k++) {
                if (!breakCycle && (t.reactiveMask & (1L << k)) != 0L) continue;
                int cx = (int) (t.inFlight[k] >> 32), cy = (int) t.inFlight[k];
                for (int j = 0; j < k; j++) {
                    if (dx != cx - (int) (t.inFlight[j] >> 32) || dy != cy - (int) t.inFlight[j]) continue;
                    boolean inChain = (t.pendingMask & (1L << j)) != 0L;
                    if (t.pendingMask == 0L || inChain) nextPending |= 1L << k;
                    if (breakCycle || !ambig || (!hasHost && inChain))
                        matchK = matchK == -1 ? k : (matchK >= 0 && t.inFlight[matchK] == t.inFlight[k] ? matchK : -2);
                }
            }
            if (matchK >= 0) {
                popTo(t, matchK, locX, locY);
                return locX != origin + t.appliedX || locY != originY + t.appliedY;
            }
            t.pendingMask = nextPending;
        }
        if (origin != Integer.MIN_VALUE && locX == origin + t.appliedX && locY == originY + t.appliedY) return false;
        t.uncertain = true;
        t.prevDx = dx;
        t.prevDy = dy;
        return true;
    }

    private static boolean matchInFlight(Track t, int ox, int oy, int locX, int locY) {
        for (int k = 0; k < t.inFlightCount; k++) if (ox + (int) (t.inFlight[k] >> 32) == locX && oy + (int) t.inFlight[k] == locY) {
            popTo(t, k, locX, locY);
            return true;
        }
        return false;
    }

    private static boolean matchesApplied(Track t, int ox, int oy, int locX, int locY) {
        if (ox + t.appliedX != locX || oy + t.appliedY != locY) return false;
        clearUncertain(t, locX, locY);
        return true;
    }

    private static void popTo(Track t, int k, int locX, int locY) {
        t.appliedX = (int) (t.inFlight[k] >> 32);
        t.appliedY = (int) t.inFlight[k];
        t.inFlightCount -= k + 1;
        System.arraycopy(t.inFlight, k + 1, t.inFlight, 0, t.inFlightCount);
        t.reactiveMask = t.inFlightCount == 0 ? 0L : t.reactiveMask >>> (k + 1);
        clearUncertain(t, locX, locY);
    }

    private static void clearUncertain(Track t, int locX, int locY) {
        t.pendingLocX = locX;
        t.pendingLocY = locY;
        t.uncertain = false;
        t.pendingMask = 0L;
        t.seenHost = Long.MIN_VALUE;
        t.revCount = 0;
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

    private boolean applyLayout(ListView list, View window, WindowManager.LayoutParams lp, int locX, int locY) {
        Track t = tracks.get(list);
        if (t != null) recordCommit(t, window, lp, locX, locY);
        manager.updateViewLayout(window, lp);
        boolean isRoot = list == rootList, hasHost = usingFallback && isRoot && syncHost(hostCand), moved = false;
        if (t != null && t.inFlightCount > 0 && origin != Integer.MIN_VALUE) {
            window.getLocationOnScreen(tmpLoc);
            if (checkInFlight(t, tmpLoc[0], tmpLoc[1], hasHost) && isRoot) {
                origin = tmpLoc[0] - t.appliedX;
                originY = tmpLoc[1] - t.appliedY;
                moved = true;
            }
        }
        syncHost(null);
        if (!moved) return false;
        fixes = 0;
        if (!measuring) reconcile(null);
        return true;
    }

    private void recordCommit(Track t, View window, WindowManager.LayoutParams lp, int locX, int locY) {
        if (lp.x != t.sentX || lp.y != t.sentY) {
            if ((usingFallback || origin == Integer.MIN_VALUE)
                    && (window.isLaidOut() || window.getWidth() > 0 || window.getHeight() > 0 || locX != 0 || locY != 0)) {
                if (t.inFlightCount == 0) {
                    t.pendingLocX = locX;
                    t.pendingLocY = locY;
                    t.reactiveMask = t.pendingMask = 0L;
                }
                if (t.inFlightCount == t.inFlight.length) {
                    if (t.inFlight.length < MAX_IN_FLIGHT) t.inFlight = Arrays.copyOf(t.inFlight, t.inFlight.length * 2);
                    else {
                        System.arraycopy(t.inFlight, 1, t.inFlight, 0, --t.inFlightCount);
                        t.reactiveMask >>>= 1;
                        t.pendingMask >>>= 1;
                    }
                }
                int idx = t.inFlightCount++;
                t.inFlight[idx] = pack(lp.x, lp.y);
                if (measuring && t.uncertain) t.reactiveMask |= 1L << idx;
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
        for (ListView l : lists) if (!isExiting(l)) return true;
        return false;
    }

    private View appWindow(View host) {
        View root = host.getRootView();
        ViewGroup.LayoutParams raw = root.getLayoutParams();
        int type = raw instanceof WindowManager.LayoutParams ? ((WindowManager.LayoutParams) raw).type : 1;
        if (type < FIRST_SUB_WINDOW || type > LAST_SUB_WINDOW) return root;
        IBinder token = host.getApplicationWindowToken();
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
