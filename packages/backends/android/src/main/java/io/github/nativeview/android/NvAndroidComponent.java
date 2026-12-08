package io.github.nativeview.android;

import android.content.Context;

import io.github.nativeview.host.Key64;
import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.NativeRuntime;

/**
 * Base contract for pluggable native Android View components (e.g. {@code nv.svg},
 * {@code nv.canvas}, {@code nv.video}, {@code nv.webview}) registered into
 * {@link NvAndroidComponentRegistry}.
 */
public interface NvAndroidComponent {
    /** Published word-table key this component realizes (e.g. {@code NvSvgTables.Svg.KEY}). */
    Key64 tableKey();

    /** Drops all cached per-node state (called on scene epoch reset or renderer teardown). */
    void clear();

    /** Trims non-essential cached resources in response to {@code NvAbi.MEMORY_PRESSURE_*}. */
    default void onMemoryPressure(int level) {}

    /** Returns {@code true} when this component supplies intrinsic leaf sizing via {@link #measureLeaf}. */
    default boolean hasLeafMeasurer() { return false; }

    /**
     * Measures intrinsic content-box size in logical dp into {@code outWh[0..2)} during runtime
     * Taffy layout. Returns {@code true} when this component owns intrinsic sizing for the leaf.
     */
    default boolean measureLeaf(
            Context context,
            float density,
            float fontScale,
            NativeRuntime.TextMeasurer textMeasurer,
            LeafMeasure.Input input,
            float[] outWh) {
        return false;
    }
}
