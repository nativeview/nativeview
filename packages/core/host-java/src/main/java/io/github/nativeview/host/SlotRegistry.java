package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;

import java.util.Arrays;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Objects;
import java.util.concurrent.CopyOnWriteArrayList;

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

    /** Handle of an {@link #onKeysChanged} listener; {@link #close} stops it (idempotent). */
    public interface Subscription extends AutoCloseable {
        @Override
        void close();
    }

    private final Map<Key64, T> registered = new LinkedHashMap<>();
    private final CopyOnWriteArrayList<Runnable> keyListeners = new CopyOnWriteArrayList<>();
    private final Object[] bySlot = new Object[MAX_SLOTS];
    private final int[] activeSlots = new int[MAX_SLOTS];
    private int activeCount;
    private long registeredLo;
    private long registeredHi;
    private int version;
    private int boundEpoch = Integer.MIN_VALUE;
    private long boundLayoutHash;
    private int boundVersion = -1;

    public void register(Key64 key, T value) {
        final boolean added = registered.put(Objects.requireNonNull(key, "key"), Objects.requireNonNull(value, "value")) == null;
        version++;
        if (added) for (Runnable listener : keyListeners) listener.run();
    }

    public void registerAll(SlotRegistry<T> other) {
        if (other == null) return;
        for (Map.Entry<Key64, T> e : other.registered.entrySet()) register(e.getKey(), e.getValue());
    }

    public boolean isEmpty() { return registered.isEmpty(); }
    public int size() { return registered.size(); }
    public Collection<T> values() { return registered.values(); }

    /** Registered table keys in registration order (raw {@link Key64#value} bits). */
    public long[] tableKeys() {
        final long[] keys = new long[registered.size()];
        int i = 0;
        for (Key64 key : registered.keySet()) keys[i++] = key.value();
        return keys;
    }

    /** Runs {@code listener} after every registration that adds a new table key, until the handle is closed. */
    public Subscription onKeysChanged(Runnable listener) {
        keyListeners.add(Objects.requireNonNull(listener, "listener"));
        return () -> keyListeners.remove(listener);
    }

    /** Rebinds active slots once per scene epoch / table-layout / registration change; returns true if rebound. */
    public boolean bind(SceneReader scene) {
        if (registered.isEmpty()) {
            if (activeCount == 0) return false;
            clearBound();
            boundEpoch = scene.sceneEpoch();
            boundLayoutHash = scene.tableLayoutHash();
            boundVersion = version;
            return true;
        }
        final int epoch = scene.sceneEpoch();
        final long layoutHash = scene.tableLayoutHash();
        if (epoch == boundEpoch && layoutHash == boundLayoutHash && version == boundVersion) return false;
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
        boundEpoch = epoch;
        boundLayoutHash = layoutHash;
        boundVersion = version;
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
        if (ps != NvAbi.PRIMARY_SLOT_NONE) return -1;
        final long lo = scene.tableSetLo(index) & registeredLo;
        final long hi = scene.tableSetHi(index) & registeredHi;
        if ((lo | hi) == 0L) return -1;
        if (((lo & (lo - 1L)) | (hi & (hi - 1L))) == 0L && (lo == 0L || hi == 0L)) {
            return lo != 0L ? Long.numberOfTrailingZeros(lo) : 64 + Long.numberOfTrailingZeros(hi);
        }
        for (int k = 0; k < activeCount; k++) {
            final int slot = activeSlots[k];
            if ((slot < 64 ? (lo & (1L << slot)) : (hi & (1L << (slot - 64)))) != 0L) return slot;
        }
        return -1;
    }

    @SuppressWarnings("unchecked")
    public T atSlot(int slot) { return slot >= 0 && slot < MAX_SLOTS ? (T) bySlot[slot] : null; }
    public int activeCount() { return activeCount; }
    public int activeSlot(int k) { return activeSlots[k]; }
}
