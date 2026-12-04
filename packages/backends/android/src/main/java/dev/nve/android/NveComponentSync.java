package dev.nve.android;

import android.view.View;

import dev.nve.host.FrameHost;
import dev.nve.host.SceneReader;
import dev.nve.host.SceneSemantics;
import dev.nve.host.SceneSemantics.Kind;
import dev.nve.host.TableReader;

/** Component-table reconciliation helpers extracted from {@link NveSceneRenderer}. */
final class NveComponentSync {
    private NveComponentSync() {}

    static boolean upsertComponent(NveSceneRenderer r, SceneReader s, FrameHost surface, int i, int id, int compSlot, boolean full) {
        final NveAndroidComponent comp = r.components().componentAtSlot(compSlot);
        NveViewNode n = r.node(id);
        final boolean created;
        final boolean isNative = comp instanceof NveAndroidNativeViewComponent;
        if (comp instanceof NveAndroidPaintComponent) {
            created = n == null || n.component != comp || !(n.view instanceof NveAndroidPaintView);
            if (created) {
                if (n != null) r.drop(id);
                final NveAndroidPaintView pv = new NveAndroidPaintView(r.context());
                n = r.install(id, new NveViewNode(id, Kind.CONTAINER, pv, pv, 0, compSlot, 0, comp));
            }
            ((NveAndroidPaintView) n.view).bind(id, (NveAndroidPaintComponent) comp, r.density());
        } else if (isNative) {
            final NveAndroidNativeViewComponent nv = (NveAndroidNativeViewComponent) comp;
            final TableReader tr = s.tableAtSlot(compSlot);
            final int subtag = nv.subtag(s, tr, i);
            created = n == null || n.component != comp || n.componentSubtag != subtag;
            if (created) {
                if (n != null) r.drop(id);
                final View v = nv.mount(r.context(), id, subtag, s, tr, surface, r.density());
                n = r.install(id, new NveViewNode(id, Kind.CONTAINER, v, nv.childContainer(v), 0, compSlot, subtag, comp));
            }
            NveViewStyle.applyBox(n.view, n.style, r.tables(), s, i, r.density(), true);
            final boolean pressable = SceneSemantics.pressable(s, r.tables(), i);
            NveViewStyle.applyAccessibility(n.view, n.style, r.tables(), s, i, pressable, true);
            r.bindPress(n, pressable, surface);
            if (!created) {
                nv.sync(n.view, id, s, tr, surface, r.density(), full);
            }
            n.boundPass = r.pass();
            return created;
        } else {
            return false;
        }
        NveViewStyle.applyBox(n.view, n.style, r.tables(), s, i, r.density(), false);
        final boolean pressable = SceneSemantics.pressable(s, r.tables(), i);
        NveViewStyle.applyAccessibility(n.view, n.style, r.tables(), s, i, pressable);
        r.bindPress(n, pressable, surface);
        return created;
    }

    /** Re-syncs active component nodes whose table reported dirty/detached owners outside node dirty indices. */
    static void syncDirtyTableComponents(NveSceneRenderer r, SceneReader s, FrameHost surface) {
        final NveAndroidComponentRegistry components = r.components();
        final int pass = r.pass();
        for (int k = 0; k < components.activeCount(); k++) {
            final int slot = components.activeSlot(k);
            final NveAndroidComponent comp = components.componentAtSlot(slot);
            final TableReader tr = s.tableAtSlot(slot);
            if (comp == null || tr == null) continue;
            final boolean isNative = comp instanceof NveAndroidNativeViewComponent;
            for (int d = 0; d < tr.dirtyCount(); d++) {
                final int id = tr.dirtyOwner(d), idx = s.resolve(id);
                if (idx <= SceneSemantics.ROOT_INDEX || s.isInline(idx)) continue;
                final NveViewNode n = r.node(id);
                if (n == null || n.component != comp || (isNative && n.boundPass != pass)) r.resyncNode(s, surface, idx);
            }
            for (int d = 0; d < tr.detachedCount(); d++) {
                final int id = tr.detachedOwner(d), idx = s.resolve(id);
                if (idx <= SceneSemantics.ROOT_INDEX || s.isInline(idx)) continue;
                final NveViewNode n = r.node(id);
                if (n != null && n.component == comp) r.resyncNode(s, surface, idx);
            }
        }
    }

    static void unmountIfNative(NveViewNode n) {
        if (n.component instanceof NveAndroidNativeViewComponent) {
            ((NveAndroidNativeViewComponent) n.component).unmount(n.view, n.id);
        }
    }
}
