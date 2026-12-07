// GTK4 `nv.res.text_input_spans` formatter for single-line (`GtkEntry` `PangoAttrList`) and
// multiline (`GtkTextView` / `GtkTextBuffer` managed `GtkTextTag`s).
#pragma once

#include <nv/text_input/spans.hpp>

#include <gtk/gtk.h>

#include <cstddef>
#include <cstdint>
#include <string>
#include <string_view>
#include <unordered_map>

namespace nv::text_input_gtk {

struct GtkSpanStyleKey {
  uint32_t color_rgba = 0u;
  uint32_t background_rgba = 0u;
  uint16_t font_weight = 0u;
  uint16_t flags = 0u;

  friend bool operator==(const GtkSpanStyleKey&, const GtkSpanStyleKey&) = default;
};

struct GtkSpanStyleKeyHash {
  [[nodiscard]] size_t operator()(const GtkSpanStyleKey& k) const noexcept {
    uint64_t h = (static_cast<uint64_t>(k.color_rgba) << 32u) | k.background_rgba;
    h ^= (static_cast<uint64_t>(k.font_weight) << 16u) | k.flags;
    h ^= h >> 33u;
    h *= 0xFF51AFD7ED558CCDULL;
    h ^= h >> 33u;
    return static_cast<size_t>(h);
  }
};

struct AppliedGtkSpans {
  uint32_t spans_res = 0u;
  uint64_t content_hash = 0u;
  std::string applied_text;
  bool active = false;
  std::unordered_map<GtkSpanStyleKey, GtkTextTag*, GtkSpanStyleKeyHash> managed_tags;
};

/// Removes any managed span attributes/tags from `widget` without disturbing cursor, selection, or IME marks.
void clear_gtk_spans(GtkWidget* widget, bool multiline, AppliedGtkSpans& state);

/// Applies decoded `nv.res.text_input_spans` onto `GtkEntry` (`PangoAttrList`) or `GtkTextView`
/// (`GtkTextBuffer` managed `GtkTextTag`s). Skips when composing or unchanged; clears when `secure`
/// is true or no spans are active.
void apply_gtk_spans(GtkWidget* widget, bool multiline, bool secure, bool composing, uint32_t spans_res,
                     const nv::text_input::DecodedTextInputSpans* decoded, std::string_view displayed_text,
                     AppliedGtkSpans& state);

}  // namespace nv::text_input_gtk
