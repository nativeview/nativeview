package io.github.nativeview.modules.context_menu;

import android.content.Context;
import android.content.res.Configuration;
import android.os.Build;
import android.text.SpannableString;
import android.text.style.ForegroundColorSpan;
import android.view.Menu;
import android.view.SubMenu;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.PopupMenu;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.context_menu.generated.NvContextMenuTables;

import java.nio.ByteBuffer;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * Pluggable Android Views {@link NvAndroidNativeViewComponent} for {@code nv.context_menu}:
 * mounts a child-hosting {@link FrameLayout} with long-press and right-click context listeners
 * presenting a native {@link PopupMenu} supporting nested {@link SubMenu}s, check states,
 * destructive red styling, disabled items, and live deferred item resolution.
 */
public final class NvContextMenuAndroidComponent implements NvAndroidNativeViewComponent {
    private final Map<Integer, NodeState> states = new HashMap<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();

    @Override
    public Key64 tableKey() {
        return NvContextMenuTables.ContextMenu.KEY;
    }

    @Override
    public ViewGroup childContainer(View view) {
        return view instanceof FrameLayout ? (FrameLayout) view : null;
    }

    @Override
    public View mount(
            Context context,
            int nodeId,
            int subtag,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density) {
        final FrameLayout container = new FrameLayout(context);
        final NodeState state = new NodeState(container, nodeId, host);
        states.put(nodeId, state);

        container.setLongClickable(true);
        container.setOnLongClickListener(v -> {
            showPopupMenu(state);
            return true;
        });
        if (Build.VERSION.SDK_INT >= 23) {
            container.setOnContextClickListener(v -> {
                showPopupMenu(state);
                return true;
            });
        }

        sync(container, nodeId, scene, table, host, density, true);
        return container;
    }

    @Override
    public void sync(
            View view,
            int nodeId,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean full) {
        final NodeState st = states.get(nodeId);
        if (st == null || st.view != view) return;
        st.host = host;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final ContextMenuModel model = ContextMenuModel.decode(scene, table, nodeIndex);
        if (model == null) return;

        tables.bind(scene);
        st.effectiveDisabled = model.disabled() || SceneSemantics.disabled(scene, tables, nodeIndex);

        final int specRes = model.specResourceId();
        if (!st.specLoaded || specRes != st.lastSpecRes || (specRes != 0 && scene.isResourceDirty(specRes))) {
            st.lastSpecRes = specRes;
            st.specLoaded = true;
            ContextMenuModel.Spec decoded = ContextMenuModel.Spec.EMPTY;
            if (specRes != 0 && host != null) {
                final ByteBuffer bytes = host.resource(specRes);
                if (bytes != null && NvContextMenuTables.ContextMenu.SPEC_RESOURCE_KIND.equals(host.resourceKind())) {
                    final ContextMenuModel.Spec parsed = ContextMenuModel.decodeSpec(bytes);
                    if (parsed != null) decoded = parsed;
                }
            }
            st.spec = decoded;
        }

        final int defRes = model.deferredResourceId();
        if (!st.defLoaded || defRes != st.lastDefRes || (defRes != 0 && scene.isResourceDirty(defRes))) {
            st.lastDefRes = defRes;
            st.defLoaded = true;
            ContextMenuModel.Deferred decoded = ContextMenuModel.Deferred.EMPTY;
            if (defRes != 0 && host != null) {
                final ByteBuffer bytes = host.resource(defRes);
                if (bytes != null
                        && NvContextMenuTables.ContextMenu.DEFERRED_RESOLUTION_RESOURCE_KIND.equals(
                                host.resourceKind())) {
                    final ContextMenuModel.Deferred parsed = ContextMenuModel.decodeDeferred(bytes);
                    if (parsed != null) decoded = parsed;
                }
            }
            st.deferred = decoded;
            if (st.activePopup != null) {
                rebuildMenu(st, st.activePopup.getMenu(), false);
            }
        }
    }

    @Override
    public void onDirtyResource(
            int resourceId, SceneReader scene, TableReader table, FrameHost host, float density) {
        if (resourceId == 0) return;
        for (Map.Entry<Integer, NodeState> e : states.entrySet()) {
            final NodeState st = e.getValue();
            if (st.lastSpecRes == resourceId) st.specLoaded = false;
            if (st.lastDefRes == resourceId) st.defLoaded = false;
            if (!st.specLoaded || !st.defLoaded) {
                sync(st.view, e.getKey(), scene, table, host, density, false);
            }
        }
    }

    @Override
    public void unmount(View view, int nodeId) {
        final NodeState st = states.remove(nodeId);
        if (st != null) st.detach();
    }

    @Override
    public void clear() {
        for (NodeState st : states.values()) st.detach();
        states.clear();
    }

    private void showPopupMenu(NodeState st) {
        if (st.effectiveDisabled || st.spec.items.isEmpty()) return;
        if (st.activePopup != null) {
            st.activePopup.dismiss();
            st.activePopup = null;
        }
        final PopupMenu popup = new PopupMenu(st.view.getContext(), st.view);
        st.activePopup = popup;
        st.cmdToItem.clear();
        dispatchEvent(st, NvContextMenuTables.ContextMenu.Event.WILL_OPEN, 0);
        rebuildMenu(st, popup.getMenu(), true);
        popup.setOnMenuItemClickListener(item -> {
            final Integer actionId = st.cmdToItem.get(item.getItemId());
            if (actionId != null) {
                dispatchEvent(st, NvContextMenuTables.ContextMenu.Event.ACTION, actionId);
                return true;
            }
            return false;
        });
        popup.setOnDismissListener(p -> {
            if (st.activePopup == p) st.activePopup = null;
            dispatchEvent(st, NvContextMenuTables.ContextMenu.Event.WILL_CLOSE, 0);
            dispatchEvent(st, NvContextMenuTables.ContextMenu.Event.DID_CLOSE, 0);
        });
        popup.show();
        dispatchEvent(st, NvContextMenuTables.ContextMenu.Event.DID_OPEN, 0);
    }

    private void rebuildMenu(NodeState st, Menu menu, boolean emitDeferred) {
        menu.clear();
        st.cmdToItem.clear();
        final boolean dark = isDark(st.view.getContext());
        final int destructiveArgb = Rgba.toArgb(ContextMenuModel.destructiveRgba(dark));
        final int[] nextCmd = new int[] {1000};
        final int[] groupId = new int[] {1};
        populateMenu(st, menu, st.spec.items, destructiveArgb, nextCmd, groupId, emitDeferred, 0, new HashSet<>());
        if (Build.VERSION.SDK_INT >= 28) {
            menu.setGroupDividerEnabled(true);
        }
    }

    private void populateMenu(
            NodeState st,
            Menu menu,
            List<ContextMenuModel.MenuItem> items,
            int destructiveArgb,
            int[] nextCmd,
            int[] groupId,
            boolean emitDeferred,
            int depth,
            Set<Integer> visited) {
        if (depth > ContextMenuModel.MAX_DEPTH) return;
        for (ContextMenuModel.MenuItem it : items) {
            if (it.kind == ContextMenuModel.KIND_SEPARATOR) {
                groupId[0]++;
            } else if (it.kind == ContextMenuModel.KIND_DEFERRED) {
                if (visited.contains(it.id)) continue;
                final List<ContextMenuModel.MenuItem> resolved = st.deferred.entries.get(it.id);
                if (resolved != null) {
                    visited.add(it.id);
                    populateMenu(st, menu, resolved, destructiveArgb, nextCmd, groupId, false, depth + 1, visited);
                    visited.remove(it.id);
                } else {
                    final android.view.MenuItem loading = menu.add(groupId[0], Menu.NONE, Menu.NONE, "Loading\u2026");
                    loading.setEnabled(false);
                    if (emitDeferred) {
                        dispatchEvent(st, NvContextMenuTables.ContextMenu.Event.DEFERRED_REQUEST, it.id);
                    }
                }
            } else if (it.kind == ContextMenuModel.KIND_ACTION) {
                if (it.isHidden()) continue;
                final int cmd = nextCmd[0]++;
                st.cmdToItem.put(cmd, it.id);
                final String raw = it.state == ContextMenuModel.STATE_MIXED ? "\u2212 " + it.title : it.title;
                final CharSequence styled;
                if (it.isDestructive()) {
                    final SpannableString span = new SpannableString(raw);
                    span.setSpan(new ForegroundColorSpan(destructiveArgb), 0, span.length(), 0);
                    styled = span;
                } else {
                    styled = raw;
                }
                final android.view.MenuItem mi = menu.add(groupId[0], cmd, Menu.NONE, styled);
                mi.setEnabled(!it.isDisabled());
                if (it.state == ContextMenuModel.STATE_ON) {
                    mi.setCheckable(true);
                    mi.setChecked(true);
                }
            } else if (it.kind == ContextMenuModel.KIND_SUBMENU) {
                if (it.isDisplayInline()) {
                    groupId[0]++;
                    populateMenu(st, menu, it.children, destructiveArgb, nextCmd, groupId, emitDeferred, depth + 1, visited);
                    groupId[0]++;
                } else {
                    final SubMenu sub = menu.addSubMenu(groupId[0], Menu.NONE, Menu.NONE, it.title);
                    populateMenu(st, sub, it.children, destructiveArgb, nextCmd, groupId, emitDeferred, depth + 1, visited);
                }
            }
        }
    }

    private static boolean isDark(Context ctx) {
        if (ctx != null && ctx.getResources() != null && ctx.getResources().getConfiguration() != null) {
            return (ctx.getResources().getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK)
                    == Configuration.UI_MODE_NIGHT_YES;
        }
        return false;
    }

    private static void dispatchEvent(NodeState st, int eventId, int p0) {
        if (st.host == null) return;
        st.host.send(r -> r.tableEvent(
                NvContextMenuTables.ContextMenu.KEY,
                eventId,
                st.nodeId,
                System.nanoTime() / 1000L,
                0,
                p0,
                0,
                0,
                0,
                0,
                0,
                null));
    }

    private static final class NodeState {
        final FrameLayout view;
        final int nodeId;
        FrameHost host;
        ContextMenuModel.Spec spec = ContextMenuModel.Spec.EMPTY;
        ContextMenuModel.Deferred deferred = ContextMenuModel.Deferred.EMPTY;
        int lastSpecRes;
        int lastDefRes;
        boolean specLoaded;
        boolean defLoaded;
        boolean effectiveDisabled;
        PopupMenu activePopup;
        final Map<Integer, Integer> cmdToItem = new HashMap<>();

        NodeState(FrameLayout view, int nodeId, FrameHost host) {
            this.view = view;
            this.nodeId = nodeId;
            this.host = host;
        }

        void detach() {
            if (activePopup != null) {
                activePopup.dismiss();
                activePopup = null;
            }
            view.setOnLongClickListener(null);
            if (Build.VERSION.SDK_INT >= 23) {
                view.setOnContextClickListener(null);
            }
            host = null;
        }
    }
}
