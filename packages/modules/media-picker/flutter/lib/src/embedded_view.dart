import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

/// PlatformView type registered on iOS (`PHPickerViewController` inline) and Android
/// (`EmbeddedPhotoPickerProvider` `SurfaceView`).
const String kMediaPickerPlatformViewType = 'io.github.nativeview.media_picker/embedded';

/// Embeds an out-of-process zero-permission inline photo picker (`nv.media_picker`) inside a
/// Flutter widget tree with automatic `ClipRRect` rounding and graceful fallback on desktop/web.
class NativeMediaPickerView extends StatelessWidget {
  const NativeMediaPickerView({
    super.key,
    required this.pickerId,
    this.borderRadiusDp = 16.0,
    this.interactive = true,
    this.fallbackBuilder,
  });

  /// Non-zero session ID returned by `MediaPickerSpec.open_embedded`.
  final int pickerId;

  /// Corner radius in logical pixels applied to the embedded picker surface.
  final double borderRadiusDp;

  /// Whether pointer/touch input is enabled on the embedded surface.
  final bool interactive;

  /// Optional fallback widget rendered on platforms without an out-of-process embedded picker.
  final WidgetBuilder? fallbackBuilder;

  @override
  Widget build(BuildContext context) {
    final Map<String, Object> creationParams = <String, Object>{
      'picker_id': pickerId,
      'border_radius_dp': borderRadiusDp,
      'interactive': interactive,
    };

    Widget child;
    if (!kIsWeb && defaultTargetPlatform == TargetPlatform.iOS && pickerId > 0) {
      child = UiKitView(
        key: ValueKey<int>(pickerId),
        viewType: kMediaPickerPlatformViewType,
        creationParams: creationParams,
        creationParamsCodec: const StandardMessageCodec(),
      );
    } else if (!kIsWeb && defaultTargetPlatform == TargetPlatform.android && pickerId > 0) {
      child = AndroidView(
        key: ValueKey<int>(pickerId),
        viewType: kMediaPickerPlatformViewType,
        creationParams: creationParams,
        creationParamsCodec: const StandardMessageCodec(),
      );
    } else {
      child = fallbackBuilder?.call(context) ??
          Container(
            color: const Color(0xFF1C1E24),
            alignment: Alignment.center,
            child: const Text(
              'Drop photos or tap to pick',
              textDirection: TextDirection.ltr,
              style: TextStyle(color: Color(0xFFB8C0D0), fontSize: 13),
            ),
          );
    }

    final Widget clipped = ClipRRect(
      borderRadius: BorderRadius.circular(borderRadiusDp < 0 ? 0 : borderRadiusDp),
      child: child,
    );
    return IgnorePointer(ignoring: !interactive, child: clipped);
  }
}
