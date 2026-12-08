// `nv.stepper` GTK4 `NativeViewComponent` plugin (`.linked` horizontal `GtkBox` of `−` / `+`
// `GtkButton`s + `GtkFixed` child-deferral container).
#include <nv/stepper/gtk/component.hpp>

#include <nv/gtk_component_helpers.hpp>
#include <nv/stepper/nv_stepper_tables.generated.h>
#include <nv/stepper/state.hpp>

#include <array>
#include <atomic>
#include <memory>
#include <string>

namespace nv::stepper_gtk {

namespace {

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
using nv::stepper::StepperResolvedState;

std::atomic<uint32_t> g_next_instance_id{1u};

std::string build_stepper_css_rule(const std::string& selector, const StepperResolvedState& s,
                                   bool has_visual_children) {
  if (has_visual_children) return deferred_container_css(selector);

  std::string out;
  // Do NOT emit CSS `opacity:` here: `NvGtkHost::apply_chrome` already calls `gtk_widget_set_opacity`.
  const std::string box_props =
      visual_box_css_props(s.style.visual_background, s.style.has_visual_border(), s.style.visual_border_width,
                           s.style.visual_border_color, s.style.visual_border_radius);
  if (!box_props.empty()) {
    out += "box." + selector + " {\n" + box_props + "}\n";
  } else if (s.style.is_dark) {
    out += "box." + selector + " > button {\n  background-color: " +
           css_rgba(nv::stepper::policy_surface_color(true)) + ";\n  background-image: none;\n  border-color: " +
           css_rgba(nv::stepper::policy_border_color(true)) + ";\n  color: " +
           css_rgba(nv::stepper::policy_glyph_color(true)) + ";\n}\n";
  }
  const std::string typo_props =
      typography_css_props(s.style.text_color, s.style.font_size, s.style.font_weight, s.style.font_family);
  if (!typo_props.empty()) {
    out += "box." + selector + " > button {\n" + typo_props + "}\n";
  }
  if (s.tint.has_value()) {
    out += "box." + selector + " > button {\n  color: " + css_rgba(*s.tint) + ";\n}\n";
  }
  return out;
}

class GtkStepperComponent final : public GtkNativeViewComponent {
 public:
  struct Entry {
    GtkStepperComponent* owner = nullptr;
    std::shared_ptr<std::atomic<bool>> alive;
    NvGtkHost* host = nullptr;
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;
    GtkWidget* dec_btn = nullptr;
    GtkWidget* inc_btn = nullptr;
    GtkEventController* key_controller = nullptr;
    gulong dec_handler = 0u;
    gulong inc_handler = 0u;
    gulong key_handler = 0u;
    bool has_visual_children = false;
    bool synced = false;
    std::string css_class;
    StepperResolvedState state;
  };

  GtkStepperComponent() : instance_id_(g_next_instance_id.fetch_add(1u, std::memory_order_relaxed)) {}

  ~GtkStepperComponent() override {
    alive_->store(false, std::memory_order_release);
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_STEPPER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::stepper::measure_stepper_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool owns_press(GtkWidget* const& widget) const noexcept override {
    const Entry* e = entries_.find_by_widget(widget);
    return e != nullptr && !e->has_visual_children && GTK_IS_BOX(widget);
  }
  [[nodiscard]] bool owns_native_pointer(uint32_t node_id, GtkWidget* const&) const noexcept override {
    const Entry* e = entries_.find(node_id);
    return e != nullptr && e->widget != nullptr && !e->has_visual_children && !e->state.effective_disabled() &&
           !e->state.has_degenerate_range();
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override {
    const uint16_t base = nv::stepper::stepper_subtag(scene, index);
    const GtkAccessibleRole role = resolve_role(scene, tables, index, GTK_ACCESSIBLE_ROLE_SPIN_BUTTON);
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
                      : GTK_WIDGET(g_object_new(GTK_TYPE_BOX, "orientation", GTK_ORIENTATION_HORIZONTAL, "spacing", 0,
                                                "homogeneous", TRUE, "accessible-role", role, nullptr));

      auto entry = std::make_unique<Entry>();
      entry->owner = this;
      entry->alive = alive_;
      entry->host = ctx.host;
      entry->id = it.id;
      entry->widget = widget;
      entry->has_visual_children = visual_kids;
      entry->css_class = "nv-stp-" + std::to_string(instance_id_) + "-node-" + std::to_string(it.id);
      if (!visual_kids) {
        gtk_widget_add_css_class(widget, "linked");
      }
      gtk_widget_add_css_class(widget, entry->css_class.c_str());
      g_object_add_weak_pointer(G_OBJECT(widget), reinterpret_cast<gpointer*>(&entry->widget));

      if (!visual_kids) {
        entry->dec_btn = gtk_button_new_with_label("\xE2\x88\x92");
        entry->inc_btn = gtk_button_new_with_label("+");
        gtk_widget_set_hexpand(entry->dec_btn, TRUE);
        gtk_widget_set_vexpand(entry->dec_btn, TRUE);
        gtk_widget_set_hexpand(entry->inc_btn, TRUE);
        gtk_widget_set_vexpand(entry->inc_btn, TRUE);
        gtk_accessible_update_property(GTK_ACCESSIBLE(entry->dec_btn), GTK_ACCESSIBLE_PROPERTY_LABEL, "Decrement", -1);
        gtk_accessible_update_property(GTK_ACCESSIBLE(entry->inc_btn), GTK_ACCESSIBLE_PROPERTY_LABEL, "Increment", -1);

        gtk_box_append(GTK_BOX(widget), entry->dec_btn);
        gtk_box_append(GTK_BOX(widget), entry->inc_btn);

        g_object_add_weak_pointer(G_OBJECT(entry->dec_btn), reinterpret_cast<gpointer*>(&entry->dec_btn));
        g_object_add_weak_pointer(G_OBJECT(entry->inc_btn), reinterpret_cast<gpointer*>(&entry->inc_btn));
        entry->dec_handler =
            g_signal_connect(entry->dec_btn, "clicked", host::to_gcallback(&on_dec_clicked), entry.get());
        entry->inc_handler =
            g_signal_connect(entry->inc_btn, "clicked", host::to_gcallback(&on_inc_clicked), entry.get());

        entry->key_controller = gtk_event_controller_key_new();
        entry->key_handler =
            g_signal_connect(entry->key_controller, "key-pressed", host::to_gcallback(&on_key_pressed), entry.get());
        g_object_add_weak_pointer(G_OBJECT(entry->key_controller),
                                  reinterpret_cast<gpointer*>(&entry->key_controller));
        gtk_widget_add_controller(widget, entry->key_controller);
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

    StepperResolvedState next;
    for (const auto& it : items) {
      Entry* ep = entries_.find(it.id);
      if (ep == nullptr || ep->widget == nullptr) continue;
      Entry& e = *ep;
      e.host = ctx.host;
      if (!nv::stepper::resolve_stepper_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = std::move(next);
      e.synced = true;

      const GtkTextDirection want_dir = e.state.rtl ? GTK_TEXT_DIR_RTL : GTK_TEXT_DIR_LTR;
      if (gtk_widget_get_direction(e.widget) != want_dir) {
        gtk_widget_set_direction(e.widget, want_dir);
      }

      // Always enforce sensitivity outside `if (changed)` so accessibility-only updates cannot clear it.
      const gboolean root_sens = e.state.effective_disabled() ? FALSE : TRUE;
      if (gtk_widget_get_sensitive(e.widget) != root_sens) {
        gtk_widget_set_sensitive(e.widget, root_sens);
      }
      if (!e.has_visual_children) {
        if (e.dec_btn != nullptr) {
          const gboolean dec_sens = e.state.decrement_enabled() ? TRUE : FALSE;
          if (gtk_widget_get_sensitive(e.dec_btn) != dec_sens) gtk_widget_set_sensitive(e.dec_btn, dec_sens);
        }
        if (e.inc_btn != nullptr) {
          const gboolean inc_sens = e.state.increment_enabled() ? TRUE : FALSE;
          if (gtk_widget_get_sensitive(e.inc_btn) != inc_sens) gtk_widget_set_sensitive(e.inc_btn, inc_sens);
        }
      }
      if (changed) {
        css_.set_rule(it.id, build_stepper_css_rule(e.css_class, e.state, e.has_visual_children));
      }

      if (ctx.host != nullptr) {
        const GtkAccessibleRole role = resolve_role(scene, tables, it.index, GTK_ACCESSIBLE_ROLE_SPIN_BUTTON);
        const bool explicit_label = has_explicit_a11y_label(scene, tables, it.index);
        const auto [lo, hi] = e.state.normalized_bounds();
        const float cur = e.state.clamped_value();
        const std::string val_text = nv::stepper::format_stepper_value(cur);
        ctx.host->update_native_semantics(it.id, [&](GtkNodeSemantics& s) {
          s.role = role;
          if (!explicit_label) s.label = e.state.label;
          s.value_text = val_text;
          s.value_min = lo;
          s.value_max = hi;
          s.value_now = cur;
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
    if (Entry* e = entries_.find_by_widget(widget); e != nullptr && !e->has_visual_children) {
      if (e->inc_btn != nullptr && gtk_widget_get_sensitive(e->inc_btn)) {
        (void)gtk_widget_grab_focus(e->inc_btn);
        return true;
      }
      if (e->dec_btn != nullptr && gtk_widget_get_sensitive(e->dec_btn)) {
        (void)gtk_widget_grab_focus(e->dec_btn);
        return true;
      }
    }
    (void)gtk_widget_grab_focus(widget);
    return true;
  }

  void clear() noexcept override { entries_.clear(css_, disconnect_entry); }

 private:
  static void disconnect_entry(Entry& e) noexcept {
    e.owner = nullptr;
    if (e.dec_btn != nullptr) {
      if (e.dec_handler != 0u) g_signal_handler_disconnect(e.dec_btn, e.dec_handler);
      g_object_remove_weak_pointer(G_OBJECT(e.dec_btn), reinterpret_cast<gpointer*>(&e.dec_btn));
      e.dec_btn = nullptr;
    }
    e.dec_handler = 0u;
    if (e.inc_btn != nullptr) {
      if (e.inc_handler != 0u) g_signal_handler_disconnect(e.inc_btn, e.inc_handler);
      g_object_remove_weak_pointer(G_OBJECT(e.inc_btn), reinterpret_cast<gpointer*>(&e.inc_btn));
      e.inc_btn = nullptr;
    }
    e.inc_handler = 0u;
    if (e.key_controller != nullptr) {
      if (e.key_handler != 0u) g_signal_handler_disconnect(e.key_controller, e.key_handler);
      g_object_remove_weak_pointer(G_OBJECT(e.key_controller), reinterpret_cast<gpointer*>(&e.key_controller));
      e.key_controller = nullptr;
    }
    e.key_handler = 0u;
    if (e.widget != nullptr) {
      g_object_remove_weak_pointer(G_OBJECT(e.widget), reinterpret_cast<gpointer*>(&e.widget));
      e.widget = nullptr;
    }
  }

  static void dispatch_value(Entry* e, float next) {
    if (e == nullptr) return;
    const auto comp_alive = e->alive;
    GtkStepperComponent* const owner = e->owner;
    NvGtkHost* const host = e->host;
    const uint32_t id = e->id;
    if (host == nullptr) return;

    const std::array<uint32_t, 6> words{nv::stepper::encode_stepper_value(next), 0u, 0u, 0u, 0u, 0u};
    (void)host->dispatch_table_event(NV_TABLE_STEPPER_KEY, id, NV_STEPPER_EVENT_CHANGE, words);
    if (comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr &&
        owner->entries_.find(id) != nullptr) {
      (void)host->dispatch_table_event(NV_TABLE_STEPPER_KEY, id, NV_STEPPER_EVENT_COMMIT, words);
    }
  }

  static void dispatch_step(Entry* e, int32_t delta) {
    if (e == nullptr) return;
    const auto next = e->state.step_by(delta);
    if (!next.has_value()) return;
    dispatch_value(e, *next);
  }

  static gboolean on_key_pressed(GtkEventControllerKey*, guint keyval, guint, GdkModifierType, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || e->state.effective_disabled() || e->state.has_degenerate_range()) return FALSE;
    std::optional<nv::stepper::StepperNavKey> nav;
    switch (keyval) {
      case GDK_KEY_Up:
      case GDK_KEY_KP_Up: nav = nv::stepper::StepperNavKey::ArrowUp; break;
      case GDK_KEY_Down:
      case GDK_KEY_KP_Down: nav = nv::stepper::StepperNavKey::ArrowDown; break;
      case GDK_KEY_Left:
      case GDK_KEY_KP_Left: nav = nv::stepper::StepperNavKey::ArrowLeft; break;
      case GDK_KEY_Right:
      case GDK_KEY_KP_Right: nav = nv::stepper::StepperNavKey::ArrowRight; break;
      case GDK_KEY_Home:
      case GDK_KEY_KP_Home: nav = nv::stepper::StepperNavKey::Home; break;
      case GDK_KEY_End:
      case GDK_KEY_KP_End: nav = nv::stepper::StepperNavKey::End; break;
      default: return FALSE;
    }
    const auto next = nv::stepper::resolve_stepper_nav(*nav, e->state.value, e->state.min, e->state.max,
                                                       e->state.step, e->state.wraps, e->state.rtl);
    if (!next.has_value()) return FALSE;
    dispatch_value(e, *next);
    return TRUE;
  }

  static void on_dec_clicked(GtkButton*, gpointer data) { dispatch_step(static_cast<Entry*>(data), -1); }
  static void on_inc_clicked(GtkButton*, gpointer data) { dispatch_step(static_cast<Entry*>(data), 1); }

  uint32_t instance_id_ = 0u;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  nv::gtk_util::ScopedCssStore css_;
  nv::gtk_util::NativeWidgetMap<Entry> entries_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_stepper_component() {
  return std::make_unique<GtkStepperComponent>();
}

}  // namespace nv::stepper_gtk
