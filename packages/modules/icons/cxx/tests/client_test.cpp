// Verifies `nv::hybrid::IconsClient` over `nv::host::RuntimeRouterTransport` backed by the
// shared `libnv_runtime` and dynamically loaded `libnativeview_icons` (auto-registered on load).

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/icons/IconsHybridSpec.generated.hpp>

#include <algorithm>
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
  for (int i = 0; i < 5 && !src.empty(); ++i) {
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

constexpr const char* kSearchSvg =
    "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" "
    "stroke=\"currentColor\" stroke-width=\"2\"><circle cx=\"11\" cy=\"11\" r=\"8\"/>"
    "<path d=\"m21 21-4.3-4.3\"/></svg>";

constexpr const char* kArrowSvg =
    "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"none\" "
    "stroke=\"currentColor\" stroke-width=\"2\"><path d=\"M5 12h14\"/>"
    "<path d=\"m12 5 7 7-7 7\"/></svg>";

}  // namespace

int main() {
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", "nv_runtime");
  const std::string mod_path = resolve_lib("NV_ICONS_DYLIB", "nativeview_icons");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: run `cargo xtask module build icons` to execute live C++ IconsClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_lib = LoadLibraryA(rt_path.c_str());
  require(rt_lib != nullptr, "LoadLibrary(nv_runtime)");
  HMODULE mod_lib = LoadLibraryA(mod_path.c_str());
  require(mod_lib != nullptr, "LoadLibrary(nativeview_icons)");
  auto get_api = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(GetProcAddress(mod_lib, "nv_mod_icons_unregister_runtime"));
#else
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_lib != nullptr, "dlopen(libnv_runtime)");
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_lib != nullptr, "dlopen(libnativeview_icons)");
  auto get_api = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_icons_unregister_runtime"));
#endif
  require(get_api != nullptr, "nv_runtime_get_interface symbol");
  const NvRuntimeApi* api = get_api(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "nv_runtime_get_interface non-null");

  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
  require(session.has_value(), "RuntimeSession::create");

  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  nv::hybrid::IconsClient client(router);

  // 1. Build a binary NVIP icon pack from SVG markup.
  nv::hybrid::IconPackBuildInput input{};
  input.prefix = "lucide";
  input.licenseSpdx = "ISC";
  input.author = "Lucide Contributors";
  input.version = "0.460.0";
  input.includeNames = true;
  input.icons.push_back(nv::hybrid::IconSourceEntry{"search", kSearchSvg, 0u});
  input.icons.push_back(nv::hybrid::IconSourceEntry{"arrow-right", kArrowSvg, 1u});

  auto pack = client.build_pack(input);
  require(pack.has_value() && pack->size() > 56u, "build_pack");

  // 2. Inspect pack metadata without mounting.
  auto info = client.inspect_pack(*pack);
  require(info.has_value() && info->prefix == "lucide" && info->iconCount == 2u && info->hasNames,
          "inspect_pack");

  // 3. Create registry handle, mount, list, suggest, resolve, trim, and verify RAII + use-after-close.
  {
    auto reg_res = client.create_registry();
    require(reg_res.has_value(), "create_registry");
    auto reg = std::move(reg_res.value());

    auto mounted = client.mount_pack(reg, *pack);
    require(mounted.has_value() && mounted->prefix == "lucide", "mount_pack");

    auto names = client.list_pack_names(reg, "lucide");
    require(names.has_value() && names->size() == 2u, "list_pack_names");
    std::sort(names->begin(), names->end());
    require((*names)[0] == "arrow-right" && (*names)[1] == "search", "listed names");

    auto sug = client.suggest(reg, "lucide", "serch", 3u);
    require(sug.has_value() && sug->size() == 1u && (*sug)[0] == "search", "suggest");

    auto res = client.resolve(reg, "lucide:arrow-right", 24.0f, 24.0f, 0x38BDF8FFu);
    require(res.has_value() && res->has_value(), "resolve");
    require((*res)->mirrorRtl && !(*res)->svgWords.empty(), "resolve flags/words");
    require((*res)->inlineSvg.find("#38bdf8") != std::string::npos, "resolve tinted svg");

    auto miss = client.resolve(reg, "lucide:missing", 24.0f, 24.0f, std::nullopt);
    require(miss.has_value() && !miss->has_value(), "resolve miss");

    auto dir = client.is_directional_name("chevron-right");
    require(dir.has_value() && *dir, "is_directional_name");

    auto parts = client.split_id("lucide:search");
    require(parts.has_value() && parts->has_value() && (*parts)->prefix == "lucide" &&
                (*parts)->name == "search",
            "split_id");
    auto bad_id = client.split_id("../evil:x");
    require(bad_id.has_value() && !bad_id->has_value(), "bad split_id");

    auto mod_trim = client.trim_memory(reg, nv::hybrid::MemoryPressure::Moderate);
    require(mod_trim.has_value() && *mod_trim == 0u, "moderate trim");
    auto crit_trim = client.trim_memory(reg, nv::hybrid::MemoryPressure::Critical);
    require(crit_trim.has_value() && *crit_trim == 1u, "critical trim");

    require(reg.close().has_value(), "explicit close");
    auto double_close = reg.close();
    require(!double_close.has_value() && double_close.error().code() == NV_MOD_NULL_HANDLE,
            "double close -> NullHandle");
    auto after_close = client.list_pack_names(reg, "lucide");
    require(!after_close.has_value() && after_close.error().code() == NV_MOD_NULL_HANDLE,
            "use-after-close -> NullHandle");
  }

  // 4. Malformed pack bytes & truncated wire payload rejected cleanly.
  const std::vector<uint8_t> bad{1u, 2u, 3u, 4u};
  require(!client.inspect_pack(bad).has_value(), "corrupt pack rejected");
  require(!router->invoke_sync(NV_MOD_ICONS_SERVICE_ID, 9999u, {}).has_value(), "unknown method rejected");

  router->shutdown();
  if (unregister_fn != nullptr) unregister_fn();

  std::cout << "icons C++ IconsClient live libnv_runtime tests passed\n";
  return 0;
}
