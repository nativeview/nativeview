// Standalone C++20 VaultClient example against live libnv_runtime + libnativeview_vault.
// Compiled and run by `scripts/module-sdk-tests.sh vault`.

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/vault/VaultHybridSpec.generated.hpp>

#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <future>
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
  const std::string mod_path = resolve_lib("NV_VAULT_DYLIB", "nativeview_vault");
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

  // #region quickstart
  nv::hybrid::VaultClient vault;

  auto key = vault.generate_key();
  if (!key) return 1;

  const std::string aad_str = "note:1";
  const std::string msg_str = "encrypted note body";
  const std::vector<uint8_t> aad(aad_str.begin(), aad_str.end());
  const std::vector<uint8_t> secret(msg_str.begin(), msg_str.end());

  auto envelope = vault.seal_with_key(*key, "notes", aad, secret);
  if (!envelope) return 1;

  auto opened = vault.open_with_key(*key, "notes", aad, *envelope);
  if (!opened || *opened != secret) return 1;

  auto recovery = vault.export_recovery_key(*key);
  if (!recovery || recovery->rfind("NVVK-", 0) != 0) return 1;

  std::promise<nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>> seal_p;
  auto seal_f = seal_p.get_future();
  auto h1 = vault.seal_portable(
      "correct horse battery staple",
      nv::hybrid::KdfPreset::FastForTests,
      aad,
      secret,
      [&seal_p](auto res) { seal_p.set_value(std::move(res)); });
  auto bundle = seal_f.get();
  if (!bundle) return 1;

  std::promise<nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>> open_p;
  auto open_f = open_p.get_future();
  auto h2 = vault.open_portable(
      "correct horse battery staple",
      aad,
      *bundle,
      [&open_p](auto res) { open_p.set_value(std::move(res)); });
  auto plain = open_f.get();
  if (!plain || *plain != secret) return 1;
  // #endregion quickstart

  std::cout << "C++ VaultClient example passed (" << recovery->substr(0, 9) << "...)\n";
  router->shutdown();
  return 0;
}
