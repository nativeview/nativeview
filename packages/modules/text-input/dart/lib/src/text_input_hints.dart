/// Pure-Dart `nve.text_input` hint resolution and controlled-text sync helpers consuming generated
/// `TextInputTable`, `NveInputKind`, `NveInputMode`, and `NveAutofillHint` constants.
library;

import 'nve_text_input_tables.generated.dart';
import 'nve_text_input_values.generated.dart';

/// Resolves effective `NveInputMode` (`mode` wins when non-`text`, else falls back to `kind`).
int effectiveInputMode(int mode, int kind) {
  if (mode != NveInputMode.text) return mode;
  return switch (kind) {
    NveInputKind.email => NveInputMode.email,
    NveInputKind.tel => NveInputMode.tel,
    NveInputKind.url => NveInputMode.url,
    NveInputKind.number => NveInputMode.decimal,
    NveInputKind.search => NveInputMode.search,
    _ => NveInputMode.text,
  };
}

/// Returns `true` when input masking is active (`secure` flag set or `kind == NveInputKind.password`).
bool isSecureInput(bool secure, int kind) => secure || kind == NveInputKind.password;

/// Single-bit `TextInputTable.listener*` mask for `eventId`, or `0` when out of range.
int textInputEventBit(int eventId) {
  if (eventId < TextInputTable.eventChange || eventId > TextInputTable.eventCompositionEnd) {
    return 0;
  }
  return 1 << eventId;
}

/// Pure-Dart controlled-text state machine matching C++ `nve::text_input::ControlledText` and
/// Swift `NveControlledTextState` (web-safe, zero platform dependencies).
final class NveControlledText {
  static const int maxInFlight = 32;

  String _appValue = '';
  String _dispatched = '';
  final List<String> _inFlight = [];
  int _lastValueGen = 0;
  bool _synced = false;
  bool _writing = false;

  String get appValue => _appValue;
  int get lastValueGen => _lastValueGen;
  bool get writing => _writing;

  /// Runs [body] inside a host-write guard so native change callbacks are not dispatched as edits.
  R withHostWrite<R>(R Function() body) {
    final prev = _writing;
    _writing = true;
    try {
      return body();
    } finally {
      _writing = prev;
    }
  }

  /// Returns `true` when [text] is a new user edit to dispatch as `TextInputTable.eventChange`.
  bool userEdited(String text) {
    if (_writing || text == _dispatched) return false;
    _dispatched = text;
    if (_inFlight.length == maxInFlight) _inFlight.removeAt(0);
    _inFlight.add(text);
    return true;
  }

  /// Decides whether the host must write [value] into the widget while it currently displays [shown].
  bool appPublished(String value, String shown, {int? valueGen}) {
    final gen = valueGen ?? _lastValueGen;
    if (_synced && gen != _lastValueGen) {
      _lastValueGen = gen;
      _dispatched = value;
      _inFlight.clear();
      _appValue = value;
      return value != shown;
    }
    _lastValueGen = gen;

    var write = false;
    final echo = _inFlight.indexOf(value);
    if (echo != -1) {
      _inFlight.removeRange(0, echo + 1);
    } else if (!_synced || (value != _appValue && value != shown)) {
      _dispatched = value;
      _inFlight.clear();
      write = true;
    }
    _appValue = value;
    _synced = true;
    return write;
  }

  /// Reconciles a synchronous app answer after dispatching an edit; returns `true` when [value]
  /// must be written back to the widget (transformed or rejected edit).
  bool appAnswered(String value) {
    _synced = true;
    _inFlight.clear();
    final write = value != _dispatched;
    if (write) _dispatched = value;
    _appValue = value;
    return write;
  }
}
