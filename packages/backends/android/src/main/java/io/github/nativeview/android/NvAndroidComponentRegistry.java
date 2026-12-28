package io.github.nativeview.android;

import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SlotRegistry;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.WindowEvents;
import io.github.nativeview.host.generated.NvAbi;

import java.util.Objects;
import java.util.function.IntConsumer;

/**
 * Zero-overhead 128-slot dense array + 128-bit bitmask registry for Android View components,
 * backed by {@link SlotRegistry}.
 */
public final class NvAndroidComponentRegistry {
    private final SlotRegistry<NvAndroidComponent> slots = new SlotRegistry<>();
    private boolean reducedMotion;

    /** Delivers the current motion setting to existing and newly registered painters. */
    public void setReducedMotion(boolean reduced) {
        if (reducedMotion == reduced) return;
        reducedMotion = reduced;
        for (NvAndroidComponent component : slots.values()) syncMotion(component);
    }

    private void syncMotion(NvAndroidComponent component) {
        if (component instanceof NvAndroidPaintComponent) {
            ((NvAndroidPaintComponent) component).setReducedMotion(reducedMotion);
        }
    }

    private boolean hasPaint, hasNativeView, hasNativeTypoWatcher, hasNativeChildWatcher;

    /** Registers {@code component} for its {@link NvAndroidComponent#tableKey()}; returns {@code this}. */
    public NvAndroidComponentRegistry register(NvAndroidComponent component) {
        Objects.requireNonNull(component, "component");
        syncMotion(component);
        slots.register(component.tableKey(), component);
        return this;
    }

    /** Copies all registrations from {@code other} into this registry. */
    public NvAndroidComponentRegistry registerAll(NvAndroidComponentRegistry other) {
        if (other != null) {
            slots.registerAll(other.slots);
            for (NvAndroidComponent component : other.slots.values()) syncMotion(component);
        }
        return this;
    }

    public boolean isEmpty() { return slots.isEmpty(); }
    public int size() { return slots.size(); }
    /** Registered table keys in registration order (raw {@code Key64} bits). */
    public long[] tableKeys() { return slots.tableKeys(); }

    /** Reports the Android Views toolkit, {@link #tableKeys}, and native zoom capability to {@code sink}. */
    SlotRegistry.Subscription reportHostEnvironment(WindowEvents.Sink sink) {
        return WindowEvents.reportHostEnvironment(
                NvAbi.HOST_TOOLKIT_ANDROID_VIEWS,
                slots,
                new long[] { NvAbi.HOST_CAP_NATIVE_ZOOM_TRANSITION.value() },
                sink);
    }

    boolean bind(SceneReader scene) {
        if (!slots.bind(scene)) return false;
        hasPaint = hasNativeView = hasNativeTypoWatcher = hasNativeChildWatcher = false;
        for (int k = 0; k < slots.activeCount(); k++) {
            final NvAndroidComponent comp = slots.atSlot(slots.activeSlot(k));
            if (comp instanceof NvAndroidPaintComponent) hasPaint = true;
            if (comp instanceof NvAndroidNativeViewComponent) {
                hasNativeView = true;
                final NvAndroidNativeViewComponent nv = (NvAndroidNativeViewComponent) comp;
                if (nv.watchesTypography()) hasNativeTypoWatcher = true;
                if (nv.watchesChildren()) hasNativeChildWatcher = true;
            }
        }
        return true;
    }

    int resolveSlot(SceneReader scene, int index) { return slots.resolveSlot(scene, index); }
    NvAndroidComponent componentAtSlot(int slot) { return slots.atSlot(slot); }
    int activeCount() { return slots.activeCount(); }
    int activeSlot(int k) { return slots.activeSlot(k); }
    boolean hasActiveComponents() { return slots.activeCount() > 0; }
    boolean hasNativeTypoWatcher() { return hasNativeTypoWatcher; }
    boolean hasNativeChildWatcher() { return hasNativeChildWatcher; }

    /** Drives table-major {@link NvAndroidPaintComponent#prepareBatch} for every active paint table. */
    void preparePaintBatches(SceneReader scene, FrameHost host, float density, boolean fullSync, IntConsumer invalidateNode) {
        if (!hasPaint) return;
        for (int k = 0; k < slots.activeCount(); k++) {
            final int slot = slots.activeSlot(k);
            final NvAndroidComponent comp = slots.atSlot(slot);
            if (!(comp instanceof NvAndroidPaintComponent)) continue;
            final TableReader table = scene.tableAtSlot(slot);
            if (table != null) ((NvAndroidPaintComponent) comp).prepareBatch(scene, table, host, density, fullSync, invalidateNode);
        }
    }

    /** Notifies active native-view components of in-place resource updates during a delta frame. */
    void notifyDirtyResources(SceneReader scene, FrameHost host, float density) {
        final int count = scene.dirtyResourceCount();
        if (!hasNativeView || count == 0 || slots.activeCount() == 0) return;
        for (int k = 0; k < slots.activeCount(); k++) {
            final int slot = slots.activeSlot(k);
            final NvAndroidComponent comp = slots.atSlot(slot);
            if (!(comp instanceof NvAndroidNativeViewComponent)) continue;
            final TableReader table = scene.tableAtSlot(slot);
            if (table == null) continue;
            final NvAndroidNativeViewComponent nv = (NvAndroidNativeViewComponent) comp;
            for (int r = 0; r < count; r++) {
                nv.onDirtyResource(scene.dirtyResource(r), scene, table, host, density);
            }
        }
    }

    /** Notifies active native-view components when frame reconciliation starts or ends (zero-alloc). */
    void notifyReconcile(boolean start) {
        if (!hasNativeView) return;
        for (int k = 0; k < slots.activeCount(); k++) {
            final NvAndroidComponent comp = slots.atSlot(slots.activeSlot(k));
            if (!(comp instanceof NvAndroidNativeViewComponent)) continue;
            final NvAndroidNativeViewComponent nv = (NvAndroidNativeViewComponent) comp;
            if (start) nv.onReconcileStart(); else nv.onReconcileEnd();
        }
    }

    /** Clears per-node state in every registered component (epoch reset / renderer teardown). */
    void clearComponents() {
        for (NvAndroidComponent comp : slots.values()) comp.clear();
    }

    /** Notifies every registered component of an OS memory pressure signal ({@code NvAbi.MEMORY_PRESSURE_*}). */
    public void notifyMemoryPressure(int level) {
        for (NvAndroidComponent comp : slots.values()) comp.onMemoryPressure(level);
    }

    /** Iterates every registered component (used to bind intrinsic leaf measurers on surface init). */
    Iterable<NvAndroidComponent> allComponents() {
        return slots.values();
    }
}
