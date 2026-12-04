package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;

/** Behavioral tests for {@link RuntimeSurface#mapTrimMemoryLevel} and ABI memory pressure constants. */
final class MemoryPressureTest {
    private MemoryPressureTest() {}

    static void run(Check c) {
        c.eq(NvAbi.MEMORY_PRESSURE_MODERATE, 1L, "MEMORY_PRESSURE_MODERATE == 1");
        c.eq(NvAbi.MEMORY_PRESSURE_BACKGROUND, 2L, "MEMORY_PRESSURE_BACKGROUND == 2");
        c.eq(NvAbi.MEMORY_PRESSURE_CRITICAL, 3L, "MEMORY_PRESSURE_CRITICAL == 3");

        // Below threshold -> 0
        c.eq(RuntimeSurface.mapTrimMemoryLevel(-1), 0L, "negative trim level ignored");
        c.eq(RuntimeSurface.mapTrimMemoryLevel(0), 0L, "zero trim level ignored");
        c.eq(RuntimeSurface.mapTrimMemoryLevel(4), 0L, "below RUNNING_MODERATE ignored");

        // Running moderate / low -> MODERATE
        c.eq(RuntimeSurface.mapTrimMemoryLevel(5), NvAbi.MEMORY_PRESSURE_MODERATE, "TRIM_MEMORY_RUNNING_MODERATE");
        c.eq(RuntimeSurface.mapTrimMemoryLevel(10), NvAbi.MEMORY_PRESSURE_MODERATE, "TRIM_MEMORY_RUNNING_LOW");

        // UI hidden / background / moderate -> BACKGROUND
        c.eq(RuntimeSurface.mapTrimMemoryLevel(20), NvAbi.MEMORY_PRESSURE_BACKGROUND, "TRIM_MEMORY_UI_HIDDEN");
        c.eq(RuntimeSurface.mapTrimMemoryLevel(40), NvAbi.MEMORY_PRESSURE_BACKGROUND, "TRIM_MEMORY_BACKGROUND");
        c.eq(RuntimeSurface.mapTrimMemoryLevel(60), NvAbi.MEMORY_PRESSURE_BACKGROUND, "TRIM_MEMORY_MODERATE");

        // Running critical / complete -> CRITICAL
        c.eq(RuntimeSurface.mapTrimMemoryLevel(15), NvAbi.MEMORY_PRESSURE_CRITICAL, "TRIM_MEMORY_RUNNING_CRITICAL");
        c.eq(RuntimeSurface.mapTrimMemoryLevel(80), NvAbi.MEMORY_PRESSURE_CRITICAL, "TRIM_MEMORY_COMPLETE");
        c.eq(RuntimeSurface.mapTrimMemoryLevel(120), NvAbi.MEMORY_PRESSURE_CRITICAL, "above COMPLETE -> CRITICAL");
    }
}
