# Keep NV lottie Android Direct-FFI JNI client intact under R8/ProGuard.
-keep class io.github.nativeview.modules.lottie.** { *; }
-keep class io.github.nativeview.hybrid.LottieDirectClient { native <methods>; }
-keep class io.github.nativeview.hybrid.LottieDirectConstants { *; }
