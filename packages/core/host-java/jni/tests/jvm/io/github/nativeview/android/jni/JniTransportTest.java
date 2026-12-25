package io.github.nativeview.android.jni;

import io.github.nativeview.host.JniNvTransport;
import io.github.nativeview.host.NativeRuntime;

/** {@link TransportSuite} over {@link JniNvTransport}; {@code bench} prints its latency instead. */
public final class JniTransportTest {
    private JniTransportTest() {}

    public static void main(String[] args) throws Exception {
        System.loadLibrary("nv_android_shell");
        final long handle = NativeRuntime.create(1, 320f, 240f, 1f);
        try {
            final TransportSuite<JniNvTransport> suite =
                    new TransportSuite<>(handle, tag -> new JniNvTransport(handle, tag));
            if (args.length > 0 && args[0].equals("bench")) suite.bench("JNI");
            else suite.run();
        } finally {
            NativeRuntime.destroy(handle);
        }
        System.out.println("JniTransportTest: all live checks passed");
    }
}
