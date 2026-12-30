#include <nv/host/service_transport.hpp>
#include <nv/sync/SyncHybridSpec.generated.hpp>

#include <iostream>
#include <memory>
#include <string>
#include <unordered_map>
#include <vector>

namespace {

/// Minimal local wire transport for standalone example execution.
/// In apps, link `nv::sync_lib` + `nv::runtime_shared` so `SyncClient{}` uses the live Rust engine.
class LocalSyncTransport final : public nv::host::ServiceTransport {
 public:
  nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    using namespace nv::hybrid;
    if (service_id != SyncClient::kServiceId) {
      return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unknown service"));
    }
    WireReader r(request);
    WireWriter w;
    switch (method_id) {
      case NV_MOD_SYNC_METHOD_CREATE_ROOM: {
        if (request.empty()) {
          return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_INVALID_ARG, "room name must not be empty"));
        }
        if (!nv_utf8_valid(request.data(), request.size())) {
          return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_CODEC, "invalid UTF-8 room name"));
        }
        w.put_u64(++next_room_);
        return w.take_bytes();
      }
      case NV_MOD_SYNC_METHOD_DESTROY_ROOM: {
        (void)r.read_u64();
        return std::vector<uint8_t>{};
      }
      case NV_MOD_SYNC_METHOD_SET_LWW: {
        (void)r.read_u64();
        std::string key(r.read_str());
        auto val = SyncValue::decode_wire(r);
        (void)r.read_u64();
        values_[key] = val;
        SyncOpId{1u, ++seq_}.encode_wire(w);
        return w.take_bytes();
      }
      case NV_MOD_SYNC_METHOD_GET_LWW: {
        (void)r.read_u64();
        std::string key(r.read_str());
        auto it = values_.find(key);
        if (it == values_.end()) {
          w.put_u8(0);
        } else {
          w.put_u8(1);
          it->second.encode_wire(w);
        }
        return w.take_bytes();
      }
      case NV_MOD_SYNC_METHOD_COUNTER_INCREMENT: {
        (void)r.read_u64();
        std::string key(r.read_str());
        counter_[key] += static_cast<int64_t>(r.read_u64());
        SyncOpId{1u, ++seq_}.encode_wire(w);
        return w.take_bytes();
      }
      case NV_MOD_SYNC_METHOD_COUNTER_VALUE: {
        (void)r.read_u64();
        std::string key(r.read_str());
        w.put_i64(counter_[key]);
        return w.take_bytes();
      }
      default:
        return nv::host::Unexpected<DirectError>(DirectError(NV_MOD_UNSUPPORTED, "unknown method"));
    }
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::hybrid::DirectError>)>
          on_done) override {
    if (on_done) on_done(invoke_sync(service_id, method_id, request));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t, std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)>) override {
    return {};
  }

 private:
  uint64_t next_room_ = 0;
  uint64_t seq_ = 0;
  std::unordered_map<std::string, nv::hybrid::SyncValue> values_;
  std::unordered_map<std::string, int64_t> counter_;
};

}  // namespace

int main() {
  nv::host::ServiceRegistry::set_default_transport(std::make_shared<LocalSyncTransport>());

  // #region quickstart
  nv::hybrid::SyncClient sync;
  auto room = sync.create_room("design-review").value();

  (void)sync.set_lww(room, "doc.title", nv::hybrid::SyncValue{nv::hybrid::SyncValue::Text{"Launch Plan"}}, 1000u).value();
  auto title = sync.get_lww(room, "doc.title").value();
  if (!title.has_value() || *title != nv::hybrid::SyncValue{nv::hybrid::SyncValue::Text{"Launch Plan"}}) {
    return 1;
  }

  (void)sync.counter_increment(room, "votes", 3u).value();
  if (sync.counter_value(room, "votes").value() != 3) {
    return 1;
  }
  // #endregion quickstart

  auto invalid = sync.create_room("");
  if (invalid.has_value() || invalid.error().code() != NV_MOD_INVALID_ARG) {
    std::cerr << "expected InvalidArg for an empty room name\n";
    return 1;
  }

  std::cout << "C++ SyncClient example passed\n";
  return 0;
}
