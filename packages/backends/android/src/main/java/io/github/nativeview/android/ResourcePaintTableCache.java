package io.github.nativeview.android;

import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.function.IntConsumer;
import java.util.function.Supplier;

/**
 * Reusable table-major per-node cache and reverse resource index for resource-backed
 * {@link NvAndroidPaintComponent} implementations (such as {@code nv.svg} and
 * {@code nv.canvas}).
 */
public final class ResourcePaintTableCache<E extends ResourcePaintTableCache.Entry> {
    public abstract static class Entry {
        int resourceId;
        int boundPass;
        int lastDirection = -1;

        public final int resourceId() { return resourceId; }
    }

    @FunctionalInterface
    public interface RowBinder<E extends Entry> {
        /** Binds {@code entry} from {@code table} row {@code row}; returns {@code true} when output changed. */
        boolean bind(E entry, int nodeId, TableReader table, int row, SceneReader scene, FrameHost host, boolean force);
    }

    private final Supplier<E> factory;
    private final RowBinder<E> binder;
    private final boolean watchesTypography;
    private final Map<Integer, E> entries = new HashMap<>();
    private final Map<Integer, List<Integer>> byResource = new HashMap<>();
    private int pass;

    public ResourcePaintTableCache(Supplier<E> factory, RowBinder<E> binder) {
        this(factory, binder, false);
    }

    public ResourcePaintTableCache(Supplier<E> factory, RowBinder<E> binder, boolean watchesTypography) {
        this.factory = factory;
        this.binder = binder;
        this.watchesTypography = watchesTypography;
    }

    public E get(int nodeId) { return entries.get(nodeId); }

    public void clear() {
        entries.clear();
        byResource.clear();
        pass = 0;
    }

    public void prepareBatch(SceneReader scene, TableReader table, FrameHost host, boolean fullSync, IntConsumer invalidate) {
        if (++pass == 0) {
            pass = 1;
            for (E e : entries.values()) e.boundPass = 0;
        }
        if (fullSync) {
            final Map<Integer, E> prev = new HashMap<>(entries);
            entries.clear();
            byResource.clear();
            for (int r = 0; r < table.rowCount(); r++) {
                final int nodeId = table.isSparse() ? table.owner(r) : scene.nodeId(r);
                if (nodeId == 0 || (!table.isSparse() && scene.isInline(r))) continue;
                final int nodeIdx = table.isSparse() ? scene.resolve(nodeId) : r;
                if (table.isSparse() && (nodeIdx <= 0 || scene.isInline(nodeIdx))) continue;
                final E reused = prev.get(nodeId);
                final E entry = reused != null ? reused : factory.get();
                entry.resourceId = 0;
                entry.boundPass = pass;
                entry.lastDirection = scene.facts().layoutDirectionAt(nodeIdx);
                entries.put(nodeId, entry);
                if (binder.bind(entry, nodeId, table, r, scene, host, true)) invalidate.accept(nodeId);
            }
            return;
        }
        for (int k = 0; k < scene.removedCount(); k++) dropNode(scene.removedId(k));
        for (int k = 0; k < table.detachedCount(); k++) {
            final int nodeId = table.detachedOwner(k);
            if (dropNode(nodeId)) invalidate.accept(nodeId);
        }
        for (int k = 0; k < table.dirtyCount(); k++) syncNode(table.dirtyOwner(k), table, scene, host, false, invalidate);
        final int slot = table.slot();
        for (int k = 0; k < scene.dirtyCount(); k++) {
            final int idx = scene.dirtyIndex(k);
            if (scene.hasTable(idx, slot)) syncNode(scene.nodeId(idx), table, scene, host, false, invalidate);
        }
        for (int k = 0; k < scene.dirtyResourceCount(); k++) {
            final List<Integer> users = byResource.get(scene.dirtyResource(k));
            if (users == null) continue;
            for (int u = users.size() - 1; u >= 0; u--) {
                if (u >= users.size()) continue;
                final int nodeId = users.get(u);
                final E entry = entries.get(nodeId);
                if (entry == null || entry.boundPass == pass) continue;
                syncNode(nodeId, table, scene, host, true, invalidate);
            }
        }
        if (watchesTypography) {
            final TableReader typo = scene.findTable(NvTables.Typography.KEY);
            final boolean typoChanged = NvComponentSync.typographyChanged(scene, typo);
            final Iterator<Map.Entry<Integer, E>> it = entries.entrySet().iterator();
            while (it.hasNext()) {
                final Map.Entry<Integer, E> kv = it.next();
                final E entry = kv.getValue();
                if (entry.boundPass == pass) continue;
                final int nodeId = kv.getKey();
                final int idx = scene.resolve(nodeId);
                final int row = (idx > 0 && !scene.isInline(idx)) ? scene.rowOf(table, idx) : -1;
                if (row < 0) {
                    it.remove();
                    indexResource(entry, nodeId, 0);
                    invalidate.accept(nodeId);
                    continue;
                }
                final int dir = scene.facts().layoutDirectionAt(idx);
                if (!typoChanged && dir == entry.lastDirection) continue;
                entry.boundPass = pass;
                entry.lastDirection = dir;
                if (binder.bind(entry, nodeId, table, row, scene, host, false)) invalidate.accept(nodeId);
            }
        }
    }

    private void syncNode(int nodeId, TableReader table, SceneReader scene, FrameHost host, boolean force, IntConsumer invalidate) {
        final int idx = scene.resolve(nodeId);
        final int row = (idx > 0 && !scene.isInline(idx)) ? scene.rowOf(table, idx) : -1;
        if (row < 0) {
            if (dropNode(nodeId)) invalidate.accept(nodeId);
            return;
        }
        E entry = entries.get(nodeId);
        if (entry != null && entry.boundPass == pass) return;
        final boolean created = entry == null;
        if (created) {
            entry = factory.get();
            entries.put(nodeId, entry);
        }
        entry.boundPass = pass;
        entry.lastDirection = scene.facts().layoutDirectionAt(idx);
        if (binder.bind(entry, nodeId, table, row, scene, host, force || created)) invalidate.accept(nodeId);
    }

    private boolean dropNode(int nodeId) {
        final E removed = entries.remove(nodeId);
        if (removed == null) return false;
        indexResource(removed, nodeId, 0);
        return true;
    }

    public void indexResource(E entry, int nodeId, int nextResId) {
        if (entry.resourceId == nextResId) return;
        if (entry.resourceId != 0) {
            final List<Integer> users = byResource.get(entry.resourceId);
            if (users != null && users.remove(Integer.valueOf(nodeId)) && users.isEmpty()) byResource.remove(entry.resourceId);
        }
        entry.resourceId = nextResId;
        if (nextResId != 0) byResource.computeIfAbsent(nextResId, k -> new ArrayList<>(1)).add(nodeId);
    }
}
