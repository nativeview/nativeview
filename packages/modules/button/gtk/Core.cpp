// `nv.button` GTK4 `NativeViewComponent` plugin (`GtkButton`).
#include <nv/button/gtk/component.hpp>

#include <nv/button/nv_button_tables.generated.h>
#include <nv/button/state.hpp>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <memory>
#include <string>
#include <unordered_map>
#include <vector>

namespace nv::button_gtk {

namespace {

using nv::button::ButtonResolvedState;
using nv::gtk::GtkNativeSyncContext;
using nv::gtk::GtkNativeViewComponent;
using nv::gtk::GtkNodeSemantics;
using nv::gtk::NvGtkHost;

std::atomic<uint32_t> g_next_instance_id{1u};

GtkAccessibleRole resolve_role(const host::SceneReader& scene, const host::SceneTables& tables,
                               uint32_t index) noexcept {
  if (const NvNodeRow* row = scene.row(index)) {
    if (const host::RowRef a = tables.accessibility.at(index, *row); a.present()) {
      if (const auto r = a.opt_bits(NV_TABLE_ACCESSIBILITY_ROLE)) {
        return nv::gtk::aria_role_to_gtk(static_cast<uint8_t>(*r));
      }
    }
  }
  return GTK_ACCESSIBLE_ROLE_BUTTON;
}

bool has_explicit_a11y_label(const host::SceneReader& scene, const host::SceneTables& tables,
                             uint32_t index) noexcept {
  if (const NvNodeRow* row = scene.row(index)) {
    if (const host::RowRef a = tables.accessibility.at(index, *row); a.present()) {
      return !a.str(NV_TABLE_ACCESSIBILITY_LABEL, scene).empty();
    }
  }
  return false;
}

std::string ascii_float(double value, const char* fmt) {
  char buf[G_ASCII_DTOSTR_BUF_SIZE];
  g_ascii_formatd(buf, sizeof(buf), fmt, std::isfinite(value) ? value : 0.0);
  return std::string(buf);
}

std::string css_rgba(host::Rgba c) {
  const double alpha = static_cast<double>(c.a()) / 255.0;
  return "rgba(" + std::to_string(c.r()) + ", " + std::to_string(c.g()) + ", " + std::to_string(c.b()) + ", " +
         ascii_float(alpha, "%.4f") + ")";
}

void load_css(GtkCssProvider* provider, const std::string& css) {
  if (provider == nullptr) return;
#if GTK_CHECK_VERSION(4, 12, 0)
  gtk_css_provider_load_from_string(provider, css.c_str());
#else
  gtk_css_provider_load_from_data(provider, css.data(), static_cast<gssize>(css.size()));
#endif
}

std::string build_button_css_rule(const std::string& selector, const ButtonResolvedState& s,
                                  bool has_visual_children) {
  if (has_visual_children) {
    return "button." + selector +
           " {\n"
           "  background-color: transparent;\n"
           "  background-image: none;\n"
           "  border: 0px none transparent;\n"
           "  padding: 0px;\n"
           "  min-width: 0px;\n"
           "  min-height: 0px;\n"
           "}\n";
  }
  std::string d;
  d.reserve(320u);
  const std::string bg = s.background_color.a() > 0u ? css_rgba(s.background_color) : std::string("transparent");
  d += "  background-color: " + bg + ";\n";
  d += "  background-image: none;\n";
  d += "  color: " + css_rgba(s.foreground_color) + ";\n";
  if (s.has_border()) {
    d += "  border: " + ascii_float(std::max(0.0f, s.border_width), "%.2f") + "px solid " +
         css_rgba(s.border_color) + ";\n";
  } else {
    d += "  border: 0px none transparent;\n";
  }
  d += "  border-radius: " + ascii_float(std::max(0.0f, s.border_radius), "%.2f") + "px;\n";
  d += "  font-size: " + ascii_float(std::max(1.0f, s.font_size), "%.2f") + "px;\n";
  d += "  font-weight: " + std::to_string(s.font_weight) + ";\n";
  // Do NOT emit CSS `opacity:` here: `NvGtkHost::apply_chrome` already calls
  // `gtk_widget_set_opacity`, and GTK natively dims insensitive buttons.
  d += "  min-width: 0px;\n";
  d += "  min-height: " + ascii_float(std::max(0.0f, s.min_height), "%.2f") + "px;\n";
  d += "  padding: " + ascii_float(std::max(0.0f, s.padding_y), "%.2f") + "px " +
       ascii_float(std::max(0.0f, s.padding_x), "%.2f") + "px;\n";
  return "button." + selector + " {\n" + d + "}\n";
}

void sync_variant_classes(GtkWidget* widget, uint8_t variant, bool has_visual_children) {
  const auto set_class = [widget](const char* cls, bool on) {
    if (on) {
      gtk_widget_add_css_class(widget, cls);
    } else {
      gtk_widget_remove_css_class(widget, cls);
    }
  };
  set_class("suggested-action", !has_visual_children && variant == NV_BUTTON_VARIANT_PRIMARY);
  set_class("destructive-action", !has_visual_children && variant == NV_BUTTON_VARIANT_DESTRUCTIVE);
  set_class("flat", !has_visual_children && variant == NV_BUTTON_VARIANT_GHOST);
}

class GtkButtonComponent final : public GtkNativeViewComponent {
 public:
  struct Entry {
    GtkButtonComponent* owner = nullptr;
    NvGtkHost* host = nullptr;
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;
    GtkWidget* child_fixed = nullptr;
    gulong clicked_handler = 0u;
    bool has_visual_children = false;
    bool synced = false;
    std::string css_class;
    std::string displayed_label;
    ButtonResolvedState state;
  };

  GtkButtonComponent() : instance_id_(g_next_instance_id.fetch_add(1u, std::memory_order_relaxed)) {
    css_provider_ = gtk_css_provider_new();
    ensure_css_provider();
  }

  ~GtkButtonComponent() override {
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

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_BUTTON_KEY; }
  [[nodiscard]] bool owns_press(GtkWidget* const& widget) const noexcept override { return widget != nullptr; }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override {
    const uint16_t base = nv::button::button_subtag(scene, index, false);
    const GtkAccessibleRole role = resolve_role(scene, tables, index);
    return static_cast<uint16_t>(base | (static_cast<uint16_t>(role) << 8u));
  }

  [[nodiscard]] GtkWidget* child_container(GtkWidget* const& widget) const noexcept override {
    const auto it = by_widget_.find(widget);
    return it != by_widget_.end() && it->second != nullptr ? it->second->child_fixed : nullptr;
  }

  void mount_batch(GtkNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<GtkWidget*>> items, host::ResourceLookup) override {
    ensure_css_provider();
    for (auto& it : items) {
      const bool visual_kids = (host::tag_subtag(it.tag) & 1u) != 0u;
      const auto role = static_cast<GtkAccessibleRole>((host::tag_subtag(it.tag) >> 8u) & 0xFFu);
      GtkWidget* btn = visual_kids
                           ? GTK_WIDGET(g_object_new(GTK_TYPE_BUTTON, "accessible-role", role, nullptr))
                           : GTK_WIDGET(g_object_new(GTK_TYPE_BUTTON, "accessible-role", role, "label", "", nullptr));

      auto entry = std::make_unique<Entry>();
      entry->owner = this;
      entry->host = ctx.host;
      entry->id = it.id;
      entry->widget = btn;
      entry->has_visual_children = visual_kids;
      entry->css_class = "nv-btn-" + std::to_string(instance_id_) + "-node-" + std::to_string(it.id);
      gtk_widget_add_css_class(btn, entry->css_class.c_str());

      if (visual_kids) {
        entry->child_fixed = gtk_fixed_new();
        gtk_button_set_child(GTK_BUTTON(btn), entry->child_fixed);
      }

      g_object_add_weak_pointer(G_OBJECT(btn), reinterpret_cast<gpointer*>(&entry->widget));
      entry->clicked_handler = g_signal_connect(btn, "clicked", host::to_gcallback(&on_clicked), entry.get());
      by_widget_[btn] = entry.get();
      entries_[it.id] = std::move(entry);
      *it.handle = btn;
    }
  }

  void sync_batch(GtkNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<GtkWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    ensure_css_provider();
    for (const uint32_t id : detached_owners) teardown_entry(id);

    ButtonResolvedState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second || eit->second->widget == nullptr) continue;
      Entry& e = *eit->second;
      e.host = ctx.host;
      if (!nv::button::resolve_button_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = next;
      e.synced = true;

      if (changed) {
        sync_variant_classes(e.widget, e.state.variant, e.has_visual_children);
        gtk_widget_set_sensitive(e.widget, e.state.effective_disabled() ? FALSE : TRUE);

        if (!e.has_visual_children) {
          const std::string shown = e.state.display_label();
          if (shown != e.displayed_label) {
            gtk_button_set_label(GTK_BUTTON(e.widget), shown.c_str());
            e.displayed_label = shown;
          }
        }

        set_css_rule(it.id, build_button_css_rule(e.css_class, e.state, e.has_visual_children));
      }

      if (ctx.host != nullptr) {
        const GtkAccessibleRole role = resolve_role(scene, tables, it.index);
        const bool explicit_label = has_explicit_a11y_label(scene, tables, it.index);
        ctx.host->update_native_semantics(it.id, [&](GtkNodeSemantics& s) {
          s.role = role;
          if (!explicit_label) s.label = e.state.label;
          s.disabled = e.state.effective_disabled();
          s.busy = e.state.loading;
        });
      }
    }
    flush_css();
  }

  void unmount_batch(GtkNativeSyncContext&, std::span<host::UnmountItem<GtkWidget*>> items) override {
    for (const auto& it : items) teardown_entry(it.id);
    flush_css();
  }

  bool focus(GtkNativeSyncContext&, GtkWidget*& widget) override {
    if (widget == nullptr) return false;
    (void)gtk_widget_grab_focus(widget);
    return true;
  }

  void clear() noexcept override {
    for (auto& [id, e] : entries_) {
      if (e) disconnect_entry(*e);
    }
    by_widget_.clear();
    entries_.clear();
    if (!css_rules_.empty()) {
      css_rules_.clear();
      css_dirty_ = true;
      flush_css();
    }
  }

 private:
  void ensure_css_provider() noexcept {
    if (display_ != nullptr || css_provider_ == nullptr) return;
    GdkDisplay* dpy = gdk_display_get_default();
    if (dpy == nullptr) return;
    display_ = GDK_DISPLAY(g_object_ref(dpy));
    // Priority +1 sits above `NvGtkHost`'s generic `APPLICATION` transparent background reset
    // while remaining below `GTK_STYLE_PROVIDER_PRIORITY_USER`.
    gtk_style_context_add_provider_for_display(display_, GTK_STYLE_PROVIDER(css_provider_),
                                               GTK_STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
  }

  static void disconnect_entry(Entry& e) noexcept {
    if (e.widget != nullptr) {
      if (e.clicked_handler != 0u) {
        g_signal_handler_disconnect(e.widget, e.clicked_handler);
        e.clicked_handler = 0u;
      }
      g_object_remove_weak_pointer(G_OBJECT(e.widget), reinterpret_cast<gpointer*>(&e.widget));
      e.widget = nullptr;
    } else {
      e.clicked_handler = 0u;
    }
  }

  void teardown_entry(uint32_t id) {
    const auto it = entries_.find(id);
    if (it == entries_.end()) return;
    if (it->second) {
      if (it->second->widget != nullptr) by_widget_.erase(it->second->widget);
      disconnect_entry(*it->second);
    }
    entries_.erase(it);
    if (css_rules_.erase(id) > 0u) css_dirty_ = true;
  }

  void set_css_rule(uint32_t id, std::string rule) {
    auto [it, inserted] = css_rules_.try_emplace(id);
    if (!inserted && it->second == rule) return;
    it->second = std::move(rule);
    css_dirty_ = true;
  }

  void flush_css() noexcept {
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

  static void on_clicked(GtkButton*, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || e->host == nullptr || e->state.effective_disabled()) return;
    if (e->host->consume_raw_pointer_release()) return;
    NvGtkHost* const host = e->host;
    const uint32_t id = e->id;
    (void)host->simulate_press(id);
  }

  uint32_t instance_id_ = 0u;
  GdkDisplay* display_ = nullptr;
  GtkCssProvider* css_provider_ = nullptr;
  std::unordered_map<uint32_t, std::string> css_rules_;
  bool css_dirty_ = false;
  std::unordered_map<uint32_t, std::unique_ptr<Entry>> entries_;
  std::unordered_map<GtkWidget*, Entry*> by_widget_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_button_component() { return std::make_unique<GtkButtonComponent>(); }

}  // namespace nv::button_gtk
