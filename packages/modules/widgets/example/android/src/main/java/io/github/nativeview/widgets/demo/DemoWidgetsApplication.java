package io.github.nativeview.widgets.demo;

import android.app.Application;
import android.content.Context;
import io.github.nativeview.modules.widgets.NvWidgetsHost;
import io.github.nativeview.modules.widgets.NvWidgetsNativeBridge;

/**
 * Loads {@code libnativeview_widgets_demo.so} (invoking {@code JNI_OnLoad -> nv_widgets_demo_init()})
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
            System.loadLibrary("nativeview_widgets_demo");
            nativeLoaded = true;
        }
        if (context != null) {
            final String containerDir = NvWidgetsHost.resolveSharedContainerDir(context);
            NvWidgetsNativeBridge.backend().configureContainer(containerDir);
        }
    }
}
