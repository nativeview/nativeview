/// Pure-Dart canonical UTF-8 selection value type ([NvTextSelection]), zero-allocation
/// UTF-8 ↔ UTF-16 offset conversion helpers, inline event payload codec, and controlled-selection
/// sync/echo tracker ([NvControlledSelection]) for `nv.text_input` (VM + `dart2js` safe).
library;

/// Sentinel written into `payload[2]` when `payload[0..2]` carry an explicit [NvTextSelection]
/// (`[anchorUtf8, focusUtf8, 1, 0, 0, 0]`), distinguishing explicit `(0, 0)` caret reports from
/// zero-filled legacy payloads.
const int nvTextInputEventSelectionPresent = 1;

/// Directional UTF-8 byte selection range inside an `nv.text_input` buffer.
///
/// [anchor] is the fixed end where the selection started and [focus] is the active caret end.
final class NvTextSelection {
  /// Creates a directional selection from [anchor] to [focus] (unsigned 32-bit UTF-8 byte offsets).
  const NvTextSelection(int anchor, int focus)
      : anchor = anchor & 0xFFFFFFFF,
        focus = focus & 0xFFFFFFFF;

  /// Creates a collapsed caret selection at UTF-8 byte [offset].
  const NvTextSelection.collapsed(int offset) : this(offset, offset);

  /// Constructs a directional UTF-8 [NvTextSelection] from UTF-16 `(baseOffset, extentOffset)`
  /// code-unit indices inside [text], clamping mid-surrogate and out-of-bounds offsets safely.
  factory NvTextSelection.fromUtf16Offsets(String text, int baseOffset, int extentOffset) => NvTextSelection(
        utf16OffsetToUtf8Byte(text, baseOffset),
        utf16OffsetToUtf8Byte(text, extentOffset),
      );

  /// Selection anchor (unsigned 32-bit UTF-8 byte offset).
  final int anchor;

  /// Active caret / focus end (unsigned 32-bit UTF-8 byte offset).
  final int focus;

  /// Returns `true` when [anchor] equals [focus] (collapsed caret with no highlighted range).
  bool get isCollapsed => anchor == focus;

  /// Returns the active caret UTF-8 byte offset ([focus]).
  int get caret => focus;

  /// Returns ordered `(start, end)` UTF-8 byte offsets with `start <= end`.
  (int, int) get ordered => anchor <= focus ? (anchor, focus) : (focus, anchor);

  /// Ordered start UTF-8 byte offset (`min(anchor, focus)`).
  int get start => anchor <= focus ? anchor : focus;

  /// Ordered end UTF-8 byte offset (`max(anchor, focus)`).
  int get end => anchor <= focus ? focus : anchor;

  /// Clamps both [anchor] and [focus] down to valid UTF-8 character boundaries within [text].
  NvTextSelection clamp(String text) => NvTextSelection(
        clampUtf8ByteOffset(text, anchor),
        clampUtf8ByteOffset(text, focus),
      );

  /// Converts this UTF-8 selection into directional UTF-16 `(baseOffset, extentOffset)` code-unit
  /// offsets inside [text], clamping mid-codepoint and out-of-bounds offsets safely.
  (int, int) toUtf16Offsets(String text) => (
        utf8ByteToUtf16Offset(text, anchor),
        utf8ByteToUtf16Offset(text, focus),
      );

  /// Encodes this selection into the 6-word inline `NvEvent` payload (`[anchor, focus, 1, 0, 0, 0]`).
  List<int> toPayload() => encodeTextInputSelectionPayload(this);

  @override
  bool operator ==(Object other) =>
      other is NvTextSelection && other.anchor == anchor && other.focus == focus;

  @override
  int get hashCode => Object.hash(anchor, focus);

  @override
  String toString() => 'NvTextSelection($anchor, $focus)';
}

/// Encodes [selection] into the 6-word inline `NvEvent` payload
/// (`[anchorUtf8, focusUtf8, nvTextInputEventSelectionPresent, 0, 0, 0]`).
List<int> encodeTextInputSelectionPayload(NvTextSelection selection) => <int>[
      selection.anchor & 0xFFFFFFFF,
      selection.focus & 0xFFFFFFFF,
      nvTextInputEventSelectionPresent,
      0,
      0,
      0,
    ];

/// Decodes an explicit [NvTextSelection] from a 6-word inline `NvEvent` payload, returning `null`
/// when [payload] is absent, shorter than 3 words, or `payload[2] != nvTextInputEventSelectionPresent`.
NvTextSelection? decodeTextInputSelectionPayload(List<int>? payload) {
  if (payload == null || payload.length < 3) return null;
  if ((payload[2] & 0xFFFFFFFF) != nvTextInputEventSelectionPresent) return null;
  return NvTextSelection(payload[0] & 0xFFFFFFFF, payload[1] & 0xFFFFFFFF);
}

/// Clamps [byteOffset] down to a valid UTF-8 character boundary within [text] (matching Rust
/// `str::floor_char_boundary(byte_offset.min(text.len()))`).
int clampUtf8ByteOffset(String text, int byteOffset) {
  if (byteOffset <= 0 || text.isEmpty) return 0;
  final n = text.length;
  var u16Pos = 0;
  var bytePos = 0;
  while (u16Pos < n) {
    final (stepU16, stepUtf8) = _advanceCodePoint(text, u16Pos, n);
    if (bytePos + stepUtf8 > byteOffset) {
      return bytePos;
    }
    u16Pos += stepU16;
    bytePos += stepUtf8;
  }
  return bytePos;
}

/// Converts a UTF-8 byte offset in [text] to a UTF-16 code-unit offset without intermediate
/// allocations, clamping out-of-bounds or mid-codepoint offsets down to a scalar boundary.
int utf8ByteToUtf16Offset(String text, int byteOffset) {
  if (byteOffset <= 0 || text.isEmpty) return 0;
  final n = text.length;
  var u16Pos = 0;
  var bytePos = 0;
  while (u16Pos < n) {
    final (stepU16, stepUtf8) = _advanceCodePoint(text, u16Pos, n);
    if (bytePos + stepUtf8 > byteOffset) {
      return u16Pos;
    }
    u16Pos += stepU16;
    bytePos += stepUtf8;
  }
  return u16Pos;
}

/// Converts a UTF-16 code-unit offset in [text] to a UTF-8 byte offset without intermediate
/// allocations.
///
/// If [utf16Offset] lands on the trailing surrogate of a 2-unit UTF-16 pair (e.g. an emoji),
/// clamps down to the start byte of that Unicode scalar value so the result is always a valid
/// UTF-8 character boundary. Out-of-bounds offsets clamp to `[0, utf8ByteLength(text)]`.
int utf16OffsetToUtf8Byte(String text, int utf16Offset) {
  if (utf16Offset <= 0 || text.isEmpty) return 0;
  final n = text.length;
  var u16Pos = 0;
  var bytePos = 0;
  while (u16Pos < n) {
    if (u16Pos >= utf16Offset) {
      return bytePos;
    }
    final (stepU16, stepUtf8) = _advanceCodePoint(text, u16Pos, n);
    if (u16Pos + stepU16 > utf16Offset) {
      // Mid-surrogate pair -> clamp down to the scalar boundary.
      return bytePos;
    }
    u16Pos += stepU16;
    bytePos += stepUtf8;
  }
  return bytePos;
}

/// Clamps [utf16Offset] into `[0, text.length]` without splitting a valid UTF-16 surrogate pair
/// (snapping a mid-surrogate offset down by 1 to the leading surrogate).
int clampUtf16Offset(String text, int utf16Offset) {
  if (utf16Offset <= 0 || text.isEmpty) return 0;
  final n = text.length;
  if (utf16Offset >= n) return n;
  final cu = text.codeUnitAt(utf16Offset);
  if (cu >= 0xDC00 && cu <= 0xDFFF) {
    final prev = text.codeUnitAt(utf16Offset - 1);
    if (prev >= 0xD800 && prev <= 0xDBFF) {
      return utf16Offset - 1;
    }
  }
  return utf16Offset;
}

(int, int) _advanceCodePoint(String text, int u16Pos, int n) {
  final c = text.codeUnitAt(u16Pos);
  if (c < 0x80) return (1, 1);
  if (c < 0x800) return (1, 2);
  if (c >= 0xD800 && c <= 0xDBFF && u16Pos + 1 < n) {
    final next = text.codeUnitAt(u16Pos + 1);
    if (next >= 0xDC00 && next <= 0xDFFF) {
      return (2, 4);
    }
  }
  return (1, 3);
}

/// Pure-Dart controlled-selection state machine for `nv.text_input` (`selection_start`,
/// `selection_end`, `selection_gen`), suppressing echo loops and IME composition churn
/// (web-safe, zero platform dependencies).
final class NvControlledSelection {
  int _lastSelectionGen = 0;
  NvTextSelection? _lastSelection;
  NvTextSelection? _pendingSelection;
  int? _pendingSelectionGen;

  /// Last non-zero `selection_gen` applied (or `0` when currently host-owned).
  int get lastSelectionGen => _lastSelectionGen;

  /// Last canonical UTF-8 selection applied or reported by the host, or `null` if none yet.
  NvTextSelection? get lastSelection => _lastSelection;

  /// Whether a controlled selection publish was deferred while IME composition is active.
  bool get hasPendingPublish => _pendingSelection != null;

  /// Records a published `(selection, selectionGen)` received while IME composition is active
  /// without advancing [lastSelectionGen] until composition ends or cancels.
  ///
  /// `selectionGen == 0` hands selection back to the host immediately (resets [lastSelectionGen]
  /// and drops any pending publish); a generation equal to [lastSelectionGen] is already applied.
  void deferAppSelection(NvTextSelection selection, {required int selectionGen}) {
    final gen = selectionGen & 0xFFFFFFFF;
    if (gen == 0) {
      _clearPendingPublish();
      _lastSelectionGen = 0;
      return;
    }
    if (gen == _lastSelectionGen) return;
    _pendingSelection = selection;
    _pendingSelectionGen = gen;
  }

  /// Drops a deferred selection publish superseded by a committing user / IME edit while marking
  /// its `selectionGen` as consumed, so the next frame still carrying that generation does not
  /// yank the caret back to the stale pre-commit offsets.
  void consumePendingGenOnUserEdit() {
    final gen = _pendingSelectionGen;
    if (gen != null) _lastSelectionGen = gen;
    _clearPendingPublish();
  }

  void _clearPendingPublish() {
    _pendingSelection = null;
    _pendingSelectionGen = null;
  }

  /// Replays a selection publish deferred during active IME composition once composition ends
  /// without emitting a committing user edit; returns the clamped [NvTextSelection] to apply into
  /// the widget, or `null` when no write is needed.
  NvTextSelection? replayPendingPublish(String text) {
    final pending = _pendingSelection;
    final gen = _pendingSelectionGen;
    if (pending == null || gen == null) return null;
    _clearPendingPublish();
    return appPublished(pending, text, selectionGen: gen);
  }

  /// Decides whether the host must apply [selection] into the widget for [text].
  ///
  /// - `selectionGen == 0` means host-owned: resets [lastSelectionGen] to `0` and returns `null`.
  /// - When `selectionGen != 0` and differs from [lastSelectionGen], clamps [selection] to valid
  ///   UTF-8 scalar boundaries in [text], records it as the echo baseline, advances
  ///   [lastSelectionGen], and returns the clamped [NvTextSelection] to apply.
  /// - When `selectionGen` matches [lastSelectionGen], returns `null`.
  NvTextSelection? appPublished(
    NvTextSelection selection,
    String text, {
    required int selectionGen,
  }) {
    _clearPendingPublish();
    final gen = selectionGen & 0xFFFFFFFF;
    if (gen == 0) {
      _lastSelectionGen = 0;
      return null;
    }
    if (gen == _lastSelectionGen) {
      return null;
    }
    _lastSelectionGen = gen;
    final clamped = selection.clamp(text);
    _lastSelection = clamped;
    return clamped;
  }

  /// Records the live [selection] (e.g. after a host-applied text write or a `Change` event that
  /// already carried the selection inline) so subsequent identical callbacks do not echo.
  void recordSelection(NvTextSelection selection) {
    _lastSelection = selection;
  }

  /// Returns `true` when [selection] is a new user caret/selection change that should emit
  /// `TextInputTable.eventSelectionChange` (suppressed during IME composition or when unchanged).
  bool userSelectionChanged(NvTextSelection selection, {bool composing = false}) {
    if (composing) return false;
    if (_lastSelection == selection) return false;
    _lastSelection = selection;
    return true;
  }

  /// Resets all tracked selection state.
  void reset() {
    _lastSelectionGen = 0;
    _lastSelection = null;
    _clearPendingPublish();
  }
}
