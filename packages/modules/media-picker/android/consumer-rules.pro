# Keep the media-picker host leaf, which the generated JNI registration calls by name, intact under R8.
-keep class io.github.nativeview.mediapicker.** { *; }
-keep class io.github.nativeview.hybrid.MediaPickerHostBridge { native <methods>; }
