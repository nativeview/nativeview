import 'package:flutter/widgets.dart';

/// A [State] whose widget may pass a caller-owned controller ([widgetController]); otherwise the
/// state creates one lazily ([createController]) and disposes it, including when the widget later
/// starts passing its own.
mixin OwnedControllerState<W extends StatefulWidget, C extends ChangeNotifier> on State<W> {
  C? _owned;

  /// The caller-owned controller of the current widget, or `null`.
  C? get widgetController;

  C createController();

  /// The controller in effect: the caller's, else the state-owned one.
  C get controller => widgetController ?? (_owned ??= createController());

  @override
  void didUpdateWidget(covariant W oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widgetController != null) {
      _owned?.dispose();
      _owned = null;
    }
  }

  @override
  void dispose() {
    _owned?.dispose();
    super.dispose();
  }
}
