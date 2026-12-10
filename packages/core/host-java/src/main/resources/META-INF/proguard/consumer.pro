# JNI entry points of `libnv_android_shell` and the callbacks it invokes by name.
-keep class io.github.nativeview.host.NativeRuntime { native <methods>; }
-keep class io.github.nativeview.host.BoxShapeNative { native <methods>; }
-keep interface io.github.nativeview.host.NativeRuntime$TextMeasurer { *; }
-keep interface io.github.nativeview.host.NativeRuntime$HostCallbackBridge { *; }
