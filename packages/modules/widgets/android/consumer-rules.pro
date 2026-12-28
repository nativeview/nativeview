# R8 keep rules for NvWidgetsAndroid JNI native methods and reverse callbacks.
-keep class io.github.nativeview.modules.widgets.NvWidgetsNativeBridge {
    native <methods>;
}
-keep class io.github.nativeview.modules.widgets.NvWidgetsHost {
    native <methods>;
    static int reloadTimelinesFromNative(long, byte[]);
    static java.lang.String[] activeWidgetsFromNative(long);
    static java.lang.String sharedContainerDirFromNative(long);
    static java.lang.String startLiveActivityFromNative(long, byte[], int[]);
    static int updateLiveActivityFromNative(long, byte[]);
    static int endLiveActivityFromNative(long, byte[]);
}
-keep class io.github.nativeview.hybrid.WidgetsHostHostBridge { native <methods>; }
