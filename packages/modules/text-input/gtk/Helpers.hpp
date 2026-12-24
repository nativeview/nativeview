// Internal GTK4 widget helpers (text, selection, IM context, input hints) for `nv.text_input`.
#pragma once

#include <nv/text_input/gtk/component.hpp>

#include <nv/text_input/controlled.hpp>
#include <nv/text_input/offsets.hpp>
#include <nv/text_input/selection.hpp>
#include <nv/text_input/state.hpp>

#include <algorithm>
#include <cinttypes>
#include <cstdint>
#include <cstdio>
#include <limits>
#include <optional>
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

inline void update_gtk_multiline_placeholder(GtkWidget* text_view, GtkWidget* label) noexcept {
  if (text_view == nullptr || label == nullptr) return;
  GtkTextBuffer* buf = gtk_text_view_get_buffer(GTK_TEXT_VIEW(text_view));
  const char* txt = gtk_label_get_text(GTK_LABEL(label));
  const bool show = (buf != nullptr && gtk_text_buffer_get_char_count(buf) == 0 && txt != nullptr && txt[0] != '\0');
  gtk_widget_set_visible(label, show ? TRUE : FALSE);
}

/// Takes the placeholder colour of `target` off its display and drops `provider`.
inline void clear_gtk_placeholder_css(GtkWidget* target, GtkCssProvider*& provider) noexcept {
  if (provider == nullptr) return;
  if (target != nullptr) {
    gtk_style_context_remove_provider_for_display(gtk_widget_get_display(target), GTK_STYLE_PROVIDER(provider));
  }
  g_clear_object(&provider);
}

/// Colours the placeholder of one field: the provider belongs to the display, its rule to a class
/// only `target` carries.
inline void sync_gtk_placeholder_color(GtkWidget* widget, GtkWidget* label, bool multiline,
                                       GtkCssProvider*& provider, std::optional<uint32_t>& cached,
                                       std::optional<uint32_t> rgba) noexcept {
  if (cached == rgba) return;
  cached = rgba;
  GtkWidget* target = multiline ? label : widget;
  if (target == nullptr) return;
  if (multiline) gtk_widget_set_opacity(target, rgba.has_value() ? 1.0 : 0.45);
  if (!rgba.has_value()) {
    clear_gtk_placeholder_css(target, provider);
    return;
  }
  char css_class[40];
  std::snprintf(css_class, sizeof(css_class), "nv-placeholder-%" PRIxPTR, reinterpret_cast<uintptr_t>(target));
  if (provider == nullptr) {
    provider = gtk_css_provider_new();
    gtk_widget_add_css_class(target, css_class);
    gtk_style_context_add_provider_for_display(gtk_widget_get_display(target), GTK_STYLE_PROVIDER(provider),
                                               GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
  }
  const uint32_t c = *rgba;
  char css[128];
  std::snprintf(css, sizeof(css), ".%s%s { color: rgba(%u,%u,%u,%.4f); }", css_class,
                multiline ? "" : " placeholder", c & 0xFFu, (c >> 8u) & 0xFFu,
                (c >> 16u) & 0xFFu, static_cast<double>((c >> 24u) & 0xFFu) / 255.0);
  gtk_css_provider_load_from_string(provider, css);
}

/// A signal handler paired with the instance it is connected on.
struct GtkSignal {
  gpointer instance = nullptr;
  gulong id = 0u;

  void connect(gpointer target, const char* name, GCallback callback, gpointer data) {
    instance = target;
    id = g_signal_connect(target, name, callback, data);
  }
  void disconnect() noexcept {
    if (id != 0u && instance != nullptr) g_signal_handler_disconnect(instance, id);
    id = 0u;
    instance = nullptr;
  }
  [[nodiscard]] bool connected() const noexcept { return id != 0u; }
};

/// Selection I/O adapter (`nv::text_input` leaf steps) over a `GtkEntry` / `GtkTextView`.
struct GtkSelectionIo {
  GtkWidget* widget;
  bool multiline;
  nv::text_input::ControlledText& control;

  [[nodiscard]] std::string text() const { return read_widget_text(widget, multiline); }
  [[nodiscard]] nv::text_input::TextSelection read(std::string_view displayed) const {
    return read_gtk_selection(widget, multiline, displayed);
  }
  void write(std::string_view displayed, nv::text_input::TextSelection clamped) const {
    const auto scope = control.host_write();
    write_gtk_selection(widget, multiline, displayed, clamped);
  }
};

/// Tracks a user edit of a `GtkEntry` between its delegate `GtkText`'s `insert-text` /
/// `delete-text` and the `changed` that reports it.
///
/// `GtkText` emits `changed` before an inserting caller moves the caret past the inserted text
/// (`gtk_editable_insert_text` + `set_position`), and its `notify::cursor-position` for a typed or
/// pasted character fires before `changed` (`begin_change` freezes notifications until the edit
/// ends). `EntryEditTrack` lets `changed` carry the true post-edit caret and keeps selection
/// notifications raised mid-edit from being reported ahead of the `Change`.
class EntryEditTrack {
 public:
  /// `insert-text` at char `position` (`ed` still shows the pre-insert text).
  void on_insert(GtkEditable* ed, int position) {
    begin(ed);
    int start = 0, end = 0;
    const bool has_selection = gtk_editable_get_selection_bounds(ed, &start, &end) != FALSE;
    insert_at_caret_ = !has_selection && position == gtk_editable_get_position(ed);
    insert_pos_ = position;
    const char* now = gtk_editable_get_text(ed);  // after a preceding delete of the same edit
    len_before_ = now != nullptr ? static_cast<int>(g_utf8_strlen(now, -1)) : 0;
  }

  /// `delete-text`: the caret `GtkText` leaves is already final when `changed` fires.
  void on_delete(GtkEditable* ed) {
    begin(ed);
    insert_at_caret_ = false;
  }

  /// `true` while an edit has changed the text but its `changed` has not run yet (an edit that
  /// left the text as it was, e.g. an insert into a full `max-length` entry, ends the tracking).
  [[nodiscard]] bool edit_unreported(std::string_view shown) {
    if (!active_) return false;
    if (shown != base_) return true;
    reset();
    return false;
  }

  /// `changed`: the post-edit caret (char index) when the edit was an insertion at the caret.
  [[nodiscard]] std::optional<int> take_caret(std::string_view shown) {
    std::optional<int> caret;
    if (active_ && insert_at_caret_) {
      const int len_now = static_cast<int>(g_utf8_strlen(shown.data(), static_cast<gssize>(shown.size())));
      caret = std::clamp(insert_pos_ + (len_now - len_before_), 0, len_now);
    }
    reset();
    return caret;
  }

  void reset() noexcept {
    active_ = false;
    insert_at_caret_ = false;
    base_.clear();
  }

 private:
  void begin(GtkEditable* ed) {
    if (active_) return;
    active_ = true;
    const char* raw = gtk_editable_get_text(ed);
    base_ = raw != nullptr ? raw : "";
  }

  std::string base_;
  int insert_pos_ = 0;
  int len_before_ = 0;
  bool insert_at_caret_ = false;
  bool active_ = false;
};

}  // namespace nv::text_input_gtk
