/// Pure-Dart `nv.text_input` hint resolution and controlled-text sync helpers consuming generated
/// `TextInputTable`, `NvInputKind`, `NvInputMode`, and `NvAutofillHint` constants.
library;

import 'nv_text_input_controlled_policy.generated.dart';
import 'nv_text_input_tables.generated.dart';
import 'nv_text_input_values.generated.dart';

/// Resolves effective `NvInputMode` (`mode` wins when non-`text`, else falls back to `kind`).
int effectiveInputMode(int mode, int kind) {
  if (mode != NvInputMode.text) return mode;
  return switch (kind) {
    NvInputKind.email => NvInputMode.email,
    NvInputKind.tel => NvInputMode.tel,
    NvInputKind.url => NvInputMode.url,
    NvInputKind.number => NvInputMode.decimal,
    NvInputKind.search => NvInputMode.search,
    _ => NvInputMode.text,
  };
}

/// Returns `true` when input masking is active (`secure` flag set or `kind == NvInputKind.password`).
bool isSecureInput(bool secure, int kind) => secure || kind == NvInputKind.password;

/// Single-bit `TextInputTable.listener*` mask for `eventId`, or `0` when unknown.
int textInputEventBit(int eventId) => switch (eventId) {
  TextInputTable.eventChange => TextInputTable.listenerChange,
  TextInputTable.eventSubmit => TextInputTable.listenerSubmit,
  TextInputTable.eventCompositionStart => TextInputTable.listenerCompositionStart,
  TextInputTable.eventCompositionUpdate => TextInputTable.listenerCompositionUpdate,
  TextInputTable.eventCompositionEnd => TextInputTable.listenerCompositionEnd,
  TextInputTable.eventSelectionChange => TextInputTable.listenerSelectionChange,
  TextInputTable.eventSelectionRect => TextInputTable.listenerSelectionRect,
  _ => 0,
};

/// Pure-Dart controlled-text state machine matching Rust `ControlledText`, C++
/// `nv::text_input::ControlledText`, Swift `NvControlledTextState`, and Java `NvControlledText`
/// (web-safe, zero platform dependencies).
final class NvControlledText {
  static const int maxInFlight = NvTextInputControlledPolicy.textInputMaxInFlight;

  String _appValue = '';
  String _dispatched = '';
  final List<String> _inFlight = [];
  int _lastValueGen = 0;
  bool _synced = false;
  bool _writing = false;
  String? _pendingAppValue;
  int? _pendingValueGen;

  String get appValue => _appValue;
  int get lastValueGen => _lastValueGen;
  bool get writing => _writing;
  bool get hasPendingPublish => _pendingAppValue != null;

  /// Records an app publish received while IME composition is active without advancing
  /// [appValue] or [lastValueGen] until composition ends or cancels.
  void deferAppValue(String value, {int? valueGen}) {
    _pendingAppValue = value;
    _pendingValueGen = valueGen != null ? (valueGen & 0xFFFFFFFF) : null;
  }

  /// Clears any publish deferred during active IME composition.
  void clearPendingPublish() {
    _pendingAppValue = null;
    _pendingValueGen = null;
  }

  /// Replays a publish deferred during active IME composition once composition ends without
  /// emitting a new user edit; returns `true` when [appValue] must be written into the widget.
  bool replayPendingPublish(String shown) {
    final pending = _pendingAppValue;
    if (pending == null) return false;
    final gen = _pendingValueGen;
    _pendingAppValue = null;
    _pendingValueGen = null;
    return appPublished(pending, shown, valueGen: gen);
  }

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
    clearPendingPublish();
    if (_inFlight.length == maxInFlight) _inFlight.removeAt(0);
    _inFlight.add(text);
    return true;
  }

  /// Decides whether the host must write [value] into the widget while it currently displays [shown].
  ///
  /// [valueGen] is strictly an explicit application reset generation (unsigned 32-bit, wrapping).
  /// Any change to [valueGen] after the initial sync unconditionally resets the field to [value],
  /// clears [_inFlight], and returns `true` whenever `value != shown` — even if [value] matches
  /// an earlier locally emitted edit or the previous [_appValue]. Same-generation publishes absorb
  /// delayed in-flight echoes without clobbering newer typing, and unrelated frames carrying
  /// unchanged [_appValue] never evict [_inFlight].
  bool appPublished(String value, String shown, {int? valueGen}) {
    clearPendingPublish();
    final gen = valueGen != null ? (valueGen & 0xFFFFFFFF) : _lastValueGen;
    if (_synced && gen != _lastValueGen) {
      _lastValueGen = gen;
      _dispatched = value;
      _inFlight.clear();
      _appValue = value;
      return value != shown;
    }
    _lastValueGen = gen;

    if (_synced && value == _appValue) return false;

    var write = false;
    final echo = _inFlight.indexOf(value);
    if (echo != -1) {
      _inFlight.removeRange(0, echo + 1);
    } else if (!_synced || value != shown) {
      _dispatched = value;
      _inFlight.clear();
      write = true;
    }
    _appValue = value;
    _synced = true;
    return write;
  }

  /// Reconciles a synchronous app answer (and optional explicit reset [valueGen]) after dispatching
  /// an edit; returns `true` when [value] must be written back to the widget (transformed or
  /// rejected edit).
  bool appAnswered(String value, {int? valueGen}) {
    clearPendingPublish();
    if (valueGen != null) _lastValueGen = valueGen & 0xFFFFFFFF;
    _synced = true;
    _inFlight.clear();
    final write = value != _dispatched;
    if (write) _dispatched = value;
    _appValue = value;
    return write;
  }
}
