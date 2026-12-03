package dev.nve.android;

import dev.nve.host.Key64;

/**
 * Base contract for pluggable native Android View components (e.g. {@code nve.svg},
 * {@code nve.canvas}, {@code nve.video}, {@code nve.webview}) registered into
 * {@link NveAndroidComponentRegistry}.
 */
public interface NveAndroidComponent {
    /** Published word-table key this component realizes (e.g. {@code NveSvgTables.Svg.KEY}). */
    Key64 tableKey();

    /** Drops all cached per-node state (called on scene epoch reset or renderer teardown). */
    void clear();
}
