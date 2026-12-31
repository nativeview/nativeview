// `nv.slider` GTK4 `NativeViewComponent` plugin (`GtkScale` + fluid `GtkDrawingArea` + `GtkFixed` child-deferral).
#include "Fluid.hpp"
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
  // Fluid capsules paint `visual_background` as the capsule track color in Cairo; CSS styles borders/radius.
  const auto css_bg = s.is_fluid() ? std::optional<nv::host::Rgba>{} : s.style.visual_background;
  const std::string base =
      visual_box_css_props(css_bg, s.style.has_visual_border(), s.style.visual_border_width,
                           s.style.visual_border_color, s.style.visual_border_radius);
  if (!base.empty()) {
    out += (s.is_fluid() ? "drawingarea." : "scale.") + selector + " {\n" + base + "}\n";
  }
  if (!s.is_fluid() && s.tint.has_value()) {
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
    GtkEventController* capture_ctrl = nullptr;
    GtkEventController* bubble_ctrl = nullptr;
    GtkEventController* focus_ctrl = nullptr;
    GtkGesture* click_gesture = nullptr;
    gulong value_changed_handler = 0u;
    gulong capture_event_handler = 0u;
    gulong bubble_event_handler = 0u;
    gulong focus_leave_handler = 0u;
    gulong click_released_handler = 0u;
    guint deferred_commit_idle_id = 0u;
    bool has_visual_children = false;
    bool is_fluid = false;
    FluidState fluid;
    bool syncing = false;
    bool in_value_changed = false;
    bool restart_pending = false;
    bool synced = false;
    bool dirty_since_commit = false;
    bool pending_immediate_commit = false;
    float last_emitted = 0.0f;
    std::string css_class;
    SliderResolvedState state;
  };

  struct IdleCommitCtx {
    std::weak_ptr<std::atomic<bool>> alive;
    GtkSliderComponent* owner = nullptr;
    uint32_t id = 0u;
  };

  GtkSliderComponent() : instance_id_(g_next_instance_id.fetch_add(1u, std::memory_order_relaxed)) {}

  ~GtkSliderComponent() override {
    alive_->store(false, std::memory_order_release);
    clear();
  }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SLIDER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::slider::measure_slider_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool owns_press(GtkWidget* const& widget) const noexcept override {
    return widget != nullptr && (GTK_IS_SCALE(widget) || GTK_IS_DRAWING_AREA(widget));
  }
  [[nodiscard]] bool owns_native_pointer(uint32_t node_id, GtkWidget* const&) const noexcept override {
    const Entry* e = entries_.pointer_owner(node_id);
    return e != nullptr && !e->state.has_degenerate_range();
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
      const bool is_fluid = !visual_kids && ((host::tag_subtag(it.tag) & 2u) != 0u);
      const auto role = static_cast<GtkAccessibleRole>((host::tag_subtag(it.tag) >> 8u) & 0xFFu);
      GtkWidget* widget =
          visual_kids ? GTK_WIDGET(g_object_new(GTK_TYPE_FIXED, "accessible-role", role, nullptr))
          : is_fluid  ? GTK_WIDGET(g_object_new(GTK_TYPE_DRAWING_AREA, "accessible-role", role, nullptr))
                      : GTK_WIDGET(g_object_new(GTK_TYPE_SCALE, "accessible-role", role, nullptr));

      auto entry = std::make_unique<Entry>();
      entry->owner = this;
      entry->alive = alive_;
      entry->host = ctx.host;
      entry->id = it.id;
      entry->widget = widget;
      entry->has_visual_children = visual_kids;
      entry->is_fluid = is_fluid;
      entry->css_class = "nv-sl-" + std::to_string(instance_id_) + "-node-" + std::to_string(it.id);
      gtk_widget_add_css_class(widget, entry->css_class.c_str());

      g_object_add_weak_pointer(G_OBJECT(widget), reinterpret_cast<gpointer*>(&entry->widget));
      if (is_fluid) {
        FluidCallbacks cb{};
        cb.emit_change = &on_fluid_change;
        cb.emit_commit = &on_fluid_commit;
        cb.emit_stretch = &on_fluid_stretch;
        cb.clear_dirty = [](void* p) noexcept {
          if (p != nullptr) static_cast<Entry*>(p)->dirty_since_commit = false;
        };
        cb.get_state = [](const void* p) noexcept { return &static_cast<const Entry*>(p)->state; };
        cb.get_widget = [](const void* p) noexcept { return static_cast<const Entry*>(p)->widget; };
        attach_fluid_drawing_area(widget, entry->fluid, entry.get(), cb);

        GtkEventController* foc = gtk_event_controller_focus_new();
        entry->focus_ctrl = foc;
        entry->focus_leave_handler =
            g_signal_connect(foc, "leave", host::to_gcallback(&on_focus_leave), entry.get());
        gtk_widget_add_controller(widget, foc);
      } else if (!visual_kids) {
        gtk_scale_set_draw_value(GTK_SCALE(widget), FALSE);
        entry->value_changed_handler =
            g_signal_connect(widget, "value-changed", host::to_gcallback(&on_value_changed), entry.get());

        // Bubble-phase legacy observer commits synchronously AFTER `GtkRange` finishes updating its
        // adjustment; capture-phase observer flags scroll/release so `on_value_changed` or a guarded
        // post-dispatch idle flushes `NV_SLIDER_EVENT_COMMIT` even if `GtkRange` stops propagation.
        GtkEventController* cap = gtk_event_controller_legacy_new();
        gtk_event_controller_set_propagation_phase(cap, GTK_PHASE_CAPTURE);
        entry->capture_ctrl = cap;
        entry->capture_event_handler =
            g_signal_connect(cap, "event", host::to_gcallback(&on_capture_event), entry.get());
        gtk_widget_add_controller(widget, cap);

        GtkEventController* bub = gtk_event_controller_legacy_new();
        gtk_event_controller_set_propagation_phase(bub, GTK_PHASE_BUBBLE);
        entry->bubble_ctrl = bub;
        entry->bubble_event_handler =
            g_signal_connect(bub, "event", host::to_gcallback(&on_bubble_event), entry.get());
        gtk_widget_add_controller(widget, bub);

        GtkEventController* foc = gtk_event_controller_focus_new();
        entry->focus_ctrl = foc;
        entry->focus_leave_handler =
            g_signal_connect(foc, "leave", host::to_gcallback(&on_focus_leave), entry.get());
        gtk_widget_add_controller(widget, foc);

        GtkGesture* click = gtk_gesture_click_new();
        gtk_event_controller_set_propagation_phase(GTK_EVENT_CONTROLLER(click), GTK_PHASE_BUBBLE);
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

      const bool now_enabled = !e.state.effective_disabled() && !e.state.has_degenerate_range();
      if (e.is_fluid && !now_enabled &&
          (e.fluid.dragging || e.fluid.active_t != 0.0f || std::fabs(e.fluid.stretch_px) > 1e-3f)) {
        if (!cancel_fluid_drag(e.fluid)) continue;
        ep = entries_.find(it.id);
        if (ep == nullptr || ep->widget == nullptr) continue;
      }
      Entry& cur_e = *ep;

      reconcile_slider_state(cur_e);

      const gboolean sensitive = now_enabled ? TRUE : FALSE;
      if (gtk_widget_get_sensitive(cur_e.widget) != sensitive) {
        gtk_widget_set_sensitive(cur_e.widget, sensitive);
      }
      if (changed) {
        css_.set_rule(it.id, build_slider_css_rule(cur_e.css_class, cur_e.state, cur_e.has_visual_children));
      }

      if (ctx.host != nullptr) {
        const auto [lo, hi] = cur_e.state.normalized_bounds();
        const float qv = cur_e.state.quantized_value();
        const GtkAccessibleRole role = resolve_role(scene, tables, it.index, GTK_ACCESSIBLE_ROLE_SLIDER);
        const bool explicit_label = has_explicit_a11y_label(scene, tables, it.index);
        ctx.host->update_native_semantics(it.id, [&](GtkNodeSemantics& s) {
          s.role = role;
          if (!explicit_label) s.label = cur_e.state.label;
          s.value_min = lo;
          s.value_max = hi;
          s.value_now = qv;
          s.orientation =
              static_cast<uint8_t>(cur_e.state.vertical ? NV_ARIA_ORIENTATION_VERTICAL : NV_ARIA_ORIENTATION_HORIZONTAL);
          s.disabled = !now_enabled;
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
    if (e.has_visual_children || e.widget == nullptr) return;
    if (e.is_fluid) {
      sync_fluid_a11y_and_redraw(e.widget, e.state);
      return;
    }
    if (!GTK_IS_SCALE(e.widget)) return;
    GtkRange* range = GTK_RANGE(e.widget);
    const GtkOrientation want_orient = e.state.vertical ? GTK_ORIENTATION_VERTICAL : GTK_ORIENTATION_HORIZONTAL;
    // Vertical sliders are bottom=min, top=max regardless of RTL; horizontal sliders follow widget text direction.
    const gboolean want_inv = e.state.vertical ? TRUE : FALSE;
    const GtkTextDirection want_dir = e.state.rtl ? GTK_TEXT_DIR_RTL : GTK_TEXT_DIR_LTR;
    const auto [lo, hi] = e.state.normalized_bounds();
    const double eff_lo = static_cast<double>(lo);
    const double eff_hi = (hi > lo) ? static_cast<double>(hi) : (eff_lo + 1.0);
    const float want_val_f = e.state.quantized_value();

    e.syncing = true;
    const double before_val = gtk_range_get_value(range);
    if (gtk_widget_get_direction(e.widget) != want_dir) {
      gtk_widget_set_direction(e.widget, want_dir);
    }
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
    const float eff_step = e.state.effective_step();
    const double step_inc = (std::isfinite(eff_step) && eff_step > 0.0f) ? static_cast<double>(eff_step)
                                                                         : std::max(span * 0.01, 1e-4);
    const double page_inc = std::max(step_inc * 10.0, span * 0.1);
    gtk_range_set_increments(range, step_inc, page_inc);
    if (static_cast<float>(gtk_range_get_value(range)) != want_val_f) {
      gtk_range_set_value(range, static_cast<double>(want_val_f));
    }
    // `GtkAdjustment::"value-changed"` is `G_SIGNAL_NO_RECURSE`: changing its value while
    // `on_value_changed` is on the stack schedules `EMISSION_RESTART` after `e.syncing` clears.
    if (e.in_value_changed && gtk_range_get_value(range) != before_val) {
      e.restart_pending = true;
    }
    e.syncing = false;
  }

  static void cancel_deferred_commit(Entry& e) noexcept {
    if (e.deferred_commit_idle_id != 0u) {
      g_source_remove(e.deferred_commit_idle_id);
      e.deferred_commit_idle_id = 0u;
    }
  }

  static void disconnect_entry(Entry& e) noexcept {
    e.owner = nullptr;
    cancel_deferred_commit(e);
    if (e.widget != nullptr) {
      if (e.is_fluid) detach_fluid_drawing_area(e.widget, e.fluid);
      if (e.value_changed_handler != 0u) {
        g_signal_handler_disconnect(e.widget, e.value_changed_handler);
        e.value_changed_handler = 0u;
      }
      if (e.capture_ctrl != nullptr && e.capture_event_handler != 0u) {
        g_signal_handler_disconnect(e.capture_ctrl, e.capture_event_handler);
      }
      if (e.bubble_ctrl != nullptr && e.bubble_event_handler != 0u) {
        g_signal_handler_disconnect(e.bubble_ctrl, e.bubble_event_handler);
      }
      if (e.focus_ctrl != nullptr && e.focus_leave_handler != 0u) {
        g_signal_handler_disconnect(e.focus_ctrl, e.focus_leave_handler);
      }
      if (e.click_gesture != nullptr && e.click_released_handler != 0u) {
        g_signal_handler_disconnect(e.click_gesture, e.click_released_handler);
      }
      g_object_remove_weak_pointer(G_OBJECT(e.widget), reinterpret_cast<gpointer*>(&e.widget));
      e.widget = nullptr;
    } else {
      e.value_changed_handler = 0u;
    }
    e.capture_ctrl = nullptr;
    e.capture_event_handler = 0u;
    e.bubble_ctrl = nullptr;
    e.bubble_event_handler = 0u;
    e.focus_ctrl = nullptr;
    e.focus_leave_handler = 0u;
    e.click_gesture = nullptr;
    e.click_released_handler = 0u;
  }

  static void commit_if_dirty(Entry* e) {
    if (e == nullptr || e->syncing) return;
    cancel_deferred_commit(*e);
    e->pending_immediate_commit = false;
    if (!e->dirty_since_commit) return;
    if (e->state.effective_disabled() || e->state.has_degenerate_range()) {
      e->dirty_since_commit = false;
      reconcile_slider_state(*e);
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

  static void free_idle_commit_ctx(gpointer data) { delete static_cast<IdleCommitCtx*>(data); }

  static gboolean on_deferred_commit_idle(gpointer data) {
    auto* ctx = static_cast<IdleCommitCtx*>(data);
    if (ctx == nullptr) return G_SOURCE_REMOVE;
    const auto alive = ctx->alive.lock();
    if (!alive || !alive->load(std::memory_order_acquire) || ctx->owner == nullptr) return G_SOURCE_REMOVE;
    if (Entry* cur = ctx->owner->entries_.find(ctx->id); cur != nullptr) {
      cur->deferred_commit_idle_id = 0u;
      commit_if_dirty(cur);
    }
    return G_SOURCE_REMOVE;
  }

  static void schedule_deferred_commit(Entry& e) {
    if (e.deferred_commit_idle_id != 0u || e.owner == nullptr) return;
    auto* ctx = new IdleCommitCtx{e.alive, e.owner, e.id};
    e.deferred_commit_idle_id =
        g_idle_add_full(G_PRIORITY_HIGH_IDLE, &on_deferred_commit_idle, ctx, &free_idle_commit_ctx);
  }

  static void on_value_changed(GtkRange* range, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || e->syncing) return;
    if (e->restart_pending) {
      e->restart_pending = false;
      return;
    }
    const auto comp_alive = e->alive;
    GtkSliderComponent* const owner = e->owner;
    NvGtkHost* const host = e->host;
    const uint32_t id = e->id;
    e->in_value_changed = true;
    const auto finish = [&]() noexcept {
      if (comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr) {
        if (Entry* cur = owner->entries_.find(id); cur != nullptr) cur->in_value_changed = false;
      }
    };
    if (e->state.effective_disabled() || e->state.has_degenerate_range()) {
      e->pending_immediate_commit = false;
      reconcile_slider_state(*e);
      finish();
      return;
    }
    const float raw = static_cast<float>(gtk_range_get_value(range));
    const float qv = e->state.quantize(raw);
    const bool immediate_commit = e->pending_immediate_commit;
    e->pending_immediate_commit = false;
    e->last_emitted = qv;
    e->dirty_since_commit = true;
    if (host != nullptr) {
      const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(qv), 0u, 0u, 0u, 0u, 0u};
      (void)host->dispatch_table_event(NV_TABLE_SLIDER_KEY, id, NV_SLIDER_EVENT_CHANGE, words);
    }
    if (comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr) {
      if (Entry* cur = owner->entries_.find(id); cur != nullptr) {
        if (immediate_commit) {
          commit_if_dirty(cur);
        } else {
          reconcile_slider_state(*cur);
        }
      }
    }
    finish();
  }

  static gboolean on_capture_event(GtkEventControllerLegacy*, GdkEvent* ev, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || ev == nullptr || e->syncing) return FALSE;
    const GdkEventType type = gdk_event_get_event_type(ev);
    if (type == GDK_SCROLL) {
      e->pending_immediate_commit = true;
      schedule_deferred_commit(*e);
    } else if (type == GDK_BUTTON_RELEASE || type == GDK_TOUCH_END) {
      // Do NOT commit in capture phase (before `GtkRange` finishes updating its adjustment).
      // Flag immediate commit for release-driven jumps and arm an idle fallback in case `GtkRange`
      // stops propagation before `on_bubble_event` runs.
      e->pending_immediate_commit = true;
      if (e->dirty_since_commit) schedule_deferred_commit(*e);
    }
    return FALSE;
  }

  static gboolean on_bubble_event(GtkEventControllerLegacy*, GdkEvent* ev, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || ev == nullptr) return FALSE;
    const GdkEventType type = gdk_event_get_event_type(ev);
    if (type == GDK_BUTTON_RELEASE || type == GDK_TOUCH_END || type == GDK_SCROLL ||
        (type == GDK_KEY_RELEASE && is_slider_nav_keyval(gdk_key_event_get_keyval(ev)))) {
      commit_if_dirty(e);
    }
    return FALSE;
  }

  static bool on_fluid_change(void* data, float qv) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || e->syncing || e->host == nullptr) return e != nullptr;
    if (e->state.effective_disabled() || e->state.has_degenerate_range()) return true;
    const auto comp_alive = e->alive;
    GtkSliderComponent* const owner = e->owner;
    NvGtkHost* const host = e->host;
    const uint32_t id = e->id;
    e->last_emitted = qv;
    e->dirty_since_commit = true;
    const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(qv), 0u, 0u, 0u, 0u, 0u};
    (void)host->dispatch_table_event(NV_TABLE_SLIDER_KEY, id, NV_SLIDER_EVENT_CHANGE, words);
    return comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr &&
           owner->entries_.find(id) != nullptr;
  }

  static bool on_fluid_commit(void* data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr) return false;
    const auto comp_alive = e->alive;
    GtkSliderComponent* const owner = e->owner;
    const uint32_t id = e->id;
    commit_if_dirty(e);
    return comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr &&
           owner->entries_.find(id) != nullptr;
  }

  static bool on_fluid_stretch(void* data, float stretch_px) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr || e->host == nullptr) return e != nullptr;
    const auto comp_alive = e->alive;
    GtkSliderComponent* const owner = e->owner;
    NvGtkHost* const host = e->host;
    const uint32_t id = e->id;
    const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(stretch_px), 0u, 0u, 0u, 0u, 0u};
    (void)host->dispatch_table_event(NV_TABLE_SLIDER_KEY, id, NV_SLIDER_EVENT_STRETCH, words);
    return comp_alive && comp_alive->load(std::memory_order_acquire) && owner != nullptr &&
           owner->entries_.find(id) != nullptr;
  }

  static void on_focus_leave(GtkEventControllerFocus*, gpointer data) {
    auto* e = static_cast<Entry*>(data);
    if (e == nullptr) return;
    const NvGtkHost::FocusReport report(*e->host);
    if (e->is_fluid) {
      (void)cancel_fluid_drag(e->fluid);
      return;
    }
    commit_if_dirty(e);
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
