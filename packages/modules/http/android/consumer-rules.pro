# Keep NV HTTP Android JNI Direct-FFI client intact under R8/ProGuard.
-keep class io.github.nativeview.http.** { *; }
-keep class io.github.nativeview.hybrid.HttpDirectClient { native <methods>; }
-keep class io.github.nativeview.hybrid.HttpDirectConstants { *; }
