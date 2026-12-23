// Verifies `nv::hybrid::StorageClient` over `nv::host::RuntimeRouterTransport` backed by the
// shared `libnv_runtime` and dynamically linked `libnativeview_storage` (auto-registered on load).

#include <nv/host/runtime_session.hpp>
#include <nv/host/service_transport.hpp>
#include <nv/storage/StorageHybridSpec.generated.hpp>

#include <cstdint>
#include <cstdlib>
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

void require(bool cond, const char* msg) {
  if (!cond) {
    std::cerr << "FAIL: " << msg << "\n";
    std::abort();
  }
}

std::string_view as_sv(const std::vector<uint8_t>& v) {
  return std::string_view(reinterpret_cast<const char*>(v.data()), v.size());
}

}  // namespace

int main() {
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  require(api != nullptr, "nv_runtime_get_interface");
  auto session = nv::host::RuntimeSession::create(
      api, nv::host::RuntimeSession::default_config(1u, 390.0f, 844.0f, 2.0f));
  require(session.has_value(), "RuntimeSession::create");

  auto router = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  nv::hybrid::StorageClient client(router);

  // 1. Verify load-time auto-registration works immediately with zero manual register calls.
  require(client.put("autoload_ns", "autoload_key", "autoload_ok").has_value(), "autoload put");
  auto auto_got = client.get("autoload_ns", "autoload_key");
  require(auto_got.has_value() && auto_got.value().has_value() && as_sv(*auto_got.value()) == "autoload_ok",
          "autoload get");

  // Direct string args: empty value, non-ASCII/emoji UTF-8, embedded NUL, mixed string key + binary value.
  require(client.put("autoload_ns", "empty_val_key", "").has_value(), "empty value put");
  auto empty_got = client.get("autoload_ns", "empty_val_key");
  require(empty_got.has_value() && empty_got.value().has_value() && empty_got.value()->empty(), "empty value get");

  require(client.put("autoload_ns", "emoji:🔑", "héllo 🌍 日本語").has_value(), "emoji put");
  auto emoji_got = client.get("autoload_ns", "emoji:🔑");
  require(emoji_got.has_value() && emoji_got.value().has_value() && as_sv(*emoji_got.value()) == "héllo 🌍 日本語",
          "emoji get");

  const std::string_view nul_key("k\0nul", 5u);
  const std::string_view nul_val("v\0nul", 5u);
  require(client.put("autoload_ns", nul_key, nul_val).has_value(), "embedded NUL put");
  auto nul_got = client.get("autoload_ns", nul_key);
  require(nul_got.has_value() && nul_got.value().has_value() && as_sv(*nul_got.value()) == nul_val,
          "embedded NUL get");

  // 2. Point the auto-registered module at a fresh WAL directory and verify persistence across reopen.
  const auto wal_dir =
      std::filesystem::temp_directory_path() / "nv_cpp_storage_router_test";
  std::error_code ec;
  std::filesystem::remove_all(wal_dir, ec);
  std::filesystem::create_directories(wal_dir, ec);
  require(!ec, "create wal_dir");

  const std::string wal_dir_str = wal_dir.string();
  require(nv_mod_storage_set_data_dir(
              reinterpret_cast<const uint8_t*>(wal_dir_str.data()), wal_dir_str.size()) == 0,
          "nv_mod_storage_set_data_dir");

  constexpr std::string_view key = "cpp_router_key";
  const std::vector<uint8_t> val{0x00u, 0xDEu, 0xADu, 0xBEu, 0xEFu, 0x55u};

  auto missing = client.get("cpp_ns", key);
  require(missing.has_value() && !missing.value().has_value(), "missing get");

  require(client.put("cpp_ns", key, val).has_value(), "wal put");
  auto read1 = client.get("cpp_ns", key);
  require(read1.has_value() && read1.value().has_value() && read1.value().value() == val, "wal get");

  // Invalid namespace propagates NV_MOD_INVALID_ARG from Rust DirectStorageEngine through libnv_runtime.
  auto bad = client.put("../escape", key, val);
  require(!bad.has_value(), "invalid ns rejected");
  require(bad.error().code() == NV_MOD_INVALID_ARG, "invalid ns code");

  // Reopen fresh DirectStorageEngine on same WAL directory to verify durability through libnv_runtime.
  require(nv_mod_storage_reregister_runtime() == 0, "reregister_runtime");

  auto reopened = client.get("cpp_ns", key);
  require(reopened.has_value() && reopened.value().has_value() && reopened.value().value() == val,
          "reopened get");

  auto del1 = client.delete_("cpp_ns", key);
  require(del1.has_value() && del1.value() == true, "del1");
  auto del2 = client.delete_("cpp_ns", key);
  require(del2.has_value() && del2.value() == false, "del2");
  auto after_del = client.get("cpp_ns", key);
  require(after_del.has_value() && !after_del.value().has_value(), "after_del");

  router->shutdown();
  nv_mod_storage_unregister_runtime();
  std::filesystem::remove_all(wal_dir, ec);

  std::cout << "storage C++ StorageClient live libnv_runtime tests passed\n";
  return 0;
}
