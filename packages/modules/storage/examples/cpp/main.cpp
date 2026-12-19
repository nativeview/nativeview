#include <nv/storage/StorageHybridSpec.generated.hpp>

#include <cassert>
#include <iostream>
#include <map>
#include <memory>
#include <string>
#include <string_view>
#include <vector>

namespace {

/// Minimal wire `nv::host::ServiceTransport` for standalone execution.
/// In a NativeView app, pass `nv::host::RuntimeRouterTransport` or default-construct
/// `nv::hybrid::StorageClient()` when linking the Rust WAL library directly.
class LocalStorageTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != NV_MOD_STORAGE_SERVICE_ID) {
      return nv::host::Unexpected<nv::hybrid::DirectError>(
          nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    nv::hybrid::WireReader r(request);
    const std::string ns(r.read_str());
    const auto key_span = r.read_bytes();
    const std::vector<uint8_t> key(key_span.begin(), key_span.end());
    if (method_id == NV_MOD_STORAGE_METHOD_GET) {
      if (!r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad get"));
      }
      const auto it = store_[ns].find(key);
      if (it == store_[ns].end()) return std::vector<uint8_t>{0u};
      std::vector<uint8_t> out(1u + it->second.size());
      out[0] = 1u;
      std::copy(it->second.begin(), it->second.end(), out.begin() + 1);
      return out;
    }
    if (method_id == NV_MOD_STORAGE_METHOD_PUT) {
      const auto val_span = r.read_bytes();
      const std::vector<uint8_t> val(val_span.begin(), val_span.end());
      if (!r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad put"));
      }
      store_[ns][key] = val;
      return std::vector<uint8_t>{};
    }
    if (method_id == NV_MOD_STORAGE_METHOD_DELETE) {
      if (!r.require_end()) {
        return nv::host::Unexpected<nv::hybrid::DirectError>(nv::hybrid::DirectError(NV_MOD_CODEC, "bad delete"));
      }
      const bool removed = store_[ns].erase(key) > 0u;
      nv::hybrid::WireWriter w;
      w.put_bool(removed);
      return std::vector<uint8_t>(w.bytes().begin(), w.bytes().end());
    }
    return nv::host::Unexpected<nv::hybrid::DirectError>(
        nv::hybrid::DirectError(NV_MOD_UNSUPPORTED, "unknown method"));
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError>)> on_done) override {
    if (on_done) on_done(invoke_sync(service_id, method_id, request));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }

 private:
  std::map<std::string, std::map<std::vector<uint8_t>, std::vector<uint8_t>>> store_;
};

}  // namespace

int main() {
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LocalStorageTransport>());

  // #region quickstart
  nv::hybrid::StorageClient storage;

  const std::string_view key_sv = "session:theme";
  const std::string_view val_sv = "dark";
  const std::vector<uint8_t> key(key_sv.begin(), key_sv.end());
  const std::vector<uint8_t> value(val_sv.begin(), val_sv.end());

  auto put = storage.put("prefs", key, value);
  auto loaded = storage.get("prefs", key);

  auto deleted = storage.delete_("prefs", key);
  auto after_delete = storage.get("prefs", key);
  // #endregion quickstart

  assert(put.has_value());
  assert(loaded.has_value() && loaded->has_value() && **loaded == value);
  assert(deleted.has_value() && *deleted == true);
  assert(after_delete.has_value() && !after_delete->has_value());
  const std::string text(reinterpret_cast<const char*>((*loaded)->data()), (*loaded)->size());
  std::cout << "C++ StorageClient example passed: " << text << "\n";
  return 0;
}
