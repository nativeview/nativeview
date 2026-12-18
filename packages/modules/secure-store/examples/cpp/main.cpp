#include <nv/secure_store/SecureStoreHybridSpec.generated.hpp>

#include <cassert>
#include <cstdint>
#include <iostream>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <utility>
#include <vector>

namespace {

using nv::hybrid::SecureStoreClient;
using nv::hybrid::SecureStoreProvider;

class DemoSecureStoreProvider final : public SecureStoreProvider {
 public:
  std::optional<std::vector<uint8_t>> get(NvSurfaceToken, std::string_view svc,
                                          std::string_view acct) override {
    auto it = map.find({std::string(svc), std::string(acct)});
    return it == map.end() ? std::nullopt : std::optional<std::vector<uint8_t>>(it->second);
  }
  void set(NvSurfaceToken, std::string_view svc, std::string_view acct,
           std::span<const uint8_t> secret) override {
    map[{std::string(svc), std::string(acct)}] = std::vector<uint8_t>(secret.begin(), secret.end());
  }
  bool delete_(NvSurfaceToken, std::string_view svc, std::string_view acct) override {
    return map.erase({std::string(svc), std::string(acct)}) > 0u;
  }

  std::map<std::pair<std::string, std::string>, std::vector<uint8_t>> map;
};

std::optional<std::vector<uint8_t>> run_quickstart() {
  // #region quickstart
  SecureStoreClient store;
  const std::vector<uint8_t> token{'s', 'k', '_', 'd', 'e', 'm', 'o'};
  (void)store.set("com.example.myapp", "api-token", token);
  auto secret = store.get("com.example.myapp", "api-token");
  (void)store.delete_("com.example.myapp", "api-token");
  // #endregion quickstart
  assert(secret.has_value());
  return *secret;
}

}  // namespace

int main() {
  auto provider = std::make_shared<DemoSecureStoreProvider>();
  nv::host::ServiceRegistry::register_provider(SecureStoreClient::kServiceId, provider);
  const auto got = run_quickstart();
  assert(got.has_value() && got->size() == 7u);
  assert(provider->map.empty());
  nv::host::ServiceRegistry::unregister_provider(SecureStoreClient::kServiceId);
  std::cout << "C++ SecureStoreClient example passed\n";
  return 0;
}
