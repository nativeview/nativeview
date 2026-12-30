# R8 keep rules of the Android Linking leaf (consumed by every host that ships it). The JNI half
# (`packages/modules/linking/android/jni/Core.cpp`) binds `LinkingNative`'s natives by
# name and resolves its callbacks with `GetStaticMethodID`. Guarded against drift by
# `packages/tools/arch-invariants/tests/suite/hosts/linking_android_packaging.rs`.
-keep class io.github.nativeview.linking.LinkingNative {
    native <methods>;
    static int openUrlFromNative(byte[]);
    static int canOpenUrlFromNative(byte[]);
    static void onUrlConsumedFromNative(int, byte[]);
}

# Keep Direct-FFI bridge & registration intact under R8/ProGuard.
-keep class io.github.nativeview.hybrid.LinkingHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.LinkingHostRegistration { *; }
