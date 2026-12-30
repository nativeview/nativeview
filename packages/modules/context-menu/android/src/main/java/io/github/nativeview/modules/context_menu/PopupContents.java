package io.github.nativeview.modules.context_menu;

import android.content.Context;
import android.os.Build;
import android.text.SpannableString;
import android.text.style.ForegroundColorSpan;
import android.view.Menu;
import android.view.SubMenu;

import io.github.nativeview.host.Rgba;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

/** One open session. Rebuilds replace the displayed rows but retain the IDs already requested. */
final class PopupContents {
    private final Context context;
    private final List<ContextMenuModel.MenuItem> actions = new ArrayList<>();
    private final ArrayDeque<Integer> unresolved = new ArrayDeque<>();
    private final Set<Integer> requested = new HashSet<>();
    boolean flushing;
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

    ContextMenuModel.MenuItem action(int command) {
        // Menu.NONE is reserved for submenus and disabled placeholders.
        return command > 0 && command <= actions.size() ? actions.get(command - 1) : null;
    }

    void rebuild(Menu menu, ContextMenuModel.Spec spec, ContextMenuModel.Deferred answers, boolean dark) {
        menu.clear();
        actions.clear();
        unresolved.clear();
        deferred = answers;
        destructiveArgb = Rgba.toArgb(ContextMenuModel.destructiveRgba(dark));
        groupId = 1;
        populate(menu, spec.items, 0);
        if (Build.VERSION.SDK_INT >= 28) menu.setGroupDividerEnabled(true);
    }

    private void populate(Menu menu, List<ContextMenuModel.MenuItem> items, int depth) {
        if (depth > ContextMenuModel.MAX_DEPTH) return;
        for (ContextMenuModel.MenuItem it : items) {
            if (it.kind == ContextMenuModel.KIND_SEPARATOR) {
                groupId++;
            } else if (it.kind == ContextMenuModel.KIND_DEFERRED) {
                final List<ContextMenuModel.MenuItem> resolved = deferred.entries.get(it.id);
                if (resolved != null) {
                    populate(menu, resolved, depth + 1);
                } else {
                    menu.add(groupId, Menu.NONE, Menu.NONE, "Loading\u2026").setEnabled(false);
                    unresolved.add(it.id);
                }
            } else if (it.kind == ContextMenuModel.KIND_ACTION) {
                if (it.isHidden()) continue;
                actions.add(it);
                final String raw = it.state == ContextMenuModel.STATE_MIXED ? "\u2212 " + it.title : it.title;
                final CharSequence styled;
                if (it.isDestructive()) {
                    final SpannableString span = new SpannableString(raw);
                    span.setSpan(new ForegroundColorSpan(destructiveArgb), 0, span.length(), 0);
                    styled = span;
                } else {
                    styled = raw;
                }
                final android.view.MenuItem mi = menu.add(groupId, actions.size(), Menu.NONE, styled);
                mi.setEnabled(!it.isDisabled());
                if (it.state == ContextMenuModel.STATE_ON) {
                    mi.setCheckable(true);
                    mi.setChecked(true);
                }
                MenuCustomizationHelper.applyMenuItemIcon(context, mi, it, destructiveArgb);
            } else if (it.kind == ContextMenuModel.KIND_SUBMENU) {
                if (it.isDisplayInline()) {
                    groupId++;
                    populate(menu, it.children, depth + 1);
                    groupId++;
                } else {
                    final SubMenu sub = menu.addSubMenu(groupId, Menu.NONE, Menu.NONE, it.title);
                    MenuCustomizationHelper.applyMenuItemIcon(context, sub.getItem(), it, destructiveArgb);
                    populate(sub, it.children, depth + 1);
                }
            }
        }
    }
}
