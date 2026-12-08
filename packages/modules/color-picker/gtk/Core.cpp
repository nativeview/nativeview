// `nv.color_picker` GTK4 `NativeViewComponent` plugin (`GtkColorDialogButton` on GTK >= 4.10 with
// `GtkColorButton` fallback + `GtkFixed` child-deferral container).
#include <nv/color_picker/gtk/component.hpp>

#include <nv/color_picker/nv_color_picker_tables.generated.h>
#include <nv/color_picker/state.hpp>
#include <nv/gtk_component_helpers.hpp>

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <memory>
#include <string>

namespace nv::color_picker_gtk {

namespace {

using nv::color_picker::ColorPickerResolvedState;
using nv::gtk::GtkNativeSyncContext;
using nv::gtk::GtkNativeViewComponent;
using nv::gtk::GtkNodeSemantics;
using nv::gtk::NvGtkHost;
using nv::gtk_util::css_rgba;
using nv::gtk_util::deferred_container_css;
using nv::gtk_util::has_explicit_a11y_label;
using nv::gtk_util::resolve_role;
using nv::gtk_util::visual_box_css_props;

std::atomic<uint32_t> g_next_instance_id{1u};

[[nodiscard]] GdkRGBA to_gdk_rgba(host::Rgba c) noexcept {
  return GdkRGBA{static_cast<float>(c.r()) / 255.0f, static_cast<float>(c.g()) / 255.0f,
                 static_cast<float>(c.b()) / 255.0f, static_cast<float>(c.a()) / 255.0f};
}

[[nodiscard]] host::Rgba from_gdk_rgba(const GdkRGBA& g) noexcept {
  const auto to_u8 = [](float v) noexcept {
    const float clamped = std::isfinite(v) ? std::clamp(v, 0.0f, 1.0f) : 0.0f;
    return static_cast<uint8_t>(std::lround(clamped * 255.0f));
  };
  return host::rgba_color(to_u8(g.red), to_u8(g.green), to_u8(g.blue), to_u8(g.alpha));
}

std::string build_color_picker_css_rule(const std::string& selector, const ColorPickerResolvedState& s,
                                        bool has_visual_children) {
  if (has_visual_children) return deferred_container_css(selector);

  std::string out;
  // Do NOT emit CSS `opacity:` here: `NvGtkHost::apply_chrome` already calls `gtk_widget_set_opacity`.
  const std::string base = visual_box_css_props(s.style.visual_background, s.style.has_visual_border(),
                                                s.style.visual_border_width, s.style.visual_border_color,
                                                s.style.visual_border_radius);
  if (!base.empty()) {
    out += "." + selector + " > button {\n" + base + "}\n";
  }
  if (s.tint.has_value()) {
    out += "." + selector + " > button {\n  border-color: " + css_rgba(*s.tint) + ";\n}\n";
  }
  return out;
}

class GtkColorPickerComponent final : public GtkNativeViewComponent {
 public:
  struct Entry {
    GtkColorPickerComponent* owner = nullptr;
    std::shared_ptr<std::atomic<bool>> alive;
    NvGtkHost* host = nullptr;
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;
#if GTK_CHECK_VERSION(4, 10, 0)
    GtkColorDialog* dialog = nullptr;
#endif
    gulong color_handler = 0u;
    bool has_visual_children = false;
    bool syncing = false;
    bool in_color_changed = false;
    bool restart_pending = false;
    bool synced = false;
    std::string css_class;
    ColorPickerResolvedState state;
  };

  GtkColorPickerComponent() : instance_id_(g_next_instance_id.fetch_add(1u, std::memory_order_relaxed)) {}

  ~GtkColorPickerComponent() override {
    alive_->store(false, std::memory_order_release);
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_COLOR_PICKER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::color_picker::measure_color_picker_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool owns_press(GtkWidget* const& widget) const noexcept override {
    const Entry* e = entries_.find_by_widget(widget);
    return e != nullptr && !e->has_visual_children;
  }
  [[nodiscard]] bool owns_native_pointer(uint32_t node_id, GtkWidget* const&) const noexcept override {
    const Entry* e = entries_.find(node_id);
    return e != nullptr && !e->has_visual_children && !e->state.effective_disabled();
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override {
    const uint16_t base = nv::color_picker::color_picker_subtag(scene, index);
    const GtkAccessibleRole role = resolve_role(scene, tables, index, GTK_ACCESSIBLE_ROLE_BUTTON);
    return static_cast<uint16_t>(base | (static_cast<uint16_t>(role) << 8u));
  }

  [[nodiscard]] GtkWidget* child_container(GtkWidget* const& widget) const noexcept override {
    return entries_.deferred_container(widget);
  }

  void mount_batch(GtkNativeSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<GtkWidget*>> items, host::ResourceLookup) override {
    css_.ensure_provider();
    for (auto& it : items) {
      const bool visual_kids = (host::tag_subtag(it.tag) & 1u) != 0u;
      const auto role = static_cast<GtkAccessibleRole>((host::tag_subtag(it.tag) >> 8u) & 0xFFu);

      auto entry = std::make_unique<Entry>();
      entry->owner = this;
      entry->alive = alive_;
      entry->host = ctx.host;
      entry->id = it.id;
      entry->has_visual_children = visual_kids;
      entry->css_class = "nv-cp-" + std::to_string(instance_id_) + "-node-" + std::to_string(it.id);

      GtkWidget* widget = nullptr;
      if (visual_kids) {
        widget = GTK_WIDGET(g_object_new(GTK_TYPE_FIXED, "accessible-role", role, nullptr));
      } else {
#if GTK_CHECK_VERSION(4, 10, 0)
        GtkColorDialog* dlg = gtk_color_dialog_new();
        gtk_color_dialog_set_with_alpha(dlg, FALSE);
        widget = GTK_WIDGET(g_object_new(GTK_TYPE_COLOR_DIALOG_BUTTON, "dialog", dlg, "accessible-role", role, nullptr));
        entry->dialog = dlg;
        g_object_add_weak_pointer(G_OBJECT(dlg), reinterpret_cast<gpointer*>(&entry->dialog));
        g_object_unref(dlg);
        entry->color_handler =
            g_signal_connect(widget, "notify::rgba", host::to_gcallback(&on_rgba_changed), entry.get());
#else
        G_GNUC_BEGIN_IGNORE_DEPRECATIONS
        widget = GTK_WIDGET(g_object_new(GTK_TYPE_COLOR_BUTTON, "accessible-role", role, nullptr));
        gtk_color_chooser_set_use_alpha(GTK_COLOR_CHOOSER(widget), FALSE);
        G_GNUC_END_IGNORE_DEPRECATIONS
        entry->color_handler =
            g_signal_connect(widget, "color-set", host::to_gcallback(&on_color_set_legacy), entry.get());
#endif
      }

      entry->widget = widget;
      gtk_widget_add_css_class(widget, entry->css_class.c_str());
      g_object_add_weak_pointer(G_OBJECT(widget), reinterpret_cast<gpointer*>(&entry->widget));
      entries_.insert(it.id, widget, std::move(entry));
      *it.handle = widget;
    }
  }

  void sync_batch(GtkNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<GtkWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    css_.ensure_provider();
    for (const uint32_t id : detached_owners) entries_.teardown(id, css_, disconnect_entry);

    ColorPickerResolvedState next;
    for (const auto& it : items) {
      Entry* ep = entries_.find(it.id);
      if (ep == nullptr || ep->widget == nullptr) continue;
      Entry& e = *ep;
      e.host = ctx.host;
      if (!nv::color_picker::resolve_color_picker_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = std::move(next);
      e.synced = true;

      reconcile_color_state(e);

      // Always enforce sensitivity outside `if (changed)` so accessibility-only updates cannot clear it.
      const gboolean sensitive = e.state.effective_disabled() ? FALSE : TRUE;
      if (gtk_widget_get_sensitive(e.widget) != sensitive) {
        gtk_widget_set_sensitive(e.widget, sensitive);
      }
      const GtkTextDirection want_dir = e.state.rtl ? GTK_TEXT_DIR_RTL : GTK_TEXT_DIR_LTR;
      if (gtk_widget_get_direction(e.widget) != want_dir) {
        gtk_widget_set_direction(e.widget, want_dir);
      }
      if (changed) {
        css_.set_rule(it.id, build_color_picker_css_rule(e.css_class, e.state, e.has_visual_children));
      }

      if (ctx.host != nullptr) {
        const GtkAccessibleRole role = resolve_role(scene, tables, it.index, GTK_ACCESSIBLE_ROLE_BUTTON);
        const bool explicit_label = has_explicit_a11y_label(scene, tables, it.index);
        const std::string hex = e.state.hex_string();
        ctx.host->update_native_semantics(it.id, [&](GtkNodeSemantics& s) {
          s.role = role;
          if (!explicit_label) s.label = e.state.label;
          s.value_text = hex;
          s.disabled = e.state.effective_disabled();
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
  static void reconcile_color_state(Entry& e) noexcept {
    if (e.has_visual_children || e.widget == nullptr) return;
    const host::Rgba want = e.state.normalized_value();
    const GdkRGBA want_gdk = to_gdk_rgba(want);
    bool emitted = false;
    e.syncing = true;
#if GTK_CHECK_VERSION(4, 10, 0)
    if (GTK_IS_COLOR_DIALOG_BUTTON(e.widget)) {
      GtkColorDialogButton* btn = GTK_COLOR_DIALOG_BUTTON(e.widget);
      if (e.dialog != nullptr) {
        const gboolean want_alpha = e.state.supports_alpha ? TRUE : FALSE;
        if (gtk_color_dialog_get_with_alpha(e.dialog) != want_alpha) {
          gtk_color_dialog_set_with_alpha(e.dialog, want_alpha);
        }
      }
      const GdkRGBA* cur = gtk_color_dialog_button_get_rgba(btn);
      if (cur == nullptr || from_gdk_rgba(*cur).packed != want.packed) {
        gtk_color_dialog_button_set_rgba(btn, &want_gdk);
        emitted = true;
      }
    }
#else
    G_GNUC_BEGIN_IGNORE_DEPRECATIONS
    if (GTK_IS_COLOR_CHOOSER(e.widget)) {
      gtk_color_chooser_set_use_alpha(GTK_COLOR_CHOOSER(e.widget), e.state.supports_alpha ? TRUE : FALSE);
      GdkRGBA cur{};
      gtk_color_chooser_get_rgba(GTK_COLOR_CHOOSER(e.widget), &cur);
      if (from_gdk_rgba(cur).packed != want.packed) {
        gtk_color_chooser_set_rgba(GTK_COLOR_CHOOSER(e.widget), &want_gdk);
        emitted = true;
      }
    }
    G_GNUC_END_IGNORE_DEPRECATIONS
#endif
    if (e.in_color_changed && emitted) {
      e.restart_pending = true;
    }
    e.syncing = false;
  }

  static void disconnect_entry(Entry& e) noexcept {
    e.owner = nullptr;
#if GTK_CHECK_VERSION(4, 10, 0)
    if (e.dialog != nullptr) {
      g_object_remove_weak_pointer(G_OBJECT(e.dialog), reinterpret_cast<gpointer*>(&e.dialog));
      e.dialog = nullptr;
    }
#endif
    if (e.widget != nullptr) {
      if (e.color_handler != 0u) {
        g_signal_handler_disconnect(e.widget, e.color_handler);
        e.color_handler = 0u;
      }
      g_object_remove_weak_pointer(G_OBJECT(e.widget), reinterpret_cast<gpointer*>(&e.widget));
      e.widget = nullptr;
    } else {
      e.color_handler = 0u;
    }
  }

  static void dispatch_color_change(Entry* e, host::Rgba picked) noexcept {
    const auto comp_alive = e->alive;
    GtkColorPickerComponent* const owner = e->owner;
    NvGtkHost* const host = e->host;
    const uint32_t id = e->id;
    e->in_color_changed = true;
    const auto finish = [&]() noexcept {
      if (comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr) {
        if (Entry* cur = owner->entries_.find(id); cur != nullptr) cur->in_color_changed = false;
      }
    };

    if (e->state.effective_disabled()) {
      reconcile_color_state(*e);
      finish();
      return;
    }

    const uint32_t word = nv::color_picker::encode_color_payload(picked, e->state.supports_alpha);
    const std::array<uint32_t, 6> words{word, 0u, 0u, 0u, 0u, 0u};
    if (host != nullptr) {
      (void)host->dispatch_table_event(NV_TABLE_COLOR_PICKER_KEY, id, NV_COLOR_PICKER_EVENT_CHANGE, words);
    }
    if (host != nullptr && comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr &&
        owner->entries_.find(id) != nullptr) {
      (void)host->dispatch_table_event(NV_TABLE_COLOR_PICKER_KEY, id, NV_COLOR_PICKER_EVENT_COMMIT, words);
    }
    if (comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr) {
      if (Entry* cur = owner->entries_.find(id); cur != nullptr) {
        reconcile_color_state(*cur);
      }
    }
    finish();
  }

#if GTK_CHECK_VERSION(4, 10, 0)
  static void on_rgba_changed(GObject* obj, GParamSpec*, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || e->syncing || !GTK_IS_COLOR_DIALOG_BUTTON(obj)) return;
    if (e->restart_pending) {
      e->restart_pending = false;
      return;
    }
    const GdkRGBA* cur = gtk_color_dialog_button_get_rgba(GTK_COLOR_DIALOG_BUTTON(obj));
    if (cur == nullptr) return;
    dispatch_color_change(e, from_gdk_rgba(*cur));
  }
#else
  static void on_color_set_legacy(GtkColorButton* btn, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || e->syncing || btn == nullptr) return;
    GdkRGBA cur{};
    G_GNUC_BEGIN_IGNORE_DEPRECATIONS
    gtk_color_chooser_get_rgba(GTK_COLOR_CHOOSER(btn), &cur);
    G_GNUC_END_IGNORE_DEPRECATIONS
    dispatch_color_change(e, from_gdk_rgba(cur));
  }
#endif

  uint32_t instance_id_ = 0u;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  nv::gtk_util::ScopedCssStore css_;
  nv::gtk_util::NativeWidgetMap<Entry> entries_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_color_picker_component() {
  return std::make_unique<GtkColorPickerComponent>();
}

}  // namespace nv::color_picker_gtk
