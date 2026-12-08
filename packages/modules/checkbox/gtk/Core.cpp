// `nv.checkbox` GTK4 `NativeViewComponent` plugin (`GtkCheckButton` + `GtkFixed` child-deferral container).
#include <nv/checkbox/gtk/component.hpp>

#include <nv/checkbox/nv_checkbox_tables.generated.h>
#include <nv/checkbox/state.hpp>
#include <nv/gtk_component_helpers.hpp>

#include <atomic>
#include <memory>
#include <string>

namespace nv::checkbox_gtk {

namespace {

using nv::checkbox::CheckboxResolvedState;
using nv::gtk::GtkNativeSyncContext;
using nv::gtk::GtkNativeViewComponent;
using nv::gtk::GtkNodeSemantics;
using nv::gtk::NvGtkHost;
using nv::gtk_util::css_rgba;
using nv::gtk_util::deferred_container_css;
using nv::gtk_util::has_explicit_a11y_label;
using nv::gtk_util::resolve_role;
using nv::gtk_util::typography_css_props;
using nv::gtk_util::visual_box_css_props;

std::atomic<uint32_t> g_next_instance_id{1u};

std::string build_checkbox_css_rule(const std::string& selector, const CheckboxResolvedState& s,
                                    bool has_visual_children) {
  if (has_visual_children) return deferred_container_css(selector);

  std::string out;
  // Do NOT emit CSS `opacity:` here: `NvGtkHost::apply_chrome` already calls `gtk_widget_set_opacity`.
  const std::string base =
      visual_box_css_props(s.style.visual_background, s.style.has_visual_border(), s.style.visual_border_width,
                           s.style.visual_border_color, s.style.visual_border_radius) +
      typography_css_props(s.style.text_color, s.style.font_size, s.style.font_weight, s.style.font_family);
  if (!base.empty()) {
    out += "checkbutton." + selector + " {\n" + base + "}\n";
  }
  if (s.tint.has_value()) {
    const std::string color = css_rgba(*s.tint);
    out += "checkbutton." + selector + " check:checked,\ncheckbutton." + selector +
           " check:indeterminate {\n  background-color: " + color + ";\n  border-color: " + color +
           ";\n  background-image: none;\n}\n";
  }
  return out;
}

class GtkCheckboxComponent final : public GtkNativeViewComponent {
 public:
  struct Entry {
    GtkCheckboxComponent* owner = nullptr;
    std::shared_ptr<std::atomic<bool>> alive;
    NvGtkHost* host = nullptr;
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;
    gulong toggled_handler = 0u;
    bool has_visual_children = false;
    bool syncing = false;
    bool synced = false;
    std::string css_class;
    CheckboxResolvedState state;
  };

  GtkCheckboxComponent() : instance_id_(g_next_instance_id.fetch_add(1u, std::memory_order_relaxed)) {}

  ~GtkCheckboxComponent() override {
    alive_->store(false, std::memory_order_release);
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_CHECKBOX_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::checkbox::measure_checkbox_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool owns_press(GtkWidget* const& widget) const noexcept override {
    return widget != nullptr && GTK_IS_CHECK_BUTTON(widget);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override {
    const uint16_t base = nv::checkbox::checkbox_subtag(scene, index);
    const GtkAccessibleRole role = resolve_role(scene, tables, index, GTK_ACCESSIBLE_ROLE_CHECKBOX);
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
                      : GTK_WIDGET(g_object_new(GTK_TYPE_CHECK_BUTTON, "accessible-role", role, nullptr));

      auto entry = std::make_unique<Entry>();
      entry->owner = this;
      entry->alive = alive_;
      entry->host = ctx.host;
      entry->id = it.id;
      entry->widget = widget;
      entry->has_visual_children = visual_kids;
      entry->css_class = "nv-cb-" + std::to_string(instance_id_) + "-node-" + std::to_string(it.id);
      gtk_widget_add_css_class(widget, entry->css_class.c_str());

      g_object_add_weak_pointer(G_OBJECT(widget), reinterpret_cast<gpointer*>(&entry->widget));
      if (!visual_kids) {
        entry->toggled_handler =
            g_signal_connect(widget, "toggled", host::to_gcallback(&on_toggled), entry.get());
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

    CheckboxResolvedState next;
    for (const auto& it : items) {
      Entry* ep = entries_.find(it.id);
      if (ep == nullptr || ep->widget == nullptr) continue;
      Entry& e = *ep;
      e.host = ctx.host;
      if (!nv::checkbox::resolve_checkbox_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = next;
      e.synced = true;

      reconcile_checkbox_state(e);

      if (changed) {
        if (!e.has_visual_children && GTK_IS_CHECK_BUTTON(e.widget)) {
          const char* cur = gtk_check_button_get_label(GTK_CHECK_BUTTON(e.widget));
          const std::string cur_s = cur != nullptr ? cur : "";
          if (cur_s != e.state.label) {
            gtk_check_button_set_label(GTK_CHECK_BUTTON(e.widget),
                                       e.state.label.empty() ? nullptr : e.state.label.c_str());
          }
        }
        gtk_widget_set_direction(e.widget, e.state.rtl ? GTK_TEXT_DIR_RTL : GTK_TEXT_DIR_LTR);
        gtk_widget_set_sensitive(e.widget, e.state.effective_disabled() ? FALSE : TRUE);
        css_.set_rule(it.id, build_checkbox_css_rule(e.css_class, e.state, e.has_visual_children));
      }

      if (ctx.host != nullptr) {
        const GtkAccessibleRole role = resolve_role(scene, tables, it.index, GTK_ACCESSIBLE_ROLE_CHECKBOX);
        const bool explicit_label = has_explicit_a11y_label(scene, tables, it.index);
        ctx.host->update_native_semantics(it.id, [&](GtkNodeSemantics& s) {
          s.role = role;
          if (!explicit_label) s.label = e.state.label;
          s.checked = e.state.aria_checked();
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
  static void reconcile_checkbox_state(Entry& e) noexcept {
    if (e.has_visual_children || e.widget == nullptr || !GTK_IS_CHECK_BUTTON(e.widget)) return;
    GtkCheckButton* cb = GTK_CHECK_BUTTON(e.widget);
    const gboolean want_active = e.state.is_checked() ? TRUE : FALSE;
    const gboolean want_inc = e.state.is_indeterminate() ? TRUE : FALSE;
    if (gtk_check_button_get_active(cb) != want_active || gtk_check_button_get_inconsistent(cb) != want_inc) {
      e.syncing = true;
      gtk_check_button_set_inconsistent(cb, want_inc);
      gtk_check_button_set_active(cb, want_active);
      e.syncing = false;
    }
  }

  static void disconnect_entry(Entry& e) noexcept {
    e.owner = nullptr;
    if (e.widget != nullptr) {
      if (e.toggled_handler != 0u) {
        g_signal_handler_disconnect(e.widget, e.toggled_handler);
        e.toggled_handler = 0u;
      }
      g_object_remove_weak_pointer(G_OBJECT(e.widget), reinterpret_cast<gpointer*>(&e.widget));
      e.widget = nullptr;
    } else {
      e.toggled_handler = 0u;
    }
  }

  static void on_toggled(GtkCheckButton*, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || e->syncing) return;
    const auto comp_alive = e->alive;
    GtkCheckboxComponent* const owner = e->owner;
    NvGtkHost* const host = e->host;
    const uint32_t id = e->id;
    if (host != nullptr && !e->state.effective_disabled() && !host->consume_raw_pointer_release()) {
      (void)host->simulate_press(id);
    }
    if (comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr) {
      if (Entry* cur = owner->entries_.find(id); cur != nullptr) {
        reconcile_checkbox_state(*cur);
      }
    }
  }

  uint32_t instance_id_ = 0u;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  nv::gtk_util::ScopedCssStore css_;
  nv::gtk_util::NativeWidgetMap<Entry> entries_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_checkbox_component() { return std::make_unique<GtkCheckboxComponent>(); }

}  // namespace nv::checkbox_gtk
