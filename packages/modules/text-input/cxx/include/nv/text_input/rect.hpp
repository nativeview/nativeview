// Single-source C++20 `nv.text_input` caret/selection bounding-rect payload codec, clipping, and
// per-field query/dedup tracker shared by Apple, GTK4, Qt Widgets/Quick, and Windows leaves.
#pragma once

#include "nv/text_input/nv_text_input_selection_policy.generated.h"
#include "nv/text_input/offsets.hpp"

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdint>
#include <optional>
#include <string_view>

namespace nv::text_input {

/// Surface-space caret or selection bounding rectangle (`TextInputEvent::SelectionRect = 6`).
struct TextSelectionRect {
  float x = 0.0f;
  float y = 0.0f;
  float width = 0.0f;
  float height = 0.0f;
  bool is_range = false;
  bool clipped = false;
  bool rtl = false;
  bool composing = false;
  uint32_t query_gen = 0u;

  [[nodiscard]] bool same_bits(const TextSelectionRect& o) const noexcept {
    return std::bit_cast<uint32_t>(x) == std::bit_cast<uint32_t>(o.x) &&
           std::bit_cast<uint32_t>(y) == std::bit_cast<uint32_t>(o.y) &&
           std::bit_cast<uint32_t>(width) == std::bit_cast<uint32_t>(o.width) &&
           std::bit_cast<uint32_t>(height) == std::bit_cast<uint32_t>(o.height) &&
           is_range == o.is_range && clipped == o.clipped && rtl == o.rtl &&
           composing == o.composing && query_gen == o.query_gen;
  }
};

/// Sanitizes non-finite/negative dimensions and encodes `r` into 6 inline `NvEvent` payload words.
[[nodiscard]] inline std::array<uint32_t, 6> encode_selection_rect_payload(const TextSelectionRect& r) noexcept {
  const auto clean = [](float v) noexcept { return std::isfinite(v) ? v : 0.0f; };
  const auto clean_dim = [](float v) noexcept { return (std::isfinite(v) && v > 0.0f) ? v : 0.0f; };
  uint32_t flags = NV_TEXT_INPUT_RECT_FLAG_PRESENT;
  if (r.is_range) flags |= NV_TEXT_INPUT_RECT_FLAG_RANGE;
  if (r.clipped) flags |= NV_TEXT_INPUT_RECT_FLAG_CLIPPED;
  if (r.rtl) flags |= NV_TEXT_INPUT_RECT_FLAG_RTL;
  if (r.composing) flags |= NV_TEXT_INPUT_RECT_FLAG_COMPOSING;
  return {
      std::bit_cast<uint32_t>(clean(r.x)),
      std::bit_cast<uint32_t>(clean(r.y)),
      std::bit_cast<uint32_t>(clean_dim(r.width)),
      std::bit_cast<uint32_t>(clean_dim(r.height)),
      flags,
      r.query_gen,
  };
}

/// Decodes a 6-word inline `SelectionRect` payload; returns `std::nullopt` if malformed/non-finite.
[[nodiscard]] inline std::optional<TextSelectionRect> decode_selection_rect_payload(
    const std::array<uint32_t, 6>& words) noexcept {
  const uint32_t flags = words[4u];
  if ((flags & NV_TEXT_INPUT_RECT_FLAG_PRESENT) == 0u) return std::nullopt;
  const float x = std::bit_cast<float>(words[0u]);
  const float y = std::bit_cast<float>(words[1u]);
  const float w = std::bit_cast<float>(words[2u]);
  const float h = std::bit_cast<float>(words[3u]);
  if (!std::isfinite(x) || !std::isfinite(y) || !std::isfinite(w) || !std::isfinite(h) || w < 0.0f || h < 0.0f) {
    return std::nullopt;
  }
  return TextSelectionRect{
      x, y, w, h,
      (flags & NV_TEXT_INPUT_RECT_FLAG_RANGE) != 0u,
      (flags & NV_TEXT_INPUT_RECT_FLAG_CLIPPED) != 0u,
      (flags & NV_TEXT_INPUT_RECT_FLAG_RTL) != 0u,
      (flags & NV_TEXT_INPUT_RECT_FLAG_COMPOSING) != 0u,
      words[5u],
  };
}

/// Clips a raw surface-space box against the field's surface viewport and sets `clipped` metadata.
[[nodiscard]] inline TextSelectionRect finalize_selection_rect(float rx, float ry, float rw, float rh, float fx,
                                                               float fy, float fw, float fh, bool is_range, bool rtl,
                                                               bool composing, uint32_t query_gen) noexcept {
  const float fx1 = fx + std::max(0.0f, fw);
  const float fy1 = fy + std::max(0.0f, fh);
  const float rx1 = rx + std::max(0.0f, rw);
  const float ry1 = ry + std::max(0.0f, rh);
  const bool clipped = rx < fx - 0.5f || rx1 > fx1 + 0.5f || ry < fy - 0.5f || ry1 > fy1 + 0.5f;
  const float cx0 = std::clamp(rx, fx, fx1);
  const float cy0 = std::clamp(ry, fy, fy1);
  const float cx1 = std::clamp(rx1, fx, fx1);
  const float cy1 = std::clamp(ry1, fy, fy1);
  const float w = is_range ? std::max(0.0f, cx1 - cx0) : std::max(2.0f, rw);
  const float h = std::max(cy1 - cy0, is_range ? 0.0f : std::max(1.0f, rh));
  return TextSelectionRect{cx0, cy0, w, h, is_range, clipped, rtl, composing, query_gen};
}

/// Resolved UTF-8 byte query range for a `rect_query_{start,end,gen}` request.
struct ResolvedRectQuery {
  uint32_t lo = 0u;
  uint32_t hi = 0u;
  bool is_live = true;
};

inline constexpr uint32_t kRectQueryLive = static_cast<uint32_t>(NV_TEXT_INPUT_RECT_QUERY_LIVE);

[[nodiscard]] inline ResolvedRectQuery resolve_rect_query(std::string_view displayed, uint32_t query_start,
                                                          uint32_t query_end, uint32_t query_gen,
                                                          TextSelection live_sel) noexcept {
  // Live updates (`query_gen == 0`) always measure the active selection, ignoring any retained
  // explicit query bounds left in `nv.text_input.rect_query_{start,end}`.
  if (query_gen == 0u || query_start == kRectQueryLive) {
    const TextSelection ord = clamp_text_selection(displayed, live_sel).ordered();
    return {ord.anchor, ord.focus, true};
  }
  const TextSelection ord = clamp_text_selection(displayed, TextSelection{query_start, query_end}).ordered();
  return {ord.anchor, ord.focus, false};
}

/// Per-field generation tracking and steady-state deduplication for `TextInputEvent::SelectionRect`.
class ControlledSelectionRect {
 public:
  /// Returns `true` when `query_gen` is a new non-zero explicit query that has not yet been
  /// answered and acknowledged via `ack_query(query_gen)`. `query_gen == 0` resets tracking so a
  /// future `0 -> 1` transition fires again.
  [[nodiscard]] bool has_pending_query(uint32_t query_gen) noexcept {
    if (query_gen == 0u) {
      last_query_gen_ = 0u;
      return false;
    }
    return query_gen != last_query_gen_;
  }

  /// Marks `query_gen` as answered once measurement and emission succeed.
  void ack_query(uint32_t query_gen) noexcept {
    if (query_gen != 0u) last_query_gen_ = query_gen;
  }

  [[nodiscard]] uint32_t last_query_gen() const noexcept { return last_query_gen_; }

  /// Restores the prior generation when a synchronous delivery fails mid-flight.
  void restore_query_gen(uint32_t gen) noexcept { last_query_gen_ = gen; }

  /// Deduplicates live (`query_gen == 0`) updates while always permitting explicit query answers.
  [[nodiscard]] bool should_emit(const TextSelectionRect& rect) noexcept {
    if (rect.query_gen != 0u) return true;
    if (has_emitted_ && last_emitted_.same_bits(rect)) return false;
    has_emitted_ = true;
    last_emitted_ = rect;
    return true;
  }

  /// Clears live dedup baseline when the `SelectionRect` listener turns off so re-enabling
  /// tracking at an unchanged caret emits a fresh initial rect.
  void on_unsubscribed() noexcept { has_emitted_ = false; }

  void reset() noexcept {
    last_query_gen_ = 0u;
    has_emitted_ = false;
  }

 private:
  uint32_t last_query_gen_ = 0u;
  TextSelectionRect last_emitted_{};
  bool has_emitted_ = false;
};

}  // namespace nv::text_input
