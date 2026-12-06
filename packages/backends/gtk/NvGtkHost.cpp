#include <nv/gtk/internal.hpp>

#include <nv/host/drag_events.hpp>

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

  root_widget_ = gtk_fixed_new();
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

  top_layer_fixed_ = gtk_fixed_new();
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
  install_wake_poster();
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
  g_signal_handlers_disconnect_by_data(press_gesture_, this);
  gtk_widget_remove_controller(overlay_wrapper_, press_gesture_);
  if (live_paint_timer_id_ != 0u) {
    g_source_remove(live_paint_timer_id_);
    live_paint_timer_id_ = 0u;
  }
  cancel_tick_pacing();
  syncing_ = true;
  clear_top_layer_scrims();
  tree_.clear(adapter_);
  components_.clear_plugins();
  components_.reset_binding();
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
  notify_memory_pressure(NV_MEMORY_PRESSURE_BACKGROUND);
  components_.prune_resources();
}

void NvGtkHost::resume() noexcept {
  hibernated_ = false;
  sync_tick_pacing();
  update_live_paint_timer();
}

void NvGtkHost::cancel_tick_pacing() noexcept {
  if (tick_timer_id_ != 0u) {
    g_source_remove(tick_timer_id_);
    tick_timer_id_ = 0u;
  }
  if (tick_id_ != 0u && !in_frame_tick_) {
    if (overlay_wrapper_ != nullptr) {
      gtk_widget_remove_tick_callback(overlay_wrapper_, tick_id_);
    }
    tick_id_ = 0u;
  }
}

void NvGtkHost::sync_tick_pacing() noexcept {
  if (hibernated_ || !alive_->load(std::memory_order_acquire) || !session_) {
    cancel_tick_pacing();
    return;
  }
  const NvTickOutcome& out = session_->last_tick_outcome();
  if (out.demand == NV_TICK_DEMAND_NEXT_FRAME) {
    if (tick_timer_id_ != 0u) {
      g_source_remove(tick_timer_id_);
      tick_timer_id_ = 0u;
    }
    if (tick_id_ == 0u && overlay_wrapper_ != nullptr) {
      tick_id_ = gtk_widget_add_tick_callback(overlay_wrapper_, &NvGtkHost::on_tick, this, nullptr);
    }
  } else if (out.demand == NV_TICK_DEMAND_AFTER_MS) {
    if (tick_id_ != 0u && !in_frame_tick_) {
      if (overlay_wrapper_ != nullptr) {
        gtk_widget_remove_tick_callback(overlay_wrapper_, tick_id_);
      }
      tick_id_ = 0u;
    }
    if (tick_timer_id_ != 0u) {
      g_source_remove(tick_timer_id_);
      tick_timer_id_ = 0u;
    }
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
  const bool want = !is_hibernated() && components_.has_live_paint();
  if (want && live_paint_timer_id_ == 0u) {
    live_paint_timer_id_ = g_timeout_add_seconds(1u, &NvGtkHost::on_live_paint_tick, this);
  } else if (!want && live_paint_timer_id_ != 0u) {
    g_source_remove(live_paint_timer_id_);
    live_paint_timer_id_ = 0u;
  }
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
  if (session_->runtime().submit_nv02(nv02) != NV_RUNTIME_OK) return false;
  (void)pump();
  return true;
}

bool NvGtkHost::register_paint_component(std::unique_ptr<GtkPaintComponent> component) {
  if (!components_.register_paint(std::move(component))) return false;
  tree_.force_resync();
  return true;
}

bool NvGtkHost::register_native_view_component(std::unique_ptr<GtkNativeViewComponent> component) {
  if (!components_.register_native(std::move(component))) return false;
  tree_.force_resync();
  return true;
}

// --- App state & dev loop ----------------------------------------------------------------------

bool NvGtkHost::save_state(std::string_view path, uint32_t schema_version) {
  return session_->save_state(path, schema_version);
}

bool NvGtkHost::restore_state(std::string_view path, uint32_t schema_version) {
  if (!session_->restore_state_file(path, schema_version)) return false;
  (void)pump();
  return true;
}

bool NvGtkHost::clear_state(std::string_view path) { return session_->clear_state_file(path); }

bool NvGtkHost::save_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash) {
  return session_->save_frame0_file(path, app_build_id, env_hash);
}

bool NvGtkHost::boot_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash) {
  if (!session_->boot_frame0_file(path, app_build_id, env_hash)) return false;
  focused_node_id_ = 0u;
  pending_blur_id_ = 0u;
  (void)pump();
  return true;
}

bool NvGtkHost::boot_frame0_bytes(std::span<const uint8_t> envelope, uint64_t app_build_id, uint64_t env_hash) {
  if (!session_->boot_frame0_bytes(envelope, app_build_id, env_hash)) return false;
  focused_node_id_ = 0u;
  pending_blur_id_ = 0u;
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
  syncing_ = true;
  std::vector<NvScrollOffset> published_scrolls;
  {
    auto guard = session_->runtime().acquire_scene();
    if (guard) {
      scene_ = &*guard;
      const size_t touched = tree_.sync(guard->reader(), tables_, adapter_);
      modal_focus_.update(tree_.top_layer(), focused_node_id_);
      if (const uint32_t n = guard->reader().node_capacity(); touched > 0u || focusable_facts_.size() != n) {
        focusable_facts_.resize(n);
        for (uint32_t i = 0u; i < n; ++i) focusable_facts_[i] = guard->reader().facts().focusable_at(i);
      }
      const auto offs = guard->reader().scroll_offsets();
      published_scrolls.assign(offs.begin(), offs.end());
      scene_ = nullptr;
    }
  }
  update_scroll_extents();
  const auto apply_adj = [](GtkNodeView& v, GtkAdjustment* adj, float target) {
    if (std::isnan(target) || adj == nullptr) return;
    const double upper = std::max(0.0, gtk_adjustment_get_upper(adj) - gtk_adjustment_get_page_size(adj));
    const double clamped = std::clamp(static_cast<double>(target), 0.0, upper);
    const bool prev = std::exchange(v.scrolling_programmatically, true);
    gtk_adjustment_set_value(adj, clamped);
    v.scrolling_programmatically = prev;
  };
  for (GtkNodeView* v : pending_scroll_requests_) {
    if (v == nullptr || !v->request_pending || v->kind != WidgetKind::Scrolled) continue;
    v->request_pending = false;
    GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
    apply_adj(*v, gtk_scrolled_window_get_hadjustment(sw), v->pending_requested_x);
    apply_adj(*v, gtk_scrolled_window_get_vadjustment(sw), v->pending_requested_y);
  }
  pending_scroll_requests_.clear();
  for (const NvScrollOffset& off : published_scrolls) {
    GtkNodeView* const* found = tree_.find(off.node_id);
    GtkNodeView* v = found != nullptr ? *found : nullptr;
    if (v == nullptr || v->kind != WidgetKind::Scrolled) continue;
    GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
    GtkAdjustment* hadj = gtk_scrolled_window_get_hadjustment(sw);
    GtkAdjustment* vadj = gtk_scrolled_window_get_vadjustment(sw);
    if (hadj != nullptr && std::abs(gtk_adjustment_get_value(hadj) - static_cast<double>(off.x)) > 0.5) {
      apply_adj(*v, hadj, off.x);
    }
    if (vadj != nullptr && std::abs(gtk_adjustment_get_value(vadj) - static_cast<double>(off.y)) > 0.5) {
      apply_adj(*v, vadj, off.y);
    }
  }
  sync_aria_relations();
  flush_css();
  update_live_paint_timer();
  sync_tick_pacing();
  syncing_ = false;
  auto post_actions = std::exchange(post_sync_actions_, {});
  const uint32_t blur_id = std::exchange(pending_blur_id_, 0u);
  const auto alive = alive_;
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

// --- Input -------------------------------------------------------------------------------------

bool NvGtkHost::dispatch(const NvEvent& ev) {
  if (syncing_) return false;
  const auto alive = alive_;  // the event sink may destroy this host during the dispatch
  const bool changed = session_->dispatch(ev);
  if (!alive->load(std::memory_order_acquire)) return changed;
  sync_views();
  return changed;
}

bool NvGtkHost::dispatch_table_event_text(uint64_t table, uint32_t node_id, uint32_t event_id,
                                           std::string_view text, uint32_t flags) {
  if (syncing_) return false;
  const auto alive = alive_;  // the event sink may destroy this host during the dispatch
  const bool changed = session_->dispatch_table_event_text(table, node_id, event_id, text, flags);
  if (!alive->load(std::memory_order_acquire)) return changed;
  sync_views();
  return changed;
}

void NvGtkHost::defer_post_sync(std::function<void()> fn) {
  if (!fn) return;
  if (syncing_) {
    post_sync_actions_.push_back(std::move(fn));
  } else {
    fn();
  }
}

bool NvGtkHost::simulate_press(uint32_t node_id, float x, float y) {
  return dispatch(session_->events().press(node_id, x, y));
}

bool NvGtkHost::dispatch_custom(uint32_t node_id, std::string_view name, std::span<const uint8_t> data, uint32_t flags) {
  if (syncing_ || node_id == 0u || name.empty()) return false;
  const auto alive = alive_;
  const bool changed = session_->dispatch_custom(node_id, name, data, flags);
  if (!alive->load(std::memory_order_acquire)) return changed;
  sync_views();
  return changed;
}

bool NvGtkHost::dispatch_key(uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code,
                              uint32_t flags, uint32_t key_code) {
  if (syncing_) return false;
  const auto alive = alive_;
  const bool changed = session_->dispatch_key(node_id, kind, key, code, flags, key_code);
  if (!alive->load(std::memory_order_acquire)) return changed;
  sync_views();
  return changed;
}

bool NvGtkHost::dispatch_focus(uint32_t node_id, bool focused) {
  return dispatch(session_->events().focus(node_id, focused));
}

bool NvGtkHost::dispatch_scroll(uint32_t node_id, float offset_x, float offset_y, float content_width,
                                 float content_height) {
  // Adjustments GTK clamps while sync resizes content are not user scrolls: the runtime clamps
  // its own offsets, and mutating it mid-sync would race the scene being applied.
  if (syncing_) return false;
  // Keep the runtime's scroll offset (hit testing, programmatic scroll clamping) in step with GTK.
  (void)session_->runtime().scroll_to(node_id, offset_x, offset_y);
  return dispatch(session_->events().scroll(node_id, offset_x, offset_y, content_width, content_height));
}

bool NvGtkHost::dispatch_external_drag(uint32_t node_id, NvDragDropEvent kind, float x, float y, uint32_t session_id,
                                        uint8_t drop_effect, std::span<const std::string> file_paths,
                                        std::string_view text) {
  if (syncing_ || node_id == 0u) return false;
  const uint64_t ts = host::EventFactory::now_us();
  const auto alive = alive_;
  bool ok = false;
  if (host::drag_event_forbids_payload_bytes(kind) || (file_paths.empty() && text.empty())) {
    const uint32_t count =
        !file_paths.empty()
            ? static_cast<uint32_t>(std::min<size_t>(file_paths.size(), size_t{NV_DRAG_MAX_FILES}))
            : (!text.empty() ? 1u : 0u);
    const NvEvent ev =
        host::make_external_drag_event(config_.surface_id, node_id, ts, kind, x, y, session_id, drop_effect, count);
    ok = session_->dispatch_ok(ev);
  } else {
    host::OwnedEvents evs;
    if (!host::push_external_drag_event(evs, config_.surface_id, node_id, ts, kind, x, y, session_id, drop_effect,
                                        file_paths, text)) {
      return false;
    }
    ok = session_->dispatch_ok(evs.batch());
  }
  if (!alive->load(std::memory_order_acquire)) return ok;
  sync_views();
  return ok;
}

bool NvGtkHost::simulate_external_file_drop(uint32_t node_id, std::span<const std::string> file_paths, float x,
                                             float y) {
  GtkNodeView* const* found = tree_.find(node_id);
  if (found == nullptr || *found == nullptr) return false;
  const GtkNodeView& v = **found;
  if (v.sem.disabled || !host::drag_accepts_external_drop(v.drag_accept, v.drag_events, !file_paths.empty(), false,
                                                          !file_paths.empty())) {
    return false;
  }
  const uint32_t sid = next_drag_session_id();
  const uint8_t eff = host::effective_drop_effect(v.drop_effect);
  const auto alive = alive_;
  (void)dispatch_external_drag(node_id, NV_DRAG_DROP_EVENT_DRAG_ENTER, x, y, sid, eff, file_paths);
  if (!alive->load(std::memory_order_acquire)) return true;
  (void)dispatch_external_drag(node_id, NV_DRAG_DROP_EVENT_DRAG_OVER, x, y, sid, eff, {});
  if (!alive->load(std::memory_order_acquire)) return true;
  (void)dispatch_external_drag(node_id, NV_DRAG_DROP_EVENT_DROP, x, y, sid, eff, file_paths);
  return true;
}

// --- Surface -----------------------------------------------------------------------------------

void NvGtkHost::set_surface_size(float width, float height, float scale_factor) {
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return;
  config_.width = width;
  config_.height = height;
  config_.scale_factor = positive_or(scale_factor, config_.scale_factor);
  resize_active_scrims();
  (void)session_->runtime().set_viewport(config_.width, config_.height, config_.scale_factor);
  (void)pump();
}

double NvGtkHost::query_widget_scale(GtkWidget* widget) noexcept {
  if (widget == nullptr) return 1.0;
#if GTK_CHECK_VERSION(4, 12, 0)
  if (GtkNative* native = gtk_widget_get_native(widget); native != nullptr) {
    if (GdkSurface* surface = gtk_native_get_surface(native); surface != nullptr) {
      const double s = gdk_surface_get_scale(surface);
      if (std::isfinite(s) && s > 0.0) return s;
    }
  }
#endif
  return static_cast<double>(std::max(1, gtk_widget_get_scale_factor(widget)));
}

void NvGtkHost::attach_surface_scale() {
  detach_surface_scale();
  if (viewport_widget_ == nullptr) return;
  GtkNative* native = gtk_widget_get_native(viewport_widget_);
  if (native == nullptr) return;
  GdkSurface* surface = gtk_native_get_surface(native);
  if (surface == nullptr) return;
  observed_surface_ = GDK_SURFACE(g_object_ref(surface));
  surface_layout_handler_ = g_signal_connect(
      observed_surface_, "layout", host::to_gcallback(&NvGtkHost::on_surface_layout), this);
#if GTK_CHECK_VERSION(4, 12, 0)
  surface_scale_handler_ = g_signal_connect(
      observed_surface_, "notify::scale", host::to_gcallback(&NvGtkHost::on_scale_notify), this);
#endif
}

void NvGtkHost::detach_surface_scale() {
  if (observed_surface_ != nullptr) {
    if (surface_scale_handler_ != 0u) {
      g_signal_handler_disconnect(observed_surface_, surface_scale_handler_);
      surface_scale_handler_ = 0u;
    }
    if (surface_layout_handler_ != 0u) {
      g_signal_handler_disconnect(observed_surface_, surface_layout_handler_);
      surface_layout_handler_ = 0u;
    }
    g_object_unref(observed_surface_);
    observed_surface_ = nullptr;
  }
}

void NvGtkHost::sync_surface_size_from_widget() {
  const int w = gtk_widget_get_width(overlay_wrapper_);
  const int h = gtk_widget_get_height(overlay_wrapper_);
  const double scale = query_widget_scale(overlay_wrapper_);
  if (w <= 0 || h <= 0 || (w == observed_w_ && h == observed_h_ && std::abs(scale - observed_scale_) <= 1e-4)) return;
  observed_w_ = w;
  observed_h_ = h;
  observed_scale_ = scale;
  set_surface_size(static_cast<float>(w), static_cast<float>(h), static_cast<float>(scale));
}

void NvGtkHost::attach_window_resize(GtkWindow* window) {
  detach_window_resize();
  if (window == nullptr) return;
  window_binding_.window = window;
  const GCallback notify = host::to_gcallback(&NvGtkHost::on_window_size_notify);
  window_binding_.width_handler = g_signal_connect(window, "notify::default-width", notify, this);
  window_binding_.height_handler = g_signal_connect(window, "notify::default-height", notify, this);
  window_binding_.destroy_handler =
      g_signal_connect(window, "destroy", host::to_gcallback(&NvGtkHost::on_window_destroy), this);
}

void NvGtkHost::detach_window_resize() {
  if (window_binding_.window == nullptr) return;
  g_signal_handler_disconnect(window_binding_.window, window_binding_.width_handler);
  g_signal_handler_disconnect(window_binding_.window, window_binding_.height_handler);
  g_signal_handler_disconnect(window_binding_.window, window_binding_.destroy_handler);
  window_binding_ = WindowBinding{};
}

GtkWidget* NvGtkHost::widget_for_node_id(uint32_t node_id) const noexcept {
  if (host::node_index(node_id) == host::kRootIndex) return root_widget_;
  GtkNodeView* const* v = const_cast<host::RetainedTree<Adapter>&>(tree_).find(node_id);
  return v != nullptr && *v != nullptr ? (*v)->widget : nullptr;
}

bool NvGtkHost::has_drop_target_for_node_id(uint32_t node_id) const noexcept {
  GtkNodeView* const* v = const_cast<host::RetainedTree<Adapter>&>(tree_).find(node_id);
  return v != nullptr && *v != nullptr && (*v)->drop_target != nullptr;
}

gboolean NvGtkHost::on_tick(GtkWidget*, GdkFrameClock*, gpointer user_data) {
  auto* host = static_cast<NvGtkHost*>(user_data);
  if (host == nullptr || !host->alive_->load(std::memory_order_acquire) || host->hibernated_) {
    if (host != nullptr) host->tick_id_ = 0u;
    return G_SOURCE_REMOVE;
  }
  const guint my_id = host->tick_id_;
  if (my_id == 0u) return G_SOURCE_REMOVE;
  const auto alive = host->alive_;
  host->in_frame_tick_ = true;
  host->sync_surface_size_from_widget();
  if (alive->load(std::memory_order_acquire)) (void)host->pump();
  if (!alive->load(std::memory_order_acquire)) return G_SOURCE_REMOVE;
  host->in_frame_tick_ = false;
  if (host->tick_id_ != my_id) return G_SOURCE_REMOVE;
  if (host->hibernated_ || host->session_->last_tick_outcome().demand != NV_TICK_DEMAND_NEXT_FRAME) {
    host->tick_id_ = 0u;
    return G_SOURCE_REMOVE;
  }
  return G_SOURCE_CONTINUE;
}

void NvGtkHost::on_surface_layout(GdkSurface*, int, int, gpointer u) {
  static_cast<NvGtkHost*>(u)->sync_surface_size_from_widget();
}

void NvGtkHost::on_viewport_realize(GtkWidget*, gpointer user_data) {
  auto* host = static_cast<NvGtkHost*>(user_data);
  host->attach_surface_scale();
  host->sync_surface_size_from_widget();
}

void NvGtkHost::on_viewport_unrealize(GtkWidget*, gpointer u) { static_cast<NvGtkHost*>(u)->detach_surface_scale(); }

void NvGtkHost::on_scale_notify(GObject*, GParamSpec*, gpointer u) {
  static_cast<NvGtkHost*>(u)->sync_surface_size_from_widget();
}

void NvGtkHost::on_window_size_notify(GObject* object, GParamSpec*, gpointer user_data) {
  auto* host = static_cast<NvGtkHost*>(user_data);
  int w = 0, h = 0;
  gtk_window_get_default_size(GTK_WINDOW(object), &w, &h);
  if (w > 0 && h > 0) {
    const double scale =
        query_widget_scale(host->viewport_widget_ != nullptr ? host->viewport_widget_ : GTK_WIDGET(object));
    host->observed_w_ = w;
    host->observed_h_ = h;
    host->observed_scale_ = scale;
    host->set_surface_size(static_cast<float>(w), static_cast<float>(h), static_cast<float>(scale));
  } else {
    host->sync_surface_size_from_widget();
  }
}

void NvGtkHost::on_window_destroy(GtkWidget*, gpointer u) { static_cast<NvGtkHost*>(u)->window_binding_ = {}; }

}  // namespace nv::gtk
