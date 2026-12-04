package io.github.nativeview.host;

/** Inclusive scene-tree containment the top-layer press policy reads ({@link OverlaySlab#press}). */
public interface TopLayerTree {
    /** {@code node} is {@code ancestor} or lies within its subtree; unknown or stale ids contain nothing. */
    boolean isWithin(int node, int ancestor);
}
