// Shared `nv.text_input` selection payload helpers and controlled `selection_gen` +
// echo-suppression tracker (`ControlledSelection`).
#pragma once

#include "nv/text_input/offsets.hpp"

#include <array>
#include <cstdint>
#include <optional>
#include <string_view>

namespace nv::text_input {

/// Clamps both `anchor` and `focus` to valid UTF-8 character boundaries within `utf8`.
[[nodiscard]] constexpr TextSelection clamp_selection(TextSelection sel, std::string_view utf8) noexcept {
  return clamp_text_selection(utf8, sel);
}

/// Encodes `(anchor_utf8, focus_utf8)` into the 6-word inline event payload `[anchor, focus, 1, 0, 0, 0]`.
[[nodiscard]] constexpr std::array<uint32_t, 6> make_selection_payload(uint32_t anchor_utf8,
                                                                       uint32_t focus_utf8) noexcept {
  return encode_selection_payload(TextSelection{anchor_utf8, focus_utf8});
}

/// Encodes `sel` into the 6-word inline event payload `[anchor, focus, 1, 0, 0, 0]`.
[[nodiscard]] constexpr std::array<uint32_t, 6> make_selection_payload(TextSelection sel) noexcept {
  return encode_selection_payload(sel);
}

/// Decodes an explicit `TextSelection` from a 6-word inline event payload, returning `std::nullopt`
/// when `payload[2] != kTextInputEventSelectionPresent`.
[[nodiscard]] constexpr std::optional<TextSelection> decode_selection_payload(
    const std::array<uint32_t, 6>& payload) noexcept {
  if (payload[2u] != kTextInputEventSelectionPresent) return std::nullopt;
  return TextSelection{payload[0u], payload[1u]};
}

/// Per-field controlled selection tracker: applies programmatic `selection_gen` transitions once
/// (`0` = host-owned; any non-zero change commands host write) and suppresses duplicate / echoed
/// native `SelectionChange` notifications.
class ControlledSelection {
 public:
  /// Returns `true` when `sel_gen` is non-zero and differs from `last_selection_gen_`.
  /// When `sel_gen == 0`, resets `last_selection_gen_` to `0` (host-owned) so a subsequent
  /// `0 -> 1` transition re-triggers cleanly, and returns `false`.
  [[nodiscard]] bool should_apply(uint32_t sel_gen) noexcept {
    if (sel_gen == 0u) {
      last_selection_gen_ = 0u;
      return false;
    }
    return sel_gen != last_selection_gen_;
  }

  /// Records a programmatic selection applied for `sel_gen`, updating the echo baseline so
  /// synchronous or deferred native notifications for the same `(anchor, focus)` are absorbed.
  void record_applied(uint32_t sel_gen, uint32_t anchor, uint32_t focus) noexcept {
    last_selection_gen_ = sel_gen;
    has_emitted_ = true;
    last_emitted_anchor_ = anchor;
    last_emitted_focus_ = focus;
  }

  void record_applied(uint32_t sel_gen, TextSelection sel) noexcept {
    record_applied(sel_gen, sel.anchor, sel.focus);
  }

  /// Records a selection already attached atomically to a `Change` event so an immediately
  /// following native selection signal for the same `(anchor, focus)` does not emit a duplicate
  /// `SelectionChange`.
  void record_emitted(uint32_t anchor, uint32_t focus) noexcept {
    has_emitted_ = true;
    last_emitted_anchor_ = anchor;
    last_emitted_focus_ = focus;
  }

  void record_emitted(TextSelection sel) noexcept { record_emitted(sel.anchor, sel.focus); }

  /// Native widget reported user caret/selection `(anchor, focus)` (UTF-8 bytes).
  /// Returns `true` when it differs from the last emitted/applied selection and should be
  /// dispatched as `NV_TEXT_INPUT_EVENT_SELECTION_CHANGE`.
  [[nodiscard]] bool on_host_selection(uint32_t anchor, uint32_t focus) noexcept {
    if (has_emitted_ && last_emitted_anchor_ == anchor && last_emitted_focus_ == focus) {
      return false;
    }
    has_emitted_ = true;
    last_emitted_anchor_ = anchor;
    last_emitted_focus_ = focus;
    return true;
  }

  [[nodiscard]] bool on_host_selection(TextSelection sel) noexcept {
    return on_host_selection(sel.anchor, sel.focus);
  }

  [[nodiscard]] static constexpr std::array<uint32_t, 6> make_selection_payload(
      uint32_t anchor, uint32_t focus) noexcept {
    return nv::text_input::make_selection_payload(anchor, focus);
  }

  [[nodiscard]] static constexpr std::array<uint32_t, 6> make_selection_payload(TextSelection sel) noexcept {
    return nv::text_input::make_selection_payload(sel);
  }

  [[nodiscard]] uint32_t last_selection_gen() const noexcept { return last_selection_gen_; }
  [[nodiscard]] uint32_t last_emitted_anchor() const noexcept { return last_emitted_anchor_; }
  [[nodiscard]] uint32_t last_emitted_focus() const noexcept { return last_emitted_focus_; }
  [[nodiscard]] TextSelection last_selection() const noexcept {
    return TextSelection{last_emitted_anchor_, last_emitted_focus_};
  }
  [[nodiscard]] bool has_emitted() const noexcept { return has_emitted_; }

  void reset() noexcept {
    last_selection_gen_ = 0u;
    last_emitted_anchor_ = 0u;
    last_emitted_focus_ = 0u;
    has_emitted_ = false;
  }

 private:
  uint32_t last_selection_gen_ = 0u;
  uint32_t last_emitted_anchor_ = 0u;
  uint32_t last_emitted_focus_ = 0u;
  bool has_emitted_ = false;
};

}  // namespace nv::text_input
