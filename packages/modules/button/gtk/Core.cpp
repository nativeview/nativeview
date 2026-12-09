// `nv.button` GTK4 `NativeViewComponent` plugin (`GtkButton`).
#include <nv/button/gtk/component.hpp>

#include <nv/button/nv_button_tables.generated.h>
#include <nv/button/state.hpp>
#include <nv/gtk_component_helpers.hpp>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <memory>
#include <string>

namespace nv::button_gtk {

namespace {

using nv::button::ButtonResolvedState;
using nv::button::PressableState;
using nv::gtk::GtkNativeSyncContext;
using nv::gtk::GtkNativeViewComponent;
using nv::gtk::GtkNodeSemantics;
using nv::gtk::NvGtkHost;
using nv::gtk_util::ascii_float;
using nv::gtk_util::css_rgba;
using nv::gtk_util::has_explicit_a11y_label;
using nv::gtk_util::resolve_role;

std::atomic<uint32_t> g_next_instance_id{1u};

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

  GtkButtonComponent() : instance_id_(g_next_instance_id.fetch_add(1u, std::memory_order_relaxed)) {}

  ~GtkButtonComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_BUTTON_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::button::measure_button_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool owns_press(GtkWidget* const& widget) const noexcept override { return widget != nullptr; }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override {
    const uint16_t base = nv::button::button_subtag(scene, index, false);
    const GtkAccessibleRole role = resolve_role(scene, tables, index, GTK_ACCESSIBLE_ROLE_BUTTON);
    return static_cast<uint16_t>(base | (static_cast<uint16_t>(role) << 8u));
  }

  [[nodiscard]] GtkWidget* child_container(GtkWidget* const& widget) const noexcept override {
    const Entry* e = entries_.find_by_widget(widget);
    return e != nullptr ? e->child_fixed : nullptr;
  }

  void mount_batch(GtkNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<GtkWidget*>> items, host::ResourceLookup) override {
    css_.ensure_provider();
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
      entries_.insert(it.id, btn, std::move(entry));
      *it.handle = btn;
    }
  }

  void sync_batch(GtkNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<GtkWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    css_.ensure_provider();
    for (const uint32_t id : detached_owners) entries_.teardown(id, css_, disconnect_entry);

    ButtonResolvedState next;
    for (const auto& it : items) {
      Entry* ep = entries_.find(it.id);
      if (ep == nullptr || ep->widget == nullptr) continue;
      Entry& e = *ep;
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

        css_.set_rule(it.id, build_button_css_rule(e.css_class, e.state, e.has_visual_children));
      }

      if (ctx.host != nullptr) {
        const GtkAccessibleRole role = resolve_role(scene, tables, it.index, GTK_ACCESSIBLE_ROLE_BUTTON);
        const bool explicit_label = has_explicit_a11y_label(scene, tables, it.index);
        ctx.host->update_native_semantics(it.id, [&](GtkNodeSemantics& s) {
          s.role = role;
          if (!explicit_label) s.label = e.state.label;
          s.disabled = e.state.effective_disabled();
          s.busy = e.state.loading;
        });
      }
    }
    css_.flush();
  }

  void unmount_batch(GtkNativeSyncContext&, std::span<host::UnmountItem<GtkWidget*>> items) override {
    entries_.unmount_all(items, css_, disconnect_entry);
  }

  bool focus(GtkNativeSyncContext&, GtkWidget*& widget) override {
    if (widget == nullptr) return false;
    (void)gtk_widget_grab_focus(widget);
    return true;
  }

  void clear() noexcept override { entries_.clear(css_, disconnect_entry); }

 private:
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

  static void on_clicked(GtkButton*, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || e->host == nullptr || e->state.effective_disabled()) return;
    if (e->host->consume_raw_pointer_release()) return;
    NvGtkHost* const host = e->host;
    const uint32_t id = e->id;
    (void)host->simulate_press(id);
  }

  uint32_t instance_id_ = 0u;
  nv::gtk_util::ScopedCssStore css_;
  nv::gtk_util::NativeWidgetMap<Entry> entries_;
};

class GtkPressableComponent final : public GtkNativeViewComponent {
 public:
  struct Entry {
    NvGtkHost* host = nullptr;
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;
    bool synced = false;
    PressableState state;
  };

  ~GtkPressableComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_PRESSABLE_KEY; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] bool owns_native_pointer(uint32_t id, GtkWidget* const&) const noexcept override {
    const Entry* e = entries_.find(id);
    return e != nullptr && e->state.effective_disabled();
  }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override {
    return static_cast<uint16_t>(resolve_role(scene, tables, index, GTK_ACCESSIBLE_ROLE_BUTTON));
  }

  [[nodiscard]] GtkWidget* child_container(GtkWidget* const& widget) const noexcept override { return widget; }

  void mount_batch(GtkNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<GtkWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      const auto role = static_cast<GtkAccessibleRole>(host::tag_subtag(it.tag) & 0xFFu);
      GtkWidget* container = GTK_WIDGET(g_object_new(GTK_TYPE_FIXED, "accessible-role", role, nullptr));

      auto entry = std::make_unique<Entry>();
      entry->host = ctx.host;
      entry->id = it.id;
      entry->widget = container;
      g_object_add_weak_pointer(G_OBJECT(container), reinterpret_cast<gpointer*>(&entry->widget));
      entries_.insert(it.id, container, std::move(entry));
      *it.handle = container;
    }
  }

  void sync_batch(GtkNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<GtkWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) teardown_entry(id);

    PressableState next;
    for (const auto& it : items) {
      Entry* ep = entries_.find(it.id);
      if (ep == nullptr || ep->widget == nullptr) continue;
      Entry& e = *ep;
      e.host = ctx.host;
      if (!nv::button::resolve_pressable_state(scene, tables, table, it.index, next)) continue;

      e.state = next;
      e.synced = true;

      const bool enabled = !e.state.effective_disabled();
      // Always enforce sensitivity & focusability outside `if (changed)` so chrome sync never
      // overrides `Pressable.disabled || Pressable.loading` when `Interaction.disabled` is false.
      gtk_widget_set_sensitive(e.widget, enabled ? TRUE : FALSE);
      gtk_widget_set_focusable(e.widget, enabled ? TRUE : FALSE);

      if (ctx.host != nullptr) {
        const GtkAccessibleRole role = resolve_role(scene, tables, it.index, GTK_ACCESSIBLE_ROLE_BUTTON);
        ctx.host->update_native_semantics(it.id, [&](GtkNodeSemantics& s) {
          s.role = role;
          s.disabled = e.state.effective_disabled();
          s.busy = e.state.loading;
        });
        if (!enabled && ctx.host->focused_node_id() == it.id) {
          NvGtkHost* const host = ctx.host;
          const uint32_t id = it.id;
          host->defer_post_sync([host, id] {
            if (host->focused_node_id() == id) (void)host->set_focused_node(0u);
          });
        }
      }
    }
  }

  void unmount_batch(GtkNativeSyncContext&, std::span<host::UnmountItem<GtkWidget*>> items) override {
    for (const auto& it : items) teardown_entry(it.id);
  }

  bool focus(GtkNativeSyncContext&, GtkWidget*& widget) override {
    if (widget == nullptr || gtk_widget_get_sensitive(widget) == FALSE) return false;
    (void)gtk_widget_grab_focus(widget);
    return true;
  }

  void clear() noexcept override { entries_.clear(unused_css_, disconnect_entry); }

 private:
  static void disconnect_entry(Entry& e) noexcept {
    if (e.widget != nullptr) {
      g_object_remove_weak_pointer(G_OBJECT(e.widget), reinterpret_cast<gpointer*>(&e.widget));
      e.widget = nullptr;
    }
  }

  void teardown_entry(uint32_t id) { entries_.teardown(id, unused_css_, disconnect_entry); }

  nv::gtk_util::ScopedCssStore unused_css_;
  nv::gtk_util::NativeWidgetMap<Entry> entries_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_button_component() { return std::make_unique<GtkButtonComponent>(); }

std::unique_ptr<GtkNativeViewComponent> make_pressable_component() {
  return std::make_unique<GtkPressableComponent>();
}

}  // namespace nv::button_gtk
