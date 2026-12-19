// Verifies `nv::hybrid::VaultClient` over `nv::host::RuntimeRouterTransport` backed by the
// shared `libnv_runtime` and dynamically loaded `libnativeview_vault` (auto-registered on load).

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/vault/VaultHybridSpec.generated.hpp>

#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <future>
#include <iostream>
#include <memory>
#include <span>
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

std::vector<uint8_t> to_bytes(std::string_view s) {
  return std::vector<uint8_t>(s.begin(), s.end());
}

}  // namespace

int main() {
  using GetIfaceFn = const NvRuntimeApi* (*)(uint32_t);
  using UnregisterFn = void (*)();

  const std::string rt_path = resolve_lib("NV_RUNTIME_LIB", "nv_runtime");
  const std::string mod_path = resolve_lib("NV_VAULT_DYLIB", "nativeview_vault");
  if (rt_path.empty() || mod_path.empty()) {
    std::cout << "SKIP: run `cargo xtask module build vault` to execute live C++ VaultClient test\n";
    return 0;
  }

#if defined(_WIN32)
  HMODULE rt_lib = LoadLibraryA(rt_path.c_str());
  require(rt_lib != nullptr, "LoadLibrary(nv_runtime)");
  HMODULE mod_lib = LoadLibraryA(mod_path.c_str());
  require(mod_lib != nullptr, "LoadLibrary(nativeview_vault)");
  auto get_api = reinterpret_cast<GetIfaceFn>(GetProcAddress(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(GetProcAddress(mod_lib, "nv_mod_vault_unregister_runtime"));
#else
  void* rt_lib = dlopen(rt_path.c_str(), RTLD_NOW | RTLD_GLOBAL);
  require(rt_lib != nullptr, "dlopen(libnv_runtime)");
  void* mod_lib = dlopen(mod_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  require(mod_lib != nullptr, "dlopen(libnativeview_vault)");
  auto get_api = reinterpret_cast<GetIfaceFn>(dlsym(rt_lib, "nv_runtime_get_interface"));
  auto unregister_fn = reinterpret_cast<UnregisterFn>(dlsym(mod_lib, "nv_mod_vault_unregister_runtime"));
#endif
  require(get_api != nullptr, "nv_runtime_get_interface symbol");
  const NvRuntimeApi* api = get_api(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "nv_runtime_get_interface non-null");

  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
  require(session.has_value(), "RuntimeSession::create");

  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  nv::hybrid::VaultClient client(router);

  // 1. KDF parameters lookup.
  auto params = client.kdf_params(nv::hybrid::KdfPreset::FastForTests);
  require(params.has_value() && params->memKib == 256u && params->iterations == 1u && params->parallelism == 1u,
          "kdf_params(FastForTests)");

  // 2. MasterKeyHandle lifecycle, recovery key export/import, and AEAD seal/open.
  const auto aad = to_bytes("record:42");
  const auto secret = to_bytes("top-secret-payload");
  {
    auto key_res = client.generate_key();
    require(key_res.has_value(), "generate_key");
    auto key = std::move(key_res.value());

    auto recovery = client.export_recovery_key(key);
    require(recovery.has_value() && recovery->rfind("NVVK-", 0) == 0, "export_recovery_key");

    auto env = client.seal_with_key(key, "notes", aad, secret);
    require(env.has_value() && env->size() > secret.size(), "seal_with_key");

    auto opened = client.open_with_key(key, "notes", aad, *env);
    require(opened.has_value() && *opened == secret, "open_with_key");

    // Wrong domain and wrong AAD fail closed.
    require(!client.open_with_key(key, "other", aad, *env).has_value(), "wrong domain rejected");
    const auto wrong_aad = to_bytes("record:99");
    require(!client.open_with_key(key, "notes", wrong_aad, *env).has_value(), "wrong aad rejected");

    // Import recovery key on a second handle and decrypt the same envelope.
    auto imported_res = client.import_recovery_key(*recovery);
    require(imported_res.has_value(), "import_recovery_key");
    auto imported = std::move(imported_res.value());
    auto opened2 = client.open_with_key(imported, "notes", aad, *env);
    require(opened2.has_value() && *opened2 == secret, "imported key opens envelope");

    // Typo in recovery key fails checksum validation.
    std::string typo = *recovery;
    typo.back() = (typo.back() == 'A') ? 'B' : 'A';
    require(!client.import_recovery_key(typo).has_value(), "recovery typo rejected");

    // Explicit close, double-close, and use-after-close return NullHandle.
    require(key.close().has_value(), "explicit close");
    auto double_close = key.close();
    require(!double_close.has_value() && double_close.error().code() == NV_MOD_NULL_HANDLE,
            "double close -> NullHandle");
    auto after_close = client.export_recovery_key(key);
    require(!after_close.has_value() && after_close.error().code() == NV_MOD_NULL_HANDLE,
            "use-after-close -> NullHandle");
  }

  // 3. EXT-2 async Argon2id portable bundle seal + open off-thread.
  {
    std::promise<nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>> seal_p;
    auto seal_f = seal_p.get_future();
    auto h_seal = client.seal_portable(
        "correct horse battery staple",
        nv::hybrid::KdfPreset::FastForTests,
        aad,
        secret,
        [&seal_p](nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> res) {
          seal_p.set_value(std::move(res));
        });
    auto bundle = seal_f.get();
    require(bundle.has_value() && bundle->size() > secret.size(), "async seal_portable");

    std::promise<nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>> open_p;
    auto open_f = open_p.get_future();
    auto h_open = client.open_portable(
        "correct horse battery staple",
        aad,
        *bundle,
        [&open_p](nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> res) {
          open_p.set_value(std::move(res));
        });
    auto plain = open_f.get();
    require(plain.has_value() && *plain == secret, "async open_portable");

    // Wrong passphrase fails closed.
    std::promise<nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>> bad_p;
    auto bad_f = bad_p.get_future();
    auto h_bad = client.open_portable(
        "wrong passphrase",
        aad,
        *bundle,
        [&bad_p](nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> res) {
          bad_p.set_value(std::move(res));
        });
    require(!bad_f.get().has_value(), "wrong passphrase rejected");
  }

  // 4. Keychain vault returns Unsupported when no OS secure-store service is registered.
  auto kc = client.open_or_create_keychain_vault("com.example.test", "primary");
  require(!kc.has_value() && kc.error().code() == NV_MOD_UNSUPPORTED, "keychain without secure-store -> Unsupported");

  router->shutdown();
  if (unregister_fn != nullptr) unregister_fn();

  std::cout << "vault C++ VaultClient live libnv_runtime tests passed\n";
  return 0;
}
