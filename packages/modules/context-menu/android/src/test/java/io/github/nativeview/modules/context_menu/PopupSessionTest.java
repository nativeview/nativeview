package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotSame;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.content.Context;
import android.os.Looper;
import android.view.Menu;
import android.view.View;
import android.view.inspector.WindowInspector;
import android.widget.FrameLayout;
import android.widget.PopupMenu;

import io.github.nativeview.android.ControlAppearance;
import io.github.nativeview.android.FakeFrameHost;
import io.github.nativeview.android.NvSceneRenderer;
import io.github.nativeview.android.TestScene;
import io.github.nativeview.host.PackedTable;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.context_menu.generated.NvContextMenuTables.ContextMenu;
import io.github.nativeview.modules.context_menu.generated.NvContextMenuTables.ContextMenu.Event;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.shadows.ShadowPopupMenu;
import org.robolectric.util.ReflectionHelpers;

import java.util.Arrays;
import java.util.List;
import java.util.stream.Collectors;

/** Count real windows, including child popups that take over the root menu on phones. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, qualifiers = "w360dp-h800dp-notnight")
public final class PopupSessionTest {
    private final FakeFrameHost host = new FakeFrameHost();
    private final NvContextMenuAndroidComponent component = new NvContextMenuAndroidComponent();
    private final TestScene scene = new TestScene(8, 1, 1).node(2, 1, 0, 0, 160, 48);
    private final PackedTable menu = scene.table(ContextMenu.KEY, ContextMenu.WORDS, false);
    private final PackedTable visual = scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false);
    private FrameLayout root;
    private FrameLayout container;
    private NvSceneRenderer renderer;
    private int baseWindows;
    private Runnable onAttach;

    private void mount(int depth, boolean applicationContext) {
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
        host.getResources().put(1, ContextMenuModelTest.nestedSpec(depth));
        host.getResourceKinds().put(1, ContextMenu.SPEC_RESOURCE_KIND);
        menu.set(2, ContextMenu.SPEC, 1);
        scene.primary(2, 0);
        apply(false);
        baseWindows = windows();
    }

    private void apply(boolean dark) {
        scene.setFrameId(scene.getFrameId() + 1);
        visual.set(2, NvTables.Visual.COLOR_SCHEME,
                dark ? NvTables.Values.ColorSchemeHint.DARK : NvTables.Values.ColorSchemeHint.LIGHT);
        renderer.apply(scene.reader(), host);
    }

    private View anchor() { return renderer.viewOf(scene.id(2)); }
    private PopupMenu popup() { return ShadowPopupMenu.getLatestPopupMenu(); }

    private static int windows() {
        shadowOf(Looper.getMainLooper()).runToEndOfTasks();
        return WindowInspector.getGlobalWindowViews().size();
    }

    private void assertEvents(Integer... expected) {
        assertEquals(Arrays.asList(expected), host.getRings().stream()
                .map(r -> r.event(0)).collect(Collectors.toList()));
    }

    private void openSubmenus(int depth) {
        Menu current = popup().getMenu();
        for (int i = 0; i < depth; i++) {
            Menu child = current.getItem(0).getSubMenu();
            assertTrue(current.performIdentifierAction(current.getItem(0).getItemId(), 0));
            assertEquals(baseWindows + 1, windows());
            current = child;
        }
        assertEquals("Archive", current.getItem(0).getTitle());
    }

    private void dismiss() {
        menu.set(2, ContextMenu.DISMISS_REVISION, 1);
        apply(true);
    }

    @Test public void flipReplacesTheVisibleSubmenuWithoutLeavingItsWindowBehind() {
        mount(1, false);
        anchor().performLongClick();
        openSubmenus(1);
        apply(true);
        assertEquals("only the new root should remain", baseWindows + 1, windows());
        ControlAppearance.assertTheme(ReflectionHelpers.getField(popup(), "mContext"), true);
        assertEvents(Event.WILL_OPEN, Event.DID_OPEN, Event.DEFERRED_REQUEST);
        popup().dismiss();
        assertEquals(baseWindows, windows());
        assertEvents(Event.WILL_OPEN, Event.DID_OPEN, Event.DEFERRED_REQUEST, Event.WILL_CLOSE, Event.DID_CLOSE);
    }

    @Test public void programmaticDismissClosesEvenTheDeepestVisibleSubmenu() {
        mount(2, false);
        anchor().performLongClick();
        openSubmenus(2);
        dismiss();
        assertEvents(Event.WILL_OPEN, Event.DID_OPEN, Event.DEFERRED_REQUEST, Event.WILL_CLOSE, Event.DID_CLOSE);
        assertEquals("no menu windows after DID_CLOSE", baseWindows, windows());
    }

    private void resolve(boolean dark) {
        host.getResources().put(2, ContextMenuModelTest.resolvedAction());
        host.getResourceKinds().put(2, ContextMenu.DEFERRED_RESOLUTION_RESOURCE_KIND);
        menu.set(2, ContextMenu.DEFERRED_RESOLUTION, 2);
        apply(dark);
    }

    @Test public void deferredRebuildDoesNotLoseOwnershipOfTheVisibleSubmenu() {
        mount(2, false);
        anchor().performLongClick();
        openSubmenus(2);
        resolve(false);
        apply(true);
        assertEquals(baseWindows + 1, windows());
        assertEquals("Save", popup().getMenu().getItem(1).getTitle());
        dismiss();
        assertEquals(baseWindows, windows());
    }

    @Test public void flipDuringDidOpenStillResolvesTheDeferredRowExactlyOnce() {
        mount(0, false);
        host.setAnswer(r -> {
            if (r.event(0) == Event.DID_OPEN) {
                PopupMenu original = popup();
                apply(true);
                assertNotSame(original, popup());
                assertEquals("Loading…", popup().getMenu().getItem(1).getTitle());
            } else if (r.event(0) == Event.DEFERRED_REQUEST) {
                assertEquals(7, r.payloadU32(0, 0));
                resolve(true);
            }
            return kotlin.Unit.INSTANCE;
        });
        anchor().performLongClick();
        assertEvents(Event.WILL_OPEN, Event.DID_OPEN, Event.DEFERRED_REQUEST);
        assertEquals("Save", popup().getMenu().getItem(1).getTitle());
        popup().dismiss();
    }

    @Test public void reopeningDuringDidOpenDoesNotInheritTheOldRequest() {
        mount(0, false);
        host.setAnswer(r -> {
            if (r.event(0) == Event.DID_OPEN) {
                host.setAnswer(null);
                dismiss();
                anchor().performLongClick();
            }
            return kotlin.Unit.INSTANCE;
        });
        anchor().performLongClick();
        assertEvents(Event.WILL_OPEN, Event.DID_OPEN, Event.WILL_CLOSE, Event.DID_CLOSE,
                Event.WILL_OPEN, Event.DID_OPEN, Event.DEFERRED_REQUEST);
        popup().dismiss();
    }

    private void reparent(boolean cancel) {
        mount(0, true);
        anchor().performLongClick();
        PopupMenu first = popup();
        assertEquals(baseWindows + 1, windows());
        root.removeView(container);
        onAttach = () -> {
            assertFalse(anchor().isAttachedToWindow());
            assertNull(anchor().getWindowToken());
            // Robolectric can accept a null token. Check the attempted presentation itself.
            List<View> before = WindowInspector.getGlobalWindowViews();
            apply(true);
            assertTrue("no window can be added without an anchor token",
                    before.containsAll(WindowInspector.getGlobalWindowViews()));
            if (cancel) dismiss();
            else {
                apply(false);
                resolve(true);
            }
        };
        root.addView(container);
        assertTrue(anchor().isAttachedToWindow());
        assertEquals(baseWindows + (cancel ? 0 : 1), windows());
        if (!cancel) {
            assertNotSame(first, popup());
            assertEquals("Save", popup().getMenu().getItem(1).getTitle());
            ControlAppearance.assertTheme(ReflectionHelpers.getField(popup(), "mContext"), true);
            assertEvents(Event.WILL_OPEN, Event.DID_OPEN, Event.DEFERRED_REQUEST);
            popup().dismiss();
        }
        assertEquals(baseWindows, windows());
        assertEvents(Event.WILL_OPEN, Event.DID_OPEN, Event.DEFERRED_REQUEST, Event.WILL_CLOSE, Event.DID_CLOSE);
    }

    @Test public void applicationContextWaitsForTheReparentedAnchorToken() { reparent(false); }
    @Test public void dismissalBeforeChildAttachmentCancelsPresentation() { reparent(true); }
}
