package dev.nve.widgets.demo;

import android.app.Application;
import android.content.Context;
import dev.nve.modules.widgets.NveWidgetsHost;
import dev.nve.modules.widgets.NveWidgetsNativeBridge;

/**
 * Loads {@code libnve_widgets_demo.so} (invoking {@code JNI_OnLoad -> nve_widgets_demo_init()})
 * and configures the app-private shared widget container directory.
 */
public final class DemoWidgetsApplication extends Application {
    private static volatile boolean nativeLoaded;

    @Override
    public void onCreate() {
        super.onCreate();
        ensureNativeInitialized(this);
    }

    public static synchronized void ensureNativeInitialized(Context context) {
        if (!nativeLoaded) {
            System.loadLibrary("nve_widgets_demo");
            nativeLoaded = true;
        }
        if (context != null) {
            final String containerDir = NveWidgetsHost.resolveSharedContainerDir(context);
            NveWidgetsNativeBridge.backend().configureContainer(containerDir);
        }
    }
}
