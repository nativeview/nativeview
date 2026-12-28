// Single-source C++20 text-input hint and event-bit helpers consuming generated
// `nv_text_input_tables.generated.h` constants (zero hand-copied discriminants).
#pragma once

#include <cstdint>

#include <nv/generated/nv_abi.generated.h>
#include <nv/text_input/nv_text_input_tables.generated.h>

namespace nv::text_input {

/// Resolves the effective `NV_INPUT_MODE_*` value (`input_mode` wins when non-`TEXT`, otherwise
/// derives a sensible default keyboard mode from `input_kind`).
[[nodiscard]] constexpr uint32_t effective_input_mode(uint32_t input_mode, uint32_t input_kind) noexcept {
  if (input_mode != NV_INPUT_MODE_TEXT) return input_mode;
  switch (input_kind) {
    case NV_INPUT_KIND_EMAIL:
      return NV_INPUT_MODE_EMAIL;
    case NV_INPUT_KIND_TEL:
      return NV_INPUT_MODE_TEL;
    case NV_INPUT_KIND_URL:
      return NV_INPUT_MODE_URL;
    case NV_INPUT_KIND_NUMBER:
      return NV_INPUT_MODE_DECIMAL;
    case NV_INPUT_KIND_SEARCH:
      return NV_INPUT_MODE_SEARCH;
    default:
      return NV_INPUT_MODE_TEXT;
  }
}

/// `true` when the field must mask input (`secure` flag set or `input_kind == PASSWORD`).
[[nodiscard]] constexpr bool is_secure_input(bool secure, uint32_t input_kind) noexcept {
  return secure || input_kind == NV_INPUT_KIND_PASSWORD;
}

/// Single-bit listener mask (`NV_TEXT_INPUT_EVENT_SET_*`) corresponding to `ev`, or `0` when
/// out of range. Switches explicitly over every generated `NvTextInputEvent` enumerator so
/// `-Wswitch` catches any new variant at compile time.
[[nodiscard]] constexpr uint32_t event_set_bit(NvTextInputEvent ev) noexcept {
  switch (ev) {
    case NV_TEXT_INPUT_EVENT_CHANGE:
      return NV_TEXT_INPUT_EVENT_SET_CHANGE;
    case NV_TEXT_INPUT_EVENT_SUBMIT:
      return NV_TEXT_INPUT_EVENT_SET_SUBMIT;
    case NV_TEXT_INPUT_EVENT_COMPOSITION_START:
      return NV_TEXT_INPUT_EVENT_SET_COMPOSITION_START;
    case NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE:
      return NV_TEXT_INPUT_EVENT_SET_COMPOSITION_UPDATE;
    case NV_TEXT_INPUT_EVENT_COMPOSITION_END:
      return NV_TEXT_INPUT_EVENT_SET_COMPOSITION_END;
    case NV_TEXT_INPUT_EVENT_SELECTION_CHANGE:
      return NV_TEXT_INPUT_EVENT_SET_SELECTION_CHANGE;
    case NV_TEXT_INPUT_EVENT_SELECTION_RECT:
      return NV_TEXT_INPUT_EVENT_SET_SELECTION_RECT;
  }
  return 0u;
}

/// `true` when `ev` is a `nv.text_input` table event with discriminant `kind`.
[[nodiscard]] constexpr bool is_text_input_event(const NvEvent& ev, NvTextInputEvent kind) noexcept {
  return ev.table == NV_TABLE_TEXT_INPUT_KEY && ev.event == static_cast<uint32_t>(kind);
}

}  // namespace nv::text_input
