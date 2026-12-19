// Standalone C++20 AssetsClient example against live libnv_runtime + libnativeview_assets.
// Compiled and run by `scripts/module-sdk-tests.sh assets`.

#include <nv/assets/AssetsHybridSpec.generated.hpp>
#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>

#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <future>
#include <iostream>
#include <memory>
#include <optional>
#include <string>

#if defined(_WIN32)
#include <windows.h>
#else
#include <dlfcn.h>
#endif

namespace {

std::filesystem::path find_repo_root() {
  std::error_code ec;
  auto cur = std::filesystem::current_path(ec);
  while (!cur.empty() && cur.has_parent_path()) {
    if (std::filesystem::is_regular_file(cur / "Cargo.lock", ec)) return cur;
    cur = cur.parent_path();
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
  if (const char* v = std::getenv(env_var); v != nullptr && v[0] != '\0') return std::string(v);
  const auto root = find_repo_root();
  if (root.empty()) return {};
  const auto p = root / "target" / "debug" / dylib_name(stem);
  std::error_code ec;
  return std::filesystem::is_regular_file(p, ec) ? p.string() : std::string{};
}

}  // namespace

int main() {
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", "nv_runtime");
  const std::string mod_path = resolve_lib("NV_ASSETS_DYLIB", "nativeview_assets");
  if (rt_path.empty() || mod_path.empty()) return 0;

#if defined(_WIN32)
  HMODULE rt_lib = LoadLibraryA(rt_path.c_str());
  LoadLibraryA(mod_path.c_str());
  auto get_api = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_lib, "nv_runtime_get_interface"));
#else
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  auto get_api = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
#endif
  const NvRuntimeApi* api = get_api(NV_RUNTIME_ABI_VERSION);
  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
  if (!session) return 1;
  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  nv::host::ServiceRegistry::set_default_transport(router);

  const auto tmp_dir = std::filesystem::temp_directory_path() / "nv_assets_cpp_example";
  std::error_code ec;
  std::filesystem::remove_all(tmp_dir, ec);
  std::filesystem::create_directories(tmp_dir / "icons", ec);
  {
    std::ofstream ofs(tmp_dir / "icons" / "logo.txt", std::ios::binary);
    ofs << "nativeview";
  }
  const std::string bundle_dir = tmp_dir.string();

  // #region quickstart
  nv::hybrid::AssetsClient assets;

  nv::hybrid::AssetSourceConfig cfg{};
  cfg.rootDir = bundle_dir;
  auto source = assets.open_source(cfg);
  if (!source) return 1;

  auto payload = assets.load(*source, "asset://icons/logo.txt", 0u);
  if (!payload || payload->mimeHint != "text/plain") return 1;

  std::promise<nv::host::Expected<nv::hybrid::AssetPayload, nv::host::DirectError>> p;
  auto fut = p.get_future();
  auto handle = assets.load_async(*source, "asset://icons/logo.txt", 0u, [&p](auto res) {
    p.set_value(std::move(res));
  });
  auto async_payload = fut.get();
  if (!async_payload || async_payload->bytes != payload->bytes) return 1;

  auto web_url = assets.asset_web_url("asset://icons/a b.png", std::nullopt);
  if (!web_url || !web_url->has_value() || **web_url != "assets/icons/a%20b.png") return 1;
  // #endregion quickstart

  std::filesystem::remove_all(tmp_dir, ec);
  std::cout << "C++ AssetsClient example passed (" << **web_url << ")\n";
  router->shutdown();
  return 0;
}
