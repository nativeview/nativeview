#pragma once

#include <nv/audio/AudioHybridSpec.generated.hpp>
#include <nv/os_modules/direct_module_bundle.hpp>
#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <map>
#include <memory>
#include <mutex>
#include <span>
#include <thread>
#include <vector>

namespace nv::audio {

struct DecodedPcm {
  uint32_t sample_rate = 48000;
  uint16_t channels = 1;
  uint32_t duration_ms = 0;
  std::vector<int16_t> samples;
};

struct ClipState {
  DecodedPcm pcm;
  std::atomic<uint32_t> pos_ms{0};
  std::atomic<float> rate{1.0f};
  std::atomic<float> volume{1.0f};
  std::atomic<bool> looping{false};
  std::atomic<bool> stop_flag{false};
  std::atomic<uint8_t> state{uint8_t(hybrid::PlaybackState::Idle)};
  std::thread worker;
  void stop_worker() { stop_flag.store(true); if (worker.joinable()) worker.join(); }
  ~ClipState() { stop_worker(); }
};

inline bool valid_rate(float r) noexcept { return std::isfinite(r) && r >= 0.25f && r <= 4.0f; }
inline bool valid_volume(float v) noexcept { return std::isfinite(v) && v >= 0.0f && v <= 1.0f; }
inline uint16_t rd16(const uint8_t* p) noexcept { return uint16_t(p[0]) | (uint16_t(p[1]) << 8); }
inline uint32_t rd32(const uint8_t* p) noexcept {
  return uint32_t(p[0]) | (uint32_t(p[1]) << 8) | (uint32_t(p[2]) << 16) | (uint32_t(p[3]) << 24);
}

inline bool decode_pcm_input(nv::host::ByteView data, hybrid::AudioFormat fmt, DecodedPcm& out) {
  if (data.empty()) return false;
  if (fmt == hybrid::AudioFormat::Wav ||
      (fmt == hybrid::AudioFormat::Auto && data.size() >= 44 && std::memcmp(data.data(), "RIFF", 4) == 0)) {
    if (data.size() < 44 || std::memcmp(data.data(), "RIFF", 4) != 0 ||
        std::memcmp(data.data() + 8, "WAVE", 4) != 0) return false;
    size_t pos = 12; uint16_t tag = 0, ch = 0, bits = 0; uint32_t sr = 0;
    const uint8_t* pcm = nullptr; size_t pcm_len = 0;
    while (pos + 8 <= data.size()) {
      const uint32_t clen = rd32(data.data() + pos + 4);
      const size_t start = pos + 8;
      if (start + clen > data.size()) return false;
      if (std::memcmp(data.data() + pos, "fmt ", 4) == 0 && clen >= 16) {
        tag = rd16(data.data() + start); ch = rd16(data.data() + start + 2);
        sr = rd32(data.data() + start + 4); bits = rd16(data.data() + start + 14);
      } else if (std::memcmp(data.data() + pos, "data", 4) == 0) { pcm = data.data() + start; pcm_len = clen; }
      if (tag && pcm) break;
      pos = start + clen + (clen & 1u);
    }
    if (!pcm || ch == 0 || sr == 0) return false;
    out.sample_rate = sr; out.channels = ch;
    if (tag == 1 && bits == 16) {
      out.samples.resize(pcm_len / 2);
      if (!out.samples.empty()) std::memcpy(out.samples.data(), pcm, out.samples.size() * 2);
    } else if (tag == 3 && bits == 32) {
      const size_t n = pcm_len / 4; out.samples.resize(n);
      for (size_t i = 0; i < n; ++i) {
        float s = 0.0f; std::memcpy(&s, pcm + i * 4, 4);
        out.samples[i] = static_cast<int16_t>((std::isfinite(s) ? std::clamp(s, -1.0f, 1.0f) : 0.0f) * 32767.0f);
      }
    } else { return false; }
  } else if (fmt == hybrid::AudioFormat::PcmI16 && (data.size() % 2 == 0)) {
    out.sample_rate = 48000; out.channels = 1; out.samples.resize(data.size() / 2);
    std::memcpy(out.samples.data(), data.data(), data.size());
  } else if (fmt == hybrid::AudioFormat::PcmF32 && (data.size() % 4 == 0)) {
    out.sample_rate = 48000; out.channels = 1; const size_t n = data.size() / 4; out.samples.resize(n);
    for (size_t i = 0; i < n; ++i) {
      float s = 0.0f; std::memcpy(&s, data.data() + i * 4, 4);
      out.samples[i] = static_cast<int16_t>((std::isfinite(s) ? std::clamp(s, -1.0f, 1.0f) : 0.0f) * 32767.0f);
    }
  } else { return false; }
  const size_t frames = out.samples.size() / out.channels;
  out.duration_ms = static_cast<uint32_t>((uint64_t(frames) * 1000u) / out.sample_rate);
  return true;
}

inline hybrid::MeterReading meter_pcm16(std::span<const int16_t> pcm, uint32_t duration_ms) noexcept {
  if (pcm.empty()) return {0.0f, 0.0f, duration_ms, false, 0, 0};
  double sum = 0.0; float peak = 0.0f; bool clipped = false;
  for (int16_t v : pcm) {
    if (v == INT16_MAX || v == INT16_MIN) clipped = true;
    const float s = std::clamp(float(v) / 32768.0f, -1.0f, 1.0f);
    const float a = std::fabs(s); if (a > peak) peak = a; sum += double(s) * double(s);
  }
  return {std::clamp(static_cast<float>(std::sqrt(sum / double(pcm.size()))), 0.0f, 1.0f),
          std::clamp(peak, 0.0f, 1.0f), duration_ms, clipped, 0, 0};
}

/// Shared clip registry base class for Linux and Windows C++ audio leaves.
class PcmClipHostBase : public hybrid::AudioProvider {
 protected:
  NvDirectEventSink sink_;
  std::mutex mu_;
  uint32_t next_id_ = 1;
  std::map<uint32_t, std::shared_ptr<ClipState>> clips_;

  // The one recording that can run: its thread fills `cap_buf_` until `cap_stop_`.
  std::atomic<bool> cap_stop_{false};
  bool capturing_ = false;
  uint32_t cap_rate_ = 16000;
  uint8_t cap_ch_ = 1;
  std::vector<uint8_t> cap_buf_;
  std::thread cap_thread_;

  void stop_capture() {
    cap_stop_.store(true);
    if (cap_thread_.joinable()) cap_thread_.join();
  }

  /// Ends the recording and every clip. A host calls it in its destructor, while the API its threads
  /// use still exists.
  void shut_down() {
    stop_capture();
    std::lock_guard lk(mu_);
    clips_.clear();
  }

  std::shared_ptr<ClipState> require_clip(uint32_t clipId) {
    std::lock_guard lk(mu_);
    auto it = clips_.find(clipId);
    if (it == clips_.end()) throw hybrid::DirectError(NV_MOD_NOT_FOUND, "clip not found");
    return it->second;
  }

  uint32_t insert_pcm_clip(nv::host::ByteView data, hybrid::AudioFormat format) {
    auto clip = std::make_shared<ClipState>();
    if (!decode_pcm_input(data, format, clip->pcm)) throw hybrid::DirectError(NV_MOD_CODEC, "invalid PCM/WAV");
    std::lock_guard lk(mu_);
    const uint32_t id = next_id_++;
    clips_[id] = std::move(clip);
    return id;
  }

 public:
  explicit PcmClipHostBase(NvDirectEventSink sink) : sink_(sink) {}
  void unloadClip(NvSurfaceToken, uint32_t clipId) override {
    std::shared_ptr<ClipState> victim;
    {
      std::lock_guard lk(mu_);
      auto it = clips_.find(clipId);
      if (it == clips_.end()) throw hybrid::DirectError(NV_MOD_NOT_FOUND, "clip not found");
      victim = std::move(it->second);
      clips_.erase(it);
    }
    victim->stop_worker();
  }
  void pause(NvSurfaceToken, uint32_t id) override {
    auto c = require_clip(id); c->stop_worker(); c->state.store(uint8_t(hybrid::PlaybackState::Paused));
  }
  void stop(NvSurfaceToken, uint32_t id) override {
    auto c = require_clip(id); c->stop_worker(); c->pos_ms.store(0); c->state.store(uint8_t(hybrid::PlaybackState::Stopped));
  }
  void seek(NvSurfaceToken surface, uint32_t id, uint32_t pos) override {
    auto c = require_clip(id);
    const uint32_t clamped = c->pcm.duration_ms > 0 ? std::min(pos, c->pcm.duration_ms) : pos;
    c->pos_ms.store(clamped);
    const auto st = static_cast<hybrid::PlaybackState>(c->state.load());
    if (st == hybrid::PlaybackState::Playing) {
      play(surface, id, c->volume.load(), c->rate.load(), c->looping.load());
    } else if (st == hybrid::PlaybackState::Ended && clamped < c->pcm.duration_ms) {
      c->state.store(uint8_t(hybrid::PlaybackState::Paused));
    }
  }
  void setRate(NvSurfaceToken, uint32_t id, float rate) override {
    if (!valid_rate(rate)) throw hybrid::DirectError(NV_MOD_INVALID_ARG, "bad rate");
    require_clip(id)->rate.store(rate);
  }
  void setVolume(NvSurfaceToken, uint32_t id, float vol) override {
    if (!valid_volume(vol)) throw hybrid::DirectError(NV_MOD_INVALID_ARG, "bad volume");
    require_clip(id)->volume.store(vol);
  }
  hybrid::PlaybackStatus playbackStatus(NvSurfaceToken, uint32_t id) override {
    auto c = require_clip(id);
    return {id, c->pos_ms.load(), c->pcm.duration_ms, c->rate.load(), c->volume.load(),
            static_cast<hybrid::PlaybackState>(c->state.load()), c->looping.load(), 0};
  }
  void setNowPlaying(NvSurfaceToken, const hybrid::NowPlayingMetadata&) override {
    throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "Now Playing unsupported on this desktop host");
  }
  void clearNowPlaying(NvSurfaceToken) override {
    throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "Now Playing unsupported on this desktop host");
  }
  void startSpeech(NvSurfaceToken, uint64_t, const hybrid::SpeechConfig&, std::function<void(int32_t)> d) override {
    d(NV_MOD_UNSUPPORTED);
  }
  void stopSpeech(NvSurfaceToken) override {}
};

std::unique_ptr<hybrid::AudioProvider> make_linux_host(NvDirectEventSink sink);
std::unique_ptr<hybrid::AudioProvider> make_windows_host(NvDirectEventSink sink);

}  // namespace nv::audio
