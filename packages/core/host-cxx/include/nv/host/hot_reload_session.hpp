// NV host runtime: 2-tier hot-reload WebSocket session client (`nv::host::HotReloadClient`).
//
// Wraps `BinaryWsClient` + `nv_hot_patch.generated.hpp` with coalesced UI-thread wake marshaling:
// - Automatically sends `ClientHello(client_kind, bundle_hash, reloaded_generation)` on open/reconnect.
// - Coalesces incoming WS bursts into a single `on_wake` post until `drain_on_main_thread()` runs.
// - Dispatches `SourceEdits` (Tier-1, raw wire bytes), `DylibReload` (Tier-2), and `DevStatus`.
// - Measures `steady_clock` apply+render latency and sends `ReloadAck` AFTER surfaces re-render.
#pragma once

#include <atomic>
#include <chrono>
#include <cstdint>
#include <filesystem>
#include <functional>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <variant>
#include <vector>

#include "../generated/nv_hot_patch.generated.hpp"
#include "binary_ws_client.hpp"

namespace nv::host {

struct HotReloadApplyResult {
  bool ok = true;
  bool applied = false;
  std::string detail;
};

struct HotReloadCallbacks {
  /// Posted from the WS worker thread (coalesced) to schedule `drain_on_main_thread()` on UI thread.
  std::function<void()> on_wake;
  /// UI thread: apply raw `NV_HOT_PATCH` Tier-1 frame bytes across active surfaces.
  std::function<HotReloadApplyResult(uint64_t generation, std::span<const uint8_t> raw_frame)> apply_tier1;
  /// UI thread: hot-reload Tier-2 app cdylib (preserving state with optional place remap) and re-render active surfaces.
  std::function<HotReloadApplyResult(uint64_t generation, std::string_view dylib_path, uint64_t build_ms, std::span<const uint8_t> place_remap)> reload_tier2;
  /// UI thread (optional): diagnostic status banner from `nv dev`.
  std::function<void(std::string_view message, uint64_t latency_ms)> on_status;
};

/// Resolves a relative `DylibReload` path against the process working directory when needed.
[[nodiscard]] inline std::string resolve_hot_reload_dylib_path(std::string_view raw_path) {
  std::error_code ec;
  const std::filesystem::path p(raw_path);
  if (p.is_absolute() || std::filesystem::exists(p, ec)) return std::string(raw_path);
  const std::filesystem::path cwd = std::filesystem::current_path(ec);
  if (!ec) {
    const std::filesystem::path candidate = cwd / p;
    if (std::filesystem::exists(candidate, ec)) return candidate.string();
  }
  return std::string(raw_path);
}

class HotReloadClient {
 public:
  HotReloadClient(std::string ws_url, std::string client_kind, HotReloadCallbacks callbacks,
                  std::string bundle_hash = {})
      : client_kind_(std::move(client_kind)),
        bundle_hash_(std::move(bundle_hash)),
        callbacks_(std::move(callbacks)),
        ws_(make_ws_config(std::move(ws_url))) {}

  ~HotReloadClient() { stop(); }
  HotReloadClient(const HotReloadClient&) = delete;
  HotReloadClient& operator=(const HotReloadClient&) = delete;

  /// Stops the background WebSocket client cleanly (<1 ms); safe to call multiple times.
  void stop() { ws_.stop(); }

  [[nodiscard]] bool valid_url() const noexcept { return ws_.valid_url(); }
  [[nodiscard]] bool is_connected() const noexcept { return ws_.is_connected(); }
  [[nodiscard]] uint64_t reloaded_generation() const noexcept {
    return reloaded_generation_.load(std::memory_order_acquire);
  }

  /// Drains all queued `NV_HOT_PATCH` frames on the UI thread, invoking callbacks and sending
  /// `ReloadAck` with measured apply+render latency. Returns number of handled frames.
  size_t drain_on_main_thread() {
    size_t handled = 0u;
    for (;;) {
      wake_scheduled_.store(false, std::memory_order_release);
      std::vector<std::vector<uint8_t>> batch = ws_.try_drain();
      if (batch.empty()) break;
      for (const std::vector<uint8_t>& raw : batch) {
        if (handle_frame(raw)) ++handled;
      }
    }
    return handled;
  }

 private:
  BinaryWsConfig make_ws_config(std::string ws_url) {
    BinaryWsConfig cfg;
    cfg.url = std::move(ws_url);
    cfg.on_wake = [this]() {
      if (!wake_scheduled_.exchange(true, std::memory_order_acq_rel)) {
        if (callbacks_.on_wake) callbacks_.on_wake();
      }
    };
    cfg.on_connect = [this]() {
      return encode_client_hello(client_kind_, bundle_hash_,
                                 reloaded_generation_.load(std::memory_order_acquire));
    };
    return cfg;
  }

  static uint64_t elapsed_ms_since(std::chrono::steady_clock::time_point t0) noexcept {
    const auto dt = std::chrono::duration_cast<std::chrono::milliseconds>(
                        std::chrono::steady_clock::now() - t0)
                        .count();
    return dt > 0 ? static_cast<uint64_t>(dt) : 0u;
  }

  // Hands a message to the app, which reads it itself, and acknowledges it. `nv dev` builds when the
  // app refuses it.
  bool apply_in_app(uint64_t generation, std::span<const uint8_t> raw) {
    const auto t0 = std::chrono::steady_clock::now();
    HotReloadApplyResult res{false, false, "tier-1 handler not configured"};
    if (callbacks_.apply_tier1) res = callbacks_.apply_tier1(generation, raw);
    if (res.ok && !res.applied) {
      res = {false, false, "the app cannot show an edit of its source without a build"};
    }
    (void)ws_.send_binary(
        encode_reload_ack(generation, res.ok, res.applied, elapsed_ms_since(t0), res.detail));
    return true;
  }

  bool handle_frame(std::span<const uint8_t> raw) {
    // C++ shells serve no DevTools: drop those frames before their payload is copied.
    const std::optional<HotPatchKind> kind = peek_hot_patch_kind(raw);
    if (!kind || *kind == HotPatchKind::DebugRequest || *kind == HotPatchKind::DebugResponse) {
      return false;
    }
    HotPatchMsg msg;
    if (!decode_hot_patch(raw, msg)) return false;
    if (const auto* se = std::get_if<SourceEditsMsg>(&msg)) return apply_in_app(se->generation, raw);
    if (const auto* dr = std::get_if<DylibReloadMsg>(&msg)) {
      const auto t0 = std::chrono::steady_clock::now();
      const std::string resolved = resolve_hot_reload_dylib_path(dr->dylib_path);
      HotReloadApplyResult res{false, false, "tier-2 handler not configured"};
      const uint64_t rg = reloaded_generation_.load(std::memory_order_acquire);
      // Fail-safe generation gate: a cold-booted or late-connecting host starts at generation 1
      // and skips remap on a mismatched base rather than risking wrong-base corruption, then
      // advances `reloaded_generation_` on success so subsequent reloads match.
      const std::span<const uint8_t> remap = (dr->base_generation != 0u && (rg == 0u ? 1u : rg) == dr->base_generation) ? std::span<const uint8_t>(dr->place_remap) : std::span<const uint8_t>{};
      if (callbacks_.reload_tier2) res = callbacks_.reload_tier2(dr->generation, resolved, dr->build_ms, remap);
      if (res.ok) reloaded_generation_.store(dr->generation, std::memory_order_release);
      (void)ws_.send_binary(
          encode_reload_ack(dr->generation, res.ok, res.applied, elapsed_ms_since(t0), res.detail));
      return true;
    }
    if (const auto* ds = std::get_if<DevStatusMsg>(&msg)) {
      if (callbacks_.on_status) callbacks_.on_status(ds->message, ds->latency_ms);
      return true;
    }
    return false;
  }

  std::string client_kind_;
  std::string bundle_hash_;
  std::atomic<uint64_t> reloaded_generation_{0u};
  std::atomic<bool> wake_scheduled_{false};
  HotReloadCallbacks callbacks_;
  BinaryWsClient ws_;
};

}  // namespace nv::host
