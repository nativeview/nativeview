# Keep NV storage Android adapters and JNI Direct-FFI client intact under R8/ProGuard.
-keep class io.github.nativeview.storage.** { *; }
-keep class io.github.nativeview.hybrid.StorageDirectClient { native <methods>; }
-keep class io.github.nativeview.hybrid.StorageDirectConstants { *; }
