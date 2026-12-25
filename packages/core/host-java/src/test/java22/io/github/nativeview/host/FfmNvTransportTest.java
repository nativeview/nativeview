package io.github.nativeview.host;

import io.github.nativeview.android.jni.TransportSuite;
import java.nio.file.Path;

/** {@link TransportSuite} over {@link FfmNvTransport}; a second argument {@code bench} prints its latency instead. */
public final class FfmNvTransportTest {
    private FfmNvTransportTest() {}

    public static void main(String[] args) throws Exception {
        if (args.length < 1) {
            throw new IllegalArgumentException("usage: FfmNvTransportTest <path/to/libnv_android_shell> [bench]");
        }
        final Path library = Path.of(args[0]).toAbsolutePath();
        System.load(library.toString());
        final FfmNvTransport.RuntimeBindings bindings = FfmNvTransport.RuntimeBindings.fromLibrary(library);
        final long handle = NativeRuntime.create(1, 320f, 240f, 1f);
        try {
            final long raw = NativeRuntime.rawRuntimeHandle(handle);
            final TransportSuite<FfmNvTransport> suite =
                    new TransportSuite<>(handle, tag -> new FfmNvTransport(bindings, raw, tag));
            if (args.length > 1 && args[1].equals("bench")) suite.bench("FFM");
            else suite.run();
        } finally {
            NativeRuntime.destroy(handle);
        }
        System.out.println("FfmNvTransportTest: all live checks passed");
    }
}
