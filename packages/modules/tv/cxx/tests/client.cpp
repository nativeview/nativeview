// Verifies `nv::hybrid::TvClient` over `nv::host::RuntimeRouterTransport` backed by the
// shared `libnv_runtime` and dynamically loaded `libnativeview_tv` (auto-registered on load).

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/tv/TvHybridSpec.generated.hpp>

#include <cmath>
#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

#if defined(_WIN32)
#include <windows.h>
#else
#include <dlfcn.h>
#endif

namespace {

void require(bool cond, const char* msg) {
  if (!cond) {
    std::cerr << "FAIL: " << msg << "\n";
    std::abort();
  }
}

bool near(float a, float b) { return std::fabs(a - b) < 1e-3f; }

std::filesystem::path find_repo_root() {
  std::error_code ec;
  auto cur = std::filesystem::current_path(ec);
  while (!cur.empty() && cur.has_parent_path()) {
    if (std::filesystem::is_regular_file(cur / "Cargo.lock", ec)) return cur;
    auto parent = cur.parent_path();
    if (parent == cur) break;
    cur = parent;
  }
  auto src = std::filesystem::path(__FILE__).parent_path();
  for (int i = 0; i < 6 && !src.empty(); ++i) {
    if (std::filesystem::is_regular_file(src / "Cargo.lock", ec)) return src;
    src = src.parent_path();
  }
  return {};
}

std::string dylib_name(const char* stem) {
#if defined(_WIN32)
  return std::string(stem) + ".dll";
#elif defined(__APPLE__)
  return std::string("lib") + stem + ".dylib";
#else
  return std::string("lib") + stem + ".so";
#endif
}

std::string resolve_lib(const char* env_var, const char* stem) {
  if (const char* v = std::getenv(env_var); v != nullptr && v[0] != '\0') {
    return std::string(v);
  }
  const auto root = find_repo_root();
  if (root.empty()) return {};
  const auto candidate = root / "target" / "debug" / dylib_name(stem);
  std::error_code ec;
  if (std::filesystem::is_regular_file(candidate, ec)) return candidate.string();
  return {};
}

nv::hybrid::SpatialFocusNode make_node(uint32_t id, float x, float y, uint32_t group = 0) {
  return nv::hybrid::SpatialFocusNode{
      id,
      nv::hybrid::SpatialRect{x, y, 200.0f, 120.0f},
      group,
      false,
      false,
      0u,
      0u,
      0u,
      0u,
  };
}

}  // namespace

int main() {
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", "nv_runtime");
  const std::string mod_path = resolve_lib("NV_TV_DYLIB", "nativeview_tv");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: build `cargo xtask module build tv` to run live C++ TvClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_lib = LoadLibraryA(rt_path.c_str());
  require(rt_lib != nullptr, "LoadLibrary(nv_runtime)");
  auto get_iface = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_lib, "nv_runtime_get_interface"));
  HMODULE mod_lib = LoadLibraryA(mod_path.c_str());
  require(mod_lib != nullptr, "LoadLibrary(nativeview_tv)");
  auto unreg_fn = reinterpret_cast<UnregisterFn>(GetProcAddress(mod_lib, "nv_mod_tv_unregister_runtime"));
#else
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_lib != nullptr, dlerror());
  auto get_iface = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_lib != nullptr, dlerror());
  auto unreg_fn = reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_tv_unregister_runtime"));
#endif
  require(get_iface != nullptr, "resolve nv_runtime_get_interface");
  const NvRuntimeApi* api = get_iface(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION)");

  {
    auto session = nv::host::RuntimeSession::create(
        api, nv::host::RuntimeSession::default_config(1u, 960.0f, 540.0f, 2.0f));
    require(session.has_value(), "RuntimeSession::create");
    auto transport = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
    nv::hybrid::TvClient client(transport);
    require(client.clear().has_value(), "clear()");

    // 1. Spatial navigation + EXT-5 FocusOutcome (Moved, Blocked, Throttled, Action)
    std::vector<nv::hybrid::SpatialFocusNode> nodes{
        make_node(1u, 0.0f, 0.0f, 10u),
        make_node(2u, 240.0f, 0.0f, 20u),
        make_node(3u, 240.0f, 160.0f, 20u),
    };
    require(client.register_nodes(nodes).has_value(), "register_nodes");
    auto ok_focus = client.set_focus(1u);
    require(ok_focus.has_value() && *ok_focus, "set_focus(1)");

    auto moved = client.handle_input(nv::hybrid::RemoteInput{nv::hybrid::RemoteAction::MoveRight, 1000000u, false});
    require(moved.has_value(), "handle_input MoveRight");
    require(std::holds_alternative<nv::hybrid::FocusOutcome::Moved>(moved->value), "outcome Moved");
    require(std::get<nv::hybrid::FocusOutcome::Moved>(moved->value).value == 2u, "moved to 2");

    auto throttled = client.handle_input(nv::hybrid::RemoteInput{nv::hybrid::RemoteAction::MoveRight, 1005000u, true});
    require(throttled.has_value() && std::holds_alternative<nv::hybrid::FocusOutcome::Throttled>(throttled->value),
            "fast repeat throttled");

    auto blocked = client.handle_input(nv::hybrid::RemoteInput{nv::hybrid::RemoteAction::MoveRight, 2000000u, false});
    require(blocked.has_value() && std::holds_alternative<nv::hybrid::FocusOutcome::Blocked>(blocked->value),
            "edge move blocked");

    auto act = client.handle_input(nv::hybrid::RemoteInput{nv::hybrid::RemoteAction::Select, 2100000u, false});
    require(act.has_value() && std::holds_alternative<nv::hybrid::FocusOutcome::Action>(act->value) &&
            std::get<nv::hybrid::FocusOutcome::Action>(act->value).value == nv::hybrid::RemoteAction::Select,
            "Select action forwarded");

    // Group memory
    auto moved_down = client.move_focus(nv::hybrid::FocusDirection::Down);
    require(moved_down.has_value() && *moved_down == 3u, "move_focus Down -> 3");
    auto last_g20 = client.last_focused_in_group(20u);
    require(last_g20.has_value() && *last_g20 == 3u, "group 20 remembers 3");

    // 2. Overscan + Scroll-into-view
    auto insets = client.overscan_for_viewport(960.0f, 540.0f, 0.05f);
    require(insets.has_value() && near(insets->left, 48.0f) && near(insets->top, 27.0f), "overscan insets");
    auto safe = client.overscan_safe_rect(*insets, 960.0f, 540.0f);
    require(safe.has_value() && near(safe->width, 864.0f) && near(safe->height, 486.0f), "overscan safe rect");

    auto scroll = client.compute_scroll_into_view(
        2u, nv::hybrid::ScrollRegion{0.0f, 0.0f, 300.0f, 300.0f, 1000.0f, 500.0f, 20.0f});
    require(scroll.has_value() && scroll->has_value() && (*scroll)->changed, "scroll adjustment");

    // 3. Web TV key normalization + Gamepad repeater
    auto plat = client.detect_web_tv_platform("Mozilla/5.0 (SMART-TV; Linux; Tizen 7.0)");
    require(plat.has_value() && *plat == nv::hybrid::WebTvPlatform::Tizen, "detect Tizen");
    auto mapped = client.map_web_tv_key(
        nv::hybrid::WebTvPlatform::Tizen,
        nv::hybrid::WebKeyInput{"Unidentified", "", 10009u, false, false, nv::hybrid::TextInputContext::None});
    require(mapped.has_value() && *mapped == nv::hybrid::RemoteAction::Back, "Tizen 10009 -> Back");

    auto gp_events = client.poll_gamepad(nv::hybrid::GamepadFrame{1u << 15u, 0.0f, 0.0f}, 1000000u);
    require(gp_events.has_value() && gp_events->size() == 1 &&
            (*gp_events)[0].action == nv::hybrid::RemoteAction::MoveRight,
            "gamepad D-pad right");

    require(client.clear().has_value(), "final clear()");
  }

  if (unreg_fn != nullptr) unreg_fn();
  std::cout << "C++ TvClient live libnv_runtime test passed!\n";
  return 0;
}
