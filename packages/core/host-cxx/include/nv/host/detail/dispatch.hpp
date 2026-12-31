// Shared host dispatch, viewport, scroll, overlay-focus, and bundle-registration helpers for
// desktop C++ backends (GTK, Qt, Windows).
#pragma once

#include <array>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include "../drag_events.hpp"
#include "../focus_press.hpp"
#include "../keyboard_reveal.hpp"
#include "../scrollbar.hpp"
#include "../session.hpp"
#include "../top_layer_scene.hpp"

namespace nv::host {

/// Friend accessor allowing desktop hosts (`NvGtkHost`, `QtHost`, `NvWinHost`) to share guarded
/// event dispatch, scroll dispatch/drain, external drag dispatch, and overlay focus settlement
/// without duplicating synchronization/liveness boilerplate.
struct HostDispatchAccess {
  template <typename Host>
  static void sync_host(Host& host) {
    if constexpr (requires { host.sync_views(); }) host.sync_views();
    else (void)host.sync();
  }

  template <typename Host, typename Fn>
  static auto run_synced(Host& host, Fn&& fn) -> decltype(fn(*host.session_)) {
    if (host.syncing_) return {};
    const auto alive = host.alive_;
    const auto session = host.session_;
    if (!session) return {};
    const auto result = fn(*session);
    if (!alive || alive->load(std::memory_order_acquire)) sync_host(host);
    return result;
  }

  template <typename Host, typename Fn>
  [[nodiscard]] static bool run_synced_disposition(
      Host& host, bool blocked, uint32_t* out_disposition, Fn&& fn) {
    const auto session = host.session_;
    if (host.syncing_ || blocked || !session) {
      if (out_disposition != nullptr) *out_disposition = NV_INPUT_DISPOSITION_PASS_THROUGH;
      return false;
    }
    const auto alive = host.alive_;
    const bool changed = fn(*session);
    if (!alive || alive->load(std::memory_order_acquire)) sync_host(host);
    return changed;
  }

  template <typename Host>
  [[nodiscard]] static bool dispatch_event(Host& host, const NvEvent& ev) {
    return run_synced(host, [&](HostSession& s) { return s.dispatch(ev); });
  }

  template <typename Host>
  [[nodiscard]] static bool dispatch_custom(
      Host& host, uint32_t node_id, std::string_view name,
      std::span<const uint8_t> data, uint32_t flags) {
    if (node_id == 0u || name.empty()) return false;
    return run_synced(host, [&](HostSession& s) { return s.dispatch_custom(node_id, name, data, flags); });
  }

  template <typename Host>
  [[nodiscard]] static bool dispatch_table_event_text(
      Host& host, uint64_t table, uint32_t node_id, uint32_t event_id,
      std::string_view text, uint32_t flags, std::array<uint32_t, 6> words) {
    return run_synced(host, [&](HostSession& s) {
      return s.dispatch_table_event_text(table, node_id, event_id, text, flags, words);
    });
  }

  template <typename Host>
  [[nodiscard]] static bool dispatch_key_ex(
      Host& host, uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code,
      uint32_t flags, uint32_t key_code, uint32_t* out_disposition, bool require_node = false) {
    return run_synced_disposition(host, require_node && node_id == 0u, out_disposition, [&](HostSession& s) {
      return s.dispatch_key_ex(node_id, kind, key, code, flags, key_code, out_disposition);
    });
  }

  template <typename Host>
  [[nodiscard]] static bool dispatch_paste_ex(
      Host& host, uint32_t node_id, std::optional<std::string_view> text,
      std::optional<std::string_view> html, std::span<const PasteFileSpan> files,
      bool truncated, uint32_t flags, uint32_t* out_disposition, bool require_node = true) {
    return run_synced_disposition(host, require_node && node_id == 0u, out_disposition, [&](HostSession& s) {
      return s.dispatch_paste_ex(node_id, text, html, files, truncated, flags, out_disposition);
    });
  }

  template <typename Host>
  [[nodiscard]] static bool dispatch_table_event(
      Host& host, uint64_t table, uint32_t node_id, uint32_t event_id,
      uint32_t flags, std::array<uint32_t, 6> words) {
    return run_synced(host, [&](HostSession& s) {
      return s.dispatch_table_event(table, node_id, event_id, flags, words);
    });
  }

  template <typename Host>
  [[nodiscard]] static bool dispatch_ok(
      Host& host, uint64_t table, uint32_t node_id, uint32_t event_id,
      uint32_t flags, std::array<uint32_t, 6> words) {
    return run_synced(host, [&](HostSession& s) {
      return s.dispatch_table_event_ok(table, node_id, event_id, flags, words);
    });
  }

  template <typename Host>
  [[nodiscard]] static bool dispatch_scroll(
      Host& host, uint32_t node_id, float offset_x, float offset_y,
      float content_width, float content_height) {
    if (node_id == 0u || !std::isfinite(offset_x) || !std::isfinite(offset_y)) return false;
    if (host.syncing_) {
      host.pending_scrolls_.push(PendingScroll{node_id, offset_x, offset_y, content_width, content_height});
      return true;
    }
    const auto session = host.session_;
    if (!session) return false;
    (void)session->runtime().scroll_to(node_id, offset_x, offset_y);
    return host.dispatch(session->events().scroll(node_id, offset_x, offset_y, content_width, content_height));
  }

  template <typename Host, typename DispatchItemFn>
  static void drain_pending_scrolls(Host& host, DispatchItemFn&& dispatch_item) {
    if (host.draining_pending_scrolls_ || host.pending_scrolls_.empty()) return;
    host.draining_pending_scrolls_ = true;
    const auto alive = host.alive_;
    for (int drain = 0; drain < PendingScrollQueue::kMaxDrains && !host.pending_scrolls_.empty(); ++drain) {
      host.pending_scrolls_.take_into(host.pending_scroll_scratch_);
      for (const PendingScroll& s : host.pending_scroll_scratch_) {
        if (!alive->load(std::memory_order_acquire)) return;
        dispatch_item(s);
        if (!alive->load(std::memory_order_acquire)) return;
      }
    }
    if (!alive->load(std::memory_order_acquire)) return;
    host.pending_scrolls_.clear();
    host.draining_pending_scrolls_ = false;
  }

  template <typename Host>
  [[nodiscard]] static bool dispatch_external_drag(
      Host& host, uint32_t node_id, NvDragDropEvent kind, float x, float y, uint32_t session_id,
      uint8_t drop_effect, std::span<const std::string> file_paths, std::string_view text) {
    if (node_id == 0u) return false;
    return run_synced(host, [&](HostSession& s) {
      return dispatch_external_drag_event(
          s, host.config_.surface_id, node_id, EventFactory::now_us(), kind, x, y, session_id,
          drop_effect, file_paths, text);
    });
  }

  template <typename Host>
  static void settle_overlay_focus(Host& host, const uint32_t& focused_id) {
    nv::host::settle_overlay_focus(
        host.alive_, host.session_->runtime(), host.modal_focus_,
        [&] { return focused_id; },
        [&](uint32_t node) { (void)host.set_focused_node(node); },
        [&] { (void)host.step_tab_focus(false); });
  }

  /// Lets the app have `sample` (`send`) and moves the focus if it is the press that does (`nv::host::dispatch_focus_press`).
  template <typename Host, typename Send>
  static uint32_t dispatch_focus_press(Host& host, const uint32_t& focused_id, const FocusPress::Sample& sample, Send&& send) {
    return nv::host::dispatch_focus_press(
        host.focus_press_, sample, host.session_->runtime(), host.alive_,
        [&] { return focused_id; },
        [&](uint32_t node) {
          const auto alive = host.alive_;
          const uint32_t before = focused_id;
          (void)host.set_focused_node(node);
          // Not every host has something that takes the focus for each node, such as a link in a text. The edit ends anyway.
          if (alive->load(std::memory_order_acquire) && node != 0u && focused_id == before) (void)host.set_focused_node(0u);
        },
        std::forward<Send>(send));
  }

  template <typename Host, typename RevealFn, typename RestoreFn>
  [[nodiscard]] static bool push_keyboard_insets(
      Host& host, float height, uint16_t duration_ms, uint16_t flags,
      RevealFn&& on_visible, RestoreFn&& on_hidden) {
    const auto session = host.session_;
    if (!session) return false;
    const auto alive = host.alive_;
    if (!nv::host::push_keyboard_insets(*session, alive, host.keyboard_insets_, height, duration_ms, flags)) {
      return false;
    }
    if (alive && !alive->load(std::memory_order_acquire)) return true;
    if (!host.syncing_) (void)host.pump();
    if (alive && !alive->load(std::memory_order_acquire)) return true;
    if (host.keyboard_insets_.visible()) on_visible();
    else on_hidden();
    return true;
  }
};

/// Validates `(width, height, scale_factor)`, updates `config`, runs `before_viewport()`, pushes
/// the viewport to `session.runtime()`, and pumps.
template <typename Config, typename PumpFn, typename BeforeViewportFn>
inline bool update_surface_viewport(
    Config& config, HostSession& session, float width, float height, float scale_factor,
    PumpFn&& pump_fn, bool skip_unchanged, BeforeViewportFn&& before_viewport) {
  if (!std::isfinite(width) || !std::isfinite(height) || width <= 0.0f || height <= 0.0f) return false;
  const float scale = (std::isfinite(scale_factor) && scale_factor > 0.0f) ? scale_factor : config.scale_factor;
  if (skip_unchanged && width == config.width && height == config.height && scale == config.scale_factor) {
    return false;
  }
  config.width = width;
  config.height = height;
  config.scale_factor = scale;
  before_viewport();
  (void)session.runtime().set_viewport(config.width, config.height, config.scale_factor);
  (void)pump_fn();
  return true;
}

template <typename Config, typename PumpFn>
inline bool update_surface_viewport(
    Config& config, HostSession& session, float width, float height, float scale_factor,
    PumpFn&& pump_fn, bool skip_unchanged = false) {
  return update_surface_viewport(config, session, width, height, scale_factor, std::forward<PumpFn>(pump_fn),
                                 skip_unchanged, []() noexcept {});
}

/// Registers every component bundle in `bundles` on `owner`, returning `true` if any succeeded.
template <typename Owner, typename Bundle>
inline bool register_component_bundles(Owner& owner, std::vector<Bundle> bundles) {
  bool ok = false;
  for (auto& b : bundles) ok = owner.register_component(std::move(b)) || ok;
  return ok;
}

}  // namespace nv::host
