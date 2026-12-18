/// Strict validated `nv.res.select_options` flat-word codec and `SelectEvent` index payload
/// helpers matching `nativeview-select` Rust semantics across VM and Web.
library;

import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart' show decodeOptionWords, encodeOptionWords;

/// Maximum number of options permitted in one `nv.res.select_options` resource.
const int nvMaxSelectOptions = 2048;

/// Maximum UTF-8 byte length permitted for any option `value` or `label`.
const int nvMaxSelectStrBytes = 1024;

/// Option flags bit 0: option is disabled and cannot be selected.
const int nvSelectOptionFlagDisabled = 1 << 0;

/// Sentinel `u32` event payload word indicating no option is selected (`None`).
const int nvSelectNone = 0xFFFFFFFF;

/// Encodes an optional zero-based option index into a `u32` `payload[0]` word (`nvSelectNone` for
/// `null`, negative, or out-of-range indices).
int encodeSelectIndex(int? index) {
  if (index == null || index < 0 || index >= nvSelectNone) {
    return nvSelectNone;
  }
  return index;
}

/// Decodes a `u32` `payload[0]` word back into an optional zero-based option index (`null` for
/// [nvSelectNone]).
int? decodeSelectIndex(int word) {
  final u = word & 0xFFFFFFFF;
  return u == nvSelectNone ? null : u;
}

/// Immutable decoded option entry from `nv.res.select_options`.
final class NvSelectOption {
  const NvSelectOption({
    required this.value,
    required this.label,
    this.disabled = false,
  });

  final String value;
  final String label;
  final bool disabled;

  @override
  bool operator ==(Object other) =>
      other is NvSelectOption && other.value == value && other.label == label && other.disabled == disabled;

  @override
  int get hashCode => Object.hash(value, label, disabled);
}

/// Strictly validates and decodes an `nv.res.select_options` little-endian word buffer matching
/// `SelectOptions::validate`, returning an unmodifiable list of [NvSelectOption] or `null` when malformed.
List<NvSelectOption>? decodeSelectOptions(Uint8List bytes) {
  final words = decodeOptionWords(bytes,
      maxItems: nvMaxSelectOptions, maxStrBytes: nvMaxSelectStrBytes, allowedFlags: nvSelectOptionFlagDisabled);
  if (words == null) return null;
  return List<NvSelectOption>.unmodifiable([
    for (final w in words)
      NvSelectOption(value: w.value, label: w.label, disabled: (w.flags & nvSelectOptionFlagDisabled) != 0),
  ]);
}

/// Encodes [items] into the canonical `nv.res.select_options` little-endian flat word buffer, returning
/// `null` if [items] exceeds [nvMaxSelectOptions] or any UTF-8 string exceeds [nvMaxSelectStrBytes].
Uint8List? encodeSelectOptions(List<NvSelectOption> items) => encodeOptionWords(
      [for (final o in items) (flags: o.disabled ? nvSelectOptionFlagDisabled : 0, value: o.value, label: o.label)],
      maxItems: nvMaxSelectOptions,
      maxStrBytes: nvMaxSelectStrBytes,
    );
