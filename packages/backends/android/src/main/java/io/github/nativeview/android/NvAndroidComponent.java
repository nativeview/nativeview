package io.github.nativeview.android;

import io.github.nativeview.host.Key64;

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
}
