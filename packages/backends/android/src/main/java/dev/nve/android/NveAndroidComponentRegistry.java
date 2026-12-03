package dev.nve.android;

import dev.nve.host.FrameHost;
import dev.nve.host.SceneReader;
import dev.nve.host.SlotRegistry;
import dev.nve.host.TableReader;

import java.util.Objects;
import java.util.function.IntConsumer;

/**
 * Zero-overhead 128-slot dense array + 128-bit bitmask registry for Android View components,
 * backed by {@link SlotRegistry}.
 */
public final class NveAndroidComponentRegistry {
    private final SlotRegistry<NveAndroidComponent> slots = new SlotRegistry<>();
    private boolean hasPaint;
    private boolean hasNativeView;

    /** Registers {@code component} for its {@link NveAndroidComponent#tableKey()}; returns {@code this}. */
    public NveAndroidComponentRegistry register(NveAndroidComponent component) {
        Objects.requireNonNull(component, "component");
        slots.register(component.tableKey(), component);
        return this;
    }

    /** Copies all registrations from {@code other} into this registry. */
    public NveAndroidComponentRegistry registerAll(NveAndroidComponentRegistry other) {
        if (other != null) slots.registerAll(other.slots);
        return this;
    }

    public boolean isEmpty() { return slots.isEmpty(); }
    public int size() { return slots.size(); }

    void bind(SceneReader scene) {
        if (!slots.bind(scene)) return;
        hasPaint = false;
        hasNativeView = false;
        for (int k = 0; k < slots.activeCount(); k++) {
            final NveAndroidComponent comp = slots.atSlot(slots.activeSlot(k));
            if (comp instanceof NveAndroidPaintComponent) hasPaint = true;
            if (comp instanceof NveAndroidNativeViewComponent) hasNativeView = true;
        }
    }

    int resolveSlot(SceneReader scene, int index) { return slots.resolveSlot(scene, index); }
    NveAndroidComponent componentAtSlot(int slot) { return slots.atSlot(slot); }
    int activeCount() { return slots.activeCount(); }
    int activeSlot(int k) { return slots.activeSlot(k); }
    boolean hasActiveNativeViewComponents() { return hasNativeView; }

    /** Drives table-major {@link NveAndroidPaintComponent#prepareBatch} for every active paint table. */
    void preparePaintBatches(SceneReader scene, FrameHost host, float density, boolean fullSync, IntConsumer invalidateNode) {
        if (!hasPaint) return;
        for (int k = 0; k < slots.activeCount(); k++) {
            final int slot = slots.activeSlot(k);
            final NveAndroidComponent comp = slots.atSlot(slot);
            if (!(comp instanceof NveAndroidPaintComponent)) continue;
            final TableReader table = scene.tableAtSlot(slot);
            if (table != null) ((NveAndroidPaintComponent) comp).prepareBatch(scene, table, host, density, fullSync, invalidateNode);
        }
    }

    /** Clears per-node state in every registered component (epoch reset / renderer teardown). */
    void clearComponents() {
        for (NveAndroidComponent comp : slots.values()) comp.clear();
    }
}
