// Shared C++20 WebView session-table, surface-ownership, POD builders, cancellation tracking,
// and `nv.web_view` table row reader reused across GTK4, Qt 6, and Windows leaves.
#pragma once

#include <nv/webview/WebviewHybridSpec.generated.hpp>
#include <nv/webview/nv_webview_tables.generated.h>
#include <nv/webview/validation.hpp>
#include <nv/webview/proxy.hpp>

#include <nv/host/scene_reader.hpp>
#include <nv/host/surface_sessions.hpp>
#include <nv/host/table_reader.hpp>

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <deque>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <vector>

namespace nv::webview_cxx {

/// Returns an honest all-false `WebViewCapabilities` POD when no native engine is available.
[[nodiscard]] constexpr nv::hybrid::WebViewCapabilities make_unsupported_capabilities() noexcept {
  nv::hybrid::WebViewCapabilities out{};
  out.supported = false;
  out.supportsEvaluateScript = false;
  out.supportsPostMessage = false;
  out.supportsHistoryQuery = false;
  out.supportsLoadHtml = false;
  return out;
}

/// Returns a full-featured `WebViewCapabilities` POD for desktop native engines.
[[nodiscard]] constexpr nv::hybrid::WebViewCapabilities make_supported_capabilities(
    bool eval_script = true, bool post_msg = true, bool history = true,
    bool load_html = true) noexcept {
  nv::hybrid::WebViewCapabilities out{};
  out.supported = true;
  out.supportsEvaluateScript = eval_script;
  out.supportsPostMessage = post_msg;
  out.supportsHistoryQuery = history;
  out.supportsLoadHtml = load_html;
  return out;
}

/// Converts a normalized `[0.0, 1.0]` progress fraction into clamped basis points (`0..=10000`).
[[nodiscard]] inline uint32_t progress_fraction_to_bps(double fraction) noexcept {
  if (!std::isfinite(fraction) || fraction <= 0.0) return 0u;
  if (fraction >= 1.0) return 10000u;
  return static_cast<uint32_t>(std::llround(fraction * 10000.0));
}

/// Validates `WebViewConfig` (URL allowlist, optional user-agent NUL/control rejection, and
/// optional `dataPartition` allowlist) and returns the normalized initial URL string (empty
/// `initialUrl` defaults to `"about:blank"`).
[[nodiscard]] inline std::string validate_config_or_throw(
    const nv::hybrid::WebViewConfig& config, std::optional<Proxy>* proxy = nullptr) {
  if (config.userAgent.has_value()) {
    for (const char ch : *config.userAgent) {
      const auto b = static_cast<unsigned char>(ch);
      if (b < 0x20u || b == 0x7Fu) {
        throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid control byte in user_agent");
      }
    }
  }
  if (config.dataPartition.has_value() && !is_valid_data_partition(*config.dataPartition)) {
    if (!config.ephemeral || !proxy || !(*proxy = Proxy::parse(*config.dataPartition))) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid WebView data_partition");
    }
  }
  if (config.initialUrl.empty()) {
    return "about:blank";
  }
  const auto valid = validate_url(config.initialUrl);
  if (!valid.has_value()) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "disallowed WebView initial_url");
  }
  return std::string(*valid);
}

/// Validates a navigation URL or throws `DirectError(NV_MOD_INVALID_ARG)`.
[[nodiscard]] inline std::string validate_url_or_throw(std::string_view url) {
  const auto valid = validate_url(url);
  if (!valid.has_value()) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "disallowed WebView URL");
  }
  return std::string(*valid);
}

/// Validates an optional `base_url` for `load_html` or throws `DirectError(NV_MOD_INVALID_ARG)`.
[[nodiscard]] inline std::optional<std::string> validate_base_url_or_throw(
    const std::optional<std::string>& base_url) {
  if (!base_url.has_value() || base_url->empty()) return std::nullopt;
  return validate_url_or_throw(*base_url);
}

/// Validates a script message body or throws `DirectError(NV_MOD_INVALID_ARG)`.
inline void validate_message_or_throw(std::string_view message) {
  if (!is_valid_message_body(message)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "WebView message exceeds policy cap");
  }
}

/// Decoded presentation row from `nv.web_view`.
struct WebViewRowState {
  uint32_t session_id = 0u;
  bool scrollable = true;
  std::string initial_url;

  bool operator==(const WebViewRowState&) const = default;
};

/// Reads `nv.web_view` fields for scene node `index` (returns `false` when node lacks the table).
[[nodiscard]] inline bool read_view_row(const nv::host::SceneReader& scene,
                                        const nv::host::TableReader& table,
                                        uint32_t index,
                                        WebViewRowState& out) {
  const auto r = table.row_of_node(index);
  if (!r) return false;
  out.session_id = table.u32(*r, NV_TABLE_WEB_VIEW_SESSION_ID).value_or(0u);
  out.scrollable = table.boolean(*r, NV_TABLE_WEB_VIEW_SCROLLABLE).value_or(true);
  if (const auto sp = table.str(*r, NV_TABLE_WEB_VIEW_INITIAL_URL)) {
    const std::string_view init = scene.text(sp->offset, sp->len).value_or(std::string_view{});
    out.initial_url.assign(init.data(), init.size());
  } else {
    out.initial_url.clear();
  }
  return true;
}

/// `NV_MOD_NOT_FOUND` message of every WebView session lookup.
inline constexpr char kSessionNotFound[] = "WebView session not found";

/// Surface-scoped WebView session registry.
template <class SessionT>
using SessionTable = nv::host::SessionTable<SessionT, kSessionNotFound>;

/// Bounded tracker for in-flight `evaluate_script` callbacks and pre-cancel tombstones.
class EvalCancelTracker final {
 public:
  using Callback = std::function<void(int32_t, std::string)>;
  static constexpr size_t kMaxTombstones = 256u;

  /// Registers a pending eval callback. If already pre-cancelled or shut down, invokes `cb` with
  /// `NV_MOD_CANCELLED` outside the lock and returns `false`.
  [[nodiscard]] bool register_eval(uint64_t request_id, uint32_t session_id, Callback cb) {
    bool rejected = false;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (closed_ || tombstones_.erase(request_id) > 0u) {
        rejected = true;
      } else {
        pending_[request_id] = Entry{session_id, std::move(cb)};
      }
    }
    if (rejected) {
      if (cb) cb(NV_MOD_CANCELLED, {});
      return false;
    }
    return true;
  }

  /// Resolves `request_id` once and invokes its callback outside the lock.
  bool complete(uint64_t request_id, int32_t status, std::string value) {
    Callback cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const auto it = pending_.find(request_id);
      if (it == pending_.end()) return false;
      cb = std::move(it->second.cb);
      pending_.erase(it);
    }
    if (cb) cb(status, std::move(value));
    return true;
  }

  /// Cancels an active `request_id` (invoking its callback with `NV_MOD_CANCELLED`) or records a
  /// bounded tombstone when cancellation races ahead of registration.
  void cancel(uint64_t request_id) {
    Callback cb;
    {
      std::lock_guard<std::mutex> lock(mu_);
      const auto it = pending_.find(request_id);
      if (it != pending_.end()) {
        cb = std::move(it->second.cb);
        pending_.erase(it);
      } else if (!closed_ && tombstones_.insert(request_id).second) {
        tombstone_order_.push_back(request_id);
        if (tombstone_order_.size() > kMaxTombstones) {
          tombstones_.erase(tombstone_order_.front());
          tombstone_order_.pop_front();
        }
      }
    }
    if (cb) cb(NV_MOD_CANCELLED, {});
  }

  /// Cancels all pending evaluations associated with `session_id`.
  void cancel_for_session(uint32_t session_id) {
    std::vector<Callback> cancelled;
    {
      std::lock_guard<std::mutex> lock(mu_);
      for (auto it = pending_.begin(); it != pending_.end();) {
        if (it->second.session_id == session_id) {
          cancelled.push_back(std::move(it->second.cb));
          it = pending_.erase(it);
        } else {
          ++it;
        }
      }
    }
    for (auto& cb : cancelled) {
      if (cb) cb(NV_MOD_CANCELLED, {});
    }
  }

  /// Marks the tracker closed and cancels all remaining pending evaluations.
  void close_all() {
    std::vector<Callback> cancelled;
    {
      std::lock_guard<std::mutex> lock(mu_);
      closed_ = true;
      cancelled.reserve(pending_.size());
      for (auto& [_, e] : pending_) cancelled.push_back(std::move(e.cb));
      pending_.clear();
      tombstones_.clear();
      tombstone_order_.clear();
    }
    for (auto& cb : cancelled) {
      if (cb) cb(NV_MOD_CANCELLED, {});
    }
  }

 private:
  struct Entry {
    uint32_t session_id = 0u;
    Callback cb;
  };
  std::mutex mu_;
  bool closed_ = false;
  std::unordered_map<uint64_t, Entry> pending_;
  std::unordered_set<uint64_t> tombstones_;
  std::deque<uint64_t> tombstone_order_;
};

/// Detaches any currently attached session widget from `container` and clears `session_id_slot`.
template <typename Reg, typename Container, typename DetachFn>
inline void detach_webview_session(
    uint32_t& session_id_slot, const std::shared_ptr<Reg>& registry, Container* container,
    DetachFn&& detach_fn) noexcept {
  if (session_id_slot != 0u && container) detach_fn(registry, session_id_slot, container);
  session_id_slot = 0u;
}

/// Switches `container` to `session_id` (detaching any different prior session first).
template <typename Reg, typename Container, typename AttachFn, typename DetachFn>
[[nodiscard]] inline bool attach_webview_session(
    uint32_t& session_id_slot, const std::shared_ptr<Reg>& registry, Container* container,
    uint32_t session_id, bool scrollable, AttachFn&& attach_fn, DetachFn&& detach_fn) noexcept {
  if (session_id != session_id_slot) detach_webview_session(session_id_slot, registry, container, detach_fn);
  if (session_id == 0u || !container) return false;
  if (attach_fn(registry, session_id, container, scrollable)) {
    session_id_slot = session_id;
    return true;
  }
  return false;
}

}  // namespace nv::webview_cxx
