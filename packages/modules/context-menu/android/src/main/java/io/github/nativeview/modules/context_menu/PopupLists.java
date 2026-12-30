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
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewTreeObserver;
import android.view.WindowManager;
import android.view.WindowMetrics;
import android.view.inspector.WindowInspector;
import android.widget.ListAdapter;
import android.widget.ListView;

import java.util.ArrayList;

/** Window service scoped to a single PopupMenu. Track its own lists (including submenus)
 * and apply width and position together before a framework realignment reaches the display. */
final class PopupLists extends ContextWrapper implements WindowManager, View.OnAttachStateChangeListener,
        ViewTreeObserver.OnGlobalLayoutListener {
    final ArrayList<ListView> lists = new ArrayList<>();
    private final WindowManager manager;
    private View anchor;
    private boolean measuring;
    private final Rect frame = new Rect();
    private int[] measured;
    private int origin, originY, shownX = Integer.MIN_VALUE, fixes;
    private final int widthCap;
    private final ViewTreeObserver.OnPreDrawListener followHost = () -> {
        if (!lists.isEmpty() && shownX != Integer.MIN_VALUE) {
            int[] loc = new int[2];
            lists.get(0).getRootView().getLocationOnScreen(loc);
            if (loc[0] != origin + params(lists.get(0)).x) reconcile(null);
        }
        return true;
    };

    PopupLists(Context base) {
        super(base);
        manager = base.getSystemService(WindowManager.class);
        Resources res = getResources();
        DisplayMetrics dm = res.getDisplayMetrics();
        int id = res.getIdentifier("config_prefDialogWidth", "dimen", "android");
        int dialog = id == 0 ? Math.round(dm.density * CONTEXT_MENU_MAX_WIDTH_PX) : res.getDimensionPixelSize(id);
        widthCap = Math.max(dm.widthPixels / 2, dialog);
    }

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
        if (list != null) list.addOnAttachStateChangeListener(this);
        manager.addView(view, lp);
    }

    @Override public void updateViewLayout(View view, ViewGroup.LayoutParams lp) {
        // PopupWindow mutates its existing LayoutParams on every anchor layout and scroll.
        // Adjust the in-flight params synchronously. Posting here shows the old offset for a frame.
        reconcile(view);
        manager.updateViewLayout(view, lp);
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
        View host = anchor != null ? anchor : (lists.isEmpty() ? null : lists.get(0));
        if (host == null || measuring || !host.isAttachedToWindow()) return;
        measuring = true;
        try { layoutCascade(updating, host); } finally { measuring = false; }
    }

    private void layoutCascade(View updating, View host) {
        // An exiting popup is still attached but has already ceded its column.
        lists.removeIf(list -> !list.isAttachedToWindow() ||
                (params(list).flags & WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE) != 0);
        if (lists.isEmpty()) return;
        int previousWidth = frame.width();
        host.getWindowVisibleDisplayFrame(frame);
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
            for (int i = 0; i < widths.length; i++) widths[i] = (int) ((long) widths[i] * frame.width() / total);
            total = frame.width();
        }
        // Keep the side Android chose, shifting the chain together at either edge.
        WindowManager.LayoutParams root = params(lists.get(0));
        readOrigin(host, root);
        int[] loc = new int[2];
        frame.offset(-origin, 0);
        boolean left = widths.length > 1 && params(lists.get(1)).x < root.x;
        int x = root.x + (host.getLayoutDirection() == View.LAYOUT_DIRECTION_RTL ? root.width - widths[0] : 0);
        if (left) x -= total - widths[0];
        x = Math.max(frame.left, Math.min(x, frame.right - total));
        for (int j = 0; j < widths.length; j++) {
            int i = left ? widths.length - 1 - j : j;
            WindowManager.LayoutParams lp = params(lists.get(i));
            View window = lists.get(i).getRootView();
            window.getLocationOnScreen(loc);
            int y = alignedY(i, window, loc);
            if (x != lp.x || y != lp.y || widths[i] != lp.width || loc[0] != origin + x && fixes < 8) {
                if (loc[0] != origin + x) fixes++; else fixes = 0;
                lp.x = x; lp.y = y; lp.width = widths[i];
                if (window != updating) manager.updateViewLayout(window, lp);
            } else if (loc[0] == origin + x) fixes = 0;
            x += widths[i];
        }
    }

    private int alignedY(int i, View window, int[] loc) {
        WindowManager.LayoutParams lp = params(lists.get(i));
        if (i == 0 || lists.get(i - 1).getChildCount() == 0) return lp.y;
        ListView owner = lists.get(i - 1);
        int h = window.getHeight(), best = Integer.MAX_VALUE, target = loc[1];
        int[] rp = new int[2];
        for (int r = 0; r < owner.getChildCount(); r++) {
            View row = owner.getChildAt(r);
            row.getLocationOnScreen(rp);
            int dTop = Math.abs(rp[1] - loc[1]);
            int dBot = Math.abs(rp[1] + row.getHeight() - (loc[1] + h));
            if (dTop < best) { best = dTop; target = rp[1]; }
            if (dBot < best) { best = dBot; target = rp[1] + row.getHeight() - h; }
        }
        if (frame.height() >= h) target = Math.max(frame.top, Math.min(target, frame.bottom - h));
        return target - originY;
    }

    private void readOrigin(View host, WindowManager.LayoutParams root) {
        int[] loc = new int[2];
        View app = appWindow(host);
        if (app != null) {
            app.getLocationOnScreen(loc);
            origin = loc[0]; originY = loc[1]; shownX = root.x;
            return;
        }
        lists.get(0).getRootView().getLocationOnScreen(loc);
        if (shownX == Integer.MIN_VALUE || root.x == shownX) {
            shownX = root.x; origin = loc[0] - shownX; originY = loc[1] - root.y;
        }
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
