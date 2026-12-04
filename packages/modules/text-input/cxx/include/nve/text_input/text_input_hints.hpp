// Single-source C++20 text-input hint and event-bit helpers consuming generated
// `nve_text_input_tables.generated.h` constants (zero hand-copied discriminants).
#pragma once

#include <cstdint>

#include <nve/generated/nve_abi.generated.h>
#include <nve/text_input/nve_text_input_tables.generated.h>

namespace nve::text_input {

/// Resolves the effective `NVE_INPUT_MODE_*` value (`input_mode` wins when non-`TEXT`, otherwise
/// derives a sensible default keyboard mode from `input_kind`).
[[nodiscard]] constexpr uint32_t effective_input_mode(uint32_t input_mode, uint32_t input_kind) noexcept {
  if (input_mode != NVE_INPUT_MODE_TEXT) return input_mode;
  switch (input_kind) {
    case NVE_INPUT_KIND_EMAIL:
      return NVE_INPUT_MODE_EMAIL;
    case NVE_INPUT_KIND_TEL:
      return NVE_INPUT_MODE_TEL;
    case NVE_INPUT_KIND_URL:
      return NVE_INPUT_MODE_URL;
    case NVE_INPUT_KIND_NUMBER:
      return NVE_INPUT_MODE_DECIMAL;
    case NVE_INPUT_KIND_SEARCH:
      return NVE_INPUT_MODE_SEARCH;
    default:
      return NVE_INPUT_MODE_TEXT;
  }
}

/// `true` when the field must mask input (`secure` flag set or `input_kind == PASSWORD`).
[[nodiscard]] constexpr bool is_secure_input(bool secure, uint32_t input_kind) noexcept {
  return secure || input_kind == NVE_INPUT_KIND_PASSWORD;
}

/// Single-bit listener mask (`NVE_TEXT_INPUT_EVENT_SET_*`) corresponding to `ev`, or `0` when
/// out of range. Switches explicitly over every generated `NveTextInputEvent` enumerator so
/// `-Wswitch` catches any new variant at compile time.
[[nodiscard]] constexpr uint32_t event_set_bit(NveTextInputEvent ev) noexcept {
  switch (ev) {
    case NVE_TEXT_INPUT_EVENT_CHANGE:
      return NVE_TEXT_INPUT_EVENT_SET_CHANGE;
    case NVE_TEXT_INPUT_EVENT_SUBMIT:
      return NVE_TEXT_INPUT_EVENT_SET_SUBMIT;
    case NVE_TEXT_INPUT_EVENT_COMPOSITION_START:
      return NVE_TEXT_INPUT_EVENT_SET_COMPOSITION_START;
    case NVE_TEXT_INPUT_EVENT_COMPOSITION_UPDATE:
      return NVE_TEXT_INPUT_EVENT_SET_COMPOSITION_UPDATE;
    case NVE_TEXT_INPUT_EVENT_COMPOSITION_END:
      return NVE_TEXT_INPUT_EVENT_SET_COMPOSITION_END;
  }
  return 0u;
}

/// `true` when `ev` is a `nve.text_input` table event with discriminant `kind`.
[[nodiscard]] constexpr bool is_text_input_event(const NveEvent& ev, NveTextInputEvent kind) noexcept {
  return ev.table == NVE_TABLE_TEXT_INPUT_KEY && ev.event == static_cast<uint32_t>(kind);
}

}  // namespace nve::text_input
