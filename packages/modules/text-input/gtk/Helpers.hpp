// Internal GTK4 widget helpers (text, selection, IM context, input hints) for `nv.text_input`.
#pragma once

#include <nv/text_input/gtk/component.hpp>

#include <nv/text_input/offsets.hpp>
#include <nv/text_input/selection.hpp>
#include <nv/text_input/state.hpp>

#include <algorithm>
#include <cstdint>
#include <limits>
#include <string>
#include <string_view>

namespace nv::text_input_gtk {

inline GtkAccessibleRole resolve_role(const host::SceneReader& scene, const host::SceneTables& tables,
                                      uint32_t index, bool is_search) noexcept {
  if (const NvNodeRow* row = scene.row(index)) {
    if (const host::RowRef a = tables.accessibility.at(index, *row); a.present()) {
      if (const auto r = a.opt_bits(NV_TABLE_ACCESSIBILITY_ROLE)) {
        return nv::gtk::aria_role_to_gtk(static_cast<uint8_t>(*r));
      }
    }
  }
  return is_search ? GTK_ACCESSIBLE_ROLE_SEARCH_BOX : GTK_ACCESSIBLE_ROLE_TEXT_BOX;
}

inline GtkInputPurpose resolve_input_purpose(const nv::text_input::TextInputSnapshot& snap) noexcept {
  if (snap.effective_secure()) return GTK_INPUT_PURPOSE_PASSWORD;
  switch (snap.effective_mode()) {
    case NV_INPUT_MODE_EMAIL: return GTK_INPUT_PURPOSE_EMAIL;
    case NV_INPUT_MODE_TEL: return GTK_INPUT_PURPOSE_PHONE;
    case NV_INPUT_MODE_URL: return GTK_INPUT_PURPOSE_URL;
    case NV_INPUT_MODE_NUMERIC: return GTK_INPUT_PURPOSE_DIGITS;
    case NV_INPUT_MODE_DECIMAL: return GTK_INPUT_PURPOSE_NUMBER;
    default: return GTK_INPUT_PURPOSE_FREE_FORM;
  }
}

inline GtkIMContext* find_widget_im_context(GtkWidget* widget, bool multiline) noexcept {
  if (widget == nullptr) return nullptr;
  GtkWidget* owner = widget;
  if (!multiline) {
    if (GtkEditable* del = gtk_editable_get_delegate(GTK_EDITABLE(widget)); del != nullptr && GTK_IS_WIDGET(del)) {
      owner = GTK_WIDGET(del);
    }
  }
  GListModel* controllers = gtk_widget_observe_controllers(owner);
  if (controllers == nullptr) return nullptr;
  GtkIMContext* found = nullptr;
  const guint n = g_list_model_get_n_items(controllers);
  for (guint i = 0u; i < n; ++i) {
    gpointer item = g_list_model_get_item(controllers, i);
    if (item != nullptr) {
      if (GTK_IS_EVENT_CONTROLLER_KEY(item)) {
        if (GtkIMContext* im = gtk_event_controller_key_get_im_context(GTK_EVENT_CONTROLLER_KEY(item))) {
          found = im;
        }
      }
      g_object_unref(item);
      if (found != nullptr) break;
    }
  }
  g_object_unref(controllers);
  return found;
}

inline std::string read_widget_text(GtkWidget* widget, bool multiline) {
  if (widget == nullptr) return {};
  if (multiline) {
    GtkTextBuffer* buf = gtk_text_view_get_buffer(GTK_TEXT_VIEW(widget));
    GtkTextIter start, end;
    gtk_text_buffer_get_bounds(buf, &start, &end);
    gchar* raw = gtk_text_buffer_get_text(buf, &start, &end, FALSE);
    std::string out = raw != nullptr ? raw : "";
    g_free(raw);
    return out;
  }
  const char* raw = gtk_editable_get_text(GTK_EDITABLE(widget));
  return raw != nullptr ? raw : "";
}

inline void write_widget_text(GtkWidget* widget, bool multiline, std::string_view text) {
  if (widget == nullptr) return;
  const std::string value(text);
  if (multiline) {
    gtk_text_buffer_set_text(gtk_text_view_get_buffer(GTK_TEXT_VIEW(widget)), value.c_str(), -1);
  } else {
    gtk_editable_set_text(GTK_EDITABLE(widget), value.c_str());
  }
}

/// Reads directional `(anchor, focus)` UTF-8 byte offsets from a `GtkEntry` (`GtkEditable`) or
/// `GtkTextView` (`GtkTextBuffer`).
[[nodiscard]] inline nv::text_input::TextSelection read_gtk_selection(
    GtkWidget* widget, bool multiline, std::string_view displayed_utf8) noexcept {
  if (widget == nullptr) return {};
  int anchor_char = 0;
  int focus_char = 0;
  if (multiline) {
    GtkTextBuffer* buf = gtk_text_view_get_buffer(GTK_TEXT_VIEW(widget));
    GtkTextIter ins_it, bound_it;
    gtk_text_buffer_get_iter_at_mark(buf, &ins_it, gtk_text_buffer_get_insert(buf));
    gtk_text_buffer_get_iter_at_mark(buf, &bound_it, gtk_text_buffer_get_selection_bound(buf));
    anchor_char = gtk_text_iter_get_offset(&bound_it);
    focus_char = gtk_text_iter_get_offset(&ins_it);
  } else {
    g_object_get(G_OBJECT(widget), "selection-bound", &anchor_char, "cursor-position", &focus_char, nullptr);
  }
  const size_t anchor_u8 =
      nv::text_input::char_index_to_utf8_byte(displayed_utf8, static_cast<size_t>(std::max(0, anchor_char)));
  const size_t focus_u8 =
      nv::text_input::char_index_to_utf8_byte(displayed_utf8, static_cast<size_t>(std::max(0, focus_char)));
  return nv::text_input::TextSelection{static_cast<uint32_t>(anchor_u8), static_cast<uint32_t>(focus_u8)};
}

/// Writes clamped directional `(anchor, focus)` UTF-8 byte offsets onto a `GtkEntry` or
/// `GtkTextView` (caller wraps in `host_write()`).
inline void write_gtk_selection(GtkWidget* widget, bool multiline, std::string_view displayed_utf8,
                                nv::text_input::TextSelection clamped) noexcept {
  if (widget == nullptr) return;
  const size_t anchor_idx = nv::text_input::utf8_byte_to_char_index(displayed_utf8, clamped.anchor);
  const size_t focus_idx = nv::text_input::utf8_byte_to_char_index(displayed_utf8, clamped.focus);
  const int anchor_char =
      static_cast<int>(std::min<size_t>(anchor_idx, static_cast<size_t>(std::numeric_limits<int>::max())));
  const int focus_char =
      static_cast<int>(std::min<size_t>(focus_idx, static_cast<size_t>(std::numeric_limits<int>::max())));
  if (multiline) {
    GtkTextBuffer* buf = gtk_text_view_get_buffer(GTK_TEXT_VIEW(widget));
    GtkTextIter ins_it, bound_it;
    gtk_text_buffer_get_iter_at_offset(buf, &bound_it, anchor_char);
    gtk_text_buffer_get_iter_at_offset(buf, &ins_it, focus_char);
    // `gtk_text_buffer_select_range(buffer, ins, bound)`: `ins` is active caret (focus), `bound` is anchor.
    gtk_text_buffer_select_range(buf, &ins_it, &bound_it);
  } else if (anchor_char == focus_char) {
    gtk_editable_set_position(GTK_EDITABLE(widget), focus_char);
  } else {
    // GTK4 `gtk_editable_select_region` normalizes `(start, end)` to `[min, max]` (`cursor-position`
    // and `selection-bound` are read-only on `GtkEditable`).
    gtk_editable_select_region(GTK_EDITABLE(widget), std::min(anchor_char, focus_char),
                               std::max(anchor_char, focus_char));
  }
}

}  // namespace nv::text_input_gtk
