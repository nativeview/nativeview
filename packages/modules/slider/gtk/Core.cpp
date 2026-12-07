// `nv.slider` GTK4 `NativeViewComponent` plugin (`GtkScale` + `GtkFixed` child-deferral container).
#include <nv/slider/gtk/component.hpp>

#include <nv/gtk_component_helpers.hpp>
#include <nv/slider/nv_slider_tables.generated.h>
#include <nv/slider/state.hpp>

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <memory>
#include <string>

namespace nv::slider_gtk {

namespace {

using nv::gtk::GtkNativeSyncContext;
using nv::gtk::GtkNativeViewComponent;
using nv::gtk::GtkNodeSemantics;
using nv::gtk::NvGtkHost;
using nv::gtk_util::css_rgba;
using nv::gtk_util::deferred_container_css;
using nv::gtk_util::has_explicit_a11y_label;
using nv::gtk_util::resolve_role;
using nv::gtk_util::visual_box_css_props;
using nv::slider::SliderResolvedState;

std::atomic<uint32_t> g_next_instance_id{1u};

std::string build_slider_css_rule(const std::string& selector, const SliderResolvedState& s,
                                  bool has_visual_children) {
  if (has_visual_children) return deferred_container_css(selector);

  std::string out;
  // Do NOT emit CSS `opacity:` here: `NvGtkHost::apply_chrome` already calls `gtk_widget_set_opacity`.
  const std::string base =
      visual_box_css_props(s.style.visual_background, s.style.has_visual_border(), s.style.visual_border_width,
                           s.style.visual_border_color, s.style.visual_border_radius);
  if (!base.empty()) {
    out += "scale." + selector + " {\n" + base + "}\n";
  }
  if (s.tint.has_value()) {
    const std::string color = css_rgba(*s.tint);
    out += "scale." + selector + " highlight {\n  background-color: " + color +
           ";\n  border-color: " + color + ";\n  background-image: none;\n}\n";
  }
  return out;
}

[[nodiscard]] bool is_slider_nav_keyval(guint keyval) noexcept {
  switch (keyval) {
    case GDK_KEY_Left:
    case GDK_KEY_Right:
    case GDK_KEY_Up:
    case GDK_KEY_Down:
    case GDK_KEY_Home:
    case GDK_KEY_End:
    case GDK_KEY_Page_Up:
    case GDK_KEY_Page_Down: return true;
    default: return false;
  }
}

class GtkSliderComponent final : public GtkNativeViewComponent {
 public:
  struct Entry {
    GtkSliderComponent* owner = nullptr;
    std::shared_ptr<std::atomic<bool>> alive;
    NvGtkHost* host = nullptr;
    uint32_t id = 0u;
    GtkWidget* widget = nullptr;
    GtkEventController* legacy_ctrl = nullptr;
    GtkGesture* click_gesture = nullptr;
    gulong value_changed_handler = 0u;
    gulong legacy_event_handler = 0u;
    gulong click_released_handler = 0u;
    bool has_visual_children = false;
    bool syncing = false;
    bool synced = false;
    bool dirty_since_commit = false;
    float last_emitted = 0.0f;
    std::string css_class;
    SliderResolvedState state;
  };

  GtkSliderComponent() : instance_id_(g_next_instance_id.fetch_add(1u, std::memory_order_relaxed)) {}

  ~GtkSliderComponent() override {
    alive_->store(false, std::memory_order_release);
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SLIDER_KEY; }
  [[nodiscard]] bool owns_press(GtkWidget* const& widget) const noexcept override {
    return widget != nullptr && GTK_IS_SCALE(widget);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables& tables,
                                uint32_t index) const noexcept override {
    const uint16_t base = nv::slider::slider_subtag(scene, index);
    const GtkAccessibleRole role = resolve_role(scene, tables, index, GTK_ACCESSIBLE_ROLE_SLIDER);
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
                      : GTK_WIDGET(g_object_new(GTK_TYPE_SCALE, "accessible-role", role, nullptr));

      auto entry = std::make_unique<Entry>();
      entry->owner = this;
      entry->alive = alive_;
      entry->host = ctx.host;
      entry->id = it.id;
      entry->widget = widget;
      entry->has_visual_children = visual_kids;
      entry->css_class = "nv-sl-" + std::to_string(instance_id_) + "-node-" + std::to_string(it.id);
      gtk_widget_add_css_class(widget, entry->css_class.c_str());

      g_object_add_weak_pointer(G_OBJECT(widget), reinterpret_cast<gpointer*>(&entry->widget));
      if (!visual_kids) {
        gtk_scale_set_draw_value(GTK_SCALE(widget), FALSE);
        entry->value_changed_handler =
            g_signal_connect(widget, "value-changed", host::to_gcallback(&on_value_changed), entry.get());

        // Capture-phase legacy observer catches pointer/touch/key release even when `GtkRange`
        // claims the pointer sequence; `GtkGestureClick` also supports direct signal emission in tests.
        GtkEventController* legacy = gtk_event_controller_legacy_new();
        gtk_event_controller_set_propagation_phase(legacy, GTK_PHASE_CAPTURE);
        entry->legacy_ctrl = legacy;
        entry->legacy_event_handler =
            g_signal_connect(legacy, "event", host::to_gcallback(&on_legacy_event), entry.get());
        gtk_widget_add_controller(widget, legacy);

        GtkGesture* click = gtk_gesture_click_new();
        gtk_gesture_single_set_button(GTK_GESTURE_SINGLE(click), 0u);
        entry->click_gesture = click;
        entry->click_released_handler =
            g_signal_connect(click, "released", host::to_gcallback(&on_click_released), entry.get());
        gtk_widget_add_controller(widget, GTK_EVENT_CONTROLLER(click));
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

    SliderResolvedState next;
    for (const auto& it : items) {
      Entry* ep = entries_.find(it.id);
      if (ep == nullptr || ep->widget == nullptr) continue;
      Entry& e = *ep;
      e.host = ctx.host;
      if (!nv::slider::resolve_slider_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = next;
      e.synced = true;

      reconcile_slider_state(e);

      if (changed) {
        gtk_widget_set_sensitive(e.widget, e.state.effective_disabled() ? FALSE : TRUE);
        css_.set_rule(it.id, build_slider_css_rule(e.css_class, e.state, e.has_visual_children));
      }

      if (ctx.host != nullptr) {
        const auto [lo, hi] = e.state.normalized_bounds();
        const float qv = e.state.quantized_value();
        const GtkAccessibleRole role = resolve_role(scene, tables, it.index, GTK_ACCESSIBLE_ROLE_SLIDER);
        const bool explicit_label = has_explicit_a11y_label(scene, tables, it.index);
        ctx.host->update_native_semantics(it.id, [&](GtkNodeSemantics& s) {
          s.role = role;
          if (!explicit_label) s.label = e.state.label;
          s.value_min = lo;
          s.value_max = hi;
          s.value_now = qv;
          s.orientation =
              static_cast<uint8_t>(e.state.vertical ? NV_ARIA_ORIENTATION_VERTICAL : NV_ARIA_ORIENTATION_HORIZONTAL);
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
  static void reconcile_slider_state(Entry& e) noexcept {
    if (e.has_visual_children || e.widget == nullptr || !GTK_IS_SCALE(e.widget)) return;
    GtkRange* range = GTK_RANGE(e.widget);
    const GtkOrientation want_orient = e.state.vertical ? GTK_ORIENTATION_VERTICAL : GTK_ORIENTATION_HORIZONTAL;
    const gboolean want_inv = e.state.vertical ? TRUE : FALSE;
    const auto [lo, hi] = e.state.normalized_bounds();
    const double eff_lo = static_cast<double>(lo);
    const double eff_hi = (hi > lo) ? static_cast<double>(hi) : (eff_lo + 1.0);
    const double want_val = static_cast<double>(e.state.quantized_value());

    e.syncing = true;
    if (gtk_orientable_get_orientation(GTK_ORIENTABLE(e.widget)) != want_orient) {
      gtk_orientable_set_orientation(GTK_ORIENTABLE(e.widget), want_orient);
    }
    if (gtk_range_get_inverted(range) != want_inv) {
      gtk_range_set_inverted(range, want_inv);
    }
    GtkAdjustment* adj = gtk_range_get_adjustment(range);
    if (adj == nullptr || gtk_adjustment_get_lower(adj) != eff_lo || gtk_adjustment_get_upper(adj) != eff_hi) {
      gtk_range_set_range(range, eff_lo, eff_hi);
    }
    const double span = eff_hi - eff_lo;
    const double step_inc = (std::isfinite(e.state.step) && e.state.step > 0.0f) ? static_cast<double>(e.state.step)
                                                                                 : std::max(span * 0.01, 1e-4);
    const double page_inc = std::max(step_inc * 10.0, span * 0.1);
    gtk_range_set_increments(range, step_inc, page_inc);
    if (std::fabs(gtk_range_get_value(range) - want_val) > 1e-6) {
      gtk_range_set_value(range, want_val);
    }
    e.syncing = false;
  }

  static void disconnect_entry(Entry& e) noexcept {
    e.owner = nullptr;
    if (e.widget != nullptr) {
      if (e.value_changed_handler != 0u) {
        g_signal_handler_disconnect(e.widget, e.value_changed_handler);
        e.value_changed_handler = 0u;
      }
      if (e.legacy_ctrl != nullptr && e.legacy_event_handler != 0u) {
        g_signal_handler_disconnect(e.legacy_ctrl, e.legacy_event_handler);
      }
      if (e.click_gesture != nullptr && e.click_released_handler != 0u) {
        g_signal_handler_disconnect(e.click_gesture, e.click_released_handler);
      }
      g_object_remove_weak_pointer(G_OBJECT(e.widget), reinterpret_cast<gpointer*>(&e.widget));
      e.widget = nullptr;
    } else {
      e.value_changed_handler = 0u;
    }
    e.legacy_ctrl = nullptr;
    e.legacy_event_handler = 0u;
    e.click_gesture = nullptr;
    e.click_released_handler = 0u;
  }

  static void commit_if_dirty(Entry* e) {
    if (e == nullptr || e->syncing || !e->dirty_since_commit) return;
    if (e->state.effective_disabled()) {
      e->dirty_since_commit = false;
      return;
    }
    const auto comp_alive = e->alive;
    GtkSliderComponent* const owner = e->owner;
    NvGtkHost* const host = e->host;
    const uint32_t id = e->id;
    const float qv = e->last_emitted;
    e->dirty_since_commit = false;
    if (host != nullptr) {
      const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(qv), 0u, 0u, 0u, 0u, 0u};
      (void)host->dispatch_table_event(NV_TABLE_SLIDER_KEY, id, NV_SLIDER_EVENT_COMMIT, words);
    }
    if (comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr) {
      if (Entry* cur = owner->entries_.find(id); cur != nullptr) {
        reconcile_slider_state(*cur);
      }
    }
  }

  static void on_value_changed(GtkRange* range, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || e->syncing) return;
    const auto comp_alive = e->alive;
    GtkSliderComponent* const owner = e->owner;
    NvGtkHost* const host = e->host;
    const uint32_t id = e->id;
    if (e->state.effective_disabled()) {
      reconcile_slider_state(*e);
      return;
    }
    const auto [lo, hi] = e->state.normalized_bounds();
    const float raw = static_cast<float>(gtk_range_get_value(range));
    const float qv = nv::slider::quantize_slider_value(raw, lo, hi, e->state.step);
    if (std::fabs(gtk_range_get_value(range) - static_cast<double>(qv)) > 1e-5) {
      e->syncing = true;
      gtk_range_set_value(range, static_cast<double>(qv));
      e->syncing = false;
    }
    e->last_emitted = qv;
    e->dirty_since_commit = true;
    if (host != nullptr) {
      const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(qv), 0u, 0u, 0u, 0u, 0u};
      (void)host->dispatch_table_event(NV_TABLE_SLIDER_KEY, id, NV_SLIDER_EVENT_CHANGE, words);
    }
    (void)comp_alive;
    (void)owner;
  }

  static gboolean on_legacy_event(GtkEventControllerLegacy*, GdkEvent* ev, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || ev == nullptr) return FALSE;
    const GdkEventType type = gdk_event_get_event_type(ev);
    if (type == GDK_BUTTON_RELEASE || type == GDK_TOUCH_END ||
        (type == GDK_KEY_RELEASE && is_slider_nav_keyval(gdk_key_event_get_keyval(ev)))) {
      commit_if_dirty(e);
    }
    return FALSE;
  }

  static void on_click_released(GtkGestureClick*, gint, gdouble, gdouble, gpointer data) {
    commit_if_dirty(static_cast<Entry*>(data));
  }

  uint32_t instance_id_ = 0u;
  std::shared_ptr<std::atomic<bool>> alive_ = std::make_shared<std::atomic<bool>>(true);
  nv::gtk_util::ScopedCssStore css_;
  nv::gtk_util::NativeWidgetMap<Entry> entries_;
};

}  // namespace

std::unique_ptr<GtkNativeViewComponent> make_slider_component() { return std::make_unique<GtkSliderComponent>(); }

}  // namespace nv::slider_gtk
