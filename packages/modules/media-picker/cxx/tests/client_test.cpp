// Verifies `nv::hybrid::MediaPickerClient` over:
// 1. Default `MediaPickerClient()` via `nv::host::ServiceRegistry` + explicit in-process `MediaPickerProvider`
// 2. Wire-level `nv::host::ServiceTransport` (sync, async, cancellation, errors, events fan-out,
//    RAII unsubscribe, bounded drop-oldest buffering, malformed payload resilience)
// 3. Live `libnv_runtime` `nv::host::RuntimeRouterTransport` (`wire_to_direct_media_picker`,
//    `DirectEventHub`, `push_host_event`, concurrent subscribe/emit stress, and lifetime safety).

#include <nv/host/testing/runtime_loader.hpp>
#include <nv/media_picker/MediaPickerHybridSpec.generated.hpp>

#include <atomic>
#include <cassert>
#include <cstdint>
#include <cstring>
#include <deque>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <thread>
#include <unordered_map>
#include <vector>

namespace {

using nv::hybrid::EmbeddedCloseReason;
using nv::hybrid::EmbeddedPickerOptions;
using nv::hybrid::MediaCameraFacing;
using nv::hybrid::MediaCaptureMode;
using nv::hybrid::MediaFilter;
using nv::hybrid::MediaKind;
using nv::hybrid::MediaPickerCapabilities;
using nv::hybrid::MediaPickerClient;
using nv::hybrid::MediaPickerEmbeddedClosedEvent;
using nv::hybrid::MediaPickerErrorEvent;
using nv::hybrid::MediaPickerHostRegistration;
using nv::hybrid::MediaPickerOptions;
using nv::hybrid::MediaPickerProvider;
using nv::hybrid::MediaPickerSelectionChangedEvent;
using nv::hybrid::PickedMedia;
using nv::hybrid::SystemCaptureOptions;

PickedMedia make_item(std::string id, std::string uri, MediaKind kind = MediaKind::Image) {
  PickedMedia m{};
  m.assetId = std::move(id);
  m.uriOrPath = std::move(uri);
  m.mimeType = (kind == MediaKind::Video) ? "video/mp4" : "image/jpeg";
  m.kind = kind;
  m.width = 1600u;
  m.height = 1200u;
  m.durationMs = (kind == MediaKind::Video) ? 4500u : 0u;
  m.fileSizeBytes = 24576u;
  m.thumbnailUri = "file:///tmp/thumb.jpg";
  return m;
}

class MemoryMediaPickerProvider final : public MediaPickerProvider {
 public:
  int calls = 0;
  uint64_t last_cancelled = 0u;
  bool defer_pick = false;
  std::function<void(int32_t, std::vector<PickedMedia>)> deferred_pick_cb;
  uint32_t next_id = 1u;
  std::unordered_map<uint32_t, EmbeddedPickerOptions> sessions;
  std::vector<std::string> last_deselected;

  MediaPickerCapabilities capabilities(NvSurfaceToken) override {
    ++calls;
    return MediaPickerCapabilities{true, true, true, true, true, true, 0u, 0u};
  }

  void pickMedia(NvSurfaceToken, uint64_t, const MediaPickerOptions& opts,
                 std::function<void(int32_t, std::vector<PickedMedia>)> on_done) override {
    ++calls;
    if (opts.maxSelection > 100u) {
      on_done(NV_MOD_INVALID_ARG, {});
      return;
    }
    if (defer_pick) {
      deferred_pick_cb = std::move(on_done);
      return;
    }
    on_done(NV_MOD_OK, {make_item("asset-1", "file:///tmp/photo1.jpg")});
  }

  void captureMedia(NvSurfaceToken, uint64_t, const SystemCaptureOptions& opts,
                    std::function<void(int32_t, std::optional<PickedMedia>)> on_done) override {
    ++calls;
    if (opts.maxVideoDurationSecs > 3600u) {
      on_done(NV_MOD_INVALID_ARG, std::nullopt);
      return;
    }
    if (opts.facing == MediaCameraFacing::Front) {
      on_done(NV_MOD_OK_NONE, std::nullopt);
      return;
    }
    on_done(NV_MOD_OK, make_item("cap-1", "file:///tmp/cap.jpg",
                                 opts.mode == MediaCaptureMode::Video ? MediaKind::Video : MediaKind::Image));
  }

  uint32_t openEmbedded(NvSurfaceToken, const EmbeddedPickerOptions& opts) override {
    ++calls;
    const uint32_t id = next_id++;
    sessions[id] = opts;
    return id;
  }

  void updateEmbedded(NvSurfaceToken, uint32_t picker_id, const EmbeddedPickerOptions& opts) override {
    ++calls;
    if (!sessions.contains(picker_id)) {
      throw nv::host::DirectError(NV_MOD_NOT_FOUND, "missing embedded picker");
    }
    sessions[picker_id] = opts;
  }

  void deselectItems(NvSurfaceToken, uint32_t picker_id, const std::vector<std::string>& asset_ids) override {
    ++calls;
    if (!sessions.contains(picker_id)) {
      throw nv::host::DirectError(NV_MOD_NOT_FOUND, "missing embedded picker");
    }
    last_deselected = asset_ids;
  }

  void closeEmbedded(NvSurfaceToken, uint32_t picker_id) override {
    ++calls;
    if (sessions.erase(picker_id) == 0u) {
      throw nv::host::DirectError(NV_MOD_NOT_FOUND, "missing embedded picker");
    }
  }

  void cancel(NvSurfaceToken, uint64_t request_id) override {
    last_cancelled = request_id;
    if (deferred_pick_cb) {
      auto cb = std::move(deferred_pick_cb);
      cb(NV_MOD_CANCELLED, {});
    }
  }
};

class MemoryMediaPickerTransport final : public nv::host::ServiceTransport {
 public:
  uint32_t next_id = 10u;
  int wire_calls = 0;

  nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != MediaPickerClient::kServiceId) {
      return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_UNSUPPORTED, "service"));
    }
    ++wire_calls;
    nv::host::WireWriter w;
    switch (method_id) {
      case NV_MOD_MEDIA_PICKER_METHOD_CAPABILITIES:
        MediaPickerCapabilities{true, true, true, true, true, false, 0u, 0u}.encode_wire(w);
        break;
      case NV_MOD_MEDIA_PICKER_METHOD_OPEN_EMBEDDED: {
        nv::host::WireReader r(request);
        auto opts = EmbeddedPickerOptions::decode_wire(r);
        if (!r.ok() || !r.require_end()) {
          return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_CODEC, "bad opts"));
        }
        (void)opts;
        w.put_u32(next_id++);
        break;
      }
      case NV_MOD_MEDIA_PICKER_METHOD_UPDATE_EMBEDDED:
      case NV_MOD_MEDIA_PICKER_METHOD_DESELECT_ITEMS:
      case NV_MOD_MEDIA_PICKER_METHOD_CLOSE_EMBEDDED: {
        nv::host::WireReader r(request);
        const uint32_t id = r.read_u32();
        if (id == 0u) {
          return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_NOT_FOUND, "not found"));
        }
        break;
      }
      default:
        return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_UNSUPPORTED, "method"));
    }
    auto bytes = w.bytes();
    return std::vector<uint8_t>(bytes.begin(), bytes.end());
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>)> on_done) override {
    if (service_id != MediaPickerClient::kServiceId) {
      if (on_done) on_done(nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_UNSUPPORTED, "svc")));
      return {};
    }
    ++wire_calls;
    nv::host::WireWriter w;
    if (method_id == NV_MOD_MEDIA_PICKER_METHOD_PICK_MEDIA) {
      nv::host::WireReader r(request);
      auto opts = MediaPickerOptions::decode_wire(r);
      if (!r.ok() || !r.require_end()) {
        if (on_done) on_done(nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_CODEC, "bad")));
        return {};
      }
      (void)opts;
      const std::vector<PickedMedia> out{make_item("wire-1", "content://media/1")};
      w.put_len(out.size());
      for (const auto& m : out) m.encode_wire(w);
    } else if (method_id == NV_MOD_MEDIA_PICKER_METHOD_CAPTURE_MEDIA) {
      nv::host::WireReader r(request);
      auto opts = SystemCaptureOptions::decode_wire(r);
      if (!r.ok() || !r.require_end()) {
        if (on_done) on_done(nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_CODEC, "bad")));
        return {};
      }
      (void)opts;
      w.put_bool(true);
      make_item("wire-cap", "file:///tmp/wire-cap.mp4", MediaKind::Video).encode_wire(w);
    } else {
      if (on_done) on_done(nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_UNSUPPORTED, "m")));
      return {};
    }
    auto bytes = w.bytes();
    if (on_done) on_done(std::vector<uint8_t>(bytes.begin(), bytes.end()));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t service_id,
      std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> on_event) override {
    if (service_id != MediaPickerClient::kServiceId || !on_event) return {};
    const uint64_t id = ++next_sub_id_;
    subs_.push_back(Sub{id, std::move(on_event)});
    return nv::host::EventSubscription([this, id]() {
      for (size_t i = 0u; i < subs_.size(); ++i) {
        if (subs_[i].id == id) {
          subs_.erase(subs_.begin() + static_cast<ptrdiff_t>(i));
          break;
        }
      }
    });
  }

  void emit_raw(uint32_t event_id, std::span<const uint8_t> payload) {
    auto snapshot = subs_;
    for (const auto& s : snapshot) s.fn(event_id, 0u, payload);
  }

  void emit_selection(uint32_t picker_id, const std::vector<PickedMedia>& items) {
    nv::host::WireWriter w;
    MediaPickerSelectionChangedEvent{picker_id, items}.encode_wire(w);
    emit_raw(NV_MOD_MEDIA_PICKER_EVENT_SELECTION_CHANGED, w.bytes());
  }

  void emit_closed(uint32_t picker_id, EmbeddedCloseReason reason) {
    nv::host::WireWriter w;
    MediaPickerEmbeddedClosedEvent{picker_id, reason}.encode_wire(w);
    emit_raw(NV_MOD_MEDIA_PICKER_EVENT_EMBEDDED_CLOSED, w.bytes());
  }

  void emit_error(uint32_t picker_id, int32_t code, std::string msg) {
    nv::host::WireWriter w;
    MediaPickerErrorEvent{picker_id, code, std::move(msg)}.encode_wire(w);
    emit_raw(NV_MOD_MEDIA_PICKER_EVENT_ERROR, w.bytes());
  }

  [[nodiscard]] size_t subscriber_count() const noexcept { return subs_.size(); }

 private:
  struct Sub {
    uint64_t id;
    std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> fn;
  };
  uint64_t next_sub_id_ = 0u;
  std::vector<Sub> subs_;
};

void test_in_process_and_default_registry() {
  auto provider = std::make_shared<MemoryMediaPickerProvider>();
  nv::host::ServiceRegistry::register_provider(MediaPickerClient::kServiceId, provider);
  MediaPickerClient client;

  auto caps = client.capabilities();
  assert(caps.has_value() && caps->supportsPhotoPicker && caps->supportsEmbeddedPicker);

  std::vector<PickedMedia> picked;
  (void)client.pick_media(MediaPickerOptions{MediaFilter::Images, 3u, true, true, {}}, [&](auto res) {
    assert(res.has_value());
    picked = std::move(res.value());
  });
  assert(picked.size() == 1u && picked[0].assetId == "asset-1");

  // Validation error path
  int32_t err_code = 0;
  (void)client.pick_media(MediaPickerOptions{MediaFilter::Images, 999u, false, false, {}}, [&](auto res) {
    assert(!res.has_value());
    err_code = res.error().code();
  });
  assert(err_code == NV_MOD_INVALID_ARG);

  // Cancellation path
  provider->defer_pick = true;
  int32_t cancel_code = 0;
  auto handle = client.pick_media(MediaPickerOptions{MediaFilter::Images, 1u, false, false, {}}, [&](auto res) {
    assert(!res.has_value());
    cancel_code = res.error().code();
  });
  handle.cancel();
  assert(provider->last_cancelled != 0u && cancel_code == NV_MOD_CANCELLED);
  provider->defer_pick = false;

  // Capture returns item or nullopt on cancel
  std::optional<PickedMedia> cap_out;
  (void)client.capture_media(SystemCaptureOptions{MediaCaptureMode::Photo, MediaCameraFacing::Back, 0u}, [&](auto r) {
    assert(r.has_value());
    cap_out = r.value();
  });
  assert(cap_out.has_value() && cap_out->assetId == "cap-1");

  bool got_none = false;
  (void)client.capture_media(SystemCaptureOptions{MediaCaptureMode::Photo, MediaCameraFacing::Front, 0u}, [&](auto r) {
    assert(r.has_value() && !r.value().has_value());
    got_none = true;
  });
  assert(got_none);

  // Embedded lifecycle + NotFound error
  auto id = client.open_embedded(EmbeddedPickerOptions{MediaFilter::Images, 4u, true, true, true, true, 0u, {}});
  assert(id.has_value() && *id > 0u);
  assert(client.update_embedded(*id, EmbeddedPickerOptions{MediaFilter::ImagesAndVideos, 8u, true, true, true, true, 0u, {}}).has_value());
  assert(client.deselect_items(*id, {"asset-1"}).has_value());
  assert(provider->last_deselected.size() == 1u && provider->last_deselected[0] == "asset-1");
  assert(client.close_embedded(*id).has_value());
  auto missing = client.close_embedded(*id);
  assert(!missing.has_value() && missing.error().code() == NV_MOD_NOT_FOUND);

  nv::host::ServiceRegistry::unregister_provider(MediaPickerClient::kServiceId);
}

void test_wire_transport_and_events() {
  auto tx = std::make_shared<MemoryMediaPickerTransport>();
  MediaPickerClient client(tx);

  assert(client.capabilities().value().supportsPhotoPicker);
  bool pick_ok = false;
  (void)client.pick_media(MediaPickerOptions{MediaFilter::Images, 2u, false, false, {}}, [&](auto r) {
    assert(r.has_value() && r->size() == 1u && (*r)[0].assetId == "wire-1");
    pick_ok = true;
  });
  assert(pick_ok);

  bool cap_ok = false;
  (void)client.capture_media(SystemCaptureOptions{MediaCaptureMode::Video, MediaCameraFacing::Back, 30u}, [&](auto r) {
    assert(r.has_value() && r->has_value() && (*r)->kind == MediaKind::Video);
    cap_ok = true;
  });
  assert(cap_ok);

  const uint32_t pid = client.open_embedded(EmbeddedPickerOptions{MediaFilter::Images, 3u, false, true, false, false, 0u, {}}).value();
  assert(pid == 10u);
  assert(!client.close_embedded(0u).has_value());

  // Multi-subscriber fan-out, RAII unsubscribe, malformed frame resilience, bounded ring buffer.
  std::vector<size_t> sub_a_counts;
  std::vector<size_t> sub_b_counts;
  std::vector<EmbeddedCloseReason> closed_reasons;
  std::vector<int32_t> error_codes;

  auto sub_a = client.on_selection_changed([&](const MediaPickerSelectionChangedEvent& ev) {
    sub_a_counts.push_back(ev.items.size());
  });
  {
    auto sub_b = client.on_selection_changed([&](const MediaPickerSelectionChangedEvent& ev) {
      sub_b_counts.push_back(ev.items.size());
    });
    auto sub_close = client.on_embedded_closed([&](const MediaPickerEmbeddedClosedEvent& ev) {
      closed_reasons.push_back(ev.reason);
    });
    auto sub_err = client.on_error([&](const MediaPickerErrorEvent& ev) {
      error_codes.push_back(ev.code);
    });
    assert(tx->subscriber_count() == 4u);

    const std::vector<uint8_t> bad{0xFFu, 0x01u};
    tx->emit_raw(NV_MOD_MEDIA_PICKER_EVENT_SELECTION_CHANGED, bad);
    tx->emit_selection(pid, {make_item("a", "file:///a.jpg")});
    tx->emit_closed(pid, EmbeddedCloseReason::UserDismissed);
    tx->emit_error(pid, NV_MOD_IO_ERROR, "disk full");
  }
  assert(tx->subscriber_count() == 1u);
  tx->emit_selection(pid, {make_item("a", "file:///a.jpg"), make_item("b", "file:///b.jpg")});
  assert(sub_a_counts.size() == 2u && sub_a_counts[0] == 1u && sub_a_counts[1] == 2u);
  assert(sub_b_counts.size() == 1u && sub_b_counts[0] == 1u);
  assert(closed_reasons.size() == 1u && closed_reasons[0] == EmbeddedCloseReason::UserDismissed);
  assert(error_codes.size() == 1u && error_codes[0] == NV_MOD_IO_ERROR);
  sub_a.reset();
  assert(tx->subscriber_count() == 0u);

  // Bounded ring buffer under burst load.
  std::deque<uint32_t> ring;
  size_t dropped = 0u;
  auto ring_sub = client.on_selection_changed([&](const MediaPickerSelectionChangedEvent& ev) {
    if (ring.size() >= 2u) {
      ring.pop_front();
      ++dropped;
    }
    ring.push_back(ev.pickerId);
  });
  for (uint32_t i = 1u; i <= 5u; ++i) {
    tx->emit_selection(i, {});
  }
  assert(dropped == 3u && ring.size() == 2u && ring[0] == 4u && ring[1] == 5u);
  ring_sub.reset();
}

void test_live_runtime_router_transport() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value() && "NV_RUNTIME_LIB must point to libnv_runtime");
  auto session = rt->create_session();
  assert(session.has_value());

  MemoryMediaPickerProvider provider;
  MediaPickerHostRegistration reg(provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModMediaPickerHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != MediaPickerClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = MediaPickerHostRegistration::wire_to_direct_media_picker(
        ctx, {0u, 0u}, request_id, method_id, req.ptr, req.len, on_done, &reply);
    if (rc < 0) return rc;
    if (reply.status < 0) return reply.status;
    if (out_len != nullptr) *out_len = reply.bytes.size();
    if (reply.bytes.size() > out_cap) return NV_HOST_BUFFER_TOO_SMALL;
    if (!reply.bytes.empty() && out_buf != nullptr) {
      std::memcpy(out_buf, reply.bytes.data(), reply.bytes.size());
    }
    return NV_HOST_OK;
  };
  assert(session->set_host_callbacks(&hcb) == NV_RUNTIME_OK);

  auto tx = std::make_shared<nv::host::RuntimeRouterTransport>(*session);
  MediaPickerClient client(tx);

  assert(client.capabilities().value().supportsPhotoPicker);
  const uint32_t pid = client.open_embedded(EmbeddedPickerOptions{MediaFilter::Images, 2u, true, true, false, false, 0u, {}}).value();
  assert(pid == 1u);

  const NvDirectEventSink sink{nullptr, rt->api()->direct_event_emit};
  std::vector<uint32_t> live_seen;
  auto sub = client.on_selection_changed([&](const MediaPickerSelectionChangedEvent& ev) {
    live_seen.push_back(ev.pickerId);
  });
  assert(MediaPickerHostRegistration::pushSelectionChanged(sink, {0u, 0u}, pid, {make_item("live-1", "file:///live.jpg")}) >= 0);
  assert(live_seen.size() == 1u && live_seen[0] == pid);
  sub.reset();

  // Concurrent subscribe/unsubscribe + emit stress on live RuntimeRouterTransport.
  {
    std::atomic<bool> stop{false};
    std::atomic<size_t> delivered{0u};
    std::vector<std::thread> workers;
    for (int t = 0; t < 4; ++t) {
      workers.emplace_back([&]() {
        for (int i = 0; i < 60; ++i) {
          auto s = client.on_embedded_closed([&](const MediaPickerEmbeddedClosedEvent&) {
            delivered.fetch_add(1u, std::memory_order_relaxed);
          });
          std::this_thread::yield();
          s.reset();
        }
      });
    }
    std::thread emitter([&]() {
      while (!stop.load(std::memory_order_relaxed)) {
        (void)MediaPickerHostRegistration::pushEmbeddedClosed(sink, {0u, 0u}, pid, EmbeddedCloseReason::Programmatic);
      }
    });
    for (auto& w : workers) w.join();
    stop.store(true, std::memory_order_relaxed);
    emitter.join();
    assert(delivered.load(std::memory_order_relaxed) > 0u);
  }

  assert(client.close_embedded(pid).has_value());
  auto dangling = client.on_error([](const MediaPickerErrorEvent&) {});
  tx.reset();
  dangling.reset();
  (void)session->clear_host_callbacks();
  reg.unregister();
}

}  // namespace

int main() {
  test_in_process_and_default_registry();
  test_wire_transport_and_events();
  test_live_runtime_router_transport();
  std::cout << "media-picker C++ MediaPickerClient tests passed\n";
  return 0;
}
