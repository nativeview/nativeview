package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import java.util.ArrayDeque;
import java.util.HashSet;
import java.util.Set;

/** Real Rust ThemeProvider round trip. Run with the shell JNI and kitchen sink dynamic libraries. */
public final class WindowAppearanceJniTest {
    private WindowAppearanceJniTest() {}

    public static void main(String[] args) {
        System.load(args[0]);
        final Check c = new Check();
        final ArrayDeque<Runnable> owner = new ArrayDeque<>();
        try (RuntimeSurface surface = new RuntimeSurface(1, 390f, 844f, 1f, owner::add)) {
            final WindowEvents.AppearancePublisher appearance =
                    new WindowEvents.AppearancePublisher(surface.hostIngress()::pushHostEvent);
            final int[] scheme = {NvRuntimeAbi.COLOR_SCHEME_NONE};
            final Set<Integer> textColors = new HashSet<>();
            surface.setFrameConsumer((scene, runtime) -> {
                scheme[0] = scene.facts().colorScheme();
                // The light canvas can remain white in both modes. Text ink follows contrast.
                textColors.clear();
                final TableReader typography = scene.findTable(NvTables.Typography.KEY);
                for (int row = 0; row < typography.rowCount(); row++) {
                    textColors.add(typography.color(row, NvTables.Typography.COLOR));
                }
            });
            appearance.sync(true, false);
            c.eq(surface.attachApp(args[1], false), NvRuntimeAbi.STATUS_OK, "attach system-themed app");
            c.that(surface.render(), "render first frame: " + surface.lastError());
            c.eq(scheme[0], NvRuntimeAbi.COLOR_SCHEME_DARK, "frame zero follows the dark host");
            appearance.sync(false, false);
            c.that(surface.render(), "render live light appearance");
            c.eq(scheme[0], NvRuntimeAbi.COLOR_SCHEME_LIGHT, "live light scene fact");
            final Set<Integer> normal = Set.copyOf(textColors);
            appearance.sync(false, true);
            c.that(surface.render(), "contrast alone produced a new frame");
            c.eq(scheme[0], NvRuntimeAbi.COLOR_SCHEME_LIGHT, "contrast preserves light scheme");
            c.that(!textColors.equals(normal), "Rust high contrast changes the rendered palette");
            appearance.sync(false, false);
            surface.render();
            c.that(textColors.equals(normal), "normal contrast restores the original palette");
            appearance.sync(true, false);
            surface.render();
            c.eq(scheme[0], NvRuntimeAbi.COLOR_SCHEME_DARK, "live return to dark");
            c.eq(surface.attachApp(args[1], false), NvRuntimeAbi.STATUS_OK, "replace local app");
            scheme[0] = NvRuntimeAbi.COLOR_SCHEME_NONE;
            surface.render();
            c.eq(scheme[0], NvRuntimeAbi.COLOR_SCHEME_DARK, "native latch replays on hot reload");
        }
        System.out.println("WindowAppearanceJniTest: " + c.passed + " passed, " + c.failed + " failed");
        if (c.failed != 0) throw new AssertionError("appearance round trip");
    }
}
