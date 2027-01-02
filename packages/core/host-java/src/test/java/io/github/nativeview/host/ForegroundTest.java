package io.github.nativeview.host;

final class ForegroundTest {
    private ForegroundTest() {}

    static void run(Check c) {
        final Object a = new Object();
        final Object b = new Object();
        final NvForeground<Object> front = new NvForeground<>();
        c.that(front.get() == null, "nothing is in front at first");
        front.enter(a);
        front.enter(b);
        c.that(front.get() == b, "the last one that entered is in front");
        c.that(!front.leave(a), "a screen behind leaves without an effect");
        c.that(front.get() == b, "the one in front stays");
        c.that(front.leave(b), "the one in front leaves");
        c.that(front.get() == null, "then nothing is in front");

        final int svc = 0x7402;
        try {
            NvServiceRegistry.restoreDefaults();
            final NvForegroundProviders<Object, String> providers = new NvForegroundProviders<>(svc);
            providers.enter(a);
            c.that(NvServiceRegistry.provider(svc, String.class) == null, "a screen without a provider serves nothing");
            providers.add(a, "of a");
            c.eq(NvServiceRegistry.provider(svc, String.class), "of a", "a new screen serves at once");
            providers.add(b, "of b");
            c.eq(NvServiceRegistry.provider(svc, String.class), "of b", "a second one takes over");
            providers.enter(a);
            c.eq(NvServiceRegistry.provider(svc, String.class), "of a", "and gives it back");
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
