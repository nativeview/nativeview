package io.github.nativeview.host;

/**
 * Thread-safe one-shot native library loader shared by Android and JVM module entry points.
 * A failed load leaves the loader unloaded so callers may retry cleanly.
 */
public final class NvNativeModuleLoader {
    private final String moduleLib;
    private final boolean loadRuntimeStack;
    private final Runnable afterLoad;
    private volatile boolean loaded;

    public NvNativeModuleLoader(String moduleLib) {
        this(moduleLib, true, null);
    }

    public NvNativeModuleLoader(String moduleLib, boolean loadRuntimeStack, Runnable afterLoad) {
        this.moduleLib = moduleLib;
        this.loadRuntimeStack = loadRuntimeStack;
        this.afterLoad = afterLoad;
    }

    public void load() {
        if (loaded) return;
        synchronized (this) {
            if (loaded) return;
            if (loadRuntimeStack) {
                System.loadLibrary("nv_runtime");
                System.loadLibrary("nv_android_shell");
            }
            System.loadLibrary(moduleLib);
            loaded = true;
            if (afterLoad != null) afterLoad.run();
        }
    }

    public void loadPath(String path) {
        if (loaded) return;
        synchronized (this) {
            if (loaded) return;
            System.load(path);
            loaded = true;
            if (afterLoad != null) afterLoad.run();
        }
    }

    public void loadFromPaths(String runtimePath, String jniShellPath, String modulePath) {
        if (loaded) return;
        synchronized (this) {
            if (loaded) return;
            System.load(runtimePath);
            System.load(jniShellPath);
            System.load(modulePath);
            loaded = true;
            if (afterLoad != null) afterLoad.run();
        }
    }

    public boolean isLoaded() {
        return loaded;
    }
}
