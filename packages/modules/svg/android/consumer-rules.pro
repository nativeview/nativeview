# Keep NV svg Android Direct-FFI JNI client intact under R8/ProGuard.
-keep class io.github.nativeview.modules.svg.** { *; }
-keep class io.github.nativeview.hybrid.SvgDirectClient { native <methods>; }
-keep class io.github.nativeview.hybrid.SvgDirectConstants { *; }
