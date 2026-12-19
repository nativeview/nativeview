package io.github.nativeview.host;

/**
 * Selects the default {@link NvTransport} implementation for a live runtime handle.
 *
 * <p>Base JDK 11 / Android ART implementation uses {@link JniNvTransport}. On desktop JDK 22+,
 * the Multi-Release JAR override ({@code META-INF/versions/22}) prefers {@code FfmNvTransport}
 * when native FFM symbols are resolvable, falling back cleanly to {@link JniNvTransport}.
 */
public final class NvDefaultTransportFactory {
    private static final Object HEADLESS_LOCK = new Object();
    private static final java.util.Set<String> LOADED_LIBS =
            java.util.concurrent.ConcurrentHashMap.newKeySet();
    private static volatile long headlessHandle = 0L;
    private static volatile NvTransport headlessTransport = null;

    private NvDefaultTransportFactory() {}

    /**
     * Lazily loads {@code nv_runtime}, {@code nv_android_shell}, and {@code libStem} once (via
     * explicit env paths when set, else {@code System.loadLibrary}) and attaches a shared headless
     * runtime transport if no default transport is active. Respects {@link NvServiceRegistry#clear()}.
     */
    public static boolean ensureRustModuleLoaded(String libStem, String envVar) {
        if (NvServiceRegistry.isDefaultsCleared()) return false;
        if (!LOADED_LIBS.contains(libStem)) {
            synchronized (HEADLESS_LOCK) {
                if (!LOADED_LIBS.contains(libStem)) {
                    try {
                        final String rtPath = System.getenv("NV_RUNTIME_LIB");
                        final String shPath = System.getenv("NV_ANDROID_SHELL_LIB");
                        final String modPath = System.getenv(envVar);
                        if (rtPath != null && !rtPath.isEmpty()
                                && shPath != null && !shPath.isEmpty()
                                && modPath != null && !modPath.isEmpty()) {
                            System.load(rtPath);
                            System.load(shPath);
                            System.load(modPath);
                        } else {
                            System.loadLibrary("nv_runtime");
                            System.loadLibrary("nv_android_shell");
                            System.loadLibrary(libStem);
                        }
                        LOADED_LIBS.add(libStem);
                    } catch (Throwable ignored) {
                        return false;
                    }
                }
            }
        }
        return ensureHeadlessRuntimeTransport() != null;
    }

    /** Loads any module initializer and Rust native library once, then returns the default transport. */
    public static NvTransport resolveRustTransport(int serviceId, String libStem, String envVar) {
        NvServiceRegistry.ensureModuleLoaded(serviceId);
        ensureRustModuleLoaded(libStem, envVar);
        return NvServiceRegistry.defaultTransport();
    }

    /** Creates an {@link AutoCloseable} {@link NvTransport} for an existing {@link RuntimeSurface}. */
    public static NvTransport create(long surfaceHandle, long rawRuntimeHandle) {
        return new JniNvTransport(surfaceHandle);
    }

    /**
     * Ensures {@link NvServiceRegistry#defaultTransport()} is populated when a standalone
     * {@code impl = "rust"} module runs without a UI {@link RuntimeSurface}.
     *
     * <p>Requires {@code libnv_runtime} + {@code libnv_android_shell} to already be loaded.
     */
    public static NvTransport ensureHeadlessRuntimeTransport() {
        final NvTransport existing = NvServiceRegistry.defaultTransport();
        if (existing != null) return existing;
        synchronized (HEADLESS_LOCK) {
            final NvTransport cur = NvServiceRegistry.defaultTransport();
            if (cur != null) return cur;
            if (headlessTransport != null) {
                NvServiceRegistry.setDefaultTransport(headlessTransport);
                return headlessTransport;
            }
            final long handle;
            final long rawHandle;
            try {
                handle = NativeRuntime.create(0, 1f, 1f, 1f);
                if (handle == 0L) return null;
                rawHandle = NativeRuntime.rawRuntimeHandle(handle);
            } catch (UnsatisfiedLinkError ignored) {
                return null;
            }
            final NvTransport tx = create(handle, rawHandle);
            headlessHandle = handle;
            headlessTransport = tx;
            NvServiceRegistry.setDefaultTransport(tx);
            return tx;
        }
    }

    /** Returns the process-wide headless runtime handle, or {@code 0L} if none was created. */
    static long headlessHandle() {
        return headlessHandle;
    }
}
