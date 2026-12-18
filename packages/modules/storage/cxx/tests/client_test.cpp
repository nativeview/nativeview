// Verifies `nv::hybrid::StorageClient` over `nv::host::RuntimeRouterTransport` backed by live
// `libnv_runtime` with the real Rust `DirectStorageEngine` WAL registered via
// `nv_storage_runtime_service_register`.

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/storage/StorageHybridSpec.generated.hpp>

#include <cassert>
#include <cstdint>
#include <cstdlib>
#include <filesystem>
#include <iostream>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

#if defined(_WIN32)
#include <windows.h>
#else
#include <dlfcn.h>
#endif

extern "C" {
int32_t nv_runtime_register_host_ops(uint32_t interface_id, uint64_t schema_hash,
                                     const void* ops, size_t ops_size);
uint32_t nv_runtime_unregister_host_ops(uint32_t interface_id, uint64_t schema_hash,
                                        const void* ops);
int32_t nv_runtime_register_wire_bridge(uint32_t interface_id, uint64_t schema_hash,
                                        NvDirectWireBridgeFn bridge_fn);
}

namespace {

using RegisterStorageFn = void* (*)(void*, void*, const uint8_t*, size_t);
using UnregisterStorageFn = void (*)(void*, void*);

std::vector<uint8_t> to_bytes(std::string_view s) {
  return std::vector<uint8_t>(reinterpret_cast<const uint8_t*>(s.data()),
                              reinterpret_cast<const uint8_t*>(s.data()) + s.size());
}

std::filesystem::path resolve_storage_dylib() {
  if (const char* env = std::getenv("NV_STORAGE_DYLIB"); env != nullptr && env[0] != '\0') {
    return std::filesystem::path(env);
  }
  auto cur = std::filesystem::path(__FILE__).parent_path();
  while (!cur.empty() && cur != cur.parent_path()) {
    if (std::filesystem::exists(cur / "Cargo.lock")) {
#if defined(__APPLE__)
      const char* name = "libnv_storage_cxx_example.dylib";
#elif defined(_WIN32)
      const char* name = "nv_storage_cxx_example.dll";
#else
      const char* name = "libnv_storage_cxx_example.so";
#endif
      return cur / "packages/modules/storage/example/cxx/ffi/target/debug" / name;
    }
    cur = cur.parent_path();
  }
  return {};
}

}  // namespace

int main() {
  const auto lib_path = resolve_storage_dylib();
  assert(!lib_path.empty() && std::filesystem::exists(lib_path));

#if defined(_WIN32)
  HMODULE lib = LoadLibraryW(lib_path.c_str());
  assert(lib != nullptr);
  auto reg_fn = reinterpret_cast<RegisterStorageFn>(
      GetProcAddress(lib, "nv_storage_runtime_service_register"));
  auto unreg_fn = reinterpret_cast<UnregisterStorageFn>(
      GetProcAddress(lib, "nv_storage_runtime_service_unregister"));
#else
  void* lib = dlopen(lib_path.c_str(), RTLD_NOW | RTLD_LOCAL);
  assert(lib != nullptr);
  auto reg_fn = reinterpret_cast<RegisterStorageFn>(
      dlsym(lib, "nv_storage_runtime_service_register"));
  auto unreg_fn = reinterpret_cast<UnregisterStorageFn>(
      dlsym(lib, "nv_storage_runtime_service_unregister"));
#endif
  assert(reg_fn != nullptr && unreg_fn != nullptr);

  const auto wal_dir =
      std::filesystem::temp_directory_path() / "nv_cpp_storage_router_test";
  std::error_code ec;
  std::filesystem::remove_all(wal_dir, ec);
  std::filesystem::create_directories(wal_dir, ec);
  assert(!ec);

  const std::string wal_dir_str = wal_dir.string();
  void* svc = reg_fn(
      reinterpret_cast<void*>(&nv_runtime_register_host_ops),
      reinterpret_cast<void*>(&nv_runtime_register_wire_bridge),
      reinterpret_cast<const uint8_t*>(wal_dir_str.data()),
      wal_dir_str.size());
  assert(svc != nullptr);

  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  assert(api != nullptr);
  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
  assert(session.has_value());

  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  nv::hybrid::StorageClient client(router);

  const auto key = to_bytes("cpp_router_key");
  const std::vector<uint8_t> val{0x00u, 0xDEu, 0xADu, 0xBEu, 0xEFu, 0x55u};

  auto missing = client.get("cpp_ns", key);
  assert(missing.has_value() && !missing.value().has_value());

  assert(client.put("cpp_ns", key, val).has_value());
  auto read1 = client.get("cpp_ns", key);
  assert(read1.has_value() && read1.value().has_value() && read1.value().value() == val);

  // Invalid namespace propagates NV_MOD_INVALID_ARG from Rust DirectStorageEngine through libnv_runtime.
  auto bad = client.put("../escape", key, val);
  assert(!bad.has_value());
  assert(bad.error().code() == NV_MOD_INVALID_ARG);

  // Reopen fresh DirectStorageEngine on same WAL directory to verify durability through libnv_runtime.
  unreg_fn(reinterpret_cast<void*>(&nv_runtime_unregister_host_ops), svc);
  svc = reg_fn(
      reinterpret_cast<void*>(&nv_runtime_register_host_ops),
      reinterpret_cast<void*>(&nv_runtime_register_wire_bridge),
      reinterpret_cast<const uint8_t*>(wal_dir_str.data()),
      wal_dir_str.size());
  assert(svc != nullptr);

  auto reopened = client.get("cpp_ns", key);
  assert(reopened.has_value() && reopened.value().has_value() && reopened.value().value() == val);

  auto del1 = client.delete_("cpp_ns", key);
  assert(del1.has_value() && del1.value() == true);
  auto del2 = client.delete_("cpp_ns", key);
  assert(del2.has_value() && del2.value() == false);
  auto after_del = client.get("cpp_ns", key);
  assert(after_del.has_value() && !after_del.value().has_value());

  router->shutdown();
  unreg_fn(reinterpret_cast<void*>(&nv_runtime_unregister_host_ops), svc);
  std::filesystem::remove_all(wal_dir, ec);

  std::cout << "storage C++ StorageClient live libnv_runtime tests passed\n";
  return 0;
}
