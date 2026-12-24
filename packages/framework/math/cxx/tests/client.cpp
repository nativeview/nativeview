// Verifies `nv::hybrid::MathClient` over `nv::host::RuntimeRouterTransport` backed by the
// shared `libnv_runtime` and dynamically loaded `libnativeview_math` (auto-registered on load).

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/math/MathHybridSpec.generated.hpp>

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
  if (const char* v = std::getenv(env_var); v != nullptr && v[0] != '\0') {
    return std::string(v);
  }
  if (alt_env != nullptr) {
    if (const char* v = std::getenv(alt_env); v != nullptr && v[0] != '\0') {
      return std::string(v);
    }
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
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", nullptr, "nv_runtime");
  const std::string mod_path = resolve_lib("NV_MATH_LIB", "NV_MATH_DYLIB", "nativeview_math");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: run `cargo xtask module build math` to execute live C++ MathClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_lib = LoadLibraryA(rt_path.c_str());
  require(rt_lib != nullptr, "LoadLibrary(nv_runtime)");
  HMODULE mod_lib = LoadLibraryA(mod_path.c_str());
  require(mod_lib != nullptr, "LoadLibrary(nativeview_math)");
  auto get_api = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(GetProcAddress(mod_lib, "nv_mod_math_unregister_runtime"));
#else
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_lib != nullptr, "dlopen(libnv_runtime)");
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_lib != nullptr, "dlopen(libnativeview_math)");
  auto get_api = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_math_unregister_runtime"));
#endif
  require(get_api != nullptr, "nv_runtime_get_interface symbol");
  const NvRuntimeApi* api = get_api(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "nv_runtime_get_interface non-null");

  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
  require(session.has_value(), "RuntimeSession::create");

  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  nv::hybrid::MathClient client(router);

  // 1. tex_to_svg (quadratic formula, Display mode)
  nv::hybrid::MathSvgConfig cfg{};
  cfg.display = nv::hybrid::MathDisplayMode::Display;
  cfg.fontSize = 20.0f;
  cfg.color = "#1e293b";
  cfg.padding = 4.0f;
  auto rendered = client.tex_to_svg(R"(x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a})", cfg);
  require(rendered.has_value(), "tex_to_svg ok");
  require(rendered->svg.starts_with("<svg "), "svg opening tag");
  require(rendered->svg.ends_with("</svg>"), "svg closing tag");
  require(rendered->width > 0.0f && rendered->height > 0.0f && rendered->baseline > 0.0f, "svg metrics");
  require(rendered->spoken.find("square root of") != std::string::npos, "svg spoken text");
  require(rendered->diagnostics.empty(), "valid tex has zero diagnostics");

  // 2. Inline mode produces a more compact height than display mode for fractions
  nv::hybrid::MathSvgConfig inline_cfg = cfg;
  inline_cfg.display = nv::hybrid::MathDisplayMode::Inline;
  auto inline_rendered = client.tex_to_svg(R"(\frac{a}{b})", inline_cfg);
  auto display_rendered = client.tex_to_svg(R"(\frac{a}{b})", cfg);
  require(inline_rendered.has_value() && display_rendered.has_value(), "inline vs display ok");
  require(inline_rendered->height <= display_rendered->height, "inline height <= display height");

  // 3. tex_to_spoken_text
  auto spoken = client.tex_to_spoken_text(R"(e^{i\pi} + 1 = 0)");
  require(spoken.has_value(), "tex_to_spoken_text ok");
  require(spoken->find("pi") != std::string::npos, "spoken contains pi");

  // 4. validate_tex (valid and malformed)
  auto valid_diags = client.validate_tex(R"(\sum_{i=1}^{n} i^2)");
  require(valid_diags.has_value() && valid_diags->empty(), "valid tex -> empty diagnostics");

  auto bad_diags = client.validate_tex(R"(\frac{1)");
  require(bad_diags.has_value() && !bad_diags->empty(), "malformed tex -> diagnostics");

  // 5. Malformed wire payload & unknown method rejected by Rust dispatcher
  const std::vector<uint8_t> truncated{0xFFu, 0xFFu};
  auto bad_wire = router->invoke_sync(NV_MOD_MATH_SERVICE_ID, NV_MOD_MATH_METHOD_TEX_TO_SVG, truncated);
  require(!bad_wire.has_value(), "truncated wire rejected");
  auto unknown = router->invoke_sync(NV_MOD_MATH_SERVICE_ID, 9999u, {});
  require(!unknown.has_value(), "unknown method rejected");

  router->shutdown();
  if (unregister_fn != nullptr) unregister_fn();

  std::cout << "math C++ MathClient live libnv_runtime tests passed\n";
  return 0;
}
