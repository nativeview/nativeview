package dev.nve.host;

import dev.nve.host.generated.NveAbi;

import java.util.Arrays;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Objects;

/**
 * Zero-overhead 128-slot dense array + 128-bit bitmask registry mapping published {@link Key64}
 * table keys to host components (shared by Android Views and Jetpack Compose).
 *
 * <p>Table keys resolve to published scene slots once per {@code scene_epoch} (or when table count
 * or registrations change). Per-node lookup pays one bitmask test on plain/core nodes via
 * {@code primarySlot} and a single O(1) slot index on component nodes (zero linear scans).
 */
public final class SlotRegistry<T> {
    public static final int MAX_SLOTS = 128;

    private final Map<Key64, T> registered = new LinkedHashMap<>();
    private final Object[] bySlot = new Object[MAX_SLOTS];
    private final int[] activeSlots = new int[MAX_SLOTS];
    private int activeCount;
    private long registeredLo;
    private long registeredHi;
    private int version;
    private int boundEpoch = Integer.MIN_VALUE;
    private int boundTableCount = -1;
    private int boundVersion = -1;

    public void register(Key64 key, T value) {
        registered.put(Objects.requireNonNull(key, "key"), Objects.requireNonNull(value, "value"));
        version++;
    }

    public void registerAll(SlotRegistry<T> other) {
        if (other == null) return;
        for (Map.Entry<Key64, T> e : other.registered.entrySet()) register(e.getKey(), e.getValue());
    }

    public boolean isEmpty() { return registered.isEmpty(); }
    public int size() { return registered.size(); }
    public Collection<T> values() { return registered.values(); }

    /** Rebinds active slots once per scene epoch / table-set change; returns true if rebound. */
    public boolean bind(SceneReader scene) {
        if (registered.isEmpty()) {
            final boolean changed = activeCount != 0;
            if (changed) clearBound();
            boundEpoch = scene.sceneEpoch();
            boundTableCount = scene.tableCount();
            boundVersion = version;
            return changed;
        }
        if (scene.sceneEpoch() == boundEpoch
                && scene.tableCount() == boundTableCount
                && version == boundVersion
                && activeSlotsStillMatch(scene)) {
            return false;
        }
        clearBound();
        for (Map.Entry<Key64, T> e : registered.entrySet()) {
            final TableReader tr = scene.findTable(e.getKey());
            if (tr == null) continue;
            final int slot = tr.slot();
            if (slot < 0 || slot >= MAX_SLOTS) continue;
            bySlot[slot] = e.getValue();
            activeSlots[activeCount++] = slot;
            if (slot < 64) registeredLo |= 1L << slot;
            else registeredHi |= 1L << (slot - 64);
        }
        boundEpoch = scene.sceneEpoch();
        boundTableCount = scene.tableCount();
        boundVersion = version;
        return true;
    }

    private boolean activeSlotsStillMatch(SceneReader scene) {
        for (int k = 0; k < activeCount; k++) {
            final int slot = activeSlots[k];
            final TableReader tr = scene.tableAtSlot(slot);
            if (tr == null || registered.get(tr.key()) != bySlot[slot]) return false;
        }
        return true;
    }

    private void clearBound() {
        Arrays.fill(bySlot, null);
        activeCount = 0;
        registeredLo = 0L;
        registeredHi = 0L;
    }

    /** Returns the active slot realizing {@code index}, or {@code -1} for plain/core nodes. */
    public int resolveSlot(SceneReader scene, int index) {
        if ((registeredLo | registeredHi) == 0L) return -1;
        final int ps = scene.primarySlot(index);
        if (ps < MAX_SLOTS) {
            return (ps < 64 ? (registeredLo & (1L << ps)) : (registeredHi & (1L << (ps - 64)))) != 0L ? ps : -1;
        }
        if (ps != NveAbi.PRIMARY_SLOT_NONE) return -1;
        final long lo = scene.tableSetLo(index) & registeredLo;
        final long hi = scene.tableSetHi(index) & registeredHi;
        if ((lo | hi) == 0L) return -1;
        return lo != 0L ? Long.numberOfTrailingZeros(lo) : 64 + Long.numberOfTrailingZeros(hi);
    }

    @SuppressWarnings("unchecked")
    public T atSlot(int slot) { return slot >= 0 && slot < MAX_SLOTS ? (T) bySlot[slot] : null; }
    public int activeCount() { return activeCount; }
    public int activeSlot(int k) { return activeSlots[k]; }
}
