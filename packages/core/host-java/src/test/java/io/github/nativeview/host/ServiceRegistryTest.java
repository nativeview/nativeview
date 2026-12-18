package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;

final class ServiceRegistryTest {
    private ServiceRegistryTest() {}

    private static final class StubTransport implements NvTransport {
        @Override
        public byte[] invokeSync(int serviceId, int methodId, byte[] request) {
            return new byte[0];
        }

        @Override
        public CancelHandle invokeAsync(int serviceId, int methodId, byte[] request, Completion onComplete) {
            return () -> {};
        }

        @Override
        public EventSubscription subscribeEvents(int serviceId, EventListener listener) {
            return () -> {};
        }
    }

    static void run(Check c) {
        final int svc = 0x7401;
        final AtomicInteger calls = new AtomicInteger(0);
        try {
            NvServiceRegistry.restoreDefaults();
            NvServiceRegistry.registerDefaultProviderFactory(svc, () -> {
                calls.incrementAndGet();
                return "default-provider";
            });
            c.eq(calls.get(), 0, "lazy factory not called eagerly");
            c.that(NvServiceRegistry.provider(svc, Integer.class) == null, "type mismatch returns null");
            c.eq(NvServiceRegistry.provider(svc, String.class), "default-provider", "first lookup invokes factory");
            c.eq(NvServiceRegistry.provider(svc, String.class), "default-provider", "second lookup memoized");
            c.eq(calls.get(), 1, "factory called once");

            NvServiceRegistry.registerProvider(svc, "override-provider");
            c.eq(NvServiceRegistry.provider(svc, String.class), "override-provider", "explicit override wins");
            NvServiceRegistry.unregisterProvider(svc);
            c.eq(NvServiceRegistry.provider(svc, String.class), "default-provider", "unregister restores default");

            NvServiceRegistry.clear();
            c.that(NvServiceRegistry.isDefaultsCleared(), "defaults cleared flag set");
            c.that(NvServiceRegistry.provider(svc, String.class) == null, "clear suppresses default");
            NvServiceRegistry.restoreDefaults();
            c.eq(NvServiceRegistry.provider(svc, String.class), "default-provider", "restoreDefaults re-enables default");

            final StubTransport txA = new StubTransport();
            final StubTransport txB = new StubTransport();
            NvServiceRegistry.setDefaultTransport(txA);
            NvServiceRegistry.clearDefaultTransportIf(txB);
            c.that(NvServiceRegistry.defaultTransport() == txA, "clearDefaultTransportIf ignores non-matching");
            NvServiceRegistry.clearDefaultTransportIf(txA);
            c.that(NvServiceRegistry.defaultTransport() == null, "clearDefaultTransportIf clears matching");

            final NvLocalEventHub hub = new NvLocalEventHub();
            hub.emit(0x7402, 1, NvAbi.DIRECT_EVENT_FLAG_RETAINED, new byte[] { 1, 2 });
            final List<Integer> seen = new ArrayList<>();
            final NvTransport.EventSubscription sub = hub.subscribeEvents(0x7402, (eid, flags, payload) -> {
                for (byte b : payload) seen.add((int) b);
            });
            try {
                hub.emit(0x7402, 1, 0, new byte[] { 3 });
            } finally {
                sub.close();
            }
            hub.emit(0x7402, 1, 0, new byte[] { 4 });
            c.eq(seen.size(), 3, "local hub replay + live + unsubscribe count");
            c.eq(seen.get(0), 1, "local hub bytes[0]");
            c.eq(seen.get(2), 3, "local hub bytes[2]");
        } finally {
            NvServiceRegistry.clear();
            NvServiceRegistry.restoreDefaults();
        }
    }
}
