#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/query/QueryHybridSpec.generated.hpp>

#include <cstdlib>
#include <cstring>
#include <dlfcn.h>
#include <filesystem>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

namespace {

std::filesystem::path find_repo_root() {
  std::error_code ec;
  if (const char* env = std::getenv("NV_REPO_ROOT"); env != nullptr && env[0] != '\0') {
    std::filesystem::path p(env);
    if (std::filesystem::is_regular_file(p / "Cargo.lock", ec)) return p;
  }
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
#if defined(__APPLE__)
  return std::string("lib") + stem + ".dylib";
#else
  return std::string("lib") + stem + ".so";
#endif
}

std::string resolve_lib(const char* env_var, const char* stem) {
  if (const char* v = std::getenv(env_var); v != nullptr && v[0] != '\0') return std::string(v);
  const auto root = find_repo_root();
  return root.empty() ? std::string{} : (root / "target" / "debug" / dylib_name(stem)).string();
}

}  // namespace

int main() {
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", "nv_runtime");
  const std::string mod_path = resolve_lib("NV_QUERY_DYLIB", "nativeview_query");
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  if (rt_lib == nullptr || mod_lib == nullptr) {
    std::cerr << "failed to load libnv_runtime or libnativeview_query\n";
    return EXIT_FAILURE;
  }
  auto get_api = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn =
      reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_query_unregister_runtime"));
  const NvRuntimeApi* api = get_api(NV_RUNTIME_ABI_VERSION);

  NvRuntimeConfig rt_cfg{};
  rt_cfg.surface_id = 1;
  rt_cfg.width = 390;
  rt_cfg.height = 844;
  rt_cfg.scale_factor = 2;
  NvRuntimeHandle runtime_handle = api->create(&rt_cfg);
  {
    auto router = std::make_shared<nv::host::RuntimeRouterTransport>(api, runtime_handle);

    // #region quickstart
    nv::hybrid::QueryClient query(router);

    nv::hybrid::QueryClientConfig cfg{};
    cfg.baseUrl = "https://api.example.com";
    cfg.rpcPrefix = "/rpc";
    cfg.defaultStaleTimeMs = 60000u;
    cfg.defaultGcTimeMs = 300000u;
    cfg.timeoutMs = 10000u;

    auto client = query.create_client(cfg).value();
    nv::hybrid::QueryOptions opts{};
    opts.staleTimeMs = 60000u;
    opts.refetchOnFocus = true;
    opts.refetchOnReconnect = true;

    std::vector<uint8_t> key = {'i', 'd', '=', '4', '2'};
    std::vector<uint8_t> payload = {'a', 'l', 'i', 'c', 'e'};
    auto slot = query.subscribe(client, "app.v1.Users/Get", key, {"users"}, opts).value();
    query.set_query_data(client, "app.v1.Users/Get", key, payload).value();

    auto snap = query.read(client, slot).value();
    auto invalidated = query.invalidate_tag(client, "users").value();
    auto snapshot_bytes = query.dehydrate(client).value();
    query.destroy_client(client).value();
    // #endregion quickstart

    if (snap.state != nv::hybrid::QueryEntryState::Fresh || invalidated != 1u ||
        snapshot_bytes.size() < 4 || std::memcmp(snapshot_bytes.data(), "NV0Q", 4) != 0) {
      std::cerr << "unexpected query example state\n";
      return EXIT_FAILURE;
    }

    router->shutdown();
  }
  if (unregister_fn != nullptr) unregister_fn();
  api->destroy(runtime_handle);
  std::cout << "C++ QueryClient example passed\n";
  return EXIT_SUCCESS;
}
