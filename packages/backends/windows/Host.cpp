#include <nv/windows/host.hpp>

#include <nv/host/drag_events.hpp>
#include <nv/host/scroll_snap.hpp>

#include <algorithm>
#include <cmath>
#include <initializer_list>
#include <optional>
#include <utility>
#include <vector>

namespace nv::win {

namespace {

using host::positive_or;

bool has_scroll_snap(const host::ScrollData& s) noexcept {
  return s.paging || s.scroll_snap_axis != NV_SCROLL_SNAP_AXIS_NONE;
}

bool is_click_focusable(const NvWinVisualTree& tree, const WinNodeVisual& v) noexcept {
  if (v.interaction.disabled || v.native_semantics.disabled) return false;
  return v.native_semantics.focusable.value_or(false) || tree.is_scene_focusable(v.id) || tree.captures_text_keys(v) ||
         v.interaction.focusable || v.interaction.tab_index.has_value() || v.wants(NV_INTERACTION_EVENT_PRESS) ||
         v.wants(NV_INTERACTION_EVENT_FOCUS) || v.wants(NV_INTERACTION_EVENT_KEY_DOWN) ||
         v.wants(NV_INTERACTION_EVENT_KEY_UP);
}

}  // namespace

std::unique_ptr<NvWinHost> NvWinHost::create(WinHostConfig config, std::string* error) {
  config.surface_id = config.surface_id != 0u ? config.surface_id : 1u;
  config.width = positive_or(config.width, 640.0f);
  config.height = positive_or(config.height, 420.0f);
  config.scale_factor = positive_or(config.scale_factor, 1.0f);
  NvRuntimeConfig rc = host::RuntimeSession::default_config(config.surface_id, config.width, config.height);
  rc.scale_factor = config.scale_factor;
  rc.flags |= NV_RUNTIME_FLAG_OVERLAY_SCROLLBARS;
  std::unique_ptr<host::HostSession> session = host::HostSession::create(rc, error);
  if (!session) return nullptr;
  std::unique_ptr<NvWinHost> host(new NvWinHost(config, std::move(session)));
#if defined(_WIN32)
  if (!host->measurer_.valid()) {
    if (error != nullptr) *error = "DirectWrite is unavailable (DWriteCreateFactory failed)";
    return nullptr;
  }
  (void)host->session_->runtime().set_paragraph_measurer(&DirectWriteTextMeasurer::measure_trampoline,
                                                         &DirectWriteTextMeasurer::hit_test_trampoline, &host->measurer_);
  (void)host->session_->runtime().set_paragraph_placeholder_measurer(
      &DirectWriteTextMeasurer::layout_placeholders_trampoline, &host->measurer_);
#endif
  return host;
}

NvWinHost::NvWinHost(WinHostConfig config, std::unique_ptr<host::HostSession> session)
    : config_(config), session_(std::move(session)) {
  tree_.set_native_context(WinNativeSyncContext{nullptr, this, config_.scale_factor, nullptr, nullptr, nullptr});
  push_host_environment();
}

NvWinHost::~NvWinHost() {
  alive_->store(false, std::memory_order_release);
  session_->set_wake_poster({});
  session_->set_event_sink({});
  on_change_ = {};
  on_scene_sync_ = {};
  on_post_sync_ = {};
  syncing_ = true;
  pending_scrolls_.clear();
  tree_.clear();
  leaf_measurers_.clear_from_session(session_->runtime());
  (void)session_->runtime().clear_paragraph_measurer();
  session_.reset();
}

// --- App sources -------------------------------------------------------------------------------

void NvWinHost::source_changed() {
  reset_input_state();
  (void)pump();
}

bool NvWinHost::attach_interface(NvGetInterfaceFn get_interface) { if (!session_->attach(get_interface)) return false; source_changed(); return true; }
bool NvWinHost::load_dylib(std::string_view path, host::ModuleError* out_error, std::string* out_message) { if (!session_->load_module(path, out_error, out_message)) return false; source_changed(); return true; }
bool NvWinHost::reload_dylib(std::string_view path, host::ModuleError* out_error, std::string* out_message) { if (!session_->reload_module(path, out_error, out_message)) return false; source_changed(); return true; }
bool NvWinHost::attach_shared_module(NvModuleHandle module, std::string_view surface_key,
                                      std::span<const uint8_t> props_bytes, host::ModuleError* out_error,
                                      std::string* out_message) {
  if (!session_->attach_shared_module(module, surface_key, props_bytes, out_error, out_message)) return false;
  source_changed();
  return true;
}
bool NvWinHost::connect_paired(std::string_view uri, std::string_view token, std::string* out_error) { if (!session_->pair(uri, token, out_error)) return false; source_changed(); return true; }
void NvWinHost::disconnect_paired() { session_->unpair(); source_changed(); }
bool NvWinHost::is_paired() const noexcept { return session_->runtime().pair_is_connected(); }
bool NvWinHost::submit_frame(std::span<const uint8_t> nv02) { return host::submit_frame_and_pump(session_->runtime(), nv02, [this] { return pump(); }); }

// --- App state & dev loop ----------------------------------------------------------------------

bool NvWinHost::save_state(std::string_view path, uint32_t schema_version) { return session_->save_state(path, schema_version); }
bool NvWinHost::restore_state(std::string_view path, uint32_t schema_version) { if (!session_->restore_state_file(path, schema_version)) return false; (void)pump(); return true; }
bool NvWinHost::clear_state(std::string_view path) { return session_->clear_state_file(path); }
bool NvWinHost::save_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash) { return session_->save_frame0_file(path, app_build_id, env_hash); }

void NvWinHost::reset_input_state() noexcept {
  focused_ = active_drop_node_ = active_drag_session_ = pending_snap_node_ = drag_snap_node_ = 0u;
  pending_scrolls_.clear();
  drag_snap_candidates_.clear();
  yielded_native_pointers_.clear();
  active_drag_files_.clear();
  active_drag_text_.clear();
}

bool NvWinHost::boot_frame0_file(std::string_view path, uint64_t app_build_id, uint64_t env_hash) {
  if (!session_->boot_frame0_file(path, app_build_id, env_hash)) return false;
  reset_input_state();
  sync_views();
  return true;
}
bool NvWinHost::boot_frame0_bytes(std::span<const uint8_t> envelope, uint64_t app_build_id, uint64_t env_hash) {
  if (!session_->boot_frame0_bytes(envelope, app_build_id, env_hash)) return false;
  reset_input_state();
  sync_views();
  return true;
}
bool NvWinHost::apply_props(std::span<const NvMapEntry> props) { const bool ok = session_->set_props(props); sync_views(); return ok; }
bool NvWinHost::apply_hot_patch(std::span<const uint8_t> patch) { const bool changed = session_->apply_hot_patch(patch); sync_views(); return changed; }
void NvWinHost::set_event_callback(EventCallback callback) { session_->set_event_sink(std::move(callback)); }
void NvWinHost::set_wake_poster(host::HostSession::WakePoster poster) { session_->set_wake_poster(std::move(poster)); }
bool NvWinHost::register_paint_component(std::unique_ptr<WinPaintComponent> component) {
  if (!tree_.register_paint_component(std::move(component), &leaf_measurers_, &session_->runtime())) return false;
  push_host_environment();
  return true;
}
bool NvWinHost::register_native_view_component(std::unique_ptr<WinNativeViewComponent> component) {
  if (!tree_.register_native_view_component(std::move(component), &leaf_measurers_, &session_->runtime())) return false;
  push_host_environment();
  return true;
}

bool NvWinHost::tick_live_paint() {
  const uint64_t before = tree_.revision();
  const bool active = tree_.tick_live_paint();
  notify_if_changed(before);
  return active;
}

size_t NvWinHost::pump() {
  if (syncing_) return 0u;  // re-entrant wake raised while mirroring
  const auto alive = alive_;  // event sink or post-sync callback may destroy this host
  (void)session_->pump();
  if (!alive->load(std::memory_order_acquire)) return 0u;
  const uint64_t before = tree_.updated_count() + tree_.created_count();
  sync_views();
  if (!alive->load(std::memory_order_acquire)) return 0u;
  return static_cast<size_t>(tree_.updated_count() + tree_.created_count() - before);
}

void NvWinHost::sync_views() {
  if (syncing_) return;
  const auto alive = alive_;  // callbacks (`on_scene_sync_`, `on_change_`, `on_post_sync_`) may destroy this host
  const auto session = session_;  // outlives `RuntimeSceneGuard` if `on_scene_sync_` destroys `this`
  if (!session) return;
  syncing_ = true;
  const uint64_t before = tree_.revision();
  bool synced = false;
  for (int pass = 0; pass < 2; ++pass) {
    bool had_scene = false;
    {
      auto guard = session->runtime().acquire_scene();
      if (guard) {
        had_scene = true;
        (void)tree_.sync(*guard, &pending_scrolls_);
        for (const uint32_t id : tree_.scroll_seq_changed()) {
          pending_scrolls_.erase(id);
          if (pending_snap_node_ == id) pending_snap_node_ = 0u;
          if (drag_snap_node_ == id) drag_snap_node_ = 0u;
        }
        if (pending_snap_node_ != 0u) {
          const WinNodeVisual* pv = tree_.find(pending_snap_node_);
          if (pv == nullptr || !pv->scrollable() || !has_scroll_snap(pv->scroll)) pending_snap_node_ = 0u;
        }
        if (drag_snap_node_ != 0u) {
          const WinNodeVisual* dv = tree_.find(drag_snap_node_);
          if (dv == nullptr || !dv->scrollable() || !has_scroll_snap(dv->scroll)) drag_snap_node_ = 0u;
        }
        if (focused_ != 0u && tree_.find(focused_) == nullptr) focused_ = 0u;
        modal_focus_.update(tree_.top_layer(), focused_);
        synced = true;
        if (on_scene_sync_) on_scene_sync_(*guard);
        if (!alive->load(std::memory_order_acquire)) return;
        for (const uint32_t id : tree_.scroll_seq_changed()) pending_scrolls_.erase(id);
      }
    }
    if (pass == 0 && had_scene && tree_.drain_leaf_measure_dirty(leaf_measurers_, session->runtime()) &&
        session->runtime().tick(0.0f) == NV_RUNTIME_OK) {
      continue;
    }
    break;
  }
  syncing_ = false;
  const uint64_t post_before = sync_post_count_;
  drain_pending_scrolls();
  if (!alive->load(std::memory_order_acquire)) return;
  notify_if_changed(before);
  if (alive->load(std::memory_order_acquire) && sync_post_count_ == post_before) {
    ++sync_post_count_;
    if (on_post_sync_) on_post_sync_();
  }
  if (synced && alive->load(std::memory_order_acquire)) settle_overlay_focus();
}

void NvWinHost::notify_if_changed(uint64_t before) {
  const uint64_t cur = tree_.revision();
  if (cur != before && cur != last_notified_revision_) {
    last_notified_revision_ = cur;
    if (on_change_) on_change_();
  }
}

// --- Input -------------------------------------------------------------------------------------

bool NvWinHost::dispatch(const NvEvent& ev) {
  if (syncing_) return false;
  const auto alive = alive_;  // the event sink may destroy this host during the dispatch
  const bool changed = session_->dispatch(ev);
  if (alive->load(std::memory_order_acquire)) sync_views();
  return changed;
}

bool NvWinHost::dispatch_table_event_text(uint64_t table, uint32_t node_id, uint32_t event_id,
                                           std::string_view text, uint32_t flags, std::array<uint32_t, 6> words) {
  if (syncing_) return false;
  const auto alive = alive_;  // the event sink may destroy this host during the dispatch
  const bool changed = session_->dispatch_table_event_text(table, node_id, event_id, text, flags, words);
  if (alive->load(std::memory_order_acquire)) sync_views();
  return changed;
}

uint32_t NvWinHost::pointer(NvInteractionEvent kind, float x, float y, uint32_t pointer_id, uint8_t pointer_type,
                            uint8_t button, uint16_t buttons, const NvPointerExt* ext, uint64_t timestamp_us) {
  if (syncing_) return 0u;
  if (kind == NV_INTERACTION_EVENT_POINTER_DOWN) {
    drag_snap_candidates_.clear();
    drag_snap_node_ = 0u;
    if (button == 0u) {
      yielded_native_pointers_.erase(pointer_id);
      uint32_t hit_id = 0u;
      if (tree_.owns_native_pointer_at(x, y, &hit_id)) {
        const auto alive = alive_;
        const bool blocked = press_top_layer(x, y, hit_id);
        if (!alive->load(std::memory_order_acquire)) return blocked ? NV_POINTER_OUTCOME_MODAL_BARRIER : 0u;
        if (blocked) return NV_POINTER_OUTCOME_MODAL_BARRIER;
        yielded_native_pointers_.insert(pointer_id);
        return 0u;
      }
    }
    for (const WinNodeVisual* v = tree_.hit_test(x, y); v != nullptr; v = tree_.parent_in_layer(v)) {
      if (v->scrollable() && has_scroll_snap(v->scroll) && !is_node_disabled(v->id)) {
        drag_snap_candidates_.push_back(v->id);
      }
    }
  } else if (kind == NV_INTERACTION_EVENT_POINTER_MOVE && yielded_native_pointers_.contains(pointer_id)) {
    if (pointer_type == NV_POINTER_TYPE_MOUSE && (buttons & 1u) == 0u) {
      yielded_native_pointers_.erase(pointer_id);
    } else {
      return 0u;
    }
  } else if ((kind == NV_INTERACTION_EVENT_POINTER_CANCEL ||
              (kind == NV_INTERACTION_EVENT_POINTER_UP && button == 0u)) &&
             yielded_native_pointers_.erase(pointer_id) > 0u) {
    return 0u;
  }
  struct PagingBefore {
    uint32_t id;
    float x;
    float y;
    uint32_t requested_seq;
  };
  std::vector<PagingBefore> before_offsets;
  if ((kind == NV_INTERACTION_EVENT_POINTER_DOWN || kind == NV_INTERACTION_EVENT_POINTER_MOVE) &&
      !drag_snap_candidates_.empty()) {
    before_offsets.reserve(drag_snap_candidates_.size());
    for (const uint32_t cid : drag_snap_candidates_) {
      if (const WinNodeVisual* v = tree_.find(cid); v != nullptr && v->scrollable() && has_scroll_snap(v->scroll)) {
        before_offsets.push_back(PagingBefore{cid, v->scroll_x, v->scroll_y, v->scroll.requested_seq});
      }
    }
  }
  const auto alive = alive_;  // the event sink may destroy this host during the dispatch
  const uint32_t outcome =
      session_->dispatch_pointer_raw(kind, x, y, pointer_id, pointer_type, button, buttons, ext, timestamp_us);
  if (!alive->load(std::memory_order_acquire)) return outcome;
  sync_views();
  if (!alive->load(std::memory_order_acquire)) return outcome;
  for (const PagingBefore& pb : before_offsets) {
    if (const WinNodeVisual* v = tree_.find(pb.id);
        v != nullptr && v->scrollable() && has_scroll_snap(v->scroll) && !is_node_disabled(pb.id) &&
        v->scroll.requested_seq == pb.requested_seq &&
        (std::abs(v->scroll_x - pb.x) > 0.5f || std::abs(v->scroll_y - pb.y) > 0.5f)) {
      drag_snap_node_ = pb.id;
      break;
    }
  }
  if (kind == NV_INTERACTION_EVENT_POINTER_UP || kind == NV_INTERACTION_EVENT_POINTER_CANCEL) {
    drag_snap_candidates_.clear();
    if (const uint32_t snap_id = std::exchange(drag_snap_node_, 0u); snap_id != 0u) {
      (void)settle_scroll_snap(snap_id);
    }
  }
  return outcome;
}

bool NvWinHost::simulate_press(uint32_t node_id, float x, float y) {
  return dispatch(session_->events().press(node_id, x, y));
}

std::optional<uint32_t> NvWinHost::focus_target(float x, float y) const {
  uint32_t target = 0u;
  for (const WinNodeVisual* v = tree_.hit_test(x, y); v != nullptr; v = tree_.parent_in_layer(v)) {
    if (target == 0u && v->interaction.keep_focus_on_press) return std::nullopt;
    if (v->interaction.disabled || v->native_semantics.disabled) return 0u;
    if (target == 0u && is_click_focusable(tree_, *v)) target = v->id;
  }
  return target;
}

bool NvWinHost::scrolled(const WinNodeVisual& node, float x, float y) {
  const uint32_t id = node.id;
  const auto [cw, ch] = tree_.content_size(node);
  const bool report = node.wants(NV_SCROLL_EVENT_SCROLL);
  const uint64_t before = tree_.revision();
  const auto alive = alive_;
  tree_.set_scroll_offset(id, x, y);
  notify_if_changed(before);
  if (!alive->load(std::memory_order_acquire)) return true;
  if (report) {
    (void)dispatch(session_->events().scroll(id, x, y, cw, ch));
  } else {
    (void)pump();  // republish the runtime's offset
  }
  return true;
}

uint32_t NvWinHost::wheel_pinch(float x, float y, float notches, uint32_t flags, uint64_t timestamp_us) {
  if (syncing_ || !session_->has_app()) return 0u;
  const auto alive = alive_;
  const uint32_t outcome =
      wheel_pinch_.magnify(*session_, x, y, host::trackpad_scale_from_wheel(notches), flags, timestamp_us);
  if (alive->load(std::memory_order_acquire)) sync_views();
  return outcome;
}

uint32_t NvWinHost::end_wheel_pinch(bool cancelled, uint64_t timestamp_us) {
  if (!wheel_pinch_.active()) return 0u;
  if (syncing_ || !session_->has_app()) {
    wheel_pinch_.begin();  // never strand the burst
    return 0u;
  }
  const auto alive = alive_;
  const auto is_alive = [&alive] { return alive->load(std::memory_order_acquire); };
  const uint32_t outcome = wheel_pinch_.end(*session_, cancelled, 0u, timestamp_us, is_alive);
  if (is_alive()) sync_views();
  return outcome;
}

bool NvWinHost::wheel_at(float x, float y, float dx, float dy, uint64_t timestamp_us) {
  if (syncing_ || !std::isfinite(dx) || !std::isfinite(dy)) return false;
  const WinNodeVisual* hit = tree_.hit_test(x, y);
  if (hit == nullptr) return false;
  struct WheelPagingBefore {
    uint32_t id;
    float x;
    float y;
    uint32_t requested_seq;
  };
  std::vector<WheelPagingBefore> paging_before;
  std::vector<uint32_t> prepare_candidates;
  for (const WinNodeVisual* v = hit; v != nullptr; v = tree_.parent_in_layer(v)) {
    if (v->scrollable() && !is_node_disabled(v->id)) {
      if (has_scroll_snap(v->scroll)) {
        paging_before.push_back(WheelPagingBefore{v->id, v->scroll_x, v->scroll_y, v->scroll.requested_seq});
      }
      if (v->wants(NV_SCROLL_EVENT_PREPARE)) prepare_candidates.push_back(v->id);
    }
  }
  const auto alive = alive_;
  const uint32_t outcome = session_->dispatch_wheel(hit->id, dx, dy, 0u, timestamp_us);
  if (!alive->load(std::memory_order_acquire)) return (outcome & NV_POINTER_OUTCOME_CONSUMED) != 0u;
  sync_views();
  if (alive->load(std::memory_order_acquire) && (outcome & NV_POINTER_OUTCOME_CONSUMED) != 0u) {
    for (const uint32_t pid : prepare_candidates) {
      const WinNodeVisual* v = tree_.find(pid);
      if (v == nullptr || !v->scrollable() || !v->wants(NV_SCROLL_EVENT_PREPARE) || is_node_disabled(pid)) continue;
      const auto [cw, ch] = tree_.content_size(*v);
      host::ScrollPrepareRect prep{};
      if (host::scroll_prepare_rect(v->scroll.axes, v->scroll_x, v->scroll_y, v->local.width, v->local.height,
                                    cw, ch, dx, dy, prep)) {
        (void)dispatch_scroll_prepare(pid, prep.x, prep.y, prep.width, prep.height);
        if (!alive->load(std::memory_order_acquire)) return true;
        break;
      }
    }
    for (const WheelPagingBefore& pb : paging_before) {
      if (const WinNodeVisual* v = tree_.find(pb.id);
          v != nullptr && v->scrollable() && has_scroll_snap(v->scroll) && !is_node_disabled(pb.id) &&
          v->scroll.requested_seq == pb.requested_seq &&
          (std::abs(v->scroll_x - pb.x) > 0.5f || std::abs(v->scroll_y - pb.y) > 0.5f)) {
        pending_snap_node_ = pb.id;
        break;
      }
    }
  }
  return (outcome & NV_POINTER_OUTCOME_CONSUMED) != 0u;
}

bool NvWinHost::settle_pending_scroll_snap() {
  const uint32_t id = std::exchange(pending_snap_node_, 0u);
  return id != 0u && settle_scroll_snap(id);
}

bool NvWinHost::settle_scroll_snap(uint32_t node_id) {
  if (pending_snap_node_ == node_id) pending_snap_node_ = 0u;
  if (drag_snap_node_ == node_id) drag_snap_node_ = 0u;
  if (syncing_ || node_id == 0u) return false;
  const WinNodeVisual* node = tree_.find(node_id);
  if (node == nullptr || !node->scrollable() || !has_scroll_snap(node->scroll) || is_node_disabled(node_id)) {
    return false;
  }
  const bool has_item_snap = node->scroll.scroll_snap_axis != NV_SCROLL_SNAP_AXIS_NONE;
  const auto [cw, ch] = tree_.content_size(*node);
  const float cur_x = node->scroll_x;
  const float cur_y = node->scroll_y;
  const host::SceneScrollSnapResult snap = host::resolve_session_scroll_snap(
      session_->runtime(), node_id, cur_x, cur_y, cur_x, cur_y, 0.0f, 0.0f,
      node->local.width, node->local.height, cw, ch);
  const auto alive = alive_;
  bool acted = false;
  if (std::abs(snap.x - cur_x) > 0.5f || std::abs(snap.y - cur_y) > 0.5f) {
    acted = dispatch_scroll(node_id, snap.x, snap.y);
    if (!alive->load(std::memory_order_acquire)) return acted;
    node = tree_.find(node_id);
  }
  if (node != nullptr && node->scrollable() && (node->scroll.paging || (has_item_snap && snap.snapped())) &&
      node->wants(NV_SCROLL_EVENT_SNAP) && !is_node_disabled(node_id)) {
    (void)dispatch(session_->events().scroll_snap(node_id, snap.x, snap.y, cw, ch, snap.item_index_plus_one));
    acted = true;
  }
  return acted;
}

bool NvWinHost::dispatch_scroll(uint32_t node_id, float offset_x, float offset_y) {
  if (node_id == 0u || !std::isfinite(offset_x) || !std::isfinite(offset_y)) return false;
  if (syncing_) {
    pending_scrolls_.push(host::PendingScroll{node_id, offset_x, offset_y, 0.0f, 0.0f});
    return true;
  }
  const WinNodeVisual* node = tree_.find(node_id);
  if (node == nullptr) return false;
  if (pending_snap_node_ == node_id) pending_snap_node_ = 0u;
  if (drag_snap_node_ == node_id) drag_snap_node_ = 0u;
  float x = 0.0f, y = 0.0f;
  if (session_->runtime().scroll_to(node_id, offset_x, offset_y, &x, &y) != NV_RUNTIME_OK) return false;
  return scrolled(*node, x, y);
}

uint32_t NvWinHost::drop_target(float x, float y, bool has_files, bool has_text, bool has_uris,
                                 uint8_t* out_effect) const {
  uint32_t target = 0u;
  uint8_t effect = NV_DROP_EFFECT_NONE;
  for (const WinNodeVisual* v = tree_.hit_test(x, y); v != nullptr; v = tree_.parent_in_layer(v)) {
    if (v->interaction.disabled) return 0u;
    if (target == 0u &&
        host::drag_accepts_external_drop(v->drag_accept, v->drag_events, has_files, has_text, has_uris)) {
      target = v->id;
      effect = host::effective_drop_effect(v->drop_effect);
    }
  }
  if (out_effect != nullptr) *out_effect = target != 0u ? effect : static_cast<uint8_t>(NV_DROP_EFFECT_NONE);
  return target;
}

uint8_t NvWinHost::external_drag_enter(float x, float y, std::span<const std::string> file_paths,
                                        std::string_view text) {
  if (syncing_) return NV_DROP_EFFECT_NONE;
  const auto alive = alive_;
  if (active_drop_node_ != 0u) {
    const uint32_t prev = std::exchange(active_drop_node_, 0u);
    const uint32_t prev_sid = std::exchange(active_drag_session_, 0u);
    const NvEvent leave_ev = host::make_external_drag_event(config_.surface_id, prev, host::EventFactory::now_us(),
                                                             NV_DRAG_DROP_EVENT_DRAG_LEAVE, x, y, prev_sid,
                                                             NV_DROP_EFFECT_NONE);
    (void)session_->dispatch_ok(leave_ev);
    if (!alive->load(std::memory_order_acquire)) return NV_DROP_EFFECT_NONE;
    sync_views();
  }
  active_drag_files_.assign(file_paths.begin(), file_paths.end());
  active_drag_text_.assign(text);
  active_drag_session_ = ++drag_session_seq_;
  return external_drag_over(x, y);
}

uint8_t NvWinHost::external_drag_over(float x, float y) {
  if (syncing_) return NV_DROP_EFFECT_NONE;
  const bool has_files = !active_drag_files_.empty();
  const bool has_text = !active_drag_text_.empty();
  uint8_t effect = NV_DROP_EFFECT_NONE;
  uint32_t next = drop_target(x, y, has_files, has_text, has_files, &effect);
  const auto alive = alive_;
  if (next != active_drop_node_) {
    const uint32_t prev = std::exchange(active_drop_node_, 0u);
    if (prev != 0u) {
      const NvEvent leave_ev = host::make_external_drag_event(config_.surface_id, prev, host::EventFactory::now_us(),
                                                               NV_DRAG_DROP_EVENT_DRAG_LEAVE, x, y,
                                                               active_drag_session_, NV_DROP_EFFECT_NONE);
      (void)session_->dispatch_ok(leave_ev);
      if (!alive->load(std::memory_order_acquire)) return NV_DROP_EFFECT_NONE;
      sync_views();
    }
    if (next != 0u) {
      // Re-validate `next` after `DRAG_LEAVE`'s `sync_views()` in case it was removed or disabled.
      const WinNodeVisual* next_view = tree_.find(next);
      if (next_view == nullptr || is_node_disabled(next) ||
          !host::drag_accepts_external_drop(next_view->drag_accept, next_view->drag_events, has_files, has_text,
                                            has_files)) {
        return NV_DROP_EFFECT_NONE;
      }
      effect = host::effective_drop_effect(next_view->drop_effect);
      if (active_drag_session_ == 0u) active_drag_session_ = ++drag_session_seq_;
      active_drop_node_ = next;
      host::OwnedEvents enter_evs;
      if (host::push_external_drag_event(enter_evs, config_.surface_id, next, host::EventFactory::now_us(),
                                         NV_DRAG_DROP_EVENT_DRAG_ENTER, x, y, active_drag_session_, effect,
                                         active_drag_files_, active_drag_text_)) {
        (void)session_->dispatch_ok(enter_evs.batch());
        if (!alive->load(std::memory_order_acquire)) return NV_DROP_EFFECT_NONE;
        sync_views();
      }
    }
  } else if (next != 0u) {
    const uint32_t count =
        has_files ? static_cast<uint32_t>(std::min<size_t>(active_drag_files_.size(), size_t{NV_DRAG_MAX_FILES}))
                  : (has_text ? 1u : 0u);
    const NvEvent over_ev = host::make_external_drag_event(config_.surface_id, next, host::EventFactory::now_us(),
                                                            NV_DRAG_DROP_EVENT_DRAG_OVER, x, y, active_drag_session_,
                                                            effect, count);
    (void)session_->dispatch_ok(over_ev);
    if (!alive->load(std::memory_order_acquire)) return NV_DROP_EFFECT_NONE;
    sync_views();
  }
  return next != 0u ? effect : static_cast<uint8_t>(NV_DROP_EFFECT_NONE);
}

void NvWinHost::external_drag_leave() {
  const uint32_t prev = std::exchange(active_drop_node_, 0u);
  const uint32_t sid = std::exchange(active_drag_session_, 0u);
  active_drag_files_.clear();
  active_drag_text_.clear();
  if (syncing_ || prev == 0u) return;
  const NvEvent leave_ev = host::make_external_drag_event(config_.surface_id, prev, host::EventFactory::now_us(),
                                                           NV_DRAG_DROP_EVENT_DRAG_LEAVE, -1.0f, -1.0f, sid,
                                                           NV_DROP_EFFECT_NONE);
  const auto alive = alive_;
  (void)session_->dispatch_ok(leave_ev);
  if (alive->load(std::memory_order_acquire)) sync_views();
}

uint8_t NvWinHost::external_drop(float x, float y, std::span<const std::string> file_paths, std::string_view text) {
  const uint32_t prev = std::exchange(active_drop_node_, 0u);
  const uint32_t sid = active_drag_session_ != 0u ? std::exchange(active_drag_session_, 0u) : ++drag_session_seq_;
  active_drag_files_.clear();
  active_drag_text_.clear();
  if (syncing_) return NV_DROP_EFFECT_NONE;
  const bool has_files = !file_paths.empty();
  const bool has_text = !text.empty();
  uint8_t effect = NV_DROP_EFFECT_NONE;
  uint32_t target = drop_target(x, y, has_files, has_text, has_files, &effect);
  const auto alive = alive_;
  if (prev != 0u && target != prev) {
    const NvEvent leave_ev = host::make_external_drag_event(config_.surface_id, prev, host::EventFactory::now_us(),
                                                             NV_DRAG_DROP_EVENT_DRAG_LEAVE, x, y, sid,
                                                             NV_DROP_EFFECT_NONE);
    (void)session_->dispatch_ok(leave_ev);
    if (!alive->load(std::memory_order_acquire)) return NV_DROP_EFFECT_NONE;
    sync_views();
    if (target != 0u) {
      const WinNodeVisual* tv = tree_.find(target);
      if (tv == nullptr || is_node_disabled(target) ||
          !host::drag_accepts_external_drop(tv->drag_accept, tv->drag_events, has_files, has_text, has_files)) {
        return NV_DROP_EFFECT_NONE;
      }
      effect = host::effective_drop_effect(tv->drop_effect);
    }
  }
  if (target == 0u) return NV_DROP_EFFECT_NONE;
  host::OwnedEvents evs;
  if (!host::push_external_drag_event(evs, config_.surface_id, target, host::EventFactory::now_us(),
                                      NV_DRAG_DROP_EVENT_DROP, x, y, sid, effect, file_paths, text)) {
    return NV_DROP_EFFECT_NONE;
  }
  const bool ok = session_->dispatch_ok(evs.batch());
  if (alive->load(std::memory_order_acquire)) sync_views();
  return ok ? effect : static_cast<uint8_t>(NV_DROP_EFFECT_NONE);
}

uint8_t NvWinHost::cursor_at(float x, float y) const {
  const WinNodeVisual* hit = tree_.hit_test(x, y);
  if (const WinNodeVisual* c = tree_.nearest(hit, [](const WinNodeVisual& v) {
        return v.interaction.cursor != NV_CURSOR_KIND_AUTO;
      })) {
    return c->interaction.cursor;
  }
  return static_cast<uint8_t>(NV_CURSOR_KIND_AUTO);
}


bool NvWinHost::dispatch_focus(uint32_t node_id, bool focused) {
  if (syncing_) return false;
  const auto alive = alive_;
  bool changed = false;
  if (focused) {
    const uint32_t prev = std::exchange(focused_, node_id);
    if (prev != 0u && prev != node_id) {
      if (const WinNodeVisual* pv = tree_.find(prev); pv != nullptr && pv->wants(NV_INTERACTION_EVENT_BLUR)) {
        changed |= dispatch(session_->events().focus(prev, false));
        if (!alive->load(std::memory_order_acquire)) return changed;
      }
    }
  } else if (focused_ == node_id) {
    focused_ = 0u;
  }
  return dispatch(session_->events().focus(node_id, focused)) || changed;
}

// --- Surface -----------------------------------------------------------------------------------

void NvWinHost::set_surface_size(float width, float height, float scale_factor) {
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return;
  config_.width = width;
  config_.height = height;
  config_.scale_factor = positive_or(scale_factor, config_.scale_factor);
  (void)session_->runtime().set_viewport(config_.width, config_.height, config_.scale_factor);
  (void)pump();
}

}  // namespace nv::win
