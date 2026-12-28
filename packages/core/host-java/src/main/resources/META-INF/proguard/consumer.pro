# JNI entry points of `libnv_android_shell` and the callbacks / classes it resolves by name.
-keep class io.github.nativeview.host.NativeRuntime { native <methods>; }
-keep class io.github.nativeview.host.BoxShapeNative { native <methods>; }
-keep class io.github.nativeview.host.ParagraphView { *; }
-keep class io.github.nativeview.host.NativeRuntime$* { *; }
-keep interface io.github.nativeview.host.NativeRuntime$* { *; }
