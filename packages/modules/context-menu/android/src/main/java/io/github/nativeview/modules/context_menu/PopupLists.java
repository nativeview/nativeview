package io.github.nativeview.modules.context_menu;

import android.content.Context;
import android.content.ContextWrapper;
import android.graphics.Rect;
import android.util.AttributeSet;
import android.view.LayoutInflater;
import android.view.View;
import android.view.WindowManager;
import android.widget.ListAdapter;
import android.widget.ListView;

import java.util.ArrayList;

/** Observe the row parents as the framework inflates this popup's menus. This also covers
 * submenus, without reaching into PopupMenu or touching any other application's windows. */
final class PopupLists extends ContextWrapper implements LayoutInflater.Factory2, View.OnAttachStateChangeListener {
    final ArrayList<ListView> lists = new ArrayList<>();
    private final LayoutInflater inflater;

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
            lists.add((ListView) parent);
            parent.addOnAttachStateChangeListener(this);
        }
        return null;
    }

    @Override public void onViewAttachedToWindow(View view) {}
    @Override public void onViewDetachedFromWindow(View view) { lists.remove(view); }

    /** MenuPopup measures once on show. Its adapter refreshes the rows but keeps the old
     * width. Measure the same row views and grow the existing window, leaving scroll intact. */
    void remeasure() {
        for (ListView list : lists) {
            if (list.isLaidOut()) widen(list);
            else list.post(() -> widen(list));
        }
    }

    private void widen(ListView list) {
        ListAdapter adapter = list.getAdapter();
        if (!list.isAttachedToWindow() || adapter == null) return;
        View window = list.getRootView();
        if (!(window.getLayoutParams() instanceof WindowManager.LayoutParams)) return;
        WindowManager.LayoutParams params = (WindowManager.LayoutParams) window.getLayoutParams();
        Rect frame = new Rect();
        window.getWindowVisibleDisplayFrame(frame);
        int width = 0;
        View row = null;
        for (int i = list.getHeaderViewsCount(); i < adapter.getCount() && width < frame.width(); i++) {
            row = adapter.getView(i, row, list);
            row.measure(View.MeasureSpec.UNSPECIFIED, View.MeasureSpec.UNSPECIFIED);
            width = Math.max(width, row.getMeasuredWidth());
        }
        width = Math.min(frame.width(), width + window.getWidth() - list.getWidth());
        if (width <= params.width) return;
        int[] loc = new int[2];
        window.getLocationOnScreen(loc);
        int shift = list.getLayoutDirection() == View.LAYOUT_DIRECTION_RTL ? params.width - width : 0;
        params.x += Math.max(frame.left - loc[0], Math.min(shift, frame.right - loc[0] - width));
        params.width = width;
        getSystemService(WindowManager.class).updateViewLayout(window, params);
    }
}
