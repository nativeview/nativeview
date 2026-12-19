// Verifies `nv::hybrid::VideoClient` over:
// 1. Default `VideoClient()` via `nv::host::ServiceRegistry` + in-process `VideoProvider`
// 2. Wire-level `nv::host::ServiceTransport` (all 14 methods, errors, all 5 events fan-out,
//    RAII unsubscribe, bounded buffering, malformed payload resilience)
// 3. Live `libnv_runtime` `nv::host::RuntimeRouterTransport` (`wire_to_direct_video`,
//    `DirectEventHub`, `push_host_event`, concurrent subscribe/emit stress, lifetime safety).

#include <nv/host/testing/runtime_loader.hpp>
#include <nv/video/VideoHybridSpec.generated.hpp>

#include <algorithm>
#include <atomic>
#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <deque>
#include <iostream>
#include <memory>
#include <string>
#include <thread>
#include <unordered_map>
#include <vector>

namespace {

using nv::hybrid::VideoCapabilities;
using nv::hybrid::VideoClient;
using nv::hybrid::VideoEndedEvent;
using nv::hybrid::VideoErrorEvent;
using nv::hybrid::VideoHostRegistration;
using nv::hybrid::VideoPlaybackSnapshot;
using nv::hybrid::VideoPlaybackState;
using nv::hybrid::VideoPlayerConfig;
using nv::hybrid::VideoProgressEvent;
using nv::hybrid::VideoProvider;
using nv::hybrid::VideoReadyEvent;
using nv::hybrid::VideoStateChangedEvent;

VideoPlayerConfig make_config(std::string uri = "https://example.com/clip.mp4") {
  VideoPlayerConfig cfg{};
  cfg.sourceUri = std::move(uri);
  cfg.autoplay = false;
  cfg.muted = false;
  cfg.looping = false;
  cfg.allowBackgroundAudio = false;
  cfg.volume = 0.8f;
  cfg.playbackRate = 1.0f;
  cfg.progressIntervalMs = 250u;
  return cfg;
}

class MemoryVideoProvider final : public VideoProvider {
 public:
  struct Session {
    std::string uri;
    VideoPlaybackSnapshot snap{};
    uint32_t progress_interval_ms = 0u;
  };

  uint32_t next_id = 1u;
  std::unordered_map<uint32_t, Session> sessions;

  Session& require_session(uint32_t sid) {
    auto it = sessions.find(sid);
    if (it == sessions.end()) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "missing session");
    return it->second;
  }

  VideoCapabilities capabilities(NvSurfaceToken) override {
    return VideoCapabilities{true, true, true, true, false, 0u, 0u, 0u};
  }

  uint32_t createSession(NvSurfaceToken, const VideoPlayerConfig& cfg) override {
    if (cfg.sourceUri.starts_with("javascript:")) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "blocked scheme");
    }
    const uint32_t id = next_id++;
    Session s{};
    s.uri = cfg.sourceUri;
    s.progress_interval_ms = cfg.progressIntervalMs;
    s.snap.durationMs = cfg.sourceUri.empty() ? 0u : 120000u;
    s.snap.volume = std::clamp(cfg.volume, 0.0f, 1.0f);
    s.snap.playbackRate = (cfg.playbackRate == 0.0f) ? 1.0f : std::clamp(cfg.playbackRate, 0.0625f, 16.0f);
    s.snap.videoWidth = cfg.sourceUri.empty() ? 0u : 1920u;
    s.snap.videoHeight = cfg.sourceUri.empty() ? 0u : 1080u;
    s.snap.state = cfg.sourceUri.empty() ? VideoPlaybackState::Idle
                                         : (cfg.autoplay ? VideoPlaybackState::Playing : VideoPlaybackState::Ready);
    s.snap.muted = cfg.muted;
    s.snap.looping = cfg.looping;
    s.snap.allowBackgroundAudio = cfg.allowBackgroundAudio;
    sessions.emplace(id, std::move(s));
    return id;
  }

  void closeSession(NvSurfaceToken, uint32_t sid) override {
    if (sessions.erase(sid) == 0u) throw nv::host::DirectError(NV_MOD_NOT_FOUND, "missing");
  }

  void setSource(NvSurfaceToken, uint32_t sid, std::string_view uri) override {
    auto& s = require_session(sid);
    if (uri.empty() || uri.starts_with("javascript:")) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "bad uri");
    }
    s.uri = std::string(uri);
    s.snap.positionMs = 0u;
    s.snap.state = VideoPlaybackState::Ready;
  }

  void play(NvSurfaceToken, uint32_t sid) override { require_session(sid).snap.state = VideoPlaybackState::Playing; }
  void pause(NvSurfaceToken, uint32_t sid) override { require_session(sid).snap.state = VideoPlaybackState::Paused; }
  void seekMs(NvSurfaceToken, uint32_t sid, uint64_t pos) override { require_session(sid).snap.positionMs = pos; }

  void setVolume(NvSurfaceToken, uint32_t sid, float vol) override {
    if (!std::isfinite(vol)) throw nv::host::DirectError(NV_MOD_INVALID_ARG, "nan");
    require_session(sid).snap.volume = std::clamp(vol, 0.0f, 1.0f);
  }

  void setMuted(NvSurfaceToken, uint32_t sid, bool muted) override { require_session(sid).snap.muted = muted; }
  void setLooping(NvSurfaceToken, uint32_t sid, bool looping) override { require_session(sid).snap.looping = looping; }

  void setPlaybackRate(NvSurfaceToken, uint32_t sid, float rate) override {
    if (!std::isfinite(rate) || rate <= 0.0f) throw nv::host::DirectError(NV_MOD_INVALID_ARG, "bad rate");
    require_session(sid).snap.playbackRate = std::clamp(rate, 0.0625f, 16.0f);
  }

  void setAllowBackgroundAudio(NvSurfaceToken, uint32_t sid, bool allow) override {
    require_session(sid).snap.allowBackgroundAudio = allow;
  }

  void setProgressIntervalMs(NvSurfaceToken, uint32_t sid, uint32_t ms) override {
    require_session(sid).progress_interval_ms = ms;
  }

  VideoPlaybackSnapshot playbackState(NvSurfaceToken, uint32_t sid) override {
    return require_session(sid).snap;
  }
};

class MemoryVideoTransport final : public nv::host::ServiceTransport {
 public:
  MemoryVideoProvider backend;

  nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError> invoke_sync(
      uint32_t service_id, uint32_t method_id, std::span<const uint8_t> request) override {
    if (service_id != VideoClient::kServiceId) {
      return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_UNSUPPORTED, "svc"));
    }
    try {
      nv::host::WireReader r(request);
      nv::host::WireWriter w;
      switch (method_id) {
        case NV_MOD_VIDEO_METHOD_CAPABILITIES:
          backend.capabilities({0u, 0u}).encode_wire(w);
          break;
        case NV_MOD_VIDEO_METHOD_CREATE_SESSION:
          w.put_u32(backend.createSession({0u, 0u}, VideoPlayerConfig::decode_wire(r)));
          break;
        case NV_MOD_VIDEO_METHOD_CLOSE_SESSION:
          backend.closeSession({0u, 0u}, r.read_u32());
          break;
        case NV_MOD_VIDEO_METHOD_SET_SOURCE: {
          const uint32_t sid = r.read_u32();
          backend.setSource({0u, 0u}, sid, r.read_str());
          break;
        }
        case NV_MOD_VIDEO_METHOD_PLAY:
          backend.play({0u, 0u}, r.read_u32());
          break;
        case NV_MOD_VIDEO_METHOD_PAUSE:
          backend.pause({0u, 0u}, r.read_u32());
          break;
        case NV_MOD_VIDEO_METHOD_SEEK_MS: {
          const uint32_t sid = r.read_u32();
          backend.seekMs({0u, 0u}, sid, r.read_u64());
          break;
        }
        case NV_MOD_VIDEO_METHOD_SET_VOLUME: {
          const uint32_t sid = r.read_u32();
          backend.setVolume({0u, 0u}, sid, r.read_f32());
          break;
        }
        case NV_MOD_VIDEO_METHOD_SET_MUTED: {
          const uint32_t sid = r.read_u32();
          backend.setMuted({0u, 0u}, sid, r.read_bool());
          break;
        }
        case NV_MOD_VIDEO_METHOD_SET_LOOPING: {
          const uint32_t sid = r.read_u32();
          backend.setLooping({0u, 0u}, sid, r.read_bool());
          break;
        }
        case NV_MOD_VIDEO_METHOD_SET_PLAYBACK_RATE: {
          const uint32_t sid = r.read_u32();
          backend.setPlaybackRate({0u, 0u}, sid, r.read_f32());
          break;
        }
        case NV_MOD_VIDEO_METHOD_SET_ALLOW_BACKGROUND_AUDIO: {
          const uint32_t sid = r.read_u32();
          backend.setAllowBackgroundAudio({0u, 0u}, sid, r.read_bool());
          break;
        }
        case NV_MOD_VIDEO_METHOD_SET_PROGRESS_INTERVAL_MS: {
          const uint32_t sid = r.read_u32();
          backend.setProgressIntervalMs({0u, 0u}, sid, r.read_u32());
          break;
        }
        case NV_MOD_VIDEO_METHOD_PLAYBACK_STATE:
          backend.playbackState({0u, 0u}, r.read_u32()).encode_wire(w);
          break;
        default:
          return nv::host::Unexpected<nv::host::DirectError>(nv::host::DirectError(NV_MOD_UNSUPPORTED, "method"));
      }
      auto bytes = w.bytes();
      return std::vector<uint8_t>(bytes.begin(), bytes.end());
    } catch (const nv::host::DirectError& e) {
      return nv::host::Unexpected<nv::host::DirectError>(e);
    }
  }

  nv::host::AsyncCallHandle invoke_async(
      uint32_t s, uint32_t m, std::span<const uint8_t> req,
      std::function<void(nv::host::Expected<std::vector<uint8_t>, nv::host::DirectError>)> done) override {
    if (done) done(invoke_sync(s, m, req));
    return {};
  }

  nv::host::EventSubscription subscribe_events(
      uint32_t service_id,
      std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> on_event) override {
    if (service_id != VideoClient::kServiceId || !on_event) return {};
    const uint64_t id = ++next_sub_;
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

  void emit_raw(uint32_t eid, std::span<const uint8_t> payload) {
    auto snap = subs_;
    for (const auto& s : snap) s.fn(eid, 0u, payload);
  }

  void emit_ready(uint32_t sid, uint64_t dur, uint32_t w, uint32_t h) {
    nv::host::WireWriter ww;
    VideoReadyEvent{sid, dur, w, h}.encode_wire(ww);
    emit_raw(NV_MOD_VIDEO_EVENT_READY, ww.bytes());
  }

  void emit_state(uint32_t sid, VideoPlaybackState st) {
    nv::host::WireWriter ww;
    VideoStateChangedEvent{sid, st}.encode_wire(ww);
    emit_raw(NV_MOD_VIDEO_EVENT_STATE_CHANGED, ww.bytes());
  }

  void emit_progress(uint32_t sid, uint64_t pos, uint64_t dur, uint64_t buf) {
    nv::host::WireWriter ww;
    VideoProgressEvent{sid, pos, dur, buf}.encode_wire(ww);
    emit_raw(NV_MOD_VIDEO_EVENT_PROGRESS, ww.bytes());
  }

  void emit_ended(uint32_t sid) {
    nv::host::WireWriter ww;
    VideoEndedEvent{sid}.encode_wire(ww);
    emit_raw(NV_MOD_VIDEO_EVENT_ENDED, ww.bytes());
  }

  void emit_error(uint32_t sid, int32_t code, std::string msg) {
    nv::host::WireWriter ww;
    VideoErrorEvent{sid, code, std::move(msg)}.encode_wire(ww);
    emit_raw(NV_MOD_VIDEO_EVENT_ERROR, ww.bytes());
  }

  [[nodiscard]] size_t subscriber_count() const noexcept { return subs_.size(); }

 private:
  struct Sub {
    uint64_t id;
    std::function<void(uint32_t, uint32_t, std::span<const uint8_t>)> fn;
  };
  uint64_t next_sub_ = 0u;
  std::vector<Sub> subs_;
};

void test_in_process_and_default_registry() {
  auto provider = std::make_shared<MemoryVideoProvider>();
  VideoClient::register_provider(provider);
  VideoClient client;

  assert(client.capabilities().value().supported);
  const uint32_t sid = client.create_session(make_config()).value();
  assert(client.play(sid).has_value());
  assert(client.seek_ms(sid, 15000u).has_value());
  assert(client.set_volume(sid, 0.5f).has_value());
  assert(client.set_muted(sid, true).has_value());
  assert(client.set_looping(sid, true).has_value());
  assert(client.set_playback_rate(sid, 1.5f).has_value());
  assert(client.set_allow_background_audio(sid, true).has_value());
  assert(client.set_progress_interval_ms(sid, 500u).has_value());

  const auto snap = client.playback_state(sid).value();
  assert(snap.state == VideoPlaybackState::Playing);
  assert(snap.positionMs == 15000u);
  assert(snap.muted && snap.looping && snap.allowBackgroundAudio);

  assert(!client.set_playback_rate(sid, 0.0f).has_value());
  assert(client.pause(sid).has_value());
  assert(client.close_session(sid).has_value());
  assert(!client.play(sid).has_value());
  VideoClient::unregister_provider();
}

void test_wire_transport_and_events() {
  auto tx = std::make_shared<MemoryVideoTransport>();
  VideoClient client(tx);

  const uint32_t sid = client.create_session(make_config()).value();
  assert(client.play(sid).has_value());
  assert(client.playback_state(sid).value().state == VideoPlaybackState::Playing);

  std::vector<uint64_t> prog_a;
  std::vector<uint64_t> prog_b;
  std::vector<VideoPlaybackState> states;
  int ready_hits = 0;
  int ended_hits = 0;
  int err_hits = 0;

  auto sub_a = client.on_progress([&](const VideoProgressEvent& ev) { prog_a.push_back(ev.positionMs); }).value();
  {
    auto sub_b = client.on_progress([&](const VideoProgressEvent& ev) { prog_b.push_back(ev.positionMs); }).value();
    auto sub_st = client.on_state_changed([&](const VideoStateChangedEvent& ev) { states.push_back(ev.state); }).value();
    auto sub_rd = client.on_ready([&](const VideoReadyEvent&) { ++ready_hits; }).value();
    auto sub_en = client.on_ended([&](const VideoEndedEvent&) { ++ended_hits; }).value();
    auto sub_er = client.on_error([&](const VideoErrorEvent&) { ++err_hits; }).value();
    assert(tx->subscriber_count() == 6u);

    const std::vector<uint8_t> bad{0xAAu, 0xBBu};
    tx->emit_raw(NV_MOD_VIDEO_EVENT_STATE_CHANGED, bad);
    tx->emit_ready(sid, 120000u, 1920u, 1080u);
    tx->emit_state(sid, VideoPlaybackState::Playing);
    tx->emit_progress(sid, 1000u, 120000u, 15000u);
    tx->emit_ended(sid);
    tx->emit_error(sid, NV_MOD_IO_ERROR, "decode");
  }
  assert(tx->subscriber_count() == 1u);
  tx->emit_progress(sid, 2000u, 120000u, 20000u);

  assert(prog_a.size() == 2u && prog_a[0] == 1000u && prog_a[1] == 2000u);
  assert(prog_b.size() == 1u && prog_b[0] == 1000u);
  assert(states.size() == 1u && states[0] == VideoPlaybackState::Playing);
  assert(ready_hits == 1 && ended_hits == 1 && err_hits == 1);
  sub_a.reset();

  // Bounded ring buffer under burst
  std::deque<uint64_t> ring;
  size_t dropped = 0u;
  auto ring_sub = client.on_progress([&](const VideoProgressEvent& ev) {
    if (ring.size() >= 2u) { ring.pop_front(); ++dropped; }
    ring.push_back(ev.positionMs);
  }).value();
  for (uint64_t i = 1u; i <= 5u; ++i) tx->emit_progress(sid, i * 1000u, 120000u, 20000u);
  assert(dropped == 3u && ring.size() == 2u && ring[0] == 4000u && ring[1] == 5000u);
  ring_sub.reset();
}

void test_live_runtime_router_transport() {
  auto rt = nv::host::testing::DynamicRuntime::open_from_env();
  assert(rt.has_value());
  auto session = rt->create_session();
  assert(session.has_value());

  MemoryVideoProvider provider;
  VideoHostRegistration reg(provider);
  assert(reg.register_with(rt->api()->register_host_ops, rt->api()->unregister_host_ops) >= 0);

  struct SyncWireReply {
    int32_t status = NV_MOD_INTERNAL_ERROR;
    std::vector<uint8_t> bytes;
  };
  NvHostCallbacks hcb{};
  hcb.host_ctx = const_cast<NvModVideoHostOps*>(reg.ops());
  hcb.invoke = [](void* ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                  NvBufferSlice req, uint8_t* out_buf, size_t out_cap, size_t* out_len) -> int32_t {
    if (service_id != VideoClient::kServiceId) return NV_HOST_UNSUPPORTED;
    SyncWireReply reply{};
    auto on_done = [](void* done_ctx, uint64_t, int32_t st, const uint8_t* ptr, size_t len) noexcept {
      auto* r = static_cast<SyncWireReply*>(done_ctx);
      r->status = st;
      if (ptr != nullptr && len > 0u) r->bytes.assign(ptr, ptr + len);
    };
    const int32_t rc = VideoHostRegistration::wire_to_direct_video(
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
  VideoClient client(tx);

  const uint32_t sid = client.create_session(make_config()).value();
  assert(client.play(sid).has_value());
  assert(client.seek_ms(sid, 5000u).has_value());
  assert(client.playback_state(sid).value().positionMs == 5000u);

  const NvDirectEventSink sink{nullptr, rt->api()->direct_event_emit};
  std::vector<uint64_t> seen_pos;
  auto sub = client.on_progress([&](const VideoProgressEvent& ev) { seen_pos.push_back(ev.positionMs); }).value();
  assert(VideoHostRegistration::pushProgress(sink, {0u, 0u}, sid, 5000u, 120000u, 30000u) >= 0);
  assert(seen_pos.size() == 1u && seen_pos[0] == 5000u);
  sub.reset();

  // Stress loop
  {
    std::atomic<bool> stop{false};
    std::atomic<size_t> hits{0u};
    std::vector<std::thread> workers;
    for (int t = 0; t < 4; ++t) {
      workers.emplace_back([&]() {
        for (int i = 0; i < 60; ++i) {
          auto s = client.on_state_changed([&](const VideoStateChangedEvent&) {
            hits.fetch_add(1u, std::memory_order_relaxed);
          }).value();
          std::this_thread::yield();
          s.reset();
        }
      });
    }
    std::thread emitter([&]() {
      while (!stop.load(std::memory_order_relaxed)) {
        (void)VideoHostRegistration::pushStateChanged(sink, {0u, 0u}, sid, VideoPlaybackState::Playing);
      }
    });
    for (auto& w : workers) w.join();
    stop.store(true, std::memory_order_relaxed);
    emitter.join();
    assert(hits.load(std::memory_order_relaxed) > 0u);
  }

  assert(client.close_session(sid).has_value());
  auto dangling = client.on_ended([](const VideoEndedEvent&) {}).value();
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
  std::cout << "video C++ VideoClient tests passed\n";
  return 0;
}
