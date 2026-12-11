// Shared C++20 WebView session-table, surface-ownership, POD builders, cancellation tracking,
// and `nv.web_view` table row reader reused across GTK4, Qt 6, and Windows leaves.
#pragma once

#include <nv/webview/WebviewHybridSpec.generated.hpp>
#include <nv/webview/nv_webview_tables.generated.h>
#include <nv/webview/validation.hpp>

#include <nv/host/scene_reader.hpp>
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

/// Returns `true` when `caller` is authorized to access a session owned by `owner`.
/// Surface token `{0, 0}` acts as an unscoped/wildcard token (matching Apple & Rust `MemoryWebView`).
[[nodiscard]] constexpr bool surface_matches(NvSurfaceToken owner, NvSurfaceToken caller) noexcept {
  if (caller.surface_id == 0u || owner.surface_id == 0u) return true;
  return owner.surface_id == caller.surface_id && owner.reload_gen == caller.reload_gen;
}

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
[[nodiscard]] inline std::string validate_config_or_throw(const nv::hybrid::WebViewConfig& config) {
  if (config.userAgent.has_value()) {
    for (const char ch : *config.userAgent) {
      const auto b = static_cast<unsigned char>(ch);
      if (b < 0x20u || b == 0x7Fu) {
        throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid control byte in user_agent");
      }
    }
  }
  if (config.dataPartition.has_value() && !is_valid_data_partition(*config.dataPartition)) {
    throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid WebView data_partition");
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

/// Thread-safe surface-scoped session registry mapping non-zero `session_id` -> `std::shared_ptr<SessionT>`.
///
/// `SessionT` must expose `uint32_t session_id` and `NvSurfaceToken owner`.
template <class SessionT>
class SessionTable final {
 public:
  uint32_t insert(NvSurfaceToken owner, std::shared_ptr<SessionT> session) {
    std::lock_guard<std::mutex> lock(mu_);
    uint32_t id = next_id_++;
    if (id == 0u) id = next_id_++;
    while (sessions_.find(id) != sessions_.end()) {
      id = next_id_++;
      if (id == 0u) id = next_id_++;
    }
    session->session_id = id;
    session->owner = owner;
    sessions_.emplace(id, std::move(session));
    return id;
  }

  [[nodiscard]] std::shared_ptr<SessionT> find_any(uint32_t session_id) const {
    if (session_id == 0u) return nullptr;
    std::lock_guard<std::mutex> lock(mu_);
    const auto it = sessions_.find(session_id);
    return it != sessions_.end() ? it->second : nullptr;
  }

  [[nodiscard]] std::shared_ptr<SessionT> find_for_surface(NvSurfaceToken caller,
                                                           uint32_t session_id) const {
    auto s = find_any(session_id);
    if (!s || !surface_matches(s->owner, caller)) return nullptr;
    return s;
  }

  [[nodiscard]] std::shared_ptr<SessionT> take_for_surface(NvSurfaceToken caller,
                                                           uint32_t session_id) {
    if (session_id == 0u) return nullptr;
    std::lock_guard<std::mutex> lock(mu_);
    const auto it = sessions_.find(session_id);
    if (it == sessions_.end() || !surface_matches(it->second->owner, caller)) return nullptr;
    auto out = std::move(it->second);
    sessions_.erase(it);
    return out;
  }

  [[nodiscard]] std::vector<std::shared_ptr<SessionT>> take_by_surface(NvSurfaceToken surface) {
    std::vector<std::shared_ptr<SessionT>> removed;
    if (surface.surface_id == 0u) return removed;
    std::lock_guard<std::mutex> lock(mu_);
    for (auto it = sessions_.begin(); it != sessions_.end();) {
      if (it->second->owner.surface_id == surface.surface_id &&
          it->second->owner.reload_gen == surface.reload_gen) {
        removed.push_back(std::move(it->second));
        it = sessions_.erase(it);
      } else {
        ++it;
      }
    }
    return removed;
  }

  [[nodiscard]] std::vector<std::shared_ptr<SessionT>> take_all() {
    std::vector<std::shared_ptr<SessionT>> removed;
    std::lock_guard<std::mutex> lock(mu_);
    removed.reserve(sessions_.size());
    for (auto& [_, s] : sessions_) removed.push_back(std::move(s));
    sessions_.clear();
    return removed;
  }

  [[nodiscard]] size_t count() const noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    return sessions_.size();
  }

 private:
  mutable std::mutex mu_;
  uint32_t next_id_ = 1u;
  std::unordered_map<uint32_t, std::shared_ptr<SessionT>> sessions_;
};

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

}  // namespace nv::webview_cxx
