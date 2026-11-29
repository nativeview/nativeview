# R8 keep rules of the Android Linking leaf (consumed by every host that ships it). The JNI half
# (`packages/modules/linking/cxx/android/NveLinkingAndroid.cpp`) binds `LinkingNative`'s natives by
# name and resolves its callbacks with `GetStaticMethodID`. Guarded against drift by
# `packages/modules/linking/tests/android_packaging.rs`.
-keep class dev.nve.linking.LinkingNative {
    native <methods>;
    static int openUrlFromNative(byte[]);
    static int canOpenUrlFromNative(byte[]);
}
