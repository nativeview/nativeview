package io.github.nativeview.host;

/** Runs every host-java suite; exits non-zero on any failure. */
public final class HostTestMain {
    private HostTestMain() {}

    public static void main(String[] args) {
        final Check c = new Check();
        Xxh64Test.run(c);
        BinCodecTest.run(c);
        TableSceneTest.run(c);
        RuntimeSceneTest.run(c);
        ValidationCacheTest.run(c);
        NodePointsTest.run(c);
        OverlaySlabTest.run(c);
        OverlayFocusRestoreTest.run(c);
        CloseKeyPressTest.run(c);
        EventRingTest.run(c);
        PointerScrubTest.run(c);
        GeneratedTest.run(c);
        HostTextTest.run(c);
        DirectBatchTest.run(c);
        FrameSchedulerTest.run(c);
        MemoryPressureTest.run(c);
        ClipGeometryTest.run(c);
        FontSettingsAndFillTest.run(c);
        BoxShapeAndEffectsTest.run(c);
        BoxBordersTest.run(c);
        FlatRecordTest.run(c);
        IdlePreallocPlannerTest.run(c);
        Transform2DTest.run(c);
        StickyPositionTest.run(c);
        ScrollSnapTest.run(c);
        FocusPressTest.run(c);
        SceneStackingTest.run(c);
        DecorationStrokeTest.run(c);
        WindowEventsTest.run(c);
        ServiceRegistryTest.run(c);
        ForegroundTest.run(c);
        NativeTransportTest.run(c);
        System.out.println("host-java: " + c.passed + " checks passed, " + c.failed + " failed");
        if (c.failed != 0) System.exit(1);
    }
}
