package io.github.nativeview.host;

/** Measured surface dimensions and optional baselines returned by {@link RuntimeSurface#measureSurface}. */
public final class SurfaceMeasure {
    public final float width;
    public final float height;
    public final float firstBaseline;
    public final float lastBaseline;

    public SurfaceMeasure(float width, float height, float firstBaseline, float lastBaseline) {
        this.width = width;
        this.height = height;
        this.firstBaseline = firstBaseline;
        this.lastBaseline = lastBaseline;
    }

    public boolean hasFirstBaseline() {
        return !Float.isNaN(firstBaseline);
    }

    public boolean hasLastBaseline() {
        return !Float.isNaN(lastBaseline);
    }
}
