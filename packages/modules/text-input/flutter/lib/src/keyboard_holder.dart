import 'package:flutter/foundation.dart' show TargetPlatform, defaultTargetPlatform;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

/// Keeps the keyboard on the screen from when a press ends an edit until the app has answered it. Flutter takes the keyboard
/// away as soon as no field has the focus. The app draws its answer in the next frame and may open a field in it, so the
/// keyboard would go down and come up.
final class KeyboardHolder with TextInputClient {
  const KeyboardHolder();

  /// The app's answer is on the screen after one frame, and the field in it has the focus after the next.
  static const int _frames = 2;

  static EditableTextState? _edited() => switch (FocusManager.instance.primaryFocus?.context) {
        StatefulElement(state: final EditableTextState field) => field,
        final context => context?.findAncestorStateOfType<EditableTextState>(),
      };

  /// Call this before the focus moves. Takes the keyboard from the field that is being edited when it loses the focus, and
  /// lets it go if no field has it by then.
  Future<void> hold() async {
    final hasKeyboard = switch (defaultTargetPlatform) {
      TargetPlatform.android || TargetPlatform.fuchsia || TargetPlatform.iOS => true,
      _ => false,
    };
    final focus = FocusManager.instance.primaryFocus;
    final field = _edited();
    if (!hasKeyboard || focus == null || field == null || field.widget.readOnly) return;
    // The same keyboard, so that the system has nothing to change yet.
    final configuration = field.textInputConfiguration.copyWith(autofillConfiguration: AutofillConfiguration.disabled);
    TextInputConnection? connection;
    void take() {
      if (focus.hasFocus || connection != null || _edited() != null) return;
      connection = TextInput.attach(this, configuration)..setEditingState(TextEditingValue.empty);
    }

    focus.addListener(take);
    for (var i = 0; i < _frames; i++) {
      await WidgetsBinding.instance.endOfFrame;
    }
    focus.removeListener(take);
    if (connection case final held? when held.attached) held.close();
  }

  @override
  TextEditingValue get currentTextEditingValue => TextEditingValue.empty;
  @override
  AutofillScope? get currentAutofillScope => null;
  @override
  void updateEditingValue(TextEditingValue value) {}
  @override
  void performAction(TextInputAction action) {}
  @override
  void performPrivateCommand(String action, Map<String, dynamic> data) {}
  @override
  void updateFloatingCursor(RawFloatingCursorPoint point) {}
  @override
  void showAutocorrectionPromptRect(int start, int end) {}
  @override
  void connectionClosed() {}
}
