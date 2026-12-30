package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.content.Context;
import android.os.Build;
import android.os.Looper;
import android.view.Menu;
import android.view.View;
import android.view.WindowManager;
import android.view.inspector.WindowInspector;
import android.widget.FrameLayout;
import android.widget.ListView;
import android.widget.PopupMenu;

import io.github.nativeview.android.ControlAppearance;
import io.github.nativeview.android.FakeFrameHost;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.context_menu.generated.NvContextMenuTables.ContextMenu;
import io.github.nativeview.modules.context_menu.generated.NvContextMenuTables.ContextMenu.Event;

import org.robolectric.RuntimeEnvironment;
import org.robolectric.shadow.api.Shadow;
import org.robolectric.shadows.ShadowPopupMenu;
import org.robolectric.shadows.ShadowWindowManagerImpl;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.stream.Collectors;

/** Shared Robolectric fixture for context-menu popup session tests. */
abstract class PopupSessionFixture {
    final FakeFrameHost host = new FakeFrameHost();
    View reaction;
    final NvContextMenuAndroidComponent component =
            new NvContextMenuAndroidComponent(id -> id == 77 ? reaction : null);
    final TestScene scene = new TestScene(8, 1, 1).node(2, 1, 0, 0, 160, 48);
    final PackedTable menu = scene.table(ContextMenu.KEY, ContextMenu.WORDS, false);
    final PackedTable visual = scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false);
    FrameLayout root;
    FrameLayout container;
    NvSceneRenderer renderer;
    int baseWindows;
    Runnable onAttach;

    final void mount(int depth, boolean applicationContext) {
        mount(depth, applicationContext, 0);
    }

    final void mount(int depth, boolean applicationContext, int flags) {
        root = ControlAppearance.attachedRoot();
        Context context = applicationContext ? RuntimeEnvironment.getApplication() : root.getContext();
        container = new FrameLayout(context) {
            @Override protected void onAttachedToWindow() {
                super.onAttachedToWindow();
                if (onAttach != null) onAttach.run();
            }
        };
        root.addView(container);
        renderer = new NvSceneRenderer(context, container, 1f);
        renderer.registerComponent(component);
        host.getResources().put(1, ContextMenuModelTest.nestedSpec(depth, flags, 7));
        host.getResourceKinds().put(1, ContextMenu.SPEC_RESOURCE_KIND);
        menu.set(2, ContextMenu.SPEC, 1);
        scene.primary(2, 0);
        apply(false);
        baseWindows = windows();
    }

    final void apply(boolean dark) {
        scene.setFrameId(scene.getFrameId() + 1);
        visual.set(2, NvTables.Visual.COLOR_SCHEME,
                dark ? NvTables.Values.ColorSchemeHint.DARK : NvTables.Values.ColorSchemeHint.LIGHT);
        renderer.apply(scene.reader(), host);
    }

    final View anchor() { return renderer.viewOf(scene.id(2)); }
    final PopupMenu popup() { return ShadowPopupMenu.getLatestPopupMenu(); }

    final List<View> windowViews() {
        shadowOf(Looper.getMainLooper()).runToEndOfTasks();
        if (Build.VERSION.SDK_INT >= 29) return WindowInspector.getGlobalWindowViews();
        ShadowWindowManagerImpl manager = Shadow.extract(root.getContext().getSystemService(WindowManager.class));
        return manager.getViews();
    }

    final int windows() { return windowViews().size(); }

    // Exercise MenuPopup's actual item click and subsequent platform dismissal.
    final View row(String title) {
        ArrayList<View> matches = new ArrayList<>();
        for (View window : windowViews()) window.findViewsWithText(matches, title, View.FIND_VIEWS_WITH_TEXT);
        assertEquals(title, 1, matches.size());
        View row = matches.get(0);
        while (!(row.getParent() instanceof ListView)) row = (View) row.getParent();
        return row;
    }

    final void tap(String title) {
        View row = row(title);
        ListView list = (ListView) row.getParent();
        int position = list.getPositionForView(row);
        assertTrue(list.performItemClick(row, position, list.getItemIdAtPosition(position)));
    }

    final void assertEvents(Integer... expected) {
        assertEquals(Arrays.asList(expected), host.getRings().stream()
                .map(r -> r.event(0)).collect(Collectors.toList()));
    }

    final void openSubmenus(int depth) {
        Menu current = popup().getMenu();
        for (int i = 0; i < depth; i++) {
            Menu child = current.getItem(0).getSubMenu();
            assertTrue(current.performIdentifierAction(current.getItem(0).getItemId(), 0));
            assertEquals(baseWindows + 1, windows());
            current = child;
        }
        assertEquals("Archive", current.getItem(0).getTitle());
    }

    final void dismiss() {
        menu.set(2, ContextMenu.DISMISS_REVISION, 1);
        apply(true);
    }

    final void resolve(boolean dark) { resolve(7, dark); }

    final void resolve(int id, boolean dark) {
        host.getResources().put(id, ContextMenuModelTest.resolvedAction(id));
        host.getResourceKinds().put(id, ContextMenu.DEFERRED_RESOLUTION_RESOURCE_KIND);
        menu.set(2, ContextMenu.DEFERRED_RESOLUTION, id);
        apply(dark);
    }

    final void replaceSpec(int depth, int... deferredIds) {
        host.getResources().put(2, ContextMenuModelTest.nestedSpec(depth, 0, deferredIds));
        host.getResourceKinds().put(2, ContextMenu.SPEC_RESOURCE_KIND);
        menu.set(2, ContextMenu.SPEC, 2);
    }

    final void assertRequests(Integer... ids) {
        assertEquals(Arrays.asList(ids), host.getRings().stream()
                .filter(r -> r.event(0) == Event.DEFERRED_REQUEST)
                .map(r -> r.payloadU32(0, 0)).collect(Collectors.toList()));
    }
}
