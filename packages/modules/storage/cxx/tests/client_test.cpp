// Verifies `nv::hybrid::StorageClient` over `nv::host::RuntimeRouterTransport` backed by the
// shared `libnv_runtime` and dynamically linked `libnativeview_storage` (auto-registered on load).

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/storage/StorageHybridSpec.generated.hpp>

#include <cassert>
#include <cstdint>
#include <filesystem>
#include <iostream>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

extern "C" {
int32_t nv_mod_storage_set_data_dir(const uint8_t* ptr, size_t len);
int32_t nv_mod_storage_reregister_runtime();
void nv_mod_storage_unregister_runtime();
}

namespace {

std::vector<uint8_t> to_bytes(std::string_view s) {
  return std::vector<uint8_t>(reinterpret_cast<const uint8_t*>(s.data()),
                              reinterpret_cast<const uint8_t*>(s.data()) + s.size());
}

}  // namespace

int main() {
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  assert(api != nullptr);
  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
  assert(session.has_value());

  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  nv::hybrid::StorageClient client(router);

  // 1. Verify load-time auto-registration works immediately with zero manual register calls.
  const auto auto_key = to_bytes("autoload_key");
  const auto auto_val = to_bytes("autoload_ok");
  assert(client.put("autoload_ns", auto_key, auto_val).has_value());
  auto auto_got = client.get("autoload_ns", auto_key);
  assert(auto_got.has_value() && auto_got.value().has_value() && auto_got.value().value() == auto_val);

  // 2. Point the auto-registered module at a fresh WAL directory and verify persistence across reopen.
  const auto wal_dir =
      std::filesystem::temp_directory_path() / "nv_cpp_storage_router_test";
  std::error_code ec;
  std::filesystem::remove_all(wal_dir, ec);
  std::filesystem::create_directories(wal_dir, ec);
  assert(!ec);

  const std::string wal_dir_str = wal_dir.string();
  assert(nv_mod_storage_set_data_dir(
             reinterpret_cast<const uint8_t*>(wal_dir_str.data()), wal_dir_str.size()) == 0);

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
  assert(nv_mod_storage_reregister_runtime() == 0);

  auto reopened = client.get("cpp_ns", key);
  assert(reopened.has_value() && reopened.value().has_value() && reopened.value().value() == val);

  auto del1 = client.delete_("cpp_ns", key);
  assert(del1.has_value() && del1.value() == true);
  auto del2 = client.delete_("cpp_ns", key);
  assert(del2.has_value() && del2.value() == false);
  auto after_del = client.get("cpp_ns", key);
  assert(after_del.has_value() && !after_del.value().has_value());

  router->shutdown();
  nv_mod_storage_unregister_runtime();
  std::filesystem::remove_all(wal_dir, ec);

  std::cout << "storage C++ StorageClient live libnv_runtime tests passed\n";
  return 0;
}
