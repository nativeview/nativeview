package io.github.nativeview.modules.context_menu;

import android.content.Context;
import android.os.Build;
import android.text.SpannableString;
import android.text.style.ForegroundColorSpan;
import android.view.Menu;
import android.view.MenuItem;
import android.view.View;

import io.github.nativeview.host.Rgba;

import java.util.ArrayDeque;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Set;

/** One session. Keep the framework presenters and their scroll positions while rebinding rows. */
final class PopupContents {
    private final Context context;
    private final IdentityHashMap<MenuItem, ContextMenuModel.MenuItem> actions = new IdentityHashMap<>();
    private final ArrayDeque<Integer> unresolved = new ArrayDeque<>();
    private final Set<Integer> requested = new HashSet<>();
    boolean flushing;
    boolean hasIcons;
    private ContextMenuModel.Deferred deferred;
    private int destructiveArgb;
    private int groupId;

    PopupContents(Context context) {
        this.context = context;
    }

    Integer nextRequest() {
        Integer id;
        while ((id = unresolved.poll()) != null) {
            if (requested.add(id)) return id;
        }
        return null;
    }

    ContextMenuModel.MenuItem action(MenuItem row) {
        return actions.get(row);
    }

    boolean sync(Menu menu, ContextMenuModel.Spec spec, ContextMenuModel.Deferred answers, boolean dark) {
        actions.clear();
        hasIcons = false;
        unresolved.clear();
        deferred = answers;
        destructiveArgb = Rgba.toArgb(ContextMenuModel.destructiveRgba(dark));
        if (Build.VERSION.SDK_INT >= 28) menu.setGroupDividerEnabled(true);
        return bind(menu, spec.items, 0);
    }

    private boolean bind(Menu menu, List<ContextMenuModel.MenuItem> items, int depth) {
        groupId = 1;
        int end = populate(menu, items, depth, 0);
        if (end < 0) return false;
        while (menu.size() > end) {
            MenuItem tail = menu.getItem(menu.size() - 1);
            if (tail.hasSubMenu()) return false;
            menu.removeItem(tail.getItemId());
        }
        return true;
    }

    // Only replacing a branch requires retiring its presenter. Inline and deferred children
    // share their parent's positions, including any rows after the inserted children.
    private int populate(Menu menu, List<ContextMenuModel.MenuItem> items, int depth, int pos) {
        if (depth > ContextMenuModel.MAX_DEPTH) return pos;
        for (ContextMenuModel.MenuItem it : items) {
            if (it.isHidden()) continue;
            if (it.kind == ContextMenuModel.KIND_SEPARATOR) {
                groupId++;
                continue;
            }
            boolean loading = it.kind == ContextMenuModel.KIND_DEFERRED;
            List<ContextMenuModel.MenuItem> inline = loading ? deferred.entries.get(it.id)
                    : it.isDisplayInline() ? it.children : null;
            if (inline != null) {
                if (!loading) groupId++;
                pos = populate(menu, inline, depth + 1, pos);
                if (pos < 0) return -1;
                if (!loading) groupId++;
                continue;
            }
            boolean branch = it.kind == ContextMenuModel.KIND_SUBMENU;
            MenuItem row = pos < menu.size() ? menu.getItem(pos) : null;
            if (row != null && (row.hasSubMenu() != branch || row.getGroupId() != groupId
                    || (branch && row.getItemId() != it.id))) return -1;
            if (row == null) {
                row = branch ? menu.addSubMenu(groupId, it.id, Menu.NONE, it.title).getItem()
                        : menu.add(groupId, ~pos, Menu.NONE, it.title);
            }
            pos++;
            boolean enabled = !loading && !it.isDisabled();
            if (row.isEnabled() != enabled) row.setEnabled(enabled);
            CharSequence label = loading ? "Loading…" : title(it);
            if (!label.equals(row.getTitle())) row.setTitle(label);
            boolean checked = it.state == ContextMenuModel.STATE_ON;
            if (row.isCheckable() != checked || row.isChecked() != checked) row.setCheckable(checked).setChecked(checked);
            MenuCustomizationHelper.applyMenuItemIcon(context, row, it, destructiveArgb);
            hasIcons |= it.icon != null && !it.icon.isEmpty();
            if (branch) {
                int group = groupId;
                if (!bind(row.getSubMenu(), it.children, depth + 1)) return -1;
                groupId = group;
            } else if (loading) {
                unresolved.add(it.id);
            } else {
                actions.put(row, it);
                // MenuBuilder closes a collapsible row only if invoke() or expandActionView()
                // succeeds. Veto expansion and let the click listener decide on each invocation.
                if (it.keepsMenuPresented() && row.getActionView() == null) {
                    row.setShowAsAction(MenuItem.SHOW_AS_ACTION_COLLAPSE_ACTION_VIEW);
                    row.setActionView(new View(context)).setOnActionExpandListener(COLLAPSED);
                }
            }
        }
        return pos;
    }

    private CharSequence title(ContextMenuModel.MenuItem it) {
        String raw = it.state == ContextMenuModel.STATE_MIXED ? "− " + it.title : it.title;
        if (!it.isDestructive()) return raw;
        SpannableString span = new SpannableString(raw);
        span.setSpan(new ForegroundColorSpan(destructiveArgb), 0, span.length(), 0);
        return span;
    }

    private static final MenuItem.OnActionExpandListener COLLAPSED = new MenuItem.OnActionExpandListener() {
        @Override public boolean onMenuItemActionExpand(MenuItem item) { return false; }
        @Override public boolean onMenuItemActionCollapse(MenuItem item) { return false; }
    };
}
