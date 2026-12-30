package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import java.util.HashSet;
import java.util.Set;
import java.util.concurrent.ConcurrentLinkedQueue;

/** Real Rust ThemeProvider round trip. Run with the shell JNI and kitchen sink dynamic libraries. */
public final class WindowAppearanceJniTest {
    private WindowAppearanceJniTest() {}

    private static void selectSection(Check c, RuntimeSurface surface, String section) {
        final BinWriter props = new BinWriter();
        final long map = props.beginMap(3);
        props.writeMapKey("section");
        props.writeStr(section);
        props.writeMapKey("chrome");
        props.writeStr("minimal");
        props.writeMapKey("presentation");
        props.writeStr("custom");
        props.end(map);
        c.eq(surface.setProps(props.toByteArray()), NvRuntimeAbi.STATUS_OK, "select " + section);
        c.that(surface.render(), "render " + section);
    }

    public static void main(String[] args) {
        System.load(args[0]);
        final Check c = new Check();
        final ConcurrentLinkedQueue<Runnable> owner = new ConcurrentLinkedQueue<>();
        try (RuntimeSurface surface = new RuntimeSurface(1, 390f, 844f, 1f, owner::add)) {
            final WindowEvents.AppearancePublisher appearance =
                    new WindowEvents.AppearancePublisher(surface.hostIngress()::pushHostEvent);
            class Consumer implements RuntimeSurface.FrameConsumer {
                int scheme = NvRuntimeAbi.COLOR_SCHEME_NONE;
                final Set<Integer> textColors = new HashSet<>();
                boolean invalidated;
                long frameId;
                float triggerX, triggerY;

                @Override public boolean needsFrame() { return invalidated; }

                @Override public void onFrame(SceneReader scene, RuntimeSurface runtime) {
                    invalidated = false;
                    frameId = scene.frameId();
                    scheme = scene.facts().colorScheme();
                    final TableReader ids = scene.findTable(NvTables.DebugId.KEY);
                    if (ids != null) {
                        for (int i = 1; i < scene.nodeCapacity(); i++) {
                            if (!scene.isLive(i)) continue;
                            final int row = scene.rowOf(ids, i);
                            if (row >= 0 && "ks-cm-trigger".equals(scene.text(ids, row, NvTables.DebugId.TEST_ID))) {
                                triggerX = scene.x(i) + scene.width(i) / 2;
                                triggerY = scene.y(i) + scene.height(i) / 2;
                            }
                        }
                    }
                    // The light canvas can remain white in both modes. Text ink follows contrast.
                    textColors.clear();
                    final TableReader typography = scene.findTable(NvTables.Typography.KEY);
                    for (int row = 0; row < typography.rowCount(); row++) {
                        textColors.add(typography.color(row, NvTables.Typography.COLOR));
                    }
                }
            }
            final Consumer consumer = new Consumer();
            surface.setFrameConsumer(consumer);
            appearance.sync(true, false);
            c.eq(surface.attachApp(args[1], false), NvRuntimeAbi.STATUS_OK, "attach system-themed app");
            c.that(surface.render(), "render first frame: " + surface.lastError());
            c.eq(consumer.scheme, NvRuntimeAbi.COLOR_SCHEME_DARK, "frame zero follows the dark host");
            final long initial = consumer.frameId;
            c.that(!surface.render(), "idle scene skips delivery");
            consumer.invalidated = true;
            c.that(surface.render(), "host invalidation reacquires an unchanged scene");
            c.that(!consumer.invalidated && initial == consumer.frameId, "consumer reapplies the same frame");
            c.that(!surface.render(), "invalidation is consumed exactly once");
            appearance.sync(false, false);
            c.that(surface.render(), "render live light appearance");
            c.eq(consumer.scheme, NvRuntimeAbi.COLOR_SCHEME_LIGHT, "live light scene fact");
            final Set<Integer> normal = Set.copyOf(consumer.textColors);
            appearance.sync(false, true);
            c.that(surface.render(), "contrast alone produced a new frame");
            c.eq(consumer.scheme, NvRuntimeAbi.COLOR_SCHEME_LIGHT, "contrast preserves light scheme");
            c.that(!consumer.textColors.equals(normal), "Rust high contrast changes the rendered palette");
            appearance.sync(false, false);
            surface.render();
            c.that(consumer.textColors.equals(normal), "normal contrast restores the original palette");
            appearance.sync(true, false);
            surface.render();
            c.eq(consumer.scheme, NvRuntimeAbi.COLOR_SCHEME_DARK, "live return to dark");
            c.eq(surface.attachApp(args[1], false), NvRuntimeAbi.STATUS_OK, "replace local app");
            consumer.scheme = NvRuntimeAbi.COLOR_SCHEME_NONE;
            surface.render();
            c.eq(consumer.scheme, NvRuntimeAbi.COLOR_SCHEME_DARK, "native latch replays on hot reload");

            while (!owner.isEmpty()) owner.remove().run();
            appearance.sync(false, false);
            c.eq(owner.size(), 1, "native wake queued before detach");
            owner.clear(); // Handler.removeCallbacksAndMessages(null)
            surface.render();
            c.eq(consumer.scheme, NvRuntimeAbi.COLOR_SCHEME_LIGHT, "attach drains queued change");
            appearance.sync(true, false);
            c.eq(owner.size(), 1, "next native wake still posts after attach");
            while (!owner.isEmpty()) owner.remove().run();
            c.eq(consumer.scheme, NvRuntimeAbi.COLOR_SCHEME_DARK, "next wake delivers without manual render");

            for (int cycle = 0; cycle < 8; cycle++) {
                appearance.sync(false, false);
                c.eq(owner.size(), 1, "one wake queued before window removal");
                surface.pauseRendering();
                owner.clear();
                surface.resumeRendering();
                c.eq(consumer.scheme, NvRuntimeAbi.COLOR_SCHEME_LIGHT, "reattach recovers queued wake");
                appearance.sync(true, false);
                c.eq(owner.size(), 1, "subsequent wake posts");
                while (!owner.isEmpty()) owner.remove().run();
                c.eq(consumer.scheme, NvRuntimeAbi.COLOR_SCHEME_DARK, "subsequent wake renders");
            }

            class Scheduler implements FrameScheduler {
                Runnable pending;
                long delay;
                @Override public void postNextFrame(Runnable task) { pending = task; delay = 0; }
                @Override public void postDelayed(Runnable task, long delayMs) { pending = task; delay = delayMs; }
                @Override public void cancel() { pending = null; delay = -1; }
            }
            Scheduler scheduler = new Scheduler();
            surface.setFrameScheduler(scheduler);
            surface.pauseRendering();
            consumer.invalidated = true;
            surface.resumeRendering();
            c.that(consumer.invalidated, "idle attach skips even an unchanged scene read");
            surface.pauseRendering();
            appearance.sync(false, false);
            c.that(owner.isEmpty(), "detached wake is retained without posting");
            surface.resumeRendering();
            c.eq(consumer.scheme, NvRuntimeAbi.COLOR_SCHEME_LIGHT, "wake during detach was drained");

            // A real long-press recognizer needs a delayed tick without another pointer sample.
            surface.setViewport(390f, 16000f, 1f);
            selectSection(c, surface, "overlays");
            c.that(consumer.triggerY > 0, "found the context menu trigger");
            surface.setGestureSettings(8f, 0f, 60000, 300, 50f);
            c.eq(surface.send(r -> r.pointerRaw(NvAbi.INTERACTION_EVENT_POINTER_DOWN, 1L,
                    consumer.triggerX, consumer.triggerY, 1, 1, NvAbi.POINTER_TYPE_TOUCH, 0, null)),
                    NvRuntimeAbi.STATUS_OK, "long press begins");
            surface.render();
            c.that(scheduler.delay > 0, "native long-press timer armed: " + scheduler.delay);
            surface.pauseRendering();
            owner.clear();
            c.that(scheduler.pending == null, "long-press timer cancelled");
            surface.resumeRendering();
            c.that(scheduler.delay > 0, "long-press timer rearmed after detach: " + scheduler.delay);
            surface.send(r -> r.pointerRaw(NvAbi.INTERACTION_EVENT_POINTER_CANCEL, 2L,
                    consumer.triggerX, consumer.triggerY, 1, 0, NvAbi.POINTER_TYPE_TOUCH, 0, null));

            selectSection(c, surface, "motion");
            c.that(scheduler.pending != null && scheduler.delay == 0, "animation requests a frame");
            surface.pauseRendering();
            owner.clear();
            c.that(scheduler.pending == null, "animation cancelled at detach");
            surface.resumeRendering();
            c.that(scheduler.pending != null && scheduler.delay == 0, "animation resumes after attach");
        }
        System.out.println("WindowAppearanceJniTest: " + c.passed + " passed, " + c.failed + " failed");
        if (c.failed != 0) throw new AssertionError("appearance round trip");
    }
}
