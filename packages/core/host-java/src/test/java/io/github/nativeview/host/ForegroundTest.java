package io.github.nativeview.host;

import java.util.HashSet;
import java.util.Set;

final class ForegroundTest {
    private ForegroundTest() {}

    static void run(Check c) {
        final Object a = new Object();
        final Object b = new Object();
        final Set<Object> closing = new HashSet<>();
        final NvForeground<Object> front = new NvForeground<>(closing::contains);
        c.that(front.get() == null, "nothing is in front at first");
        front.enter(a);
        front.enter(b);
        c.that(front.get() == b, "the last one that entered is in front");
        c.that(!front.leave(a), "a screen behind leaves without an effect");
        c.that(front.get() == b, "the one in front stays");
        c.that(front.leave(b), "the one in front leaves");
        c.that(front.get() == null, "then nothing is in front");
        c.that(front.enter(a), "an open screen counts");
        closing.add(b);
        c.that(!front.enter(b), "a closing screen does not");
        c.that(front.get() == a, "so the open one stays in front");
        closing.add(a);
        c.that(front.get() == null, "nobody gets a screen that closes while it is in front");
        c.that(front.leave(a), "it still is the one that leaves");
        closing.clear();

        final int svc = 0x7402;
        try {
            NvServiceRegistry.restoreDefaults();
            final NvForegroundProviders<Object, String> providers = new NvForegroundProviders<>(svc, closing::contains);
            providers.enter(a);
            c.that(NvServiceRegistry.provider(svc, String.class) == null, "a screen without a provider serves nothing");
            providers.add(a, "of a");
            c.eq(NvServiceRegistry.provider(svc, String.class), "of a", "a new screen serves at once");
            providers.add(b, "of b");
            c.eq(NvServiceRegistry.provider(svc, String.class), "of b", "a second one takes over");
            providers.enter(a);
            c.eq(NvServiceRegistry.provider(svc, String.class), "of a", "and gives it back");
            closing.add(b);
            providers.enter(b);
            c.eq(NvServiceRegistry.provider(svc, String.class), "of a", "a closing screen does not take over");
            c.eq(providers.remove(b), "of b", "removing returns the provider");
            c.eq(NvServiceRegistry.provider(svc, String.class), "of a", "a closed screen behind changes nothing");
            c.eq(providers.remove(a), "of a", "the one in front closes");
            c.that(NvServiceRegistry.provider(svc, String.class) == null, "then nobody serves");
            c.that(providers.remove(a) == null, "a second removal does nothing");
        } finally {
            NvServiceRegistry.restoreDefaults();
        }
    }
}
