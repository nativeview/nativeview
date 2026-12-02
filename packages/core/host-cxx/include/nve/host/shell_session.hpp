// Shared C++20 host-shell session launch, app-module attachment, and state restore helpers
// consumed across `windows-shell`, `gtk-shell`, and `qt-shell`.
#pragma once

#include "demo_counter_app.hpp"
#include "host_session.hpp"
#include "launch_options.hpp"
#include "runtime_session.hpp"

#include <iostream>
#include <optional>
#include <span>
#include <string>
#include <string_view>

namespace nve::host {

/// Loads the shared `AppModule` (from `--dylib` or built-in `CounterApp`) when not pairing.
[[nodiscard]] inline std::optional<AppModule> load_launch_module(
    const NveRuntimeApi* api, const LaunchOptions& o, std::string_view tag) {
  if (!o.pair_uri.empty()) return std::nullopt;
  if (!o.dylib_path.empty()) {
    if (auto mod = AppModule::load(api, o.dylib_path); mod.has_value() && mod->valid()) return mod;
    std::cerr << "[" << tag << "] loading '" << o.dylib_path << "' failed\n";
    return std::nullopt;
  }
  return AppModule::from_interface(api, &demo::CounterApp::get_interface);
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
  return host.attach_interface(&demo::CounterApp::get_interface);
}

/// Applies post-load state clear or restore on `host` according to `LaunchOptions`.
template <class HostLike>
inline void apply_launch_state(HostLike& host, LaunchOptions& o, bool loaded, std::string_view tag) {
  switch (state_action_after_load(o, loaded)) {
    case StateAction::Clear:
      if (!host.clear_state(o.state_path)) {
        std::cerr << "[" << tag << "] clearing " << o.state_path << " failed: " << host.last_error() << "\n";
      }
      break;
    case StateAction::Restore:
      if (host.restore_state(o.state_path, o.schema_version)) {
        std::cerr << "[" << tag << "] restored app state from " << o.state_path << "\n";
      }
      break;
    case StateAction::None:
      break;
  }
}

}  // namespace nve::host
