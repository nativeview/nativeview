package dev.nve.android;

import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;
import dev.nve.host.generated.NveTables;

import java.util.HashMap;
import java.util.Iterator;
import java.util.Map;
import java.util.function.IntConsumer;
import java.util.function.Supplier;

/**
 * Reusable table-major per-node cache for non-resource {@link NveAndroidPaintComponent}
 * implementations ({@code toggle}, {@code gauge}, {@code progress}, {@code date-text}), with
 * opt-in {@code nve.typography} and direct-child invalidation and zero steady-state allocations.
 */
public final class TablePaintCache<E extends TablePaintCache.Entry> {
    public abstract static class Entry {
        int boundPass;
    }

    @FunctionalInterface
    public interface RowBinder<E extends Entry> {
        /** Binds {@code entry} from {@code table} row {@code row}; returns {@code true} when output changed. */
        boolean bind(E entry, int nodeId, TableReader table, int row, SceneReader scene, int nodeIndex, boolean force);
    }

    @FunctionalInterface
    public interface DropListener<E extends Entry> {
        void onDrop(int nodeId, E entry);
    }

    private final Supplier<E> factory;
    private final RowBinder<E> binder;
    private final boolean watchesTypography;
    private final boolean watchesChildren;
    private final DropListener<E> onDrop;
    private final Map<Integer, E> entries = new HashMap<>();
    private int pass;

    public TablePaintCache(Supplier<E> factory, RowBinder<E> binder, boolean watchesTypography, boolean watchesChildren) {
        this(factory, binder, watchesTypography, watchesChildren, null);
    }

    public TablePaintCache(
            Supplier<E> factory,
            RowBinder<E> binder,
            boolean watchesTypography,
            boolean watchesChildren,
            DropListener<E> onDrop) {
        this.factory = factory;
        this.binder = binder;
        this.watchesTypography = watchesTypography;
        this.watchesChildren = watchesChildren;
        this.onDrop = onDrop;
    }

    public E get(int nodeId) { return entries.get(nodeId); }

    public void clear() {
        entries.clear();
        pass = 0;
    }

    public void prepareBatch(SceneReader scene, TableReader table, boolean fullSync, IntConsumer invalidate) {
        if (++pass == 0) {
            pass = 1;
            for (E e : entries.values()) e.boundPass = 0;
        }
        if (fullSync) {
            final Map<Integer, E> prev = new HashMap<>(entries);
            entries.clear();
            for (int r = 0; r < table.rowCount(); r++) {
                final int nodeId = table.isSparse() ? table.owner(r) : scene.nodeId(r);
                if (nodeId == 0) continue;
                final int idx = table.isSparse() ? scene.resolve(nodeId) : r;
                if (idx <= 0 || scene.isInline(idx)) continue;
                final E reused = prev.remove(nodeId);
                final E entry = reused != null ? reused : factory.get();
                entry.boundPass = pass;
                entries.put(nodeId, entry);
                if (binder.bind(entry, nodeId, table, r, scene, idx, reused == null)) invalidate.accept(nodeId);
            }
            if (onDrop != null && !prev.isEmpty()) {
                for (Map.Entry<Integer, E> kv : prev.entrySet()) onDrop.onDrop(kv.getKey(), kv.getValue());
            }
            return;
        }
        for (int k = 0; k < scene.removedCount(); k++) dropNode(scene.removedId(k), null);
        for (int k = 0; k < table.detachedCount(); k++) dropNode(table.detachedOwner(k), invalidate);
        for (int k = 0; k < table.dirtyCount(); k++) syncNode(table.dirtyOwner(k), table, scene, invalidate);
        final int slot = table.slot();
        final TableReader typo = watchesTypography ? scene.findTable(NveTables.Typography.KEY) : null;
        boolean typoChanged = typo != null && (typo.dirtyCount() > 0 || typo.detachedCount() > 0);
        final int typoSlot = typo != null ? typo.slot() : -1;
        for (int k = 0; k < scene.dirtyCount(); k++) {
            final int idx = scene.dirtyIndex(k);
            if (scene.hasTable(idx, slot)) syncNode(scene.nodeId(idx), table, scene, invalidate);
            if (watchesChildren) syncParentIfOwned(scene, idx, slot, table, invalidate);
            if (watchesTypography && !typoChanged && typoSlot >= 0 && scene.hasTable(idx, typoSlot)) typoChanged = true;
        }
        if (watchesChildren) {
            for (int ts = 0; ts < scene.tableCount(); ts++) {
                final TableReader watched = scene.tableAtSlot(ts);
                if (watched != null && watched.slot() != slot
                        && (watched.dirtyCount() > 0 || watched.detachedCount() > 0)) {
                    syncParentsOfTable(scene, watched, slot, table, invalidate);
                }
            }
        }
        if (typoChanged) {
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
                    if (onDrop != null) onDrop.onDrop(nodeId, entry);
                    invalidate.accept(nodeId);
                    continue;
                }
                entry.boundPass = pass;
                if (binder.bind(entry, nodeId, table, row, scene, idx, false)) invalidate.accept(nodeId);
            }
        }
    }

    private void syncParentsOfTable(SceneReader scene, TableReader watched, int slot, TableReader table, IntConsumer invalidate) {
        if (watched == null) return;
        for (int k = 0; k < watched.dirtyCount(); k++) syncParentIfOwned(scene, scene.resolve(watched.dirtyOwner(k)), slot, table, invalidate);
        for (int k = 0; k < watched.detachedCount(); k++) syncParentIfOwned(scene, scene.resolve(watched.detachedOwner(k)), slot, table, invalidate);
    }

    private void syncParentIfOwned(SceneReader scene, int childIdx, int slot, TableReader table, IntConsumer invalidate) {
        if (childIdx <= 0) return;
        final int parentId = scene.parent(childIdx);
        if (parentId == 0) return;
        final int parentIdx = scene.resolve(parentId);
        if (parentIdx > 0 && scene.hasTable(parentIdx, slot)) syncNode(parentId, table, scene, invalidate);
    }

    private void syncNode(int nodeId, TableReader table, SceneReader scene, IntConsumer invalidate) {
        final int idx = scene.resolve(nodeId);
        final int row = (idx > 0 && !scene.isInline(idx)) ? scene.rowOf(table, idx) : -1;
        if (row < 0) { dropNode(nodeId, invalidate); return; }
        E entry = entries.get(nodeId);
        if (entry != null && entry.boundPass == pass) return;
        final boolean created = entry == null;
        if (created) { entry = factory.get(); entries.put(nodeId, entry); }
        entry.boundPass = pass;
        if (binder.bind(entry, nodeId, table, row, scene, idx, created)) invalidate.accept(nodeId);
    }

    private void dropNode(int nodeId, IntConsumer invalidate) {
        final E removed = entries.remove(nodeId);
        if (removed == null) return;
        if (onDrop != null) onDrop.onDrop(nodeId, removed);
        if (invalidate != null) invalidate.accept(nodeId);
    }
}
