// GTK4 `nv.res.text_input_spans` implementation (`PangoAttrList` for `GtkEntry`, managed
// `GtkTextTag`s for `GtkTextView` / `GtkTextBuffer`).
#include "Spans.hpp"

#include <algorithm>
#include <unordered_set>

namespace nv::text_input_gtk {

namespace {

using nv::text_input::DecodedTextInputSpans;
using nv::text_input::TextInputSpan;
using nv::text_input::Utf8OffsetCursor;
using nv::text_input::clamp_span_to_utf8;
using nv::text_input::span_rgba_a;
using nv::text_input::span_rgba_b;
using nv::text_input::span_rgba_g;
using nv::text_input::span_rgba_r;

[[nodiscard]] constexpr guint16 u8_to_pango16(uint8_t c) noexcept {
  return static_cast<guint16>(static_cast<uint32_t>(c) * 257u);
}

[[nodiscard]] GdkRGBA rgba_to_gdk(uint32_t rgba) noexcept {
  return GdkRGBA{
      static_cast<float>(span_rgba_r(rgba)) / 255.0f,
      static_cast<float>(span_rgba_g(rgba)) / 255.0f,
      static_cast<float>(span_rgba_b(rgba)) / 255.0f,
      static_cast<float>(span_rgba_a(rgba)) / 255.0f,
  };
}

void apply_entry_spans(GtkEntry* entry, const DecodedTextInputSpans& decoded, std::string_view text) {
  PangoAttrList* attrs = pango_attr_list_new();
  for (const TextInputSpan& span : decoded.spans) {
    if (!span.has_style()) continue;
    const auto clamped = clamp_span_to_utf8(text, span.start_byte, span.end_byte);
    if (!clamped) continue;
    const guint start_b = static_cast<guint>(clamped->first);
    const guint end_b = static_cast<guint>(clamped->second);
    const auto insert = [&](PangoAttribute* attr) {
      attr->start_index = start_b;
      attr->end_index = end_b;
      pango_attr_list_insert(attrs, attr);
    };
    if (span.has_color()) {
      insert(pango_attr_foreground_new(u8_to_pango16(span_rgba_r(span.color_rgba)),
                                       u8_to_pango16(span_rgba_g(span.color_rgba)),
                                       u8_to_pango16(span_rgba_b(span.color_rgba))));
      const uint8_t a = span_rgba_a(span.color_rgba);
      if (a < 255u) insert(pango_attr_foreground_alpha_new(u8_to_pango16(a)));
    }
    if (span.has_background()) {
      insert(pango_attr_background_new(u8_to_pango16(span_rgba_r(span.background_rgba)),
                                       u8_to_pango16(span_rgba_g(span.background_rgba)),
                                       u8_to_pango16(span_rgba_b(span.background_rgba))));
      const uint8_t a = span_rgba_a(span.background_rgba);
      if (a < 255u) insert(pango_attr_background_alpha_new(u8_to_pango16(a)));
    }
    if (span.font_weight != 0u) {
      insert(pango_attr_weight_new(static_cast<PangoWeight>(std::clamp<int>(span.font_weight, 100, 1000))));
    }
    if (span.italic()) insert(pango_attr_style_new(PANGO_STYLE_ITALIC));
    if (span.underline()) insert(pango_attr_underline_new(PANGO_UNDERLINE_SINGLE));
    if (span.strikethrough()) insert(pango_attr_strikethrough_new(TRUE));
    if (span.monospace()) insert(pango_attr_family_new("monospace"));
  }
  gtk_entry_set_attributes(entry, attrs);
  pango_attr_list_unref(attrs);
}

GtkTextTag* get_or_create_tag(GtkTextBuffer* buf, AppliedGtkSpans& state, const TextInputSpan& span,
                              const GtkSpanStyleKey& key) {
  if (const auto it = state.managed_tags.find(key); it != state.managed_tags.end()) {
    return it->second;
  }
  GtkTextTag* tag = gtk_text_buffer_create_tag(buf, nullptr, nullptr);
  if (tag == nullptr) return nullptr;
  if (span.has_color()) {
    const GdkRGBA fg = rgba_to_gdk(span.color_rgba);
    g_object_set(tag, "foreground-rgba", &fg, nullptr);
  }
  if (span.has_background()) {
    const GdkRGBA bg = rgba_to_gdk(span.background_rgba);
    g_object_set(tag, "background-rgba", &bg, nullptr);
  }
  if (span.font_weight != 0u) {
    g_object_set(tag, "weight", std::clamp<int>(span.font_weight, 100, 1000), nullptr);
  }
  if (span.italic()) g_object_set(tag, "style", PANGO_STYLE_ITALIC, nullptr);
  if (span.underline()) g_object_set(tag, "underline", PANGO_UNDERLINE_SINGLE, nullptr);
  if (span.strikethrough()) g_object_set(tag, "strikethrough", TRUE, nullptr);
  if (span.monospace()) g_object_set(tag, "family", "monospace", nullptr);
  state.managed_tags.emplace(key, tag);
  return tag;
}

void apply_text_view_spans(GtkTextView* view, const DecodedTextInputSpans& decoded, std::string_view text,
                           AppliedGtkSpans& state) {
  GtkTextBuffer* buf = gtk_text_view_get_buffer(view);
  if (buf == nullptr) return;
  GtkTextIter buf_start, buf_end;
  gtk_text_buffer_get_bounds(buf, &buf_start, &buf_end);
  for (const auto& [key, tag] : state.managed_tags) {
    if (tag != nullptr) gtk_text_buffer_remove_tag(buf, tag, &buf_start, &buf_end);
  }

  std::unordered_set<GtkSpanStyleKey, GtkSpanStyleKeyHash> used;
  used.reserve(decoded.spans.size());
  Utf8OffsetCursor cur(text);
  for (const TextInputSpan& span : decoded.spans) {
    if (!span.has_style()) continue;
    const auto clamped = clamp_span_to_utf8(text, span.start_byte, span.end_byte);
    if (!clamped) continue;
    if (clamped->first < cur.byte_pos) cur = Utf8OffsetCursor(text);
    cur.advance_to_byte(clamped->first);
    const int start_ch = static_cast<int>(cur.char_pos);
    cur.advance_to_byte(clamped->second);
    const int end_ch = static_cast<int>(cur.char_pos);
    if (start_ch >= end_ch) continue;
    const GtkSpanStyleKey key{span.color_rgba, span.background_rgba, span.font_weight, span.flags};
    GtkTextTag* tag = get_or_create_tag(buf, state, span, key);
    if (tag == nullptr) continue;
    used.insert(key);
    GtkTextIter it0, it1;
    gtk_text_buffer_get_iter_at_offset(buf, &it0, start_ch);
    gtk_text_buffer_get_iter_at_offset(buf, &it1, end_ch);
    gtk_text_buffer_apply_tag(buf, tag, &it0, &it1);
  }

  // Prune tags from `GtkTextTagTable` that are no longer referenced so repeated style changes never accumulate.
  GtkTextTagTable* table = gtk_text_buffer_get_tag_table(buf);
  for (auto it = state.managed_tags.begin(); it != state.managed_tags.end();) {
    if (!used.contains(it->first)) {
      if (table != nullptr && it->second != nullptr) gtk_text_tag_table_remove(table, it->second);
      it = state.managed_tags.erase(it);
    } else {
      ++it;
    }
  }
}

}  // namespace

void clear_gtk_spans(GtkWidget* widget, bool multiline, AppliedGtkSpans& state) {
  if (widget != nullptr) {
    if (!multiline) {
      if (state.active && GTK_IS_ENTRY(widget)) gtk_entry_set_attributes(GTK_ENTRY(widget), nullptr);
    } else if (!state.managed_tags.empty() && GTK_IS_TEXT_VIEW(widget)) {
      GtkTextBuffer* buf = gtk_text_view_get_buffer(GTK_TEXT_VIEW(widget));
      if (buf != nullptr) {
        GtkTextIter start, end;
        gtk_text_buffer_get_bounds(buf, &start, &end);
        GtkTextTagTable* table = gtk_text_buffer_get_tag_table(buf);
        for (const auto& [key, tag] : state.managed_tags) {
          if (tag != nullptr) {
            gtk_text_buffer_remove_tag(buf, tag, &start, &end);
            if (table != nullptr) gtk_text_tag_table_remove(table, tag);
          }
        }
      }
      state.managed_tags.clear();
    }
  } else {
    state.managed_tags.clear();
  }
  state.spans_res = 0u;
  state.content_hash = 0u;
  state.applied_text.clear();
  state.active = false;
}

void apply_gtk_spans(GtkWidget* widget, bool multiline, bool secure, bool composing, uint32_t spans_res,
                     const DecodedTextInputSpans* decoded, std::string_view displayed_text,
                     AppliedGtkSpans& state) {
  if (widget == nullptr || composing) return;
  if (secure || spans_res == 0u || decoded == nullptr || decoded->spans.empty() || displayed_text.empty()) {
    clear_gtk_spans(widget, multiline, state);
    return;
  }
  if (state.active && state.spans_res == spans_res && state.content_hash == decoded->content_hash &&
      state.applied_text == displayed_text) {
    return;
  }
  if (!multiline) {
    if (GTK_IS_ENTRY(widget)) apply_entry_spans(GTK_ENTRY(widget), *decoded, displayed_text);
  } else {
    if (GTK_IS_TEXT_VIEW(widget)) apply_text_view_spans(GTK_TEXT_VIEW(widget), *decoded, displayed_text, state);
  }
  state.spans_res = spans_res;
  state.content_hash = decoded->content_hash;
  state.applied_text.assign(displayed_text);
  state.active = true;
}

}  // namespace nv::text_input_gtk
