package io.github.nativeview.modules.context_menu;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotSame;
import static org.junit.Assert.assertSame;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.content.Context;
import android.graphics.Rect;
import android.view.KeyEvent;
import android.view.MotionEvent;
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

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.GraphicsMode;
import org.robolectric.shadow.api.Shadow;
import org.robolectric.shadows.ShadowPopupMenu;
import org.robolectric.shadows.ShadowWindowManagerImpl;
import org.robolectric.util.ReflectionHelpers;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.stream.Collectors;

/** Count real windows, including child popups that take over the root menu on phones. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 34, qualifiers = "w360dp-h800dp-notnight")
public final class PopupSessionTest {
    private final FakeFrameHost host = new FakeFrameHost();
    private View reaction;
    private final NvContextMenuAndroidComponent component = new NvContextMenuAndroidComponent(id -> id == 77 ? reaction : null);
    private final TestScene scene = new TestScene(8, 1, 1).node(2, 1, 0, 0, 160, 48);
    private final PackedTable menu = scene.table(ContextMenu.KEY, ContextMenu.WORDS, false);
    private final PackedTable visual = scene.table(NvTables.Visual.KEY, NvTables.Visual.WORDS, false);
    private FrameLayout root;
    private FrameLayout container;
    private NvSceneRenderer renderer;
    private int baseWindows;
    private Runnable onAttach;

    private void mount(int depth, boolean applicationContext) {
        mount(depth, applicationContext, 0);
    }

    private void mount(int depth, boolean applicationContext, int flags) {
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

    private void apply(boolean dark) {
        scene.setFrameId(scene.getFrameId() + 1);
        visual.set(2, NvTables.Visual.COLOR_SCHEME,
                dark ? NvTables.Values.ColorSchemeHint.DARK : NvTables.Values.ColorSchemeHint.LIGHT);
        renderer.apply(scene.reader(), host);
    }

    private View anchor() { return renderer.viewOf(scene.id(2)); }
    private PopupMenu popup() { return ShadowPopupMenu.getLatestPopupMenu(); }

    private List<View> windowViews() {
        shadowOf(Looper.getMainLooper()).runToEndOfTasks();
        if (Build.VERSION.SDK_INT >= 29) return WindowInspector.getGlobalWindowViews();
        ShadowWindowManagerImpl manager = Shadow.extract(root.getContext().getSystemService(WindowManager.class));
        return manager.getViews();
    }

    private int windows() { return windowViews().size(); }

    // Exercise MenuPopup's actual item click and subsequent platform dismissal.
    private View row(String title) {
        ArrayList<View> matches = new ArrayList<>();
        for (View window : windowViews()) window.findViewsWithText(matches, title, View.FIND_VIEWS_WITH_TEXT);
        assertEquals(title, 1, matches.size());
        View row = matches.get(0);
        while (!(row.getParent() instanceof ListView)) row = (View) row.getParent();
        return row;
    }

    private void tap(String title) {
        View row = row(title);
        ListView list = (ListView) row.getParent();
        int position = list.getPositionForView(row);
        assertTrue(list.performItemClick(row, position, list.getItemIdAtPosition(position)));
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

    private void resolve(boolean dark) { resolve(7, dark); }

    private void resolve(int id, boolean dark) {
        host.getResources().put(id, ContextMenuModelTest.resolvedAction(id));
        host.getResourceKinds().put(id, ContextMenu.DEFERRED_RESOLUTION_RESOURCE_KIND);
        menu.set(2, ContextMenu.DEFERRED_RESOLUTION, id);
        apply(dark);
    }

    @Test @Config(sdk = {28, 29, 34, 35}, qualifiers = "w512dp-h900dp-mdpi")
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    public void liveAnswerGetsTheSameWidthAsAFreshPresentation() {
        checkAnswerWidth(false);
    }

    @Test @Config(sdk = {28, 29, 34, 35}, qualifiers = "w512dp-h900dp-mdpi")
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    public void liveAnswerGetsTheSameWidthInsideAnOpenSubmenu() {
        checkAnswerWidth(true);
    }

    @Test @Config(sdk = 24, qualifiers = "w512dp-h900dp-mdpi")
    public void liveAnswerWidthOnNougat() {
        checkAnswerWidth(true);
    }

    private void checkAnswerWidth(boolean inside) {
        mount(1, false);
        if (inside) {
            replaceSpec(1, 8, 7);
            apply(false);
        }
        anchor().performLongClick();
        if (inside) openSubmenus(1);
        View placeholder = row("Loading…");
        View list = (View) placeholder.getParent();
        int narrow = placeholder.getWidth();
        // Native font measurement starts at API 26. The legacy Robolectric paint assigns
        // a single pixel to each character, so Nougat needs a longer fixture.
        String title = Build.VERSION.SDK_INT < 26 ? "W".repeat(212) : "Move to shared workspace";
        host.getResources().put(7, ContextMenuModelTest.resolvedAction(inside ? 8 : 7, title));
        host.getResourceKinds().put(7, ContextMenu.DEFERRED_RESOLUTION_RESOURCE_KIND);
        menu.set(2, ContextMenu.DEFERRED_RESOLUTION, 7);
        apply(false);
        View resolved = row(title);
        assertSame("resize the same list", list, resolved.getParent());
        int live = resolved.getWidth();
        assertEquals(baseWindows + 1, windows());
        if (inside) assertRequests(8, 7);
        else assertRequests(7);
        tap(title);
        assertEquals(baseWindows, windows());
        anchor().performLongClick();
        if (inside) openSubmenus(1);
        int fresh = row(title).getWidth();
        assertTrue("narrow=" + narrow + ", fresh=" + fresh, fresh > narrow);
        assertEquals("a deferred title must not be clipped to the placeholder width", fresh, live);
        dismiss();
        assertEquals(baseWindows, windows());
    }

    private void onAction(Runnable update) {
        host.setAnswer(r -> {
            if (r.event(0) == Event.ACTION) {
                assertEquals(44, r.payloadU32(0, 0));
                update.run();
            }
            return kotlin.Unit.INSTANCE;
        });
    }

    private void assertClosedAfterTap() {
        anchor().performLongClick();
        tap("Dark mode");
        assertEquals("no menu window after activation", baseWindows, windows());
        assertFalse(component.isMenuOpen(scene.id(2)));
        assertEvents(Event.WILL_OPEN, Event.DID_OPEN, Event.DEFERRED_REQUEST, Event.ACTION,
                Event.WILL_CLOSE, Event.DID_CLOSE);
    }

    @Test @Config(sdk = {24, 29, 35})
    public void actionThatFlipsAppearanceClosesOnce() {
        mount(0, false);
        onAction(() -> apply(true));
        assertClosedAfterTap();
    }

    @Test @Config(sdk = {24, 29, 35})
    public void actionThatResolvesAnAnswerAlongsideASubmenuClosesOnce() {
        mount(1, false);
        onAction(() -> resolve(false));
        assertClosedAfterTap();
    }

    @Test @Config(sdk = {24, 29, 35})
    public void keepingAnActionPresentedSurvivesNativeDismissalAndLiveUpdates() {
        mount(1, false, ContextMenuModel.ATTR_KEEPS_PRESENTED);
        anchor().performLongClick();
        tap("Dark mode");
        assertEquals(baseWindows + 1, windows());
        onAction(() -> resolve(true));
        tap("Dark mode");
        assertEquals(baseWindows + 1, windows());
        assertEquals("Save", popup().getMenu().getItem(1).getTitle());
        if (Build.VERSION.SDK_INT >= 29) {
            ControlAppearance.assertTheme(ReflectionHelpers.getField(popup(), "mContext"), true);
        }
        assertEvents(Event.WILL_OPEN, Event.DID_OPEN, Event.DEFERRED_REQUEST, Event.ACTION, Event.ACTION);
        onAction(this::dismiss);
        tap("Dark mode");
        assertEquals(baseWindows, windows());
        assertEvents(Event.WILL_OPEN, Event.DID_OPEN, Event.DEFERRED_REQUEST, Event.ACTION, Event.ACTION,
                Event.ACTION, Event.WILL_CLOSE, Event.DID_CLOSE);
    }

    private void update(int depth, int flags, int childFlags, int extra, boolean checked) {
        host.getResources().put(checked ? 3 : 2,
                ContextMenuModelTest.popupSpec(depth, flags, childFlags, extra, checked, 7));
        host.getResourceKinds().put(checked ? 3 : 2, ContextMenu.SPEC_RESOURCE_KIND);
        menu.set(2, ContextMenu.SPEC, checked ? 3 : 2);
        apply(false);
    }

    @Test @Config(sdk = {24, 28, 29, 34, 35})
    public void liveCheckmarkAndResolvedSiblingKeepTheVisibleSubmenu() {
        mount(1, false);
        anchor().performLongClick();
        openSubmenus(1);
        View list = (View) row("Archive").getParent();
        update(1, 0, 0, 0, true);
        assertTrue(popup().getMenu().getItem(2).isChecked());
        assertSame(list, row("Archive").getParent());
        resolve(false);
        assertEquals("Save", popup().getMenu().getItem(1).getTitle());
        assertSame(list, row("Archive").getParent());
        tap("Archive");
        assertEquals(baseWindows, windows());
        assertEvents(Event.WILL_OPEN, Event.DID_OPEN, Event.DEFERRED_REQUEST, Event.ACTION,
                Event.WILL_CLOSE, Event.DID_CLOSE);
    }

    @Test @Config(sdk = {24, 28, 29, 34, 35})
    public void repeatedKeepPresentedActionStaysInTheSameSubmenuUntilDismissed() {
        mount(1, false);
        update(1, 0, ContextMenuModel.ATTR_KEEPS_PRESENTED, 0, false);
        anchor().performLongClick();
        openSubmenus(1);
        View list = (View) row("Archive").getParent();
        tap("Archive");
        assertSame(list, row("Archive").getParent());
        tap("Archive");
        assertSame(list, row("Archive").getParent());
        dismiss();
        assertEquals(baseWindows, windows());
        assertEvents(Event.WILL_OPEN, Event.DID_OPEN, Event.DEFERRED_REQUEST, Event.ACTION, Event.ACTION,
                Event.WILL_CLOSE, Event.DID_CLOSE);
    }

    @Test @Config(sdk = {24, 28, 29, 34, 35})
    public void keepPresentedAndLiveCheckmarkPreserveExactScrollOffset() {
        mount(0, false);
        int keep = ContextMenuModel.ATTR_KEEPS_PRESENTED;
        update(0, keep, 0, 37, false);
        anchor().performLongClick();
        ListView list = (ListView) row("Row 0").getParent();
        list.setSelection(39);
        windows();
        int first = list.getFirstVisiblePosition();
        assertTrue(first > 0);
        int offset = list.getChildAt(0).getTop();
        onAction(() -> update(0, keep, 0, 37, true));
        tap("Dark mode");
        assertSame(list, row("Dark mode").getParent());
        assertTrue(popup().getMenu().getItem(39).isChecked());
        assertEquals(first, list.getFirstVisiblePosition());
        assertEquals(offset, list.getChildAt(0).getTop());
        popup().dismiss();
        assertEquals(baseWindows, windows());
        assertEvents(Event.WILL_OPEN, Event.DID_OPEN, Event.DEFERRED_REQUEST, Event.ACTION,
                Event.WILL_CLOSE, Event.DID_CLOSE);
    }

    @Test @Config(sdk = {24, 28, 29, 34, 35})
    public void backAndOutsideTapAfterKeepPresentedEachCloseExactlyOnce() {
        mount(0, false, ContextMenuModel.ATTR_KEEPS_PRESENTED);
        for (boolean back : new boolean[]{true, false}) {
            host.getRings().clear();
            anchor().performLongClick();
            tap("Dark mode");
            View decor = row("Dark mode").getRootView();
            if (back) {
                decor.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK));
                decor.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BACK));
            } else {
                MotionEvent ev = MotionEvent.obtain(0, 1, MotionEvent.ACTION_OUTSIDE, -1, -1, 0);
                decor.dispatchTouchEvent(ev);
                ev.recycle();
            }
            assertEquals(baseWindows, windows());
            assertEvents(Event.WILL_OPEN, Event.DID_OPEN, Event.DEFERRED_REQUEST, Event.ACTION,
                    Event.WILL_CLOSE, Event.DID_CLOSE);
        }
    }

    private static Rect bounds(View child) {
        View decor = child.getRootView();
        WindowManager.LayoutParams lp = (WindowManager.LayoutParams) decor.getLayoutParams();
        return new Rect(lp.x, lp.y, lp.x + decor.getWidth(), lp.y + decor.getHeight());
    }

    private void mountWithStrip() {
        mount(0, false);
        reaction = new View(root.getContext());
        root.addView(reaction, new FrameLayout.LayoutParams(220, 44));
        host.getResources().put(2, ContextMenuModelTest.reactionStrip());
        host.getResourceKinds().put(2, ContextMenu.SPEC_RESOURCE_KIND);
        menu.set(2, ContextMenu.SPEC, 2);
        apply(false);
        windows();
    }

    @Test @Config(sdk = {24, 28, 29, 34, 35}, qualifiers = "w360dp-h800dp-mdpi")
    public void submenuStaysAnchoredAcrossSceneChildReconciliation() {
        mountWithStrip();
        // Place both the root and its shorter child above the anchor, also edge-to-edge.
        Rect frame = new Rect();
        anchor().getWindowVisibleDisplayFrame(frame);
        int[] loc = new int[2];
        anchor().getLocationOnScreen(loc);
        anchor().setTranslationY(frame.bottom - anchor().getHeight() - loc[1]);
        anchor().performLongClick();
        Rect original = bounds(row("Item 0"));
        scene.node(3, 2, 0, 0, 100, 40);
        scene.setFrameId(scene.getFrameId() + 1);
        apply(false);
        tap("More");
        Rect child = bounds(row("Move"));
        assertEquals("submenu stays above the strip at " + original + ", found " + child,
                original.bottom, child.bottom);
        dismiss();
        assertEquals(baseWindows, windows());
    }

    @Test @Config(sdk = {24, 28, 29, 34, 35}, qualifiers = "w360dp-h800dp-mdpi")
    public void reactionStripClearsThePopupAtTopMiddleAndBottom() {
        mountWithStrip();
        Rect frame = new Rect();
        anchor().getWindowVisibleDisplayFrame(frame);
        for (int y : new int[]{frame.top + 16, frame.centerY(), frame.bottom - 72}) {
            int[] loc = new int[2];
            anchor().getLocationOnScreen(loc);
            anchor().setTranslationY(anchor().getTranslationY() + y - loc[1]);
            anchor().performLongClick();
            assertEquals(baseWindows + 2, windows());
            Rect popup = bounds(row("Item 0"));
            Rect strip = bounds(reaction);
            String at = "anchor=" + y + ", frame=" + frame + ", popup=" + popup + ", strip=" + strip;
            assertEquals(at, 44, strip.height());
            assertTrue(at, frame.contains(strip) && !popup.isEmpty());
            assertEquals(at, y > frame.centerY(), popup.top < y);
            assertFalse(at, Rect.intersects(strip, popup));
            popup().dismiss();
            assertEquals(baseWindows, windows());
            assertSame(root, reaction.getParent());
        }
    }

    private void replaceSpec(int depth, int... deferredIds) {
        host.getResources().put(2, ContextMenuModelTest.nestedSpec(depth, 0, deferredIds));
        host.getResourceKinds().put(2, ContextMenu.SPEC_RESOURCE_KIND);
        menu.set(2, ContextMenu.SPEC, 2);
    }

    private void assertRequests(Integer... ids) {
        assertEquals(Arrays.asList(ids), host.getRings().stream()
                .filter(r -> r.event(0) == Event.DEFERRED_REQUEST)
                .map(r -> r.payloadU32(0, 0)).collect(Collectors.toList()));
    }

    @Test public void liveAnswerAndSpecChangeRequestOnlyNewPlaceholdersAndReplaceLoading() {
        mount(0, false);
        anchor().performLongClick();
        replaceSpec(0, 7, 8, 8);
        resolve(false);
        assertRequests(7, 8);
        assertEquals("Loading…", popup().getMenu().getItem(2).getTitle());
        apply(true);
        assertRequests(7, 8);
        resolve(8, true);
        assertEquals("Save", popup().getMenu().getItem(2).getTitle());
        assertEquals("Save", popup().getMenu().getItem(3).getTitle());
        assertRequests(7, 8);
        popup().dismiss();
    }

    @Test public void newPlaceholderInsideASubmenuAcceptsASynchronousAnswer() {
        mount(1, false);
        anchor().performLongClick();
        replaceSpec(1, 8, 7);
        host.setAnswer(r -> {
            if (r.event(0) == Event.DEFERRED_REQUEST) {
                assertEquals(8, r.payloadU32(0, 0));
                Menu child = popup().getMenu().getItem(0).getSubMenu();
                assertEquals("Loading…", child.getItem(1).getTitle());
                resolve(8, false);
            }
            return kotlin.Unit.INSTANCE;
        });
        apply(false);
        assertRequests(7, 8);
        assertEquals("Save", popup().getMenu().getItem(0).getSubMenu().getItem(1).getTitle());
        assertEquals(baseWindows + 1, windows());
        popup().dismiss();
    }

    @Test public void newRequestsFromAReplacedSubmenuStopWhenTheSessionReopens() {
        mount(1, false);
        anchor().performLongClick();
        openSubmenus(1);
        host.setAnswer(r -> {
            if (r.event(0) == Event.DEFERRED_REQUEST && r.payloadU32(0, 0) == 8) {
                host.setAnswer(null);
                dismiss();
                menu.set(2, ContextMenu.SPEC, 1);
                apply(false);
                anchor().performLongClick();
            }
            return kotlin.Unit.INSTANCE;
        });
        replaceSpec(1, 7, 8, 9);
        apply(false);
        assertRequests(7, 8, 7);
        assertEquals(baseWindows + 1, windows());
        popup().dismiss();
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
