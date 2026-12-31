#include <nv/gtk/internal.hpp>
#include <nv/host/environment.hpp>
#include <nv/host/stacking.hpp>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <limits>
#include <utility>

namespace nv::gtk {

namespace {

std::atomic<uint32_t> g_next_host_id{1};

using gtk_internal::positive_or;

/// Pending wake on the GLib main context; dropped silently once its host is gone.
struct WakeTicket {
  std::weak_ptr<std::atomic<bool>> alive;
  NvGtkHost* host;
};

gboolean run_wake(gpointer data) {
  auto* ticket = static_cast<WakeTicket*>(data);
  if (const auto alive = ticket->alive.lock(); alive && alive->load(std::memory_order_acquire)) {
    (void)ticket->host->pump();
  }
  return G_SOURCE_REMOVE;
}

void free_wake(gpointer data) { delete static_cast<WakeTicket*>(data); }

}  // namespace

NvGtkHost::NvGtkHost(GtkHostConfig config)
    : host_instance_id_(g_next_host_id.fetch_add(1u, std::memory_order_relaxed)), config_(config) {
  config_.surface_id = config_.surface_id != 0u ? config_.surface_id : 1u;
  config_.width = positive_or(config_.width, 640.0f);
  config_.height = positive_or(config_.height, 420.0f);
  config_.scale_factor = positive_or(config_.scale_factor, 1.0f);

  NvRuntimeConfig rc = host::RuntimeSession::default_config(config_.surface_id, config_.width, config_.height);
  rc.scale_factor = config_.scale_factor;
  std::string error;
  session_ = host::HostSession::create(rc, &error);
  if (!session_) g_error("nv-gtk-shell: %s", error.c_str());  // libnv_runtime is linked in: a bug

  root_widget_ = gtk_internal::new_mask_fixed();
  g_object_ref_sink(root_widget_);
  gtk_widget_set_hexpand(root_widget_, TRUE);
  gtk_widget_set_vexpand(root_widget_, TRUE);
  gtk_widget_add_css_class(root_widget_, "nv-root");

  viewport_widget_ = gtk_scrolled_window_new();
  g_object_ref_sink(viewport_widget_);
  GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(viewport_widget_);
  gtk_scrolled_window_set_policy(sw, GTK_POLICY_EXTERNAL, GTK_POLICY_EXTERNAL);
  gtk_scrolled_window_set_propagate_natural_width(sw, FALSE);
  gtk_scrolled_window_set_propagate_natural_height(sw, FALSE);
  gtk_scrolled_window_set_min_content_width(sw, 1);
  gtk_scrolled_window_set_min_content_height(sw, 1);
  gtk_scrolled_window_set_has_frame(sw, FALSE);
  gtk_widget_set_hexpand(viewport_widget_, TRUE);
  gtk_widget_set_vexpand(viewport_widget_, TRUE);
  gtk_scrolled_window_set_child(sw, root_widget_);

  top_layer_fixed_ = gtk_internal::new_mask_fixed();
  g_object_ref_sink(top_layer_fixed_);
  gtk_widget_set_hexpand(top_layer_fixed_, TRUE);
  gtk_widget_set_vexpand(top_layer_fixed_, TRUE);
  gtk_widget_set_visible(top_layer_fixed_, FALSE);

  overlay_wrapper_ = gtk_overlay_new();
  g_object_ref_sink(overlay_wrapper_);
  gtk_widget_set_hexpand(overlay_wrapper_, TRUE);
  gtk_widget_set_vexpand(overlay_wrapper_, TRUE);
  gtk_overlay_set_child(GTK_OVERLAY(overlay_wrapper_), viewport_widget_);
  gtk_overlay_add_overlay(GTK_OVERLAY(overlay_wrapper_), top_layer_fixed_);
  gtk_overlay_set_measure_overlay(GTK_OVERLAY(overlay_wrapper_), top_layer_fixed_, FALSE);

  key_controller_ = gtk_event_controller_key_new();
  gtk_event_controller_set_propagation_phase(key_controller_, GTK_PHASE_CAPTURE);
  g_signal_connect(key_controller_, "key-pressed", host::to_gcallback(&NvGtkHost::on_key_pressed), this);
  g_signal_connect(key_controller_, "key-released", host::to_gcallback(&NvGtkHost::on_key_released), this);
  gtk_widget_add_controller(overlay_wrapper_, key_controller_);
  key_bubble_controller_ = gtk_event_controller_key_new();
  gtk_event_controller_set_propagation_phase(key_bubble_controller_, GTK_PHASE_BUBBLE);
  g_signal_connect(key_bubble_controller_, "key-pressed", host::to_gcallback(&NvGtkHost::on_key_pressed_bubble), this);
  g_signal_connect(key_bubble_controller_, "key-released", host::to_gcallback(&NvGtkHost::on_key_released_bubble), this);
  gtk_widget_add_controller(overlay_wrapper_, key_bubble_controller_);
  install_top_layer_press();

  css_provider_ = gtk_css_provider_new();
  display_ = gdk_display_get_default();
  if (display_ != nullptr) {
    g_object_ref(display_);
    gtk_style_context_add_provider_for_display(display_, GTK_STYLE_PROVIDER(css_provider_),
                                               GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
  }
  viewport_realize_handler_ =
      g_signal_connect(viewport_widget_, "realize", host::to_gcallback(&NvGtkHost::on_viewport_realize), this);
  viewport_unrealize_handler_ = g_signal_connect(
      viewport_widget_, "unrealize", host::to_gcallback(&NvGtkHost::on_viewport_unrealize), this);
  viewport_scale_handler_ = g_signal_connect(
      viewport_widget_, "notify::scale-factor", host::to_gcallback(&NvGtkHost::on_scale_notify), this);

  (void)session_->runtime().set_paragraph_measurer(&NvGtkHost::measure_trampoline, &NvGtkHost::hit_test_trampoline, this);
  (void)session_->runtime().set_paragraph_placeholder_measurer(&NvGtkHost::layout_placeholders_trampoline, this);
  install_wake_poster();
  push_host_environment();
#if GLIB_CHECK_VERSION(2, 64, 0)
  memory_monitor_ = g_memory_monitor_dup_default();
  if (memory_monitor_ != nullptr) {
    memory_monitor_handler_ = g_signal_connect(
        memory_monitor_, "low-memory-warning",
        host::to_gcallback(&NvGtkHost::on_low_memory_warning), this);
  }
#endif
}

NvGtkHost::~NvGtkHost() {
  alive_->store(false, std::memory_order_release);
  session_->set_wake_poster({});
  session_->set_event_sink({});
#if GLIB_CHECK_VERSION(2, 64, 0)
  if (memory_monitor_ != nullptr) {
    if (memory_monitor_handler_ != 0u) {
      g_signal_handler_disconnect(memory_monitor_, memory_monitor_handler_);
      memory_monitor_handler_ = 0u;
    }
    g_object_unref(memory_monitor_);
    memory_monitor_ = nullptr;
  }
#endif
  detach_window_resize();
  detach_surface_scale();
  if (viewport_widget_ != nullptr) {
    if (viewport_realize_handler_ != 0u) g_signal_handler_disconnect(viewport_widget_, viewport_realize_handler_);
    if (viewport_unrealize_handler_ != 0u) g_signal_handler_disconnect(viewport_widget_, viewport_unrealize_handler_);
    if (viewport_scale_handler_ != 0u) g_signal_handler_disconnect(viewport_widget_, viewport_scale_handler_);
    viewport_realize_handler_ = 0u;
    viewport_unrealize_handler_ = 0u;
    viewport_scale_handler_ = 0u;
  }
  if (key_controller_ != nullptr) {
    g_signal_handlers_disconnect_by_data(key_controller_, this);
    gtk_widget_remove_controller(overlay_wrapper_, key_controller_);
    key_controller_ = nullptr;
  }
  if (key_bubble_controller_ != nullptr) {
    g_signal_handlers_disconnect_by_data(key_bubble_controller_, this);
    gtk_widget_remove_controller(overlay_wrapper_, key_bubble_controller_);
    key_bubble_controller_ = nullptr;
  }
  g_signal_handlers_disconnect_by_data(press_gesture_, this);
  gtk_widget_remove_controller(overlay_wrapper_, press_gesture_);
  if (live_paint_timer_id_ != 0u) {
    g_source_remove(live_paint_timer_id_);
    live_paint_timer_id_ = 0u;
  }
  cancel_tick_pacing();
  syncing_ = true;
  pending_scrolls_.clear();
  clear_top_layer_scrims();
  tree_.clear(adapter_);
  components_.clear_plugins();
  components_.reset_binding();
  leaf_measurers_.clear_from_session(session_->runtime());
  (void)session_->runtime().clear_paragraph_measurer();
  session_.reset();
  if (display_ != nullptr) {
    gtk_style_context_remove_provider_for_display(display_, GTK_STYLE_PROVIDER(css_provider_));
    g_object_unref(display_);
  }
  g_object_unref(css_provider_);
  gtk_internal::unparent_children(top_layer_fixed_);
  gtk_overlay_remove_overlay(GTK_OVERLAY(overlay_wrapper_), top_layer_fixed_);
  gtk_overlay_set_child(GTK_OVERLAY(overlay_wrapper_), nullptr);
  g_object_unref(top_layer_fixed_);
  g_object_unref(overlay_wrapper_);
  gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(viewport_widget_), nullptr);
  g_object_unref(viewport_widget_);
  if (measure_layout_ != nullptr) g_object_unref(measure_layout_);
  gtk_internal::unparent_children(root_widget_);
  g_object_unref(root_widget_);
}

void NvGtkHost::install_wake_poster() {
  // Runtime wakes (paired frames, timers) arrive on any thread, also the owner thread in the
  // middle of `attach` / `restore_state`: always queue onto the GLib main context, never run
  // inline (`g_main_context_invoke` would, re-entering the session or running off-thread).
  std::weak_ptr<std::atomic<bool>> alive = alive_;
  session_->set_wake_poster([alive, this] {
    GSource* source = g_idle_source_new();
    g_source_set_priority(source, G_PRIORITY_DEFAULT);
    g_source_set_callback(source, &run_wake, new WakeTicket{alive, this}, &free_wake);
    g_source_attach(source, g_main_context_default());
    g_source_unref(source);
  });
}

// --- App sources -------------------------------------------------------------------------------

// Every source change starts a new `scene_epoch`: the next sync is a full pass that keeps views
// whose node still matches (focus survives a hot reload) and destroys the rest.

bool NvGtkHost::attach_interface(NvGetInterfaceFn get_interface) {
  if (!session_->attach(get_interface)) return false;
  (void)pump();
  return true;
}

bool NvGtkHost::load_dylib(std::string_view path, host::ModuleError* out_error, std::string* out_message) {
  if (!session_->load_module(path, out_error, out_message)) return false;
  (void)pump();
  return true;
}

bool NvGtkHost::reload_dylib(std::string_view path, host::ModuleError* out_error, std::string* out_message) {
  if (!session_->reload_module(path, out_error, out_message)) return false;
  (void)pump();
  return true;
}

bool NvGtkHost::attach_shared_module(NvModuleHandle module, std::string_view surface_key,
                                      std::span<const uint8_t> props_bytes, host::ModuleError* out_error,
                                      std::string* out_message) {
  return session_->attach_shared_and_pump(module, surface_key, props_bytes, [this] { return pump(); },
                                          out_error, out_message);
}

void NvGtkHost::notify_memory_pressure(NvMemoryPressureLevel level) noexcept {
  if (session_) (void)session_->notify_memory_pressure(level);
  components_.notify_memory_pressure(level);
}

#if GLIB_CHECK_VERSION(2, 64, 0)
void NvGtkHost::on_low_memory_warning(GMemoryMonitor*, GMemoryMonitorWarningLevel level,
                                      gpointer user_data) {
  auto* host = static_cast<NvGtkHost*>(user_data);
  if (host == nullptr || !host->alive_->load(std::memory_order_acquire)) return;
  const NvMemoryPressureLevel mapped =
      level >= G_MEMORY_MONITOR_WARNING_LEVEL_CRITICAL
          ? NV_MEMORY_PRESSURE_CRITICAL
          : level >= G_MEMORY_MONITOR_WARNING_LEVEL_MEDIUM
                ? NV_MEMORY_PRESSURE_BACKGROUND
                : NV_MEMORY_PRESSURE_MODERATE;
  host->notify_memory_pressure(mapped);
}
#endif

void NvGtkHost::hibernate() noexcept {
  hibernated_ = true;
  cancel_tick_pacing();
  update_live_paint_timer();
  tree_.for_each_view([](GtkNodeView* v) { if (v != nullptr) gtk_internal::cancel_scroll_settle(*v); });
  notify_memory_pressure(NV_MEMORY_PRESSURE_BACKGROUND);
  components_.prune_resources();
}

void NvGtkHost::resume() noexcept {
  hibernated_ = false;
  sync_tick_pacing();
  update_live_paint_timer();
}

void NvGtkHost::cancel_tick_pacing() noexcept {
  if (tick_timer_id_ != 0u) { g_source_remove(tick_timer_id_); tick_timer_id_ = 0u; }
  if (tick_id_ != 0u && !in_frame_tick_) {
    if (overlay_wrapper_ != nullptr) gtk_widget_remove_tick_callback(overlay_wrapper_, tick_id_);
    tick_id_ = 0u;
  }
}

void NvGtkHost::sync_tick_pacing() noexcept {
  if (hibernated_ || !alive_->load(std::memory_order_acquire) || !session_) { cancel_tick_pacing(); return; }
  const NvTickOutcome& out = session_->last_tick_outcome();
  if (out.demand == NV_TICK_DEMAND_NEXT_FRAME) {
    if (tick_timer_id_ != 0u) { g_source_remove(tick_timer_id_); tick_timer_id_ = 0u; }
    if (tick_id_ == 0u && overlay_wrapper_ != nullptr) {
      tick_id_ = gtk_widget_add_tick_callback(overlay_wrapper_, &NvGtkHost::on_tick, this, nullptr);
    }
  } else if (out.demand == NV_TICK_DEMAND_AFTER_MS) {
    if (tick_id_ != 0u && !in_frame_tick_) {
      if (overlay_wrapper_ != nullptr) gtk_widget_remove_tick_callback(overlay_wrapper_, tick_id_);
      tick_id_ = 0u;
    }
    if (tick_timer_id_ != 0u) { g_source_remove(tick_timer_id_); tick_timer_id_ = 0u; }
    tick_timer_id_ = g_timeout_add(std::max(1u, out.next_tick_ms), &NvGtkHost::on_tick_timeout, this);
  } else {
    cancel_tick_pacing();
  }
}

gboolean NvGtkHost::on_tick_timeout(gpointer user_data) noexcept {
  auto* self = static_cast<NvGtkHost*>(user_data);
  if (self == nullptr || !self->alive_->load(std::memory_order_acquire)) return G_SOURCE_REMOVE;
  self->tick_timer_id_ = 0u;
  (void)self->pump();
  return G_SOURCE_REMOVE;
}

bool NvGtkHost::tick_live_paint() noexcept {
  if (!components_.has_live_paint()) return false;
  const host::PaintInvalidator inv{
      [](void* ctx, uint32_t nid) noexcept { static_cast<NvGtkHost*>(ctx)->invalidate_node_paint(nid); }, this};
  components_.invalidate_live_nodes(inv);
  return components_.has_live_paint();
}

void NvGtkHost::update_live_paint_timer() noexcept {
  const guint interval = is_hibernated() ? 0u : components_.live_paint_interval_ms();
  if (live_paint_timer_id_ != 0u && interval == live_paint_interval_ms_) return;
  if (live_paint_timer_id_ != 0u) g_source_remove(live_paint_timer_id_);
  live_paint_interval_ms_ = interval;
  live_paint_timer_id_ = interval == 0u ? 0u : g_timeout_add(interval, &NvGtkHost::on_live_paint_tick, this);
}

gboolean NvGtkHost::on_live_paint_tick(gpointer user_data) noexcept {
  auto* self = static_cast<NvGtkHost*>(user_data);
  if (self == nullptr || !self->tick_live_paint()) {
    if (self != nullptr) self->live_paint_timer_id_ = 0u;
    return G_SOURCE_REMOVE;
  }
  return G_SOURCE_CONTINUE;
}

bool NvGtkHost::connect_paired(std::string_view uri, std::string_view token, std::string* out_error) {
  if (!session_->pair(uri, token, out_error)) return false;
  (void)pump();
  return true;
}

void NvGtkHost::disconnect_paired() {
  session_->unpair();
  (void)pump();
}

bool NvGtkHost::is_paired() const noexcept { return session_->runtime().pair_is_connected(); }

bool NvGtkHost::submit_frame(std::span<const uint8_t> nv02) {
  return host::submit_frame_and_pump(session_->runtime(), nv02, [this] { return pump(); });
}

bool NvGtkHost::register_paint_component(std::unique_ptr<GtkPaintComponent> component) {
  return components_.register_paint(std::move(component), &leaf_measurers_, &session_->runtime()) &&
         components_changed();
}

bool NvGtkHost::register_native_view_component(std::unique_ptr<GtkNativeViewComponent> component) {
  return components_.register_native(std::move(component), &leaf_measurers_, &session_->runtime()) &&
         components_changed();
}

bool NvGtkHost::components_changed() {
  tree_.force_resync();
  push_host_environment();
  return true;
}

void NvGtkHost::push_host_environment() const {
  (void)host::push_host_environment(*session_, NV_HOST_TOOLKIT_GTK, components_.table_keys());
}

// --- App state & dev loop ----------------------------------------------------------------------

bool NvGtkHost::save_state(std::string_view path, uint32_t schema_version) { return session_->save_state(path, schema_version); }
bool NvGtkHost::restore_state(std::string_view path, uint32_t schema_version) { if (!session_->restore_state_file(path, schema_version)) return false; (void)pump(); return true; }
bool NvGtkHost::clear_state(std::string_view path) { return session_->clear_state_file(path); }
bool NvGtkHost::save_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash) { return session_->save_frame0_file(path, app_build_id, env_hash); }

bool NvGtkHost::boot_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash) {
  if (!session_->boot_frame0_file(path, app_build_id, env_hash)) return false;
  focused_node_id_ = pending_blur_id_ = 0u;
  pending_scrolls_.clear();
  saved_keyboard_scrolls_.clear();
  yielded_native_pointers_.clear();
  (void)pump();
  return true;
}

bool NvGtkHost::boot_frame0_bytes(std::span<const uint8_t> envelope, uint64_t app_build_id, uint64_t env_hash) {
  if (!session_->boot_frame0_bytes(envelope, app_build_id, env_hash)) return false;
  focused_node_id_ = pending_blur_id_ = 0u;
  pending_scrolls_.clear();
  saved_keyboard_scrolls_.clear();
  yielded_native_pointers_.clear();
  (void)pump();
  return true;
}

bool NvGtkHost::apply_props(std::span<const NvMapEntry> props) {
  const bool ok = session_->set_props(props);
  sync_views();
  return ok;
}

bool NvGtkHost::apply_hot_patch(std::span<const uint8_t> patch) {
  const bool changed = session_->apply_hot_patch(patch);
  sync_views();
  return changed;
}

void NvGtkHost::set_event_callback(EventCallback callback) { session_->set_event_sink(std::move(callback)); }

size_t NvGtkHost::pump() {
  if (syncing_) return 0u;  // re-entrant wake from a widget signal raised during sync
  const auto alive = alive_;  // the event sink may destroy this host during the pump
  (void)session_->pump();
  if (!alive->load(std::memory_order_acquire)) return 0u;
  const size_t before = static_cast<size_t>(reconcile_update_count_);
  sync_views();
  return static_cast<size_t>(reconcile_update_count_) - before;
}

void NvGtkHost::sync_views() {
  if (syncing_) return;
  is_sync_late_ = focus_reports_ != 0u;
  if (is_sync_late_) return;
  syncing_ = true;
  std::vector<NvScrollOffset> published_scrolls;
  for (int pass = 0; pass < 2; ++pass) {
    bool had_scene = false;
    {
      auto guard = session_->runtime().acquire_scene();
      if (guard) {
        had_scene = true;
        scene_ = &*guard;
        const bool has_stacking = !promoted_nodes_.empty() || !stacking_candidates_.empty();
        any_stacking_dirty_in_sync_ =
            has_stacking && (!guard->reader().moved_indices().empty() || !guard->reader().removed_ids().empty());
        pending_restack_.clear();
        const size_t touched = tree_.sync(guard->reader(), tables_, adapter_);
        reconcile_stacking_promotions(guard->reader());
        modal_focus_.update(tree_.top_layer(), focused_node_id_);
        if (const uint32_t n = guard->reader().node_capacity(); touched > 0u || focusable_facts_.size() != n) {
          focusable_facts_.resize(n);
          for (uint32_t i = 0u; i < n; ++i) focusable_facts_[i] = guard->reader().facts().focusable_at(i);
        }
        if (focused_node_id_ != 0u && tree_.find(focused_node_id_) == nullptr) {
          const uint32_t fi = host::node_index(focused_node_id_);
          const NvNodeRow* fr = guard->reader().is_live(fi) ? guard->reader().row(fi) : nullptr;
          if (fr == nullptr || fr->generation != host::node_generation(focused_node_id_) ||
              fi >= focusable_facts_.size() || focusable_facts_[fi] == 0u) {
            pending_blur_id_ = std::exchange(focused_node_id_, 0u);
          }
        }
        const auto offs = guard->reader().scroll_offsets();
        published_scrolls.assign(offs.begin(), offs.end());
        if (!sticky_index_.empty()) {
          const host::SceneReader& sr = guard->reader();
          sticky_index_.refresh_all(
              sr,
              [&](uint32_t sc_id) -> std::pair<float, float> {
                if (auto* sc = tree_.find(sc_id); sc && *sc && (*sc)->kind == WidgetKind::Scrolled) {
                  auto* sw = GTK_SCROLLED_WINDOW((*sc)->widget);
                  GtkAdjustment* ha = gtk_scrolled_window_get_hadjustment(sw);
                  const float max_x = ha ? static_cast<float>(std::max(0.0, gtk_adjustment_get_upper(ha) - gtk_adjustment_get_page_size(ha))) : 0.0f;
                  return {host::native_scroll_x_to_core(ha ? static_cast<float>(gtk_adjustment_get_value(ha)) : 0.0f, max_x, (*sc)->is_rtl),
                          static_cast<float>(gtk_adjustment_get_value(gtk_scrolled_window_get_vadjustment(sw)))};
                }
                const NvScrollOffset off = sr.scroll_offset(sc_id);
                return {off.x, off.y};
              },
              [&](uint32_t nid, const host::StickyConstraint& c, float dx, float dy) {
                if (auto* s = tree_.find(nid); s && *s && (*s)->widget != nullptr) {
                  (*s)->sticky = c; (*s)->sticky_dx = dx; (*s)->sticky_dy = dy;
                  const NvLayoutRect& loc = (*s)->effective_local();
                  if (GtkWidget* p = gtk_widget_get_parent((*s)->widget)) {
                    if (GTK_IS_FIXED(p)) place_in_fixed(p, **s, loc.x + dx, loc.y + dy);
                    else gtk_widget_queue_allocate(p);
                  }
                }
              });
        }
        scene_ = nullptr;
      }
    }
    if (pass == 0 && had_scene && components_.drain_leaf_measure_dirty(leaf_measurers_, session_->runtime()) &&
        session_->runtime().tick(0.0f) == NV_RUNTIME_OK) {
      continue;
    }
    break;
  }
  update_scroll_extents();
  const auto apply_adj = [](GtkNodeView& v, GtkAdjustment* adj, float target, bool rtl_x, bool is_x) {
    if (std::isnan(target) || adj == nullptr) return;
    const double max_v = std::max(0.0, gtk_adjustment_get_upper(adj) - gtk_adjustment_get_page_size(adj));
    if (is_x) {
      v.logical_scroll_x = static_cast<double>(target);
      v.last_hadj_max = max_v;
    }
    const double clamped = rtl_x ? static_cast<double>(host::core_scroll_x_to_native(target, static_cast<float>(max_v), true))
                                 : std::clamp(static_cast<double>(target), 0.0, max_v);
    host::ScopedBoolFlag guard(v.scrolling_programmatically);
    gtk_adjustment_set_value(adj, clamped);
  };
  for (GtkNodeView* v : pending_scroll_requests_) {
    if (v == nullptr || !v->request_pending || v->kind != WidgetKind::Scrolled) continue;
    v->request_pending = false;
    pending_scrolls_.erase(v->id);
    gtk_internal::cancel_scroll_settle(*v);
    GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
    apply_adj(*v, gtk_scrolled_window_get_hadjustment(sw), v->pending_requested_x, v->is_rtl, true);
    apply_adj(*v, gtk_scrolled_window_get_vadjustment(sw), v->pending_requested_y, false, false);
  }
  pending_scroll_requests_.clear();
  for (const NvScrollOffset& off : published_scrolls) {
    if (pending_scrolls_.contains(off.node_id)) continue;
    GtkNodeView* const* found = tree_.find(off.node_id);
    GtkNodeView* v = found != nullptr ? *found : nullptr;
    if (v == nullptr || v->kind != WidgetKind::Scrolled) continue;
    GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
    GtkAdjustment* hadj = gtk_scrolled_window_get_hadjustment(sw);
    GtkAdjustment* vadj = gtk_scrolled_window_get_vadjustment(sw);
    const double max_x = hadj != nullptr ? std::max(0.0, gtk_adjustment_get_upper(hadj) - gtk_adjustment_get_page_size(hadj)) : 0.0;
    const double want_x = v->is_rtl ? static_cast<double>(host::core_scroll_x_to_native(off.x, static_cast<float>(max_x), true))
                                    : static_cast<double>(off.x);
    const bool dx = hadj != nullptr && (std::abs(gtk_adjustment_get_value(hadj) - want_x) > 0.5 ||
                                        std::abs(static_cast<double>(off.x) - v->logical_scroll_x) > 0.5);
    const bool dy = vadj != nullptr && std::abs(gtk_adjustment_get_value(vadj) - static_cast<double>(off.y)) > 0.5;
    if (dx || dy) {
      gtk_internal::cancel_scroll_settle(*v);
      if (dx) apply_adj(*v, hadj, off.x, v->is_rtl, true);
      if (dy) apply_adj(*v, vadj, off.y, false, false);
    }
  }
  sync_aria_relations();
  flush_css();
  update_live_paint_timer();
  sync_tick_pacing();
  syncing_ = false;
  const auto alive = alive_;
  drain_pending_scrolls();
  if (!alive->load(std::memory_order_acquire)) return;
  auto post_actions = std::exchange(post_sync_actions_, {});
  const uint32_t blur_id = std::exchange(pending_blur_id_, 0u);
  for (auto& fn : post_actions) {
    if (fn) fn();
    if (!alive->load(std::memory_order_acquire)) return;
  }
  if (blur_id != 0u) {
    (void)dispatch_focus(blur_id, false);
    if (!alive->load(std::memory_order_acquire)) return;
  }
  settle_overlay_focus();
}

static void place_or_alloc_gtk(GtkWidget* p, GtkNodeView& n) {
  const NvLayoutRect& loc = n.effective_local();
  if (GTK_IS_FIXED(p)) place_in_fixed(p, n, loc.x + n.sticky_dx, loc.y + n.sticky_dy);
  else gtk_widget_queue_allocate(p);
}

void NvGtkHost::refresh_sticky(GtkNodeView& v, uint32_t index) {
  bool toggled = false;
  const host::SceneReader* sr = scene_ != nullptr ? &scene_->reader() : nullptr;
  const bool moved = host::refresh_node_sticky(
      sr, sticky_index_, v.id, index, v.sticky, v.sticky_dx, v.sticky_dy, toggled,
      [&](uint32_t sc_id) -> std::pair<float, float> {
        if (auto* sc = tree_.find(sc_id); sc && *sc && (*sc)->kind == WidgetKind::Scrolled) {
          auto* sw = GTK_SCROLLED_WINDOW((*sc)->widget);
          GtkAdjustment* ha = gtk_scrolled_window_get_hadjustment(sw);
          const float max_x = ha ? static_cast<float>(std::max(0.0, gtk_adjustment_get_upper(ha) - gtk_adjustment_get_page_size(ha))) : 0.0f;
          return {host::native_scroll_x_to_core(ha ? static_cast<float>(gtk_adjustment_get_value(ha)) : 0.0f, max_x, (*sc)->is_rtl),
                  static_cast<float>(gtk_adjustment_get_value(gtk_scrolled_window_get_vadjustment(sw)))};
        }
        const NvScrollOffset off = sr ? sr->scroll_offset(sc_id) : NvScrollOffset{};
        return {off.x, off.y};
      });
  if (GtkWidget* p = v.widget != nullptr ? gtk_widget_get_parent(v.widget) : nullptr) {
    if (toggled) schedule_restack(p); else if (moved) place_or_alloc_gtk(p, v);
  }
}

void NvGtkHost::sync_sticky_for_scrolled_widget(GtkNodeView& v) {
  if (sticky_index_.empty() || v.widget == nullptr) return;
  auto* sw = GTK_SCROLLED_WINDOW(v.widget);
  GtkAdjustment* ha = gtk_scrolled_window_get_hadjustment(sw);
  const float max_x = ha ? static_cast<float>(std::max(0.0, gtk_adjustment_get_upper(ha) - gtk_adjustment_get_page_size(ha))) : 0.0f;
  update_sticky_for_scroller(v.id, host::native_scroll_x_to_core(ha ? static_cast<float>(gtk_adjustment_get_value(ha)) : 0.0f, max_x, v.is_rtl),
                             static_cast<float>(gtk_adjustment_get_value(gtk_scrolled_window_get_vadjustment(sw))));
}

void NvGtkHost::update_sticky_for_scroller(uint32_t scroller_id, float sx, float sy) {
  if (sticky_index_.empty()) return;
  sticky_index_.update_scroller(scroller_id, sx, sy, [&](uint32_t nid, float dx, float dy) {
    if (auto* s = tree_.find(nid); s && *s && (*s)->widget != nullptr) {
      (*s)->sticky_dx = dx; (*s)->sticky_dy = dy;
      if (GtkWidget* p = gtk_widget_get_parent((*s)->widget)) place_or_alloc_gtk(p, **s);
    }
  });
}

}  // namespace nv::gtk
