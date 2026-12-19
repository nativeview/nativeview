// Verifies `nv::hybrid::AssetsClient` over `nv::host::RuntimeRouterTransport` backed by the
// shared `libnv_runtime` and dynamically loaded `libnativeview_assets` (auto-registered on load).

#include <nv/assets/AssetsHybridSpec.generated.hpp>
#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>

#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <future>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <vector>

#if defined(_WIN32)
#include <windows.h>
#else
#include <dlfcn.h>
#include <unistd.h>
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
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", "nv_runtime");
  const std::string mod_path = resolve_lib("NV_ASSETS_DYLIB", "nativeview_assets");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: run `cargo xtask module build assets` to execute live C++ AssetsClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_lib = LoadLibraryA(rt_path.c_str());
  require(rt_lib != nullptr, "LoadLibrary(nv_runtime)");
  HMODULE mod_lib = LoadLibraryA(mod_path.c_str());
  require(mod_lib != nullptr, "LoadLibrary(nativeview_assets)");
  auto get_api = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(GetProcAddress(mod_lib, "nv_mod_assets_unregister_runtime"));
#else
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_lib != nullptr, "dlopen(libnv_runtime)");
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_lib != nullptr, "dlopen(libnativeview_assets)");
  auto get_api = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_assets_unregister_runtime"));
#endif
  require(get_api != nullptr, "nv_runtime_get_interface symbol");
  const NvRuntimeApi* api = get_api(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "nv_runtime_get_interface non-null");

  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
  require(session.has_value(), "RuntimeSession::create");

  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  nv::hybrid::AssetsClient client(router);

  // Create a temporary bundle directory with a sample asset.
  const auto tmp_dir = std::filesystem::temp_directory_path() / "nv_assets_cxx_client_test";
  std::error_code ec;
  std::filesystem::remove_all(tmp_dir, ec);
  std::filesystem::create_directories(tmp_dir / "icons", ec);
  {
    std::ofstream ofs(tmp_dir / "icons" / "hello.txt", std::ios::binary);
    ofs << "hello-assets-cpp";
  }

  // 1. Validate paths and web URL mapping.
  require(client.validate_rel_path("icons/hello.txt").has_value(), "valid rel path");
  require(!client.validate_rel_path("../secret.txt").has_value(), "traversal rel path rejected");

  auto web_url = client.asset_web_url("asset://icons/a b.png", std::nullopt);
  require(web_url.has_value() && web_url->has_value() && **web_url == "assets/icons/a%20b.png",
          "asset_web_url default base");
  auto custom_url = client.asset_web_url("asset://icons/logo.svg", std::string("/cdn/"));
  require(custom_url.has_value() && custom_url->has_value() && **custom_url == "/cdn/icons/logo.svg",
          "asset_web_url custom base");
  auto non_asset = client.asset_web_url("https://example.com/a.png", std::nullopt);
  require(non_asset.has_value() && !non_asset->has_value(), "non-asset -> nullopt");

  // 2. Open source handle, sync load, async load, traversal/cap checks, close/use-after-close.
  {
    nv::hybrid::AssetSourceConfig cfg{};
    cfg.rootDir = tmp_dir.string();
    cfg.maxAssetBytes = 1024u;
    auto src_res = client.open_source(cfg);
    require(src_res.has_value(), "open_source");
    auto src = std::move(src_res.value());

    auto loaded = client.load(src, "asset://icons/hello.txt", 0u);
    require(loaded.has_value(), "sync load");
    require(loaded->mimeHint == "text/plain", "mime_hint");
    std::string text(loaded->bytes.begin(), loaded->bytes.end());
    require(text == "hello-assets-cpp", "sync payload bytes");

    // Off-UI async load.
    std::promise<nv::host::Expected<nv::hybrid::AssetPayload, nv::host::DirectError>> p;
    auto f = p.get_future();
    auto ah = client.load_async(src, "asset://icons/hello.txt", 0u, [&p](auto res) {
      p.set_value(std::move(res));
    });
    auto async_loaded = f.get();
    require(async_loaded.has_value(), "async load");
    std::string async_text(async_loaded->bytes.begin(), async_loaded->bytes.end());
    require(async_text == "hello-assets-cpp", "async payload bytes");

    // Tight byte cap rejected.
    require(!client.load(src, "asset://icons/hello.txt", 4u).has_value(), "cap enforced");
    // Traversal rejected.
    auto trav = client.load(src, "asset://../secret.txt", 0u);
    require(!trav.has_value() && trav.error().code() == NV_MOD_PERMISSION_DENIED,
            "traversal -> PermissionDenied");
    // No manifest present -> lookup returns nullopt.
    auto missing_manifest = client.lookup_manifest(src, "icons/hello.txt");
    require(missing_manifest.has_value() && !missing_manifest->has_value(), "no manifest -> nullopt");

    require(src.close().has_value(), "explicit close");
    auto double_close = src.close();
    require(!double_close.has_value() && double_close.error().code() == NV_MOD_NULL_HANDLE,
            "double close -> NullHandle");
    auto after_close = client.load(src, "asset://icons/hello.txt", 0u);
    require(!after_close.has_value() && after_close.error().code() == NV_MOD_NULL_HANDLE,
            "use-after-close -> NullHandle");
  }

  // 3. Corrupt manifest rejected.
  const std::vector<uint8_t> bad{1u, 2u, 3u, 4u};
  require(!client.decode_manifest(bad).has_value(), "corrupt manifest rejected");

  std::filesystem::remove_all(tmp_dir, ec);
  router->shutdown();
  if (unregister_fn != nullptr) unregister_fn();

  std::cout << "assets C++ AssetsClient live libnv_runtime tests passed\n";
  return 0;
}
