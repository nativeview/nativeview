// Verifies `nv::hybrid::RouterClient` over `nv::host::RuntimeRouterTransport` backed by the shared
// `libnv_runtime` and dynamically loaded `libnativeview_router`, covering pattern routing,
// EXT-6 declarative guards & pre-checks, deep links, binary `NavPacket`, RAII `RouterHandle`,
// and EXT-3 retained `on_route_changed` replay, fan-out, unsubscribe, and burst stress.

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/router/RouterHybridSpec.generated.hpp>

#include <atomic>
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

std::string resolve_lib(const char* env_var, const char* alt_env, const char* stem) {
  if (const char* v = std::getenv(env_var); v != nullptr && v[0] != '\0') return std::string(v);
  if (alt_env != nullptr) {
    if (const char* v = std::getenv(alt_env); v != nullptr && v[0] != '\0') return std::string(v);
  }
  const auto root = find_repo_root();
  if (root.empty()) return {};
  const auto candidate = root / "target" / "debug" / dylib_name(stem);
  std::error_code ec;
  if (std::filesystem::is_regular_file(candidate, ec)) return candidate.string();
  return {};
}

}  // namespace

int main() {
  using namespace nv::hybrid;
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", nullptr, "nv_runtime");
  const std::string mod_path = resolve_lib("NV_ROUTER_LIB", "NV_ROUTER_DYLIB", "nativeview_router");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: run `cargo xtask module build router` to execute live C++ RouterClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_lib = LoadLibraryA(rt_path.c_str());
  require(rt_lib != nullptr, "LoadLibrary(nv_runtime)");
  HMODULE mod_lib = LoadLibraryA(mod_path.c_str());
  require(mod_lib != nullptr, "LoadLibrary(nativeview_router)");
  auto get_api = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn =
      reinterpret_cast<UnregisterFn>(GetProcAddress(mod_lib, "nv_mod_router_unregister_runtime"));
#else
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_lib != nullptr, "dlopen(libnv_runtime)");
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_lib != nullptr, "dlopen(libnativeview_router)");
  auto get_api = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn =
      reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_router_unregister_runtime"));
#endif
  require(get_api != nullptr, "nv_runtime_get_interface");
  const NvRuntimeApi* api = get_api(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "runtime api");

  NvRuntimeConfig cfg{};
  cfg.surface_id = 1;
  cfg.width = 390;
  cfg.height = 844;
  cfg.scale_factor = 2;
  NvRuntimeHandle runtime_handle = api->create(&cfg);
  require(runtime_handle != nullptr, "runtime create");

  {
    auto router_tx = std::make_shared<nv::host::RuntimeRouterTransport>(api, runtime_handle);
    RouterClient client(router_tx);

    const std::vector<RoutePattern> patterns = {
        {"home", "/", "Home"},
        {"login", "/login", "Sign In"},
        {"admin", "/admin/*section", "Admin"},
        {"issue", "/issues/:id", "Issue"},
        {"settings", "/settings", "Settings"},
    };

    {
      auto r_res = client.create_router(patterns, "/");
      require(r_res.has_value(), "create_router");
      RouterHandle r = std::move(r_res.value());
      require(client.live_router_count().value() == 1u, "1 live router");

      // Retained replay + fan-out + RAII unsubscribe.
      std::atomic<int> sub1_count{0};
      std::atomic<int> sub2_count{0};
      std::string last_uri;
      auto s1 = client.on_route_changed([&](const RouterRouteChangedEvent& ev) {
        sub1_count.fetch_add(1, std::memory_order_relaxed);
        last_uri = ev.snapshot.uri;
      });
      auto s2 = client.on_route_changed([&](const RouterRouteChangedEvent&) {
        sub2_count.fetch_add(1, std::memory_order_relaxed);
      });
      require(s1.has_value() && s2.has_value(), "subscribe route_changed");
      auto sub1 = std::move(s1.value());
      auto sub2 = std::move(s2.value());
      require(sub1_count.load() >= 1 && sub2_count.load() >= 1, "retained snapshot replayed");

      auto pushed = client.push(r, "/issues/42?tab=comments#top");
      require(pushed.has_value(), "push issue");
      require(pushed.value().patternName == "issue", "pattern issue");
      require(pushed.value().params.size() == 1u && pushed.value().params[0].value == "42", "param id=42");
      require(pushed.value().canGoBack && pushed.value().depth == 2u, "depth 2");

      // Unsubscribe sub2 and verify only sub1 receives subsequent events.
      const int sub2_before = sub2_count.load();
      sub2 = {};

      // EXT-6 declarative guards + pre-check.
      std::vector<GuardRule> rules = {
          {"admin", "", GuardRuleAction::Redirect, "/login"},
          {"settings", "", GuardRuleAction::Block, ""},
      };
      require(client.set_guard_rules(r, rules).has_value(), "set_guard_rules");

      auto chk = client.check_navigation(r, "/admin/users");
      require(chk.has_value() && chk.value().decision == GuardRuleAction::Redirect &&
                  chk.value().resolvedUri == "/login",
              "pre-check redirect");
      auto redir = client.push(r, "/admin/users");
      require(redir.has_value() && redir.value().uri == "/login", "guard redirected to /login");
      auto blk = client.push(r, "/settings");
      require(!blk.has_value() && blk.error().code() == NV_MOD_PERMISSION_DENIED, "guard blocked /settings");
      require(sub2_count.load() == sub2_before, "sub2 stopped after RAII unsubscribe");

      // Stress burst: 30 rapid replace transitions.
      const int before_burst = sub1_count.load();
      for (int i = 0; i < 30; ++i) {
        auto rep = client.replace(r, "/issues/" + std::to_string(100 + i));
        require(rep.has_value(), "replace in burst");
      }
      require(sub1_count.load() == before_burst + 30, "all 30 burst events delivered");

      // Deep-link + NavPacket codec.
      DeepLinkConfig dl{};
      dl.schemes = {"nv"};
      dl.schemeHosts = {"app"};
      dl.universalHosts = {"app.example.com"};
      dl.allowHttp = false;
      dl.allowWebPaths = true;
      dl.basePrefix = "/v1";
      dl.requireBasePrefix = false;
      auto ext = client.extract_deep_link(dl, "https://app.example.com/v1/issues/77?sort=asc");
      require(ext.has_value() && ext.value().path == "/issues/77" &&
                  ext.value().origin == DeepLinkOriginKind::UniversalLink,
              "extract_deep_link");

      NavPacket pkt{NavigationAction::Push, true, false, false, 3u, 0u, "/issues/77", "main"};
      auto raw_pkt = client.encode_nav_packet(pkt);
      require(raw_pkt.has_value(), "encode_nav_packet");
      auto dec_pkt = client.decode_nav_packet(raw_pkt.value());
      require(dec_pkt.has_value() && dec_pkt->action == pkt.action &&
                  dec_pkt->canGoBack == pkt.canGoBack &&
                  dec_pkt->canGoForward == pkt.canGoForward &&
                  dec_pkt->isModal == pkt.isModal && dec_pkt->stackDepth == pkt.stackDepth &&
                  dec_pkt->activeTabIndex == pkt.activeTabIndex && dec_pkt->uri == pkt.uri &&
                  dec_pkt->tabId == pkt.tabId,
              "decode_nav_packet round-trip");

      // Explicit close + double-close + use-after-close.
      require(r.close().has_value(), "close router");
      auto dbl = r.close();
      require(!dbl.has_value() && dbl.error().code() == NV_MOD_NULL_HANDLE, "double close rejected");
      auto uaf = client.current(r);
      require(!uaf.has_value() && uaf.error().code() == NV_MOD_NULL_HANDLE, "use-after-close rejected");
    }

    // RAII auto-close on scope exit.
    {
      auto scoped = client.create_router(patterns, "/").value();
      require(client.live_router_count().value() == 1u, "1 scoped router");
    }
    require(client.live_router_count().value() == 0u, "RAII auto-closed router");

    router_tx->shutdown();
  }

  if (unregister_fn != nullptr) unregister_fn();
  api->destroy(runtime_handle);
  std::cout << "ROUTER_CPP_CLIENT_OK\n";
  return 0;
}
