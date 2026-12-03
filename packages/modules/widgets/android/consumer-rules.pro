# R8 keep rules for NveWidgetsAndroid JNI native methods and reverse callbacks.
-keep class dev.nve.modules.widgets.NveWidgetsNativeBridge {
    native <methods>;
}
-keep class dev.nve.modules.widgets.NveWidgetsHost {
    native <methods>;
    static int reloadTimelinesFromNative(long, byte[]);
    static java.lang.String[] activeWidgetsFromNative(long);
    static java.lang.String sharedContainerDirFromNative(long);
}
