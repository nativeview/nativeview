#include <nv/audio/provider.hpp>
#if defined(__linux__)
#include <dlfcn.h>
#include <chrono>

namespace nv::audio {
namespace {
struct PaSimple;
struct PaSampleSpec { int format; uint32_t rate; uint8_t channels; };
constexpr int PA_SAMPLE_S16LE = 3, PA_STREAM_PLAYBACK = 1, PA_STREAM_RECORD = 2;

struct PulseApi {
  void* lib = nullptr;
  PaSimple* (*open)(const char*, const char*, int, const char*, const char*, const PaSampleSpec*, const void*, const void*, int*) = nullptr;
  int (*write)(PaSimple*, const void*, size_t, int*) = nullptr;
  int (*read)(PaSimple*, void*, size_t, int*) = nullptr;
  int (*drain)(PaSimple*, int*) = nullptr;
  void (*close)(PaSimple*) = nullptr;
  PulseApi() {
    lib = dlopen("libpulse-simple.so.0", RTLD_LAZY | RTLD_LOCAL);
    if (!lib) return;
    open = reinterpret_cast<decltype(open)>(dlsym(lib, "pa_simple_new"));
    write = reinterpret_cast<decltype(write)>(dlsym(lib, "pa_simple_write"));
    read = reinterpret_cast<decltype(read)>(dlsym(lib, "pa_simple_read"));
    drain = reinterpret_cast<decltype(drain)>(dlsym(lib, "pa_simple_drain"));
    close = reinterpret_cast<decltype(close)>(dlsym(lib, "pa_simple_free"));
    if (!open || !write || !read || !drain || !close) { dlclose(lib); lib = nullptr; }
  }
  ~PulseApi() { if (lib) dlclose(lib); }
  bool available() const noexcept { return lib != nullptr; }
};

class LinuxAudioHost final : public PcmClipHostBase {
  PulseApi pa_;
  std::atomic<bool> cap_stop_{false};
  bool capturing_ = false;
  uint32_t cap_rate_ = 16000;
  uint8_t cap_ch_ = 1;
  std::vector<uint8_t> cap_buf_;
  std::thread cap_thread_;

 public:
  explicit LinuxAudioHost(NvDirectEventSink sink) : PcmClipHostBase(sink) {}
  ~LinuxAudioHost() override {
    cap_stop_.store(true);
    if (cap_thread_.joinable()) cap_thread_.join();
    std::lock_guard lk(mu_);
    clips_.clear();
  }

  hybrid::AudioCapabilities capabilities(NvSurfaceToken) override {
    const bool ok = pa_.available();
    return {ok, ok, false, ok, false};
  }

  uint32_t loadClip(NvSurfaceToken, nv::host::ByteView data, hybrid::AudioFormat format) override {
    if (!pa_.available()) throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "PulseAudio/PipeWire unavailable");
    auto clip = std::make_shared<ClipState>();
    if (!decode_pcm_input(data, format, clip->pcm)) throw hybrid::DirectError(NV_MOD_CODEC, "invalid PCM/WAV");
    if (clip->pcm.channels > 2) throw hybrid::DirectError(NV_MOD_INVALID_ARG, "only mono/stereo clips supported");
    std::lock_guard lk(mu_);
    const uint32_t id = next_id_++;
    clips_[id] = std::move(clip);
    return id;
  }

  void play(NvSurfaceToken, uint32_t clipId, float volume, float rate, bool looping) override {
    if (!valid_volume(volume) || !valid_rate(rate)) throw hybrid::DirectError(NV_MOD_INVALID_ARG, "bad gain/rate");
    auto clip = require_clip(clipId);
    clip->stop_worker();
    clip->volume.store(volume); clip->rate.store(rate); clip->looping.store(looping);
    clip->stop_flag.store(false); clip->state.store(uint8_t(hybrid::PlaybackState::Playing));
    clip->worker = std::thread([this, clip] {
      PaSampleSpec spec{PA_SAMPLE_S16LE, clip->pcm.sample_rate, uint8_t(clip->pcm.channels)};
      int err = 0;
      PaSimple* stream = pa_.open(nullptr, "nativeview", PA_STREAM_PLAYBACK, nullptr, "sfx", &spec, nullptr, nullptr, &err);
      if (!stream) { clip->state.store(uint8_t(hybrid::PlaybackState::Stopped)); return; }
      const size_t total = clip->pcm.samples.size() / clip->pcm.channels;
      double cursor = (double(clip->pos_ms.load()) * clip->pcm.sample_rate) / 1000.0;
      std::vector<int16_t> chunk(512 * clip->pcm.channels);
      while (!clip->stop_flag.load() && total > 0) {
        const float r = clip->rate.load(), vol = clip->volume.load();
        size_t out_frames = 0;
        for (; out_frames < 512; ++out_frames) {
          if (cursor >= double(total)) {
            if (clip->looping.load()) cursor = std::fmod(cursor, double(total));
            else break;
          }
          const size_t idx = size_t(cursor), next = std::min(idx + 1, total - 1);
          const float frac = float(cursor - double(idx));
          for (uint16_t c = 0; c < clip->pcm.channels; ++c) {
            const float a = float(clip->pcm.samples[idx * clip->pcm.channels + c]);
            const float b = float(clip->pcm.samples[next * clip->pcm.channels + c]);
            chunk[out_frames * clip->pcm.channels + c] = static_cast<int16_t>(std::clamp((a + (b - a) * frac) * vol, -32768.0f, 32767.0f));
          }
          cursor += double(r);
        }
        if (out_frames == 0) { clip->state.store(uint8_t(hybrid::PlaybackState::Ended)); break; }
        clip->pos_ms.store(uint32_t((cursor * 1000.0) / clip->pcm.sample_rate));
        if (pa_.write(stream, chunk.data(), out_frames * clip->pcm.channels * 2, &err) < 0) break;
      }
      pa_.drain(stream, &err); pa_.close(stream);
    });
  }

  void startCapture(NvSurfaceToken, uint64_t, const hybrid::CaptureConfig& cfg, std::function<void(int32_t)> done) override {
    if (!pa_.available()) { done(NV_MOD_UNSUPPORTED); return; }
    if (cfg.channels < 1 || cfg.channels > 2) { done(NV_MOD_INVALID_ARG); return; }
    const uint32_t rate = cfg.sampleRate == 0 ? 16000 : cfg.sampleRate;
    PaSampleSpec spec{PA_SAMPLE_S16LE, rate, cfg.channels};
    int err = 0;
    std::lock_guard lk(mu_);
    if (capturing_) { done(NV_MOD_INVALID_ARG); return; }
    PaSimple* stream = pa_.open(nullptr, "nativeview", PA_STREAM_RECORD, nullptr, "mic", &spec, nullptr, nullptr, &err);
    if (!stream) { done(NV_MOD_IO_ERROR); return; }
    cap_rate_ = rate; cap_ch_ = cfg.channels; cap_buf_.clear(); cap_stop_.store(false); capturing_ = true;
    const uint32_t interval = std::max<uint32_t>(16, cfg.meterIntervalMs);
    cap_thread_ = std::thread([this, stream, interval] {
      std::vector<int16_t> chunk(512 * cap_ch_);
      auto last = std::chrono::steady_clock::now();
      int rerr = 0;
      while (!cap_stop_.load()) {
        if (pa_.read(stream, chunk.data(), chunk.size() * 2, &rerr) < 0) break;
        uint32_t dur = 0;
        {
          std::lock_guard lk(mu_);
          const auto* raw = reinterpret_cast<const uint8_t*>(chunk.data());
          cap_buf_.insert(cap_buf_.end(), raw, raw + chunk.size() * 2);
          dur = uint32_t((uint64_t(cap_buf_.size() / (2u * cap_ch_)) * 1000u) / cap_rate_);
        }
        const auto now = std::chrono::steady_clock::now();
        if (std::chrono::duration_cast<std::chrono::milliseconds>(now - last).count() >= interval) {
          last = now;
          hybrid::AudioHostRegistration::pushCaptureMeter(sink_, NvSurfaceToken{0, 0}, meter_pcm16(chunk, dur));
        }
      }
      pa_.close(stream);
    });
    done(NV_MOD_OK);
  }

  void stopCapture(NvSurfaceToken, uint64_t, std::function<void(int32_t, hybrid::CapturedAudio)> done) override {
    cap_stop_.store(true);
    if (cap_thread_.joinable()) cap_thread_.join();
    hybrid::CapturedAudio out{};
    {
      std::lock_guard lk(mu_);
      if (!capturing_) { done(NV_MOD_INVALID_ARG, {}); return; }
      capturing_ = false;
      out.format = hybrid::AudioFormat::PcmI16; out.sampleRate = cap_rate_; out.channels = cap_ch_;
      out.durationMs = uint32_t((uint64_t(cap_buf_.size() / (2u * cap_ch_)) * 1000u) / cap_rate_);
      out.data = std::move(cap_buf_);
    }
    done(NV_MOD_OK, std::move(out));
  }
};
}  // namespace

std::unique_ptr<hybrid::AudioProvider> make_linux_host(NvDirectEventSink sink) {
  return std::make_unique<LinuxAudioHost>(sink);
}
}  // namespace nv::audio
#else
namespace nv::audio {
class UnsupportedAudio final : public PcmClipHostBase {
 public:
  explicit UnsupportedAudio(NvDirectEventSink sink) : PcmClipHostBase(sink) {}
  hybrid::AudioCapabilities capabilities(NvSurfaceToken) override { return {}; }
  uint32_t loadClip(NvSurfaceToken, nv::host::ByteView, hybrid::AudioFormat) override { throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "unsupported"); }
  void play(NvSurfaceToken, uint32_t, float, float, bool) override { throw hybrid::DirectError(NV_MOD_UNSUPPORTED, "unsupported"); }
  void startCapture(NvSurfaceToken, uint64_t, const hybrid::CaptureConfig&, std::function<void(int32_t)> d) override { d(NV_MOD_UNSUPPORTED); }
  void stopCapture(NvSurfaceToken, uint64_t, std::function<void(int32_t, hybrid::CapturedAudio)> d) override { d(NV_MOD_UNSUPPORTED, {}); }
};
std::unique_ptr<hybrid::AudioProvider> make_linux_host(NvDirectEventSink sink) { return std::make_unique<UnsupportedAudio>(sink); }
}  // namespace nv::audio
#endif
