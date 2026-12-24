// Verifies `nv::hybrid::MediaFitClient` over `nv::host::RuntimeRouterTransport` backed by the
// shared `libnv_runtime` and dynamically loaded `libnativeview_media_fit` (auto-registered on load).

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/media_fit/MediaFitHybridSpec.generated.hpp>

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

bool is_near(float a, float b) { return std::fabs(a - b) < 1e-4f; }

std::filesystem::path find_repo_root() {
  std::error_code ec;
  auto cur = std::filesystem::current_path(ec);
  while (!cur.empty() && cur.has_parent_path()) {
    if (std::filesystem::is_regular_file(cur / "Cargo.lock", ec)) return cur;
    auto parent = cur.parent_path();
    if (parent == cur) break;
    cur = parent;
  }
  // Fallback relative to __FILE__: packages/modules/media-fit/cxx/tests/client.cpp -> 5 parents up.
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

nv::hybrid::Framing plain_framing(nv::hybrid::ImageFit fit) {
  nv::hybrid::Framing f{};
  f.fit = fit;
  f.position = nv::hybrid::ObjectPosition{0.5f, 0.5f};
  f.viewBox = nv::hybrid::ViewBox{0.0f, 0.0f, 1.0f, 1.0f};
  return f;
}

}  // namespace

int main() {
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", "nv_runtime");
  const std::string mod_path = resolve_lib("NV_MEDIA_FIT_DYLIB", "nativeview_media_fit");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: run `cargo xtask module build media-fit` to execute live C++ MediaFitClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_lib = LoadLibraryA(rt_path.c_str());
  require(rt_lib != nullptr, "LoadLibrary(nv_runtime)");
  HMODULE mod_lib = LoadLibraryA(mod_path.c_str());
  require(mod_lib != nullptr, "LoadLibrary(nativeview_media_fit)");
  auto get_api = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(GetProcAddress(mod_lib, "nv_mod_media_fit_unregister_runtime"));
#else
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_lib != nullptr, "dlopen(libnv_runtime)");
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_lib != nullptr, "dlopen(libnativeview_media_fit)");
  auto get_api = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_media_fit_unregister_runtime"));
#endif
  require(get_api != nullptr, "nv_runtime_get_interface symbol");
  const NvRuntimeApi* api = get_api(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "nv_runtime_get_interface non-null");

  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
  require(session.has_value(), "RuntimeSession::create");

  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  nv::hybrid::MediaFitClient client(router);

  // 1. Cover placement via auto-registered Rust DirectMediaFitEngine
  auto cover = client.compute_placement(0.0f, 0.0f, 100.0f, 100.0f, 200.0f, 100.0f,
                                        plain_framing(nv::hybrid::ImageFit::Cover));
  require(cover.has_value() && cover->has_value(), "cover placement");
  require(is_near((*cover)->srcX, 50.0f) && is_near((*cover)->srcW, 100.0f) && is_near((*cover)->dstW, 100.0f),
          "cover geometry");

  // 2. ViewBox crop + ObjectPosition::TOP
  nv::hybrid::Framing crop{};
  crop.fit = nv::hybrid::ImageFit::Contain;
  crop.position = nv::hybrid::ObjectPosition{0.5f, 0.0f};
  crop.viewBox = nv::hybrid::ViewBox{0.0f, 0.0f, 0.5f, 0.5f};
  auto cropped = client.compute_placement(0.0f, 0.0f, 100.0f, 100.0f, 200.0f, 100.0f, crop);
  require(cropped.has_value() && cropped->has_value(), "cropped placement");
  require(is_near((*cropped)->srcW, 100.0f) && is_near((*cropped)->srcH, 50.0f) &&
              is_near((*cropped)->dstY, 0.0f) && is_near((*cropped)->dstH, 50.0f),
          "cropped geometry");

  // Invalid dimensions return nullopt
  auto invalid = client.compute_placement(0.0f, 0.0f, 0.0f, 100.0f, 200.0f, 100.0f,
                                          plain_framing(nv::hybrid::ImageFit::Cover));
  require(invalid.has_value() && !invalid->has_value(), "invalid dims -> nullopt");

  // 3. compute_placement_scaled
  auto scaled = client.compute_placement_scaled(0.0f, 0.0f, 100.0f, 100.0f, 400u, 200u, 200u, 100u,
                                                plain_framing(nv::hybrid::ImageFit::Cover));
  require(scaled.has_value() && scaled->has_value(), "scaled placement");
  require(is_near((*scaled)->srcX, 50.0f) && is_near((*scaled)->srcW, 100.0f), "scaled geometry");

  // 4. compute_scaled_dimensions
  auto dims = client.compute_scaled_dimensions(4000u, 2000u, 512u);
  require(dims.has_value() && dims->width == 512u && dims->height == 256u, "scaled dims");

  // 5. resolve_sampling_mode
  auto samp = client.resolve_sampling_mode(nv::hybrid::ImageSampling::Auto, false, true);
  require(samp.has_value() && *samp == nv::hybrid::ResolvedSampling::Trilinear, "resolve sampling");

  // 6. compute_matrix_sampling_flags
  auto flags = client.compute_matrix_sampling_flags(1.0f, 0.0f, 0.0f, 1.0f, 0.0f, 0.0f, 1.0f,
                                                    64.0f, 64.0f, 64.0f, 64.0f, true);
  require(flags.has_value() && flags->isExact && !flags->isMinifying, "matrix sampling flags");

  // 7. parse_image_fit & parse_image_sampling
  auto fit = client.parse_image_fit("  SCALE-DOWN ");
  require(fit.has_value() && fit->has_value() && **fit == nv::hybrid::ImageFit::ScaleDown, "parse fit");
  auto bad_fit = client.parse_image_fit("bogus");
  require(bad_fit.has_value() && !bad_fit->has_value(), "parse unknown fit");
  auto parsed_samp = client.parse_image_sampling("pixelated");
  require(parsed_samp.has_value() && parsed_samp->has_value() &&
              **parsed_samp == nv::hybrid::ImageSampling::Nearest,
          "parse sampling");

  // 8. Malformed wire payload rejected cleanly by Rust dispatcher
  const std::vector<uint8_t> truncated{1u, 2u, 3u};
  auto bad_wire = router->invoke_sync(NV_MOD_MEDIA_FIT_SERVICE_ID,
                                      NV_MOD_MEDIA_FIT_METHOD_COMPUTE_PLACEMENT, truncated);
  require(!bad_wire.has_value(), "truncated wire rejected");

  router->shutdown();
  if (unregister_fn != nullptr) unregister_fn();

  std::cout << "media-fit C++ MediaFitClient live libnv_runtime tests passed\n";
  return 0;
}
