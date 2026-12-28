#include <nv/audio/provider.hpp>
#if defined(_WIN32)
#include <windows.h>
#include <audioclient.h>
#include <ksmedia.h>
#include <mmdeviceapi.h>
#include <wrl/client.h>
#include <chrono>
#include <future>

namespace nv::audio {
using Microsoft::WRL::ComPtr;
namespace {
enum class MixFmt { Float32, Pcm16, Pcm32, Unsupported };

MixFmt classify_mix(const WAVEFORMATEX* wf) noexcept {
  if (!wf) return MixFmt::Unsupported;
  const bool is_float = wf->wFormatTag == WAVE_FORMAT_IEEE_FLOAT ||
      (wf->wFormatTag == WAVE_FORMAT_EXTENSIBLE && wf->cbSize >= 22 &&
       IsEqualGUID(reinterpret_cast<const WAVEFORMATEXTENSIBLE*>(wf)->SubFormat, KSDATAFORMAT_SUBTYPE_IEEE_FLOAT));
  if (is_float && wf->wBitsPerSample == 32) return MixFmt::Float32;
  const bool is_pcm = wf->wFormatTag == WAVE_FORMAT_PCM ||
      (wf->wFormatTag == WAVE_FORMAT_EXTENSIBLE && wf->cbSize >= 22 &&
       IsEqualGUID(reinterpret_cast<const WAVEFORMATEXTENSIBLE*>(wf)->SubFormat, KSDATAFORMAT_SUBTYPE_PCM));
  if (is_pcm && wf->wBitsPerSample == 16) return MixFmt::Pcm16;
  if (is_pcm && wf->wBitsPerSample == 32) return MixFmt::Pcm32;
  return MixFmt::Unsupported;
}

class WasapiAudioHost final : public PcmClipHostBase {
  std::atomic<bool> cap_stop_{false};
  bool capturing_ = false;
  uint32_t cap_rate_ = 16000;
  uint8_t cap_ch_ = 1;
  std::vector<uint8_t> cap_buf_;
  std::thread cap_thread_;

  static bool open_endpoint(EDataFlow flow, ComPtr<IAudioClient>& client, WAVEFORMATEX** mix) {
    ComPtr<IMMDeviceEnumerator> en;
    if (FAILED(CoCreateInstance(__uuidof(MMDeviceEnumerator), nullptr, CLSCTX_ALL, IID_PPV_ARGS(&en)))) return false;
    ComPtr<IMMDevice> dev;
    if (FAILED(en->GetDefaultAudioEndpoint(flow, eConsole, &dev))) return false;
    if (FAILED(dev->Activate(__uuidof(IAudioClient), CLSCTX_ALL, nullptr, reinterpret_cast<void**>(client.GetAddressOf())))) return false;
    return SUCCEEDED(client->GetMixFormat(mix));
  }

 public:
  explicit WasapiAudioHost(NvDirectEventSink sink) : PcmClipHostBase(sink) {}
  ~WasapiAudioHost() override {
    cap_stop_.store(true);
    if (cap_thread_.joinable()) cap_thread_.join();
    std::lock_guard lk(mu_);
    clips_.clear();
  }

  hybrid::AudioCapabilities capabilities(NvSurfaceToken) override { return {true, true, false, true, false}; }

  uint32_t loadClip(NvSurfaceToken, nv::host::ByteView data, hybrid::AudioFormat format) override {
    return insert_pcm_clip(data, format);
  }

  void play(NvSurfaceToken, uint32_t clipId, float volume, float rate, bool looping) override {
    if (!valid_volume(volume) || !valid_rate(rate)) throw hybrid::DirectError(NV_MOD_INVALID_ARG, "bad gain/rate");
    auto clip = require_clip(clipId);
    clip->stop_worker();
    clip->volume.store(volume); clip->rate.store(rate); clip->looping.store(looping);
    clip->stop_flag.store(false); clip->state.store(uint8_t(hybrid::PlaybackState::Playing));
    clip->worker = std::thread([clip] {
      const bool com = SUCCEEDED(CoInitializeEx(nullptr, COINIT_MULTITHREADED));
      ComPtr<IAudioClient> client; WAVEFORMATEX* mix = nullptr;
      if (open_endpoint(eRender, client, &mix)) {
        const MixFmt fmt = classify_mix(mix);
        UINT32 buf_frames = 0; ComPtr<IAudioRenderClient> render;
        if (fmt != MixFmt::Unsupported &&
            SUCCEEDED(client->Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1000000, 0, mix, nullptr)) &&
            SUCCEEDED(client->GetBufferSize(&buf_frames)) && SUCCEEDED(client->GetService(IID_PPV_ARGS(&render))) &&
            SUCCEEDED(client->Start())) {
          const size_t total = clip->pcm.samples.size() / clip->pcm.channels;
          double cursor = (double(clip->pos_ms.load()) * clip->pcm.sample_rate) / 1000.0;
          const double sr_ratio = double(clip->pcm.sample_rate) / double(std::max<DWORD>(1, mix->nSamplesPerSec));
          while (!clip->stop_flag.load() && total > 0) {
            UINT32 pad = 0; if (FAILED(client->GetCurrentPadding(&pad))) break;
            const UINT32 avail = buf_frames > pad ? buf_frames - pad : 0;
            if (avail == 0) { Sleep(5); continue; }
            BYTE* dst = nullptr; if (FAILED(render->GetBuffer(avail, &dst))) break;
            const double step = sr_ratio * double(clip->rate.load());
            const float vol = clip->volume.load();
            UINT32 written = 0;
            for (; written < avail; ++written) {
              if (cursor >= double(total)) {
                if (clip->looping.load()) cursor = std::fmod(cursor, double(total));
                else break;
              }
              const size_t idx = size_t(cursor);
              for (WORD c = 0; c < mix->nChannels; ++c) {
                const uint16_t sc = std::min<uint16_t>(c, clip->pcm.channels - 1);
                const float sample = std::clamp((float(clip->pcm.samples[idx * clip->pcm.channels + sc]) / 32768.0f) * vol, -1.0f, 1.0f);
                const size_t pos = size_t(written) * mix->nChannels + c;
                if (fmt == MixFmt::Float32) reinterpret_cast<float*>(dst)[pos] = sample;
                else if (fmt == MixFmt::Pcm16) reinterpret_cast<int16_t*>(dst)[pos] = static_cast<int16_t>(sample * 32767.0f);
                else reinterpret_cast<int32_t*>(dst)[pos] = static_cast<int32_t>(sample * 2147483647.0f);
              }
              cursor += step;
            }
            render->ReleaseBuffer(written, 0);
            clip->pos_ms.store(uint32_t((cursor * 1000.0) / clip->pcm.sample_rate));
            if (written < avail) { clip->state.store(uint8_t(hybrid::PlaybackState::Ended)); break; }
          }
          client->Stop();
        }
        CoTaskMemFree(mix);
      }
      if (com) CoUninitialize();
    });
  }

  void startCapture(NvSurfaceToken, uint64_t, const hybrid::CaptureConfig& cfg, std::function<void(int32_t)> done) override {
    if (cfg.channels < 1 || cfg.channels > 2) { done(NV_MOD_INVALID_ARG); return; }
    {
      std::lock_guard lk(mu_);
      if (capturing_) { done(NV_MOD_INVALID_ARG); return; }
      cap_buf_.clear(); cap_stop_.store(false); capturing_ = true;
    }
    const uint32_t interval = std::max<uint32_t>(16, cfg.meterIntervalMs);
    std::promise<int32_t> ready;
    auto ready_future = ready.get_future();
    cap_thread_ = std::thread([this, interval, ready = std::move(ready)]() mutable {
      const bool com = SUCCEEDED(CoInitializeEx(nullptr, COINIT_MULTITHREADED));
      ComPtr<IAudioClient> client; WAVEFORMATEX* mix = nullptr; ComPtr<IAudioCaptureClient> cap;
      MixFmt fmt = MixFmt::Unsupported;
      if (!open_endpoint(eCapture, client, &mix) || (fmt = classify_mix(mix)) == MixFmt::Unsupported ||
          FAILED(client->Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1000000, 0, mix, nullptr)) ||
          FAILED(client->GetService(IID_PPV_ARGS(&cap))) || FAILED(client->Start())) {
        if (mix) CoTaskMemFree(mix);
        if (com) CoUninitialize();
        ready.set_value(NV_MOD_IO_ERROR); return;
      }
      cap_rate_ = mix->nSamplesPerSec; cap_ch_ = 1;
      ready.set_value(NV_MOD_OK);
      auto last = std::chrono::steady_clock::now(); std::vector<int16_t> mono;
      while (!cap_stop_.load()) {
        UINT32 pkt = 0; if (FAILED(cap->GetNextPacketSize(&pkt)) || pkt == 0) { Sleep(5); continue; }
        BYTE* data = nullptr; UINT32 frames = 0; DWORD flags = 0;
        if (FAILED(cap->GetBuffer(&data, &frames, &flags, nullptr, nullptr))) break;
        mono.resize(frames);
        for (UINT32 i = 0; i < frames; ++i) {
          if (flags & AUDCLNT_BUFFERFLAGS_SILENT) { mono[i] = 0; continue; }
          const size_t off = size_t(i) * mix->nChannels;
          if (fmt == MixFmt::Float32) mono[i] = static_cast<int16_t>(std::clamp(reinterpret_cast<const float*>(data)[off], -1.0f, 1.0f) * 32767.0f);
          else if (fmt == MixFmt::Pcm16) mono[i] = reinterpret_cast<const int16_t*>(data)[off];
          else mono[i] = static_cast<int16_t>(reinterpret_cast<const int32_t*>(data)[off] >> 16);
        }
        cap->ReleaseBuffer(frames);
        uint32_t dur = 0;
        {
          std::lock_guard lk(mu_);
          const auto* raw = reinterpret_cast<const uint8_t*>(mono.data());
          cap_buf_.insert(cap_buf_.end(), raw, raw + mono.size() * 2);
          dur = uint32_t((uint64_t(cap_buf_.size() / 2u) * 1000u) / std::max<uint32_t>(1, cap_rate_));
        }
        const auto now = std::chrono::steady_clock::now();
        if (std::chrono::duration_cast<std::chrono::milliseconds>(now - last).count() >= interval) {
          last = now;
          hybrid::AudioHostRegistration::pushCaptureMeter(sink_, NvSurfaceToken{0, 0}, meter_pcm16(mono, dur));
        }
      }
      client->Stop(); CoTaskMemFree(mix);
      if (com) CoUninitialize();
    });
    const int32_t rc = ready_future.get();
    if (rc != NV_MOD_OK) {
      if (cap_thread_.joinable()) cap_thread_.join();
      std::lock_guard lk(mu_); capturing_ = false;
    }
    done(rc);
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
      out.durationMs = uint32_t((uint64_t(cap_buf_.size() / 2u) * 1000u) / std::max<uint32_t>(1, cap_rate_));
      out.data = std::move(cap_buf_);
    }
    done(NV_MOD_OK, std::move(out));
  }
};
}  // namespace

std::unique_ptr<hybrid::AudioProvider> make_windows_host(NvDirectEventSink sink) {
  return std::make_unique<WasapiAudioHost>(sink);
}
}  // namespace nv::audio
#endif
