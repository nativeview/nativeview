package io.github.nativeview.modules.context_menu;

import static io.github.nativeview.modules.context_menu.generated.NvContextMenuPolicy.CONTEXT_MENU_MAX_WIDTH_PX;

import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.Rect;
import android.util.AttributeSet;
import android.util.DisplayMetrics;
import android.view.LayoutInflater;
import android.view.View;
import android.view.WindowManager;
import android.view.ViewTreeObserver;
import android.widget.ListAdapter;
import android.widget.ListView;

import java.util.ArrayList;

/** Observe the row parents as the framework inflates this popup's menus. This also covers
 * submenus, without reaching into PopupMenu or touching any other application's windows. */
final class PopupLists extends ContextWrapper implements LayoutInflater.Factory2, View.OnAttachStateChangeListener, ViewTreeObserver.OnGlobalLayoutListener {
    final ArrayList<ListView> lists = new ArrayList<>();
    private final LayoutInflater inflater;
    private View anchor;
    private boolean pending;

    PopupLists(Context base) {
        super(base);
        inflater = LayoutInflater.from(base).cloneInContext(this);
        inflater.setFactory2(this);
    }

    @Override public Object getSystemService(String name) {
        return LAYOUT_INFLATER_SERVICE.equals(name) ? inflater : super.getSystemService(name);
    }

    @Override public View onCreateView(String name, Context context, AttributeSet attrs) { return null; }

    @Override public View onCreateView(View parent, String name, Context context, AttributeSet attrs) {
        if (parent instanceof ListView && !lists.contains(parent)) {
            // Some measurement lists are never attached. Only track real windows.
            parent.removeOnAttachStateChangeListener(this);
            parent.addOnAttachStateChangeListener(this);
            if (parent.isAttachedToWindow()) onViewAttachedToWindow(parent);
        }
        return null;
    }

    @Override public void onViewAttachedToWindow(View view) {
        if (lists.contains(view)) return;
        lists.add((ListView) view);
        view.getViewTreeObserver().addOnGlobalLayoutListener(this);
    }

    @Override public void onViewDetachedFromWindow(View view) {
        lists.remove(view);
        view.getViewTreeObserver().removeOnGlobalLayoutListener(this);
    }

    @Override public void onGlobalLayout() {
        // PopupWindow realigns children using their original offsets during parent layout.
        // Even a position-only move of one ancestor may re-anchor a descendant.
        if (anchor == null || pending) return;
        pending = true;
        anchor.post(() -> {
            pending = false;
            remeasure(anchor);
        });
    }

    /** Measure native rows in place. The popup's own visible frame is unbounded on Android
     * (FLAG_LAYOUT_NO_LIMITS), so use the host window for the whole cascade. */
    void remeasure(View anchor) {
        this.anchor = anchor;
        if (lists.isEmpty() || !anchor.isAttachedToWindow()) return;
        Rect frame = new Rect();
        anchor.getWindowVisibleDisplayFrame(frame);
        if (frame.isEmpty()) return;
        DisplayMetrics dm = anchor.getResources().getDisplayMetrics();
        int cap = Math.max(dm.widthPixels / 2, Math.round(dm.density * CONTEXT_MENU_MAX_WIDTH_PX));
        int[] widths = new int[lists.size()];
        int total = 0;
        for (int i = 0; i < widths.length; i++) {
            ListView list = lists.get(i);
            if (!list.isLaidOut() || !list.isAttachedToWindow() || list.getAdapter() == null) return;
            widths[i] = Math.min(frame.width(), measure(list, cap));
            total += widths[i];
        }
        // A deep cascade may not fit even when every individual menu meets the cap.
        if (total > frame.width()) {
            for (int i = 0; i < widths.length; i++) widths[i] = (int) ((long) widths[i] * frame.width() / total);
            total = frame.width();
        }
        // Keep the side Android chose, shifting the chain together at either edge.
        int[] origin = new int[2];
        anchor.getRootView().getLocationOnScreen(origin);
        frame.offset(-origin[0], 0);
        WindowManager.LayoutParams root = params(0);
        boolean left = widths.length > 1 && params(1).x < root.x;
        int x = root.x + (anchor.getLayoutDirection() == View.LAYOUT_DIRECTION_RTL ? root.width - widths[0] : 0);
        if (left) x -= total - widths[0];
        x = Math.max(frame.left, Math.min(x, frame.right - total));
        for (int j = 0; j < widths.length; j++) {
            int i = left ? widths.length - 1 - j : j;
            WindowManager.LayoutParams lp = params(i);
            if (x != lp.x || widths[i] != lp.width) {
                lp.x = x;
                lp.width = widths[i];
                getSystemService(WindowManager.class).updateViewLayout(lists.get(i).getRootView(), lp);
            }
            x += widths[i];
        }
    }

    private WindowManager.LayoutParams params(int i) {
        return (WindowManager.LayoutParams) lists.get(i).getRootView().getLayoutParams();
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
