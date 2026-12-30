package io.github.nativeview.modules.context_menu;

import android.content.Context;
import android.graphics.Rect;
import android.os.Build;
import android.text.SpannableString;
import android.text.style.ForegroundColorSpan;
import android.util.DisplayMetrics;
import android.view.Gravity;
import android.view.Menu;
import android.view.SubMenu;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.widget.FrameLayout;
import android.widget.PopupMenu;
import android.widget.PopupWindow;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.android.NvAndroidViewSurface;
import io.github.nativeview.android.NvControlViews;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.context_menu.generated.NvContextMenuTables;

import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.IntFunction;

/**
 * Pluggable Android Views {@link NvAndroidNativeViewComponent} for {@code nv.context_menu}:
 * mounts a child-hosting {@link FrameLayout} with long-press and right-click context listeners
 * presenting a native {@link PopupMenu} supporting nested {@link SubMenu}s, check states,
 * destructive red styling, disabled items, live deferred item resolution, floating
 * {@link ContextMenuModel.MenuAccessory} {@link PopupWindow}s, and programmatic
 * {@code dismiss_revision} dismissal.
 */
public final class NvContextMenuAndroidComponent implements NvAndroidNativeViewComponent {
    private final Map<Integer, NodeState> states = new HashMap<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private final IntFunction<View> nodeViewResolver;

    public NvContextMenuAndroidComponent() {
        this(null);
    }

    /** Optional resolver override for looking up live child views by {@code nodeId} in tests. */
    public NvContextMenuAndroidComponent(IntFunction<View> nodeViewResolver) {
        this.nodeViewResolver = nodeViewResolver;
    }

    @Override
    public Key64 tableKey() {
        return NvContextMenuTables.ContextMenu.KEY;
    }

    // The inherited-style watcher also observes Visual changes below a fixed window scheme.
    @Override public boolean watchesTypography() { return true; }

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
        final NodeState state = new NodeState(container, nodeId, host, density);
        states.put(nodeId, state);

        state.scrub = new MenuScrub(container, new MenuScrub.Accessories() {
            @Override
            public int count() {
                return state.activeAccessories.size();
            }

            @Override
            public View root(int index) {
                final MountedAccessory m = state.activeAccessories.get(index);
                return m.window.isTouchable() ? m.slotContainer : null;
            }

            @Override
            public int nodeIdOf(View view) {
                final NvAndroidViewSurface surface = surfaceOf(container);
                return surface == null ? 0 : surface.nodeIdForNativeView(view);
            }
        });
        container.setOnTouchListener(state.scrub);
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
        if (Float.isFinite(density) && density > 0f) st.density = density;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final ContextMenuModel model = ContextMenuModel.decode(scene, table, nodeIndex);
        if (model == null) return;

        tables.bind(scene);
        final boolean dark = NvControlViews.isDark(scene, tables, nodeIndex, view.getContext());
        final boolean schemeChanged = st.dark != dark;
        st.dark = dark;
        st.effectiveDisabled = model.disabled() || SceneSemantics.disabled(scene, tables, nodeIndex);

        final int dismissRev = model.dismissRevision();
        final boolean dismissBumped = st.dismissRevInitialized && dismissRev != st.lastDismissRevision;
        st.lastDismissRevision = dismissRev;
        st.dismissRevInitialized = true;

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
        boolean deferredChanged = false;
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
            deferredChanged = true;
        }

        if (st.open) {
            if (st.effectiveDisabled || dismissBumped) {
                dismissActivePopup(st, true);
            } else if (st.activePopup == null) {
                // A pending presentation will read the latest scheme and deferred answers.
                return;
            } else if (schemeChanged || (deferredChanged && st.hasSubmenus())) {
                // PopupMenu inflates its surface once. Clearing a tree in place would also lose
                // the visible submenu's presenter. Replace only the window, keeping the session.
                st.removePopup();
                presentPopup(st, false);
            } else if (deferredChanged) {
                rebuildMenu(st, st.activePopup.getMenu());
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

    /** Active accessory popup count for {@code nodeId} (package-private for tests). */
    int activeAccessoryCount(int nodeId) {
        final NodeState st = states.get(nodeId);
        return st != null ? st.activeAccessories.size() : 0;
    }

    /** Active accessory {@link PopupWindow}s for {@code nodeId} (package-private for tests). */
    List<PopupWindow> activeAccessoryWindows(int nodeId) {
        final NodeState st = states.get(nodeId);
        if (st == null) return java.util.Collections.emptyList();
        final List<PopupWindow> out = new ArrayList<>(st.activeAccessories.size());
        for (MountedAccessory m : st.activeAccessories) out.add(m.window);
        return out;
    }

    /** Whether a popup menu is currently active for {@code nodeId} (package-private for tests). */
    boolean isMenuOpen(int nodeId) {
        final NodeState st = states.get(nodeId);
        return st != null && st.open;
    }

    private View resolveAccessoryView(View anchor, int nodeId) {
        if (nodeId == 0) return null;
        if (nodeViewResolver != null) return nodeViewResolver.apply(nodeId);
        final NvAndroidViewSurface surface = surfaceOf(anchor);
        return surface == null ? null : surface.findNativeViewForNodeId(nodeId);
    }

    private static NvAndroidViewSurface surfaceOf(View view) {
        for (ViewParent p = view.getParent(); p != null; p = p.getParent()) {
            if (p instanceof NvAndroidViewSurface) return (NvAndroidViewSurface) p;
        }
        return null;
    }

    private static boolean isAncestorOf(View candidate, View descendant) {
        for (ViewParent p = descendant.getParent(); p != null; p = p.getParent()) {
            if (p == candidate) return true;
        }
        return false;
    }

    private void showAccessories(NodeState st) {
        st.dismissAccessories();
        final List<ContextMenuModel.MenuAccessory> accessories = st.spec.accessories;
        if (accessories.isEmpty() || !st.view.isAttachedToWindow()) return;

        final List<ContextMenuModel.MenuAccessory> valid = new ArrayList<>(accessories.size());
        final List<View> views = new ArrayList<>(accessories.size());
        final List<AccessoryPlacement.Size> sizes = new ArrayList<>(accessories.size());
        final Set<View> seenViews = new HashSet<>();

        for (ContextMenuModel.MenuAccessory acc : accessories) {
            final View v = resolveAccessoryView(st.view, acc.nodeId);
            if (v == null || v == st.view || isAncestorOf(v, st.view) || !seenViews.add(v)) {
                continue;
            }
            float w = v.getWidth();
            float h = v.getHeight();
            if (!(w > 0f && h > 0f)) {
                final int spec = View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED);
                v.measure(spec, spec);
                w = v.getMeasuredWidth();
                h = v.getMeasuredHeight();
            }
            valid.add(acc);
            views.add(v);
            sizes.add(new AccessoryPlacement.Size(w, h));
        }
        if (valid.isEmpty()) return;

        final int[] loc = new int[2];
        st.view.getLocationOnScreen(loc);
        final float anchorW = st.view.getWidth() > 0 ? st.view.getWidth() : 1f;
        final float anchorH = st.view.getHeight() > 0 ? st.view.getHeight() : 1f;
        final AccessoryPlacement.Rect previewRect =
                new AccessoryPlacement.Rect(loc[0], loc[1], anchorW, anchorH);

        final float d = st.density > 0f ? st.density : 1f;
        final float menuW = ContextMenuModel.minWidthDp() * d;
        final float menuH = AccessoryPlacement.estimateMenuHeightDp(st.spec.items, st.spec.title) * d;
        final AccessoryPlacement.Rect menuRect =
                new AccessoryPlacement.Rect(loc[0], loc[1] + anchorH, menuW, menuH);

        final Rect visibleFrame = new Rect();
        st.view.getWindowVisibleDisplayFrame(visibleFrame);
        AccessoryPlacement.Rect viewport;
        if (visibleFrame.width() > 0 && visibleFrame.height() > 0) {
            viewport = new AccessoryPlacement.Rect(
                    visibleFrame.left, visibleFrame.top, visibleFrame.width(), visibleFrame.height());
        } else {
            final DisplayMetrics dm = st.view.getResources() != null
                    ? st.view.getResources().getDisplayMetrics()
                    : null;
            viewport = dm != null && dm.widthPixels > 0 && dm.heightPixels > 0
                    ? new AccessoryPlacement.Rect(0f, 0f, dm.widthPixels, dm.heightPixels)
                    : null;
        }

        final boolean rtl = st.view.getLayoutDirection() == View.LAYOUT_DIRECTION_RTL;
        final List<AccessoryPlacement.Rect> rects = AccessoryPlacement.place(
                valid,
                sizes,
                previewRect,
                menuRect,
                viewport,
                ContextMenuModel.viewportMarginDp(),
                rtl,
                d);

        for (int i = 0; i < valid.size(); i++) {
            final ContextMenuModel.MenuAccessory acc = valid.get(i);
            final View v = views.get(i);
            final AccessoryPlacement.Rect r = rects.get(i);

            final ViewParent rawParent = v.getParent();
            final ViewGroup origParent = rawParent instanceof ViewGroup ? (ViewGroup) rawParent : null;
            final int origIndex = origParent != null ? origParent.indexOfChild(v) : -1;
            final ViewGroup.LayoutParams origLp = v.getLayoutParams();
            final int origVisibility = v.getVisibility();
            final float origAlpha = v.getAlpha();
            final float origTx = v.getTranslationX();
            final float origTy = v.getTranslationY();

            final NvAndroidViewSurface surface = surfaceOf(st.view);
            if (surface != null) surface.setHostedElsewhere(acc.nodeId, true);
            if (origParent != null) {
                origParent.removeView(v);
            }
            v.setVisibility(View.VISIBLE);
            v.setAlpha(1.0f);
            v.setTranslationX(0f);
            v.setTranslationY(0f);

            final int wPx = Math.max(1, Math.round(r.width));
            final int hPx = Math.max(1, Math.round(r.height));
            final FrameLayout slotContainer = new FrameLayout(st.view.getContext());
            slotContainer.addView(
                    v,
                    new FrameLayout.LayoutParams(wPx, hPx));
            final PopupWindow pw = new PopupWindow(slotContainer, wPx, hPx, false);
            pw.setWidth(wPx);
            pw.setHeight(hPx);
            pw.setAnimationStyle(0);
            pw.setTouchable(acc.interactive);
            pw.setOutsideTouchable(false);
            pw.setClippingEnabled(false);
            pw.setElevation(8f * d);
            pw.showAtLocation(st.view, Gravity.NO_GRAVITY, Math.round(r.x), Math.round(r.y));

            final AccessoryPlacement.Rect targetRect =
                    (acc.location == ContextMenuModel.ACCESSORY_LOCATION_PREVIEW && !previewRect.isEmpty())
                            ? previewRect
                            : menuRect;
            final int resolvedEdge = AccessoryPlacement.resolveEdge(
                    acc.edge, targetRect, viewport, ContextMenuModel.viewportMarginDp(), d);
            MenuCustomizationHelper.startAccessoryTransition(slotContainer, acc, resolvedEdge, rtl, d);

            st.activeAccessories.add(new MountedAccessory(
                    surface,
                    acc.nodeId,
                    pw,
                    slotContainer,
                    v,
                    origParent,
                    origIndex,
                    origLp,
                    origVisibility,
                    origAlpha,
                    origTx,
                    origTy));
        }
    }

    private void dismissActivePopup(NodeState st, boolean emitEvents) {
        if (!st.open) return;
        st.endSession();
        if (emitEvents) {
            dispatchEvent(st, NvContextMenuTables.ContextMenu.Event.WILL_CLOSE, 0);
            dispatchEvent(st, NvContextMenuTables.ContextMenu.Event.DID_CLOSE, 0);
        }
    }

    private void showPopupMenu(NodeState st) {
        if (st.effectiveDisabled || st.spec.items.isEmpty() || !st.view.isAttachedToWindow()) return;
        dismissActivePopup(st, false);
        final long session = ++st.sessionId;
        dispatchEvent(st, NvContextMenuTables.ContextMenu.Event.WILL_OPEN, 0);
        if (st.sessionId != session || st.effectiveDisabled || !st.view.isAttachedToWindow()) return;
        st.open = true;
        presentPopup(st, true);
    }

    private void presentPopup(NodeState st, boolean opening) {
        final long session = st.sessionId;
        // A parent can resume rendering before Android attaches its children. View.post queues
        // work on a detached anchor until attachment, when its window token is available.
        if (!st.view.isAttachedToWindow() || st.view.getWindowToken() == null) {
            st.view.post(() -> {
                if (st.open && st.sessionId == session) presentPopup(st, opening);
            });
            return;
        }
        final Context context = NvControlViews.materialContext(st.view.getContext(), st.dark);
        final PopupMenu popup = new PopupMenu(context, st.view);
        if (Build.VERSION.SDK_INT >= 29 && MenuCustomizationHelper.hasAnyIcon(st.spec.items, 0)) {
            popup.setForceShowIcon(true);
        }
        st.activePopup = popup;
        final List<Integer> requests = rebuildMenu(st, popup.getMenu());
        popup.setOnMenuItemClickListener(item -> {
            final Integer actionId = st.cmdToItem.get(item.getItemId());
            if (actionId != null) {
                dispatchEvent(st, NvContextMenuTables.ContextMenu.Event.ACTION, actionId);
                return true;
            }
            return false;
        });
        popup.setOnDismissListener(p -> {
            if (st.activePopup != p) return;
            st.activePopup = null;
            dismissActivePopup(st, true);
        });
        popup.show();
        if (!opening) return;
        showAccessories(st);
        st.scrub.begin(st.host, st.density);
        dispatchEvent(st, NvContextMenuTables.ContextMenu.Event.DID_OPEN, 0);
        // The app may answer at once, which rebuilds the menu: only a finished one may be asked for.
        for (int id : requests) {
            if (!st.open || st.sessionId != session) return;
            dispatchEvent(st, NvContextMenuTables.ContextMenu.Event.DEFERRED_REQUEST, id);
        }
    }

    /** Fills {@code menu}; returns the deferred items it shows a placeholder for. */
    private List<Integer> rebuildMenu(NodeState st, Menu menu) {
        menu.clear();
        st.cmdToItem.clear();
        final int destructiveArgb = Rgba.toArgb(ContextMenuModel.destructiveRgba(st.dark));
        final int[] nextCmd = new int[] {1000};
        final int[] groupId = new int[] {1};
        final List<Integer> unresolved = new ArrayList<>();
        populateMenu(st, menu, st.spec.items, destructiveArgb, nextCmd, groupId, unresolved, 0, new HashSet<>());
        if (Build.VERSION.SDK_INT >= 28) {
            menu.setGroupDividerEnabled(true);
        }
        return unresolved;
    }

    private void populateMenu(
            NodeState st,
            Menu menu,
            List<ContextMenuModel.MenuItem> items,
            int destructiveArgb,
            int[] nextCmd,
            int[] groupId,
            List<Integer> unresolved,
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
                    populateMenu(st, menu, resolved, destructiveArgb, nextCmd, groupId, unresolved, depth + 1, visited);
                    visited.remove(it.id);
                } else {
                    final android.view.MenuItem loading = menu.add(groupId[0], Menu.NONE, Menu.NONE, "Loading\u2026");
                    loading.setEnabled(false);
                    unresolved.add(it.id);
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
                MenuCustomizationHelper.applyMenuItemIcon(st.view.getContext(), mi, it, destructiveArgb);
            } else if (it.kind == ContextMenuModel.KIND_SUBMENU) {
                if (it.isDisplayInline()) {
                    groupId[0]++;
                    populateMenu(st, menu, it.children, destructiveArgb, nextCmd, groupId, unresolved, depth + 1, visited);
                    groupId[0]++;
                } else {
                    final SubMenu sub = menu.addSubMenu(groupId[0], Menu.NONE, Menu.NONE, it.title);
                    MenuCustomizationHelper.applyMenuItemIcon(st.view.getContext(), sub.getItem(), it, destructiveArgb);
                    populateMenu(st, sub, it.children, destructiveArgb, nextCmd, groupId, unresolved, depth + 1, visited);
                }
            }
        }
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
        float density;
        ContextMenuModel.Spec spec = ContextMenuModel.Spec.EMPTY;
        ContextMenuModel.Deferred deferred = ContextMenuModel.Deferred.EMPTY;
        int lastSpecRes;
        int lastDefRes;
        int lastDismissRevision;
        boolean specLoaded;
        boolean defLoaded;
        boolean dismissRevInitialized;
        boolean effectiveDisabled;
        boolean dark;
        long sessionId;
        boolean open;
        PopupMenu activePopup;
        MenuScrub scrub;
        final List<MountedAccessory> activeAccessories = new ArrayList<>();
        final Map<Integer, Integer> cmdToItem = new HashMap<>();

        NodeState(FrameLayout view, int nodeId, FrameHost host, float density) {
            this.view = view;
            this.nodeId = nodeId;
            this.host = host;
            this.density = (Float.isFinite(density) && density > 0f) ? density : 1f;
        }

        /** Ends a running scrub and puts the accessories back. */
        void dismissAccessories() {
            scrub.cancel();
            for (int i = activeAccessories.size() - 1; i >= 0; i--) {
                activeAccessories.get(i).restore();
            }
            activeAccessories.clear();
        }

        boolean hasSubmenus() {
            final Menu menu = activePopup.getMenu();
            for (int i = 0; i < menu.size(); i++) {
                if (menu.getItem(i).hasSubMenu()) return true;
            }
            return false;
        }

        // On phones each submenu replaces its parent's window and takes over dismissal.
        private static void closeMenus(Menu menu) {
            for (int i = 0; i < menu.size(); i++) {
                SubMenu child = menu.getItem(i).getSubMenu();
                if (child != null) closeMenus(child);
            }
            menu.close();
        }

        void removePopup() {
            final PopupMenu popup = activePopup;
            activePopup = null;
            popup.setOnMenuItemClickListener(null);
            popup.setOnDismissListener(null);
            closeMenus(popup.getMenu());
            popup.dismiss();
        }

        void endSession() {
            open = false;
            if (activePopup != null) removePopup();
            dismissAccessories();
        }

        void detach() {
            ++sessionId;
            endSession();
            view.setOnTouchListener(null);
            view.setOnLongClickListener(null);
            if (Build.VERSION.SDK_INT >= 23) {
                view.setOnContextClickListener(null);
            }
            host = null;
        }
    }
}
