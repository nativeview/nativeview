# Keep NV drag-out Android adapters and JNI Direct-FFI bridge intact under R8/ProGuard.
-keep class io.github.nativeview.drag_out.** { *; }
-keep class io.github.nativeview.hybrid.DragOutHostBridge { native <methods>; }
-keep class io.github.nativeview.hybrid.DragOutHostRegistration { *; }
