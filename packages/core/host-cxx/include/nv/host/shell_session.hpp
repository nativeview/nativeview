// Shared C++20 host-shell session launch, app-module attachment, and state restore helpers
// consumed across `windows-shell`, `gtk-shell`, and `qt-shell`.
#pragma once

#include "demo_counter_app.hpp"
#include "hot_reload_session.hpp"
#include "session.hpp"
#include "launch_options.hpp"
#include "runtime_session.hpp"

#include <atomic>
#include <chrono>
#include <functional>
#include <iostream>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <thread>
#include <utility>
#include <vector>

#if defined(NV_STATIC_APP) && NV_STATIC_APP
extern "C" const void* nv_get_interface(uint32_t interface_id);
#endif

#define NV_HOST_SHELL_SESSION_TX_HOOKS 1

namespace nv::host {

using LaunchInterfaceOverrideFn = NvGetInterfaceFn (*)(void);
using LaunchInterfaceCommitFn = bool (*)(void);
using LaunchInterfaceAbortFn = void (*)(void);

inline std::atomic<LaunchInterfaceOverrideFn>& launch_interface_override_slot() noexcept {
  static std::atomic<LaunchInterfaceOverrideFn> fn{nullptr};
  return fn;
}

inline std::atomic<LaunchInterfaceCommitFn>& launch_interface_commit_slot() noexcept {
  static std::atomic<LaunchInterfaceCommitFn> fn{nullptr};
  return fn;
}

inline std::atomic<LaunchInterfaceAbortFn>& launch_interface_abort_slot() noexcept {
  static std::atomic<LaunchInterfaceAbortFn> fn{nullptr};
  return fn;
}

inline void set_launch_interface_override(LaunchInterfaceOverrideFn fn) noexcept {
  launch_interface_override_slot().store(fn, std::memory_order_release);
}

inline void set_launch_interface_tx_hooks(
    LaunchInterfaceCommitFn commit, LaunchInterfaceAbortFn abort) noexcept {
  launch_interface_commit_slot().store(commit, std::memory_order_release);
  launch_interface_abort_slot().store(abort, std::memory_order_release);
}

[[nodiscard]] inline std::optional<AppModule> load_launch_module(
    const NvRuntimeApi* api, const LaunchOptions& o, std::string_view tag) {
  if (!o.pair_uri.empty()) return std::nullopt;
  if (auto* fn = launch_interface_override_slot().load(std::memory_order_acquire)) {
    if (NvGetInterfaceFn iface = fn()) {
      auto* commit = launch_interface_commit_slot().load(std::memory_order_acquire);
      auto* abort = launch_interface_abort_slot().load(std::memory_order_acquire);
      if (auto mod = AppModule::from_interface(api, iface); mod.has_value() && mod->valid()) {
        if (!commit || commit()) return mod;
      }
      if (abort) abort();
      std::cerr << "[" << tag << "] launch interface override failed; falling back to bundled app\n";
    }
  }
  if (!o.dylib_path.empty()) {
    if (auto mod = AppModule::load(api, o.dylib_path); mod.has_value() && mod->valid()) return mod;
    std::cerr << "[" << tag << "] loading '" << o.dylib_path << "' failed\n";
    return std::nullopt;
  }
#if defined(NV_STATIC_APP) && NV_STATIC_APP
  return AppModule::from_interface(api, &nv_get_interface);
#else
  return AppModule::from_interface(api, &demo::CounterApp::get_interface);
#endif
}

/// Attaches the requested app source (paired, shared `AppModule`, or built-in demo) to `host`.
/// Never double-loads `--dylib` when `load_launch_module` already failed.
template <class HostLike>
inline bool attach_launch_app(
    HostLike& host, const LaunchOptions& o, const std::optional<AppModule>& shared_mod,
    std::string_view tag, std::string_view surface_key = {}, std::span<const uint8_t> props = {}) {
  if (!o.pair_uri.empty()) {
    std::string err;
    if (host.connect_paired(o.pair_uri, o.pair_token, &err)) return true;
    std::cerr << "[" << tag << "] pairing with '" << o.pair_uri << "' failed: " << err << "\n";
    return false;
  }
  if (shared_mod.has_value() && shared_mod->valid()) {
    ModuleError code = ModuleError::None;
    std::string err;
    if (host.attach_shared_module(shared_mod->handle(), surface_key, props, &code, &err)) return true;
    std::cerr << "[" << tag << "] attaching shared module failed (" << static_cast<int>(code) << "): " << err << "\n";
    return false;
  }
  if (!o.dylib_path.empty()) return false;
#if defined(NV_STATIC_APP) && NV_STATIC_APP
  return host.attach_interface(&nv_get_interface);
#else
  return host.attach_interface(&demo::CounterApp::get_interface);
#endif
}

/// Forwards `o.props` (`--prop`, `--demo`, `--theme`, `--chrome`) into the attached app via
/// `host.apply_props(...)` (or `host.session().set_props(...)`).
template <class HostLike>
inline bool apply_launch_props(HostLike& host, const LaunchOptions& o, std::string_view tag) {
  if (o.props.empty() || !o.pair_uri.empty()) return true;
  std::vector<NvMapEntry> entries;
  entries.reserve(o.props.size());
  for (const auto& [k, v] : o.props) {
    NvMapEntry e{};
    e.key = NvStrSlice{reinterpret_cast<const uint8_t*>(k.data()), k.size()};
    e.value.tag = NV_VAL_STR;
    e.value.data.str_val = NvStrSlice{reinterpret_cast<const uint8_t*>(v.data()), v.size()};
    entries.push_back(e);
  }
  const std::span<const NvMapEntry> span(entries.data(), entries.size());
  const bool ok = [&]() {
    if constexpr (requires { host.apply_props(span); }) return host.apply_props(span);
    else return host.session().set_props(span);
  }();
  if (!ok) std::cerr << "[" << tag << "] app rejected launch props\n";
  return ok;
}

/// Applies post-load state clear or restore on `host` according to `LaunchOptions`.
template <class HostLike>
inline void apply_launch_state(HostLike& host, LaunchOptions& o, bool loaded, std::string_view tag) {
  switch (state_action_after_load(o, loaded)) {
    case StateAction::Clear:
      if (!host.clear_state(o.state_path))
        std::cerr << "[" << tag << "] clearing " << o.state_path << " failed: " << host.last_error() << "\n";
      break;
    case StateAction::Restore:
      if (host.restore_state(o.state_path, o.schema_version))
        std::cerr << "[" << tag << "] restored app state from " << o.state_path << "\n";
      break;
    case StateAction::None: break;
  }
}

/// Bounded pump wait until a paired host receives its initial scene (up to `timeout_ms`).
template <class HostLike>
inline void pump_until_paired_ready(HostLike& host, bool pairing_requested, uint32_t timeout_ms = 2000u) {
  if (!pairing_requested) return;
  const auto has_views = [&host]() -> bool {
    if constexpr (requires { host.view_count(); }) return host.view_count() > 0u;
    else { const auto s = host.session().runtime().acquire_scene(); return s.has_value() && !s->reader().rows().empty(); }
  };
  const auto deadline = std::chrono::steady_clock::now() + std::chrono::milliseconds(timeout_ms);
  while (!has_views() && std::chrono::steady_clock::now() < deadline) {
    std::this_thread::sleep_for(std::chrono::milliseconds(10));
    (void)host.pump();
  }
}

/// Shared Tier-1 (`apply_hot_patch`) + Tier-2 (`AppModule::reload(path, true)` + `pump()`)
/// callbacks for native desktop shells (`windows-shell`, `gtk-shell`, `qt-shell`).
template <class GetIdsFn, class GetHostFn, class AfterReloadFn>
[[nodiscard]] inline HotReloadCallbacks make_shell_hot_reload_callbacks(
    std::optional<AppModule>& shared_mod, std::function<void()> on_wake, GetIdsFn get_surface_ids,
    GetHostFn get_host, AfterReloadFn after_reload) {
  HotReloadCallbacks cbs;
  cbs.on_wake = std::move(on_wake);
  cbs.apply_tier1 = [get_surface_ids, get_host](uint64_t, std::span<const uint8_t> raw) -> HotReloadApplyResult {
    bool applied = false;
    for (const uint32_t sid : get_surface_ids())
      if (auto* h = get_host(sid); h != nullptr && h->apply_hot_patch(raw)) applied = true;
    return {true, applied, ""};
  };
  cbs.reload_tier2 = [&shared_mod, get_surface_ids, get_host, after_reload](
      uint64_t, std::string_view path, uint64_t, std::span<const uint8_t> place_remap) -> HotReloadApplyResult {
    if (!shared_mod.has_value() || !shared_mod->valid()) return {false, false, "no shared app module loaded"};
    if (shared_mod->reload(path, true, place_remap) != NV_RUNTIME_OK) return {false, false, "shared module reload failed"};
    for (const uint32_t sid : get_surface_ids()) {
      if (auto* h = get_host(sid); h != nullptr) (void)h->pump();
      after_reload(sid);
    }
    return {true, true, ""};
  };
  return cbs;
}

}  // namespace nv::host
