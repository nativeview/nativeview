// Shared GTK4 `NativeViewComponent` helpers (accessible role/label lookup, locale-safe CSS
// formatting via `g_ascii_formatd`, and lazy per-component `GtkCssProvider` rule management).
#pragma once

#include <nv/gtk/host.hpp>
#include <nv/paint_helpers.hpp>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

namespace nv::gtk_util {

[[nodiscard]] inline GtkAccessibleRole resolve_role(const host::SceneReader& scene, const host::SceneTables& tables,
                                                    uint32_t index, GtkAccessibleRole fallback) noexcept {
  if (const NvNodeRow* row = scene.row(index)) {
    if (const host::RowRef a = tables.accessibility.at(index, *row); a.present()) {
      if (const auto r = a.opt_bits(NV_TABLE_ACCESSIBILITY_ROLE)) {
        return nv::gtk::aria_role_to_gtk(static_cast<uint8_t>(*r));
      }
    }
  }
  return fallback;
}

[[nodiscard]] inline bool has_explicit_a11y_label(const host::SceneReader& scene, const host::SceneTables& tables,
                                                  uint32_t index) noexcept {
  if (const NvNodeRow* row = scene.row(index)) {
    if (const host::RowRef a = tables.accessibility.at(index, *row); a.present()) {
      return !a.str(NV_TABLE_ACCESSIBILITY_LABEL, scene).empty();
    }
  }
  return false;
}

[[nodiscard]] inline std::string ascii_float(double value, const char* fmt) {
  char buf[G_ASCII_DTOSTR_BUF_SIZE];
  g_ascii_formatd(buf, sizeof(buf), fmt, std::isfinite(value) ? value : 0.0);
  return std::string(buf);
}

[[nodiscard]] inline std::string css_rgba(host::Rgba c) {
  const double alpha = static_cast<double>(c.a()) / 255.0;
  return "rgba(" + std::to_string(c.r()) + ", " + std::to_string(c.g()) + ", " + std::to_string(c.b()) + ", " +
         ascii_float(alpha, "%.4f") + ")";
}

[[nodiscard]] inline std::string deferred_container_css(const std::string& selector) {
  return "." + selector +
         " {\n"
         "  background-color: transparent;\n"
         "  background-image: none;\n"
         "  border: 0px none transparent;\n"
         "  padding: 0px;\n"
         "  min-width: 0px;\n"
         "  min-height: 0px;\n"
         "}\n";
}

[[nodiscard]] inline std::string visual_box_css_props(const std::optional<host::Rgba>& bg, bool has_border,
                                                      const std::optional<float>& border_w,
                                                      const std::optional<host::Rgba>& border_c,
                                                      const std::optional<float>& radius) {
  std::string out;
  if (bg.has_value()) {
    out += "  background-color: " + css_rgba(*bg) + ";\n  background-image: none;\n";
  }
  if (has_border && border_w.has_value() && border_c.has_value()) {
    out += "  border: " + ascii_float(std::max(0.0f, *border_w), "%.2f") + "px solid " + css_rgba(*border_c) + ";\n";
  }
  if (radius.has_value()) {
    out += "  border-radius: " + ascii_float(std::max(0.0f, *radius), "%.2f") + "px;\n";
  }
  return out;
}

[[nodiscard]] inline std::string typography_css_props(const std::optional<host::Rgba>& text_color,
                                                      const std::optional<float>& font_size,
                                                      const std::optional<uint16_t>& font_weight,
                                                      const std::string& font_family) {
  std::string out;
  if (text_color.has_value()) {
    out += "  color: " + css_rgba(*text_color) + ";\n";
  }
  if (font_size.has_value()) {
    out += "  font-size: " + ascii_float(std::max(1.0f, *font_size), "%.2f") + "px;\n";
  }
  if (font_weight.has_value()) {
    out += "  font-weight: " + std::to_string(std::clamp<int>(*font_weight, 100, 900)) + ";\n";
  }
  if (!font_family.empty()) {
    std::string escaped;
    escaped.reserve(font_family.size());
    for (const char ch : font_family) {
      if (ch == '"' || ch == '\\') escaped.push_back('\\');
      if (ch != '\n' && ch != '\r') escaped.push_back(ch);
    }
    out += "  font-family: \"" + escaped + "\";\n";
  }
  return out;
}

inline void load_css(GtkCssProvider* provider, const std::string& css) {
  if (provider == nullptr) return;
#if GTK_CHECK_VERSION(4, 12, 0)
  gtk_css_provider_load_from_string(provider, css.c_str());
#else
  gtk_css_provider_load_from_data(provider, css.data(), static_cast<gssize>(css.size()));
#endif
}

/// Manages a display-scoped `GtkCssProvider` attached lazily at `APPLICATION + 1` priority with
/// deterministic rule concatenation per node ID.
class ScopedCssStore {
 public:
  ScopedCssStore() : css_provider_(gtk_css_provider_new()) { ensure_provider(); }

  ~ScopedCssStore() {
    clear();
    if (display_ != nullptr) {
      gtk_style_context_remove_provider_for_display(display_, GTK_STYLE_PROVIDER(css_provider_));
      g_object_unref(display_);
      display_ = nullptr;
    }
    if (css_provider_ != nullptr) {
      g_object_unref(css_provider_);
      css_provider_ = nullptr;
    }
  }

  ScopedCssStore(const ScopedCssStore&) = delete;
  ScopedCssStore& operator=(const ScopedCssStore&) = delete;

  void ensure_provider() noexcept {
    if (display_ != nullptr || css_provider_ == nullptr) return;
    GdkDisplay* dpy = gdk_display_get_default();
    if (dpy == nullptr) return;
    display_ = GDK_DISPLAY(g_object_ref(dpy));
    // Priority +1 sits above `NvGtkHost`'s generic `APPLICATION` transparent background reset
    // while remaining below `GTK_STYLE_PROVIDER_PRIORITY_USER`.
    gtk_style_context_add_provider_for_display(display_, GTK_STYLE_PROVIDER(css_provider_),
                                               GTK_STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
  }

  void set_rule(uint32_t id, std::string rule) {
    if (rule.empty()) {
      erase_rule(id);
      return;
    }
    auto [it, inserted] = css_rules_.try_emplace(id);
    if (!inserted && it->second == rule) return;
    it->second = std::move(rule);
    css_dirty_ = true;
  }

  void erase_rule(uint32_t id) {
    if (css_rules_.erase(id) > 0u) css_dirty_ = true;
  }

  void clear() noexcept {
    if (!css_rules_.empty()) {
      css_rules_.clear();
      css_dirty_ = true;
      flush();
    }
  }

  void flush() noexcept {
    if (!css_dirty_ || css_provider_ == nullptr) return;
    std::vector<uint32_t> ids;
    ids.reserve(css_rules_.size());
    for (const auto& [id, _] : css_rules_) ids.push_back(id);
    std::sort(ids.begin(), ids.end());
    std::string css;
    for (const uint32_t id : ids) css += css_rules_[id];
    load_css(css_provider_, css);
    css_dirty_ = false;
  }

 private:
  GdkDisplay* display_ = nullptr;
  GtkCssProvider* css_provider_ = nullptr;
  std::unordered_map<uint32_t, std::string> css_rules_;
  bool css_dirty_ = false;
};

/// Removes the weak pointer `g_object_add_weak_pointer` installed on `slot` and nulls it.
template <class T>
inline void release_weak_ref(T*& slot) noexcept {
  if (slot == nullptr) return;
  g_object_remove_weak_pointer(G_OBJECT(slot), reinterpret_cast<gpointer*>(&slot));
  slot = nullptr;
}

/// `NativeWidgetMap` disconnect for entries that own only a weak `widget` pointer.
template <class Entry>
inline void release_entry_widget(Entry& e) noexcept {
  release_weak_ref(e.widget);
}

/// Shared per-node/per-widget entry table + teardown/clear/child-container lookup for GTK4
/// `NativeViewComponent` plugins.
template <class Entry>
class NativeWidgetMap {
 public:
  void insert(uint32_t id, GtkWidget* widget, std::unique_ptr<Entry> entry) {
    by_widget_[widget] = entry.get();
    entries_[id] = std::move(entry);
  }

  [[nodiscard]] Entry* find(uint32_t id) noexcept {
    const auto it = entries_.find(id);
    return it != entries_.end() ? it->second.get() : nullptr;
  }

  [[nodiscard]] const Entry* find(uint32_t id) const noexcept {
    const auto it = entries_.find(id);
    return it != entries_.end() ? it->second.get() : nullptr;
  }

  [[nodiscard]] Entry* find_by_widget(GtkWidget* widget) const noexcept {
    const auto it = by_widget_.find(widget);
    return it != by_widget_.end() ? it->second : nullptr;
  }

  /// The entry for `id` when its control owns primary pointer handling
  /// (`host::leaf_owns_native_pointer`), else `nullptr`.
  [[nodiscard]] const Entry* pointer_owner(uint32_t id) const noexcept {
    const Entry* e = find(id);
    return e != nullptr && host::leaf_owns_native_pointer(e->has_visual_children, e->state) ? e : nullptr;
  }

  /// Returns `widget` itself when the entry is mounted as a `GtkFixed` child-deferral container.
  [[nodiscard]] GtkWidget* deferred_container(GtkWidget* widget) const noexcept {
    const Entry* e = find_by_widget(widget);
    return (e != nullptr && e->has_visual_children) ? widget : nullptr;
  }

  template <class DisconnectFn>
  void teardown(uint32_t id, ScopedCssStore& css, DisconnectFn&& disconnect) {
    const auto it = entries_.find(id);
    if (it == entries_.end()) return;
    if (it->second) {
      if (it->second->widget != nullptr) by_widget_.erase(it->second->widget);
      disconnect(*it->second);
    }
    entries_.erase(it);
    css.erase_rule(id);
  }

  template <class DisconnectFn>
  void unmount_all(std::span<host::UnmountItem<GtkWidget*>> items, ScopedCssStore& css, DisconnectFn&& disconnect) {
    for (const auto& it : items) teardown(it.id, css, disconnect);
    css.flush();
  }

  template <class DisconnectFn>
  void clear(ScopedCssStore& css, DisconnectFn&& disconnect) noexcept {
    for (auto& [id, e] : entries_) {
      if (e) disconnect(*e);
    }
    by_widget_.clear();
    entries_.clear();
    css.clear();
  }

  [[nodiscard]] auto begin() noexcept { return entries_.begin(); }
  [[nodiscard]] auto end() noexcept { return entries_.end(); }
  [[nodiscard]] auto begin() const noexcept { return entries_.begin(); }
  [[nodiscard]] auto end() const noexcept { return entries_.end(); }

 private:
  std::unordered_map<uint32_t, std::unique_ptr<Entry>> entries_;
  std::unordered_map<GtkWidget*, Entry*> by_widget_;
};

}  // namespace nv::gtk_util
