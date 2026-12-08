// `nv.toggle` GTK4 `NativeViewComponent` plugin (`GtkSwitch` + `GtkFixed` child-deferral container).
#include <nv/toggle/gtk/component.hpp>

#include <nv/gtk_component_helpers.hpp>
#include <nv/toggle/nv_toggle_tables.generated.h>
#include <nv/toggle/state.hpp>

#include <algorithm>
#include <atomic>
#include <memory>
#include <string>

namespace nv::toggle_gtk {

namespace {

using nv::gtk::GtkNativeSyncContext;
using nv::gtk::GtkNativeViewComponent;
using nv::gtk::GtkNodeSemantics;
using nv::gtk::NvGtkHost;
using nv::gtk_util::ascii_float;
using nv::gtk_util::css_rgba;
using nv::gtk_util::has_explicit_a11y_label;
using nv::gtk_util::resolve_role;
using nv::toggle::ToggleResolvedState;

std::atomic<uint32_t> g_next_instance_id{1u};

std::string build_toggle_css_rule(const std::string& selector, const ToggleResolvedState& s,
                                  bool has_visual_children) {
  if (has_visual_children) {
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
  std::string out;
  std::string base;
  // Do NOT emit CSS `opacity:` here: `NvGtkHost::apply_chrome` already calls
  // `gtk_widget_set_opacity`, and GTK natively dims insensitive switches.
  if (s.visual_background.has_value()) {
    base += "  background-color: " + css_rgba(*s.visual_background) + ";\n";
    base += "  background-image: none;\n";
  }
  if (s.has_visual_border()) {
    base += "  border: " + ascii_float(std::max(0.0f, *s.visual_border_width), "%.2f") + "px solid " +
            css_rgba(*s.visual_border_color) + ";\n";
  }
  if (s.visual_border_radius.has_value()) {
    base += "  border-radius: " + ascii_float(std::max(0.0f, *s.visual_border_radius), "%.2f") + "px;\n";
  }
  if (!base.empty()) {
    out += "switch." + selector + " {\n" + base + "}\n";
  }
  if (s.tint.has_value()) {
    out += "switch." + selector + ":checked {\n  background-color: " + css_rgba(*s.tint) +
           ";\n  background-image: none;\n}\n";
  }
  return out;
}

class GtkToggleComponent final : public GtkNativeViewComponent {
 public:
  struct Entry {
    GtkToggleComponent* owner = nullptr;
    std::shared_ptr<std::atomic<bool>> alive;
    NvGtkHost* host = nullptr;
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;
    gulong state_set_handler = 0u;
    bool has_visual_children = false;
    bool syncing = false;
    bool synced = false;
    std::string css_class;
    ToggleResolvedState state;
  };

  GtkToggleComponent() : instance_id_(g_next_instance_id.fetch_add(1u, std::memory_order_relaxed)) {}

  ~GtkToggleComponent() override {
    alive_->store(false, std::memory_order_release);
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_TOGGLE_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::toggle::measure_toggle_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool owns_press(GtkWidget* const& widget) const noexcept override {
    return widget != nullptr && GTK_IS_SWITCH(widget);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override {
    const uint16_t base = nv::toggle::toggle_subtag(scene, index);
    const GtkAccessibleRole role = resolve_role(scene, tables, index, GTK_ACCESSIBLE_ROLE_SWITCH);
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
      GtkWidget* widget =
          visual_kids ? GTK_WIDGET(g_object_new(GTK_TYPE_FIXED, "accessible-role", role, nullptr))
                      : GTK_WIDGET(g_object_new(GTK_TYPE_SWITCH, "accessible-role", role, nullptr));

      auto entry = std::make_unique<Entry>();
      entry->owner = this;
      entry->alive = alive_;
      entry->host = ctx.host;
      entry->id = it.id;
      entry->widget = widget;
      entry->has_visual_children = visual_kids;
      entry->css_class = "nv-tog-" + std::to_string(instance_id_) + "-node-" + std::to_string(it.id);
      gtk_widget_add_css_class(widget, entry->css_class.c_str());

      g_object_add_weak_pointer(G_OBJECT(widget), reinterpret_cast<gpointer*>(&entry->widget));
      if (!visual_kids) {
        entry->state_set_handler =
            g_signal_connect(widget, "state-set", host::to_gcallback(&on_state_set), entry.get());
      }
      entries_.insert(it.id, widget, std::move(entry));
      *it.handle = widget;
    }
  }

  void sync_batch(GtkNativeSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<GtkWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    css_.ensure_provider();
    for (const uint32_t id : detached_owners) entries_.teardown(id, css_, disconnect_entry);

    ToggleResolvedState next;
    for (const auto& it : items) {
      Entry* ep = entries_.find(it.id);
      if (ep == nullptr || ep->widget == nullptr) continue;
      Entry& e = *ep;
      e.host = ctx.host;
      if (!nv::toggle::resolve_toggle_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = next;
      e.synced = true;

      reconcile_switch_state(e);

      if (changed) {
        gtk_widget_set_sensitive(e.widget, e.state.effective_disabled() ? FALSE : TRUE);
        css_.set_rule(it.id, build_toggle_css_rule(e.css_class, e.state, e.has_visual_children));
      }

      if (ctx.host != nullptr) {
        const GtkAccessibleRole role = resolve_role(scene, tables, it.index, GTK_ACCESSIBLE_ROLE_SWITCH);
        const bool explicit_label = has_explicit_a11y_label(scene, tables, it.index);
        ctx.host->update_native_semantics(it.id, [&](GtkNodeSemantics& s) {
          s.role = role;
          if (!explicit_label) s.label = e.state.label;
          s.checked = static_cast<uint8_t>(e.state.checked ? NV_ARIA_TRI_STATE_TRUE : NV_ARIA_TRI_STATE_FALSE);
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
  static void reconcile_switch_state(Entry& e) noexcept {
    if (e.has_visual_children || e.widget == nullptr || !GTK_IS_SWITCH(e.widget)) return;
    GtkSwitch* sw = GTK_SWITCH(e.widget);
    const gboolean want = e.state.checked ? TRUE : FALSE;
    if (gtk_switch_get_active(sw) != want || gtk_switch_get_state(sw) != want) {
      e.syncing = true;
      gtk_switch_set_active(sw, want);
      gtk_switch_set_state(sw, want);
      e.syncing = false;
    }
  }

  static void disconnect_entry(Entry& e) noexcept {
    e.owner = nullptr;
    if (e.widget != nullptr) {
      if (e.state_set_handler != 0u) {
        g_signal_handler_disconnect(e.widget, e.state_set_handler);
        e.state_set_handler = 0u;
      }
      g_object_remove_weak_pointer(G_OBJECT(e.widget), reinterpret_cast<gpointer*>(&e.widget));
      e.widget = nullptr;
    } else {
      e.state_set_handler = 0u;
    }
  }

  static gboolean on_state_set(GtkSwitch*, gboolean, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || e->syncing) return TRUE;
    const auto comp_alive = e->alive;
    GtkToggleComponent* const owner = e->owner;
    NvGtkHost* const host = e->host;
    const uint32_t id = e->id;
    if (host != nullptr && !e->state.effective_disabled() && !host->consume_raw_pointer_release()) {
      (void)host->simulate_press(id);
    }
    if (comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr) {
      if (Entry* cur = owner->entries_.find(id); cur != nullptr) {
        reconcile_switch_state(*cur);
      }
    }
    return TRUE;
  }

  uint32_t instance_id_ = 0u;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  nv::gtk_util::ScopedCssStore css_;
  nv::gtk_util::NativeWidgetMap<Entry> entries_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_toggle_component() { return std::make_unique<GtkToggleComponent>(); }

}  // namespace nv::toggle_gtk
