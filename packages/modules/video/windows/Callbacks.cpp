// Win32 Media Foundation (`mfplay.dll`) COM callback, dynamic loader, and progress timer.
#include "Internal.hpp"

#include <nv/video/validation.hpp>

#include <utility>

#if defined(_WIN32)

namespace nv::video_windows {

namespace hy = nv::hybrid;
namespace vid = nv::video_cxx;

MfPlayLoaderRef* acquire_mfplay_loader() noexcept {
  HMODULE mod = ::LoadLibraryW(L"mfplay.dll");
  if (mod == nullptr) return nullptr;
  FARPROC raw = ::GetProcAddress(mod, "MFPCreateMediaPlayer");
  if (raw == nullptr) {
    ::FreeLibrary(mod);
    return nullptr;
  }
  auto* ref = new MfPlayLoaderRef{};
  ref->mod = mod;
  std::memcpy(&ref->create_player, &raw, sizeof(raw));
  return ref;
}

void addref_loader(MfPlayLoaderRef* ref) noexcept {
  if (ref != nullptr) ::InterlockedIncrement(&ref->refs);
}

void release_loader(MfPlayLoaderRef* ref) noexcept {
  if (ref == nullptr) return;
  if (::InterlockedDecrement(&ref->refs) == 0) {
    if (ref->mod != nullptr) ::FreeLibrary(ref->mod);
    delete ref;
  }
}

std::wstring utf8_to_wide(std::string_view s) {
  if (s.empty()) return {};
  const int needed =
      ::MultiByteToWideChar(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), nullptr, 0);
  if (needed <= 0) return {};
  std::wstring out(static_cast<size_t>(needed), L'\0');
  (void)::MultiByteToWideChar(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), out.data(), needed);
  return out;
}

DWORD to_mf_aspect_mode(uint32_t fit) noexcept {
  switch (fit) {
    case NV_VIDEO_RESIZE_MODE_FILL: return abi::kMfVideoArModeNone;
    case NV_VIDEO_RESIZE_MODE_COVER: return abi::kMfVideoArModeNonLinearStretch;
    default: return abi::kMfVideoArModePreservePicture;
  }
}

void query_player_metrics_locked(WinVideoSession& s) noexcept {
  if (s.player == nullptr) return;
  PROPVARIANT pv;
  ::PropVariantInit(&pv);
  if (SUCCEEDED(s.player->lpVtbl->GetPosition(s.player, abi::kMfpPositionType100Ns, &pv)) &&
      pv.vt == VT_I8) {
    s.snapshot.positionMs = vid::hns_to_clamped_ms(pv.hVal.QuadPart);
  }
  ::PropVariantClear(&pv);

  ::PropVariantInit(&pv);
  if (SUCCEEDED(s.player->lpVtbl->GetDuration(s.player, abi::kMfpPositionType100Ns, &pv)) &&
      pv.vt == VT_I8) {
    s.snapshot.durationMs = vid::hns_to_clamped_ms(pv.hVal.QuadPart);
  }
  ::PropVariantClear(&pv);

  SIZE native_sz{0, 0};
  SIZE ar_sz{0, 0};
  if (SUCCEEDED(s.player->lpVtbl->GetNativeVideoSize(s.player, &native_sz, &ar_sz))) {
    if (native_sz.cx > 0 && native_sz.cy > 0) {
      s.snapshot.videoWidth = static_cast<uint32_t>(native_sz.cx);
      s.snapshot.videoHeight = static_cast<uint32_t>(native_sz.cy);
    }
  }
}

namespace {

void emit_state_unlocked(const std::shared_ptr<WinVideoRegistry>& reg, const WinVideoSession& s,
                         hy::VideoPlaybackState next) noexcept {
  if (!reg) return;
  const NvDirectEventSink sink = reg->sink();
  if (sink.emit_fn != nullptr && s.owner.surface_id != 0u) {
    (void)hy::VideoHostRegistration::pushStateChanged(sink, s.owner, s.session_id, next);
  }
}

void CALLBACK on_progress_timer(PVOID param, BOOLEAN) {
  auto* raw_weak = static_cast<std::weak_ptr<WinVideoSession>*>(param);
  if (raw_weak == nullptr) return;
  auto s = raw_weak->lock();
  if (!s || s->closed.load(std::memory_order_acquire)) return;
  uint64_t pos = 0u;
  uint64_t dur = 0u;
  uint64_t buf = 0u;
  NvSurfaceToken owner{};
  uint32_t sid = 0u;
  std::shared_ptr<WinVideoRegistry> reg;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    if (!s->progress_throttle.enabled() || s->player == nullptr) return;
    query_player_metrics_locked(*s);
    pos = s->snapshot.positionMs;
    dur = s->snapshot.durationMs;
    buf = s->snapshot.bufferedMs;
    owner = s->owner;
    sid = s->session_id;
    reg = s->registry.lock();
  }
  if (reg && owner.surface_id != 0u) {
    const NvDirectEventSink sink = reg->sink();
    if (sink.emit_fn != nullptr) {
      (void)hy::VideoHostRegistration::pushProgress(sink, owner, sid, pos, dur, buf);
    }
  }
}

struct MfpCallbackImpl {
  const abi::IMFPMediaPlayerCallbackVtbl* lpVtbl;
  LONG refs;
  std::weak_ptr<WinVideoSession> session;
  MfPlayLoaderRef* loader;
  std::weak_ptr<WinVideoSession>* timer_ctx;
};

HRESULT STDMETHODCALLTYPE cb_qi(abi::IMFPMediaPlayerCallback* base, REFIID riid, void** ppv) {
  auto* self = reinterpret_cast<MfpCallbackImpl*>(base);
  if (ppv == nullptr) return E_POINTER;
  if (IsEqualGUID(riid, IID_IUnknown) || IsEqualGUID(riid, abi::kIidMfpCallback)) {
    *ppv = self;
    ::InterlockedIncrement(&self->refs);
    return S_OK;
  }
  *ppv = nullptr;
  return E_NOINTERFACE;
}

ULONG STDMETHODCALLTYPE cb_addref(abi::IMFPMediaPlayerCallback* base) {
  auto* self = reinterpret_cast<MfpCallbackImpl*>(base);
  return static_cast<ULONG>(::InterlockedIncrement(&self->refs));
}

ULONG STDMETHODCALLTYPE cb_release(abi::IMFPMediaPlayerCallback* base) {
  auto* self = reinterpret_cast<MfpCallbackImpl*>(base);
  const ULONG rc = static_cast<ULONG>(::InterlockedDecrement(&self->refs));
  if (rc == 0u) {
    delete self->timer_ctx;
    release_loader(self->loader);
    delete self;
  }
  return rc;
}

void STDMETHODCALLTYPE cb_on_event(abi::IMFPMediaPlayerCallback* base, abi::MfpEventHeader* hdr) {
  auto* self = reinterpret_cast<MfpCallbackImpl*>(base);
  if (hdr == nullptr) return;
  auto s = self->session.lock();
  if (!s || s->closed.load(std::memory_order_acquire)) return;
  auto reg = s->registry.lock();
  if (!reg) return;

  if (FAILED(hdr->hr_event)) {
    {
      std::lock_guard<std::mutex> lock(s->mu);
      s->snapshot.state = hy::VideoPlaybackState::Failed;
    }
    emit_state_unlocked(reg, *s, hy::VideoPlaybackState::Failed);
    const NvDirectEventSink sink = reg->sink();
    if (sink.emit_fn != nullptr && s->owner.surface_id != 0u) {
      (void)hy::VideoHostRegistration::pushError(sink, s->owner, s->session_id,
                                                 static_cast<int32_t>(hdr->hr_event),
                                                 "Media Foundation playback error");
    }
    return;
  }

  switch (hdr->event_type) {
    case abi::kMfpEventMediaItemCreated: {
      const auto* ev = reinterpret_cast<const abi::MfpMediaItemCreatedEvent*>(hdr);
      if (ev->item != nullptr && hdr->player != nullptr) {
        (void)hdr->player->lpVtbl->SetMediaItem(hdr->player, ev->item);
      }
      break;
    }
    case abi::kMfpEventMediaItemSet: {
      uint64_t dur = 0u;
      uint32_t w = 0u;
      uint32_t h = 0u;
      bool emit_ready = false;
      bool should_play = false;
      hy::VideoPlaybackState next = hy::VideoPlaybackState::Ready;
      {
        std::lock_guard<std::mutex> lock(s->mu);
        if (s->player != nullptr) {
          (void)s->player->lpVtbl->SetVolume(s->player, s->snapshot.volume);
          (void)s->player->lpVtbl->SetMute(s->player, s->snapshot.muted ? TRUE : FALSE);
          (void)s->player->lpVtbl->SetRate(s->player, s->snapshot.playbackRate);
          (void)s->player->lpVtbl->SetAspectRatioMode(s->player, to_mf_aspect_mode(s->fit));
          query_player_metrics_locked(*s);
        }
        dur = s->snapshot.durationMs;
        w = s->snapshot.videoWidth;
        h = s->snapshot.videoHeight;
        if (!s->ready_emitted) {
          s->ready_emitted = true;
          emit_ready = true;
          next = s->autoplay ? hy::VideoPlaybackState::Playing : hy::VideoPlaybackState::Ready;
          s->snapshot.state = next;
          should_play = s->autoplay;
        }
      }
      if (emit_ready) {
        const NvDirectEventSink sink = reg->sink();
        if (sink.emit_fn != nullptr && s->owner.surface_id != 0u) {
          (void)hy::VideoHostRegistration::pushReady(sink, s->owner, s->session_id, dur, w, h);
        }
        emit_state_unlocked(reg, *s, next);
      }
      if (should_play && hdr->player != nullptr) {
        (void)hdr->player->lpVtbl->Play(hdr->player);
      }
      break;
    }
    case abi::kMfpEventPlay: {
      bool changed = false;
      {
        std::lock_guard<std::mutex> lock(s->mu);
        if (s->snapshot.state != hy::VideoPlaybackState::Playing) {
          s->snapshot.state = hy::VideoPlaybackState::Playing;
          changed = true;
        }
      }
      if (changed) emit_state_unlocked(reg, *s, hy::VideoPlaybackState::Playing);
      break;
    }
    case abi::kMfpEventPause: {
      bool changed = false;
      {
        std::lock_guard<std::mutex> lock(s->mu);
        if (s->snapshot.state != hy::VideoPlaybackState::Paused) {
          s->snapshot.state = hy::VideoPlaybackState::Paused;
          changed = true;
        }
      }
      if (changed) emit_state_unlocked(reg, *s, hy::VideoPlaybackState::Paused);
      break;
    }
    case abi::kMfpEventPlaybackEnded: {
      bool loop = false;
      {
        std::lock_guard<std::mutex> lock(s->mu);
        loop = s->snapshot.looping;
        if (!loop) s->snapshot.state = hy::VideoPlaybackState::Ended;
      }
      if (loop && hdr->player != nullptr) {
        PROPVARIANT zero;
        ::PropVariantInit(&zero);
        zero.vt = VT_I8;
        zero.hVal.QuadPart = 0;
        (void)hdr->player->lpVtbl->SetPosition(hdr->player, abi::kMfpPositionType100Ns, &zero);
        (void)hdr->player->lpVtbl->Play(hdr->player);
      } else {
        emit_state_unlocked(reg, *s, hy::VideoPlaybackState::Ended);
        const NvDirectEventSink sink = reg->sink();
        if (sink.emit_fn != nullptr && s->owner.surface_id != 0u) {
          (void)hy::VideoHostRegistration::pushEnded(sink, s->owner, s->session_id);
        }
      }
      break;
    }
    case abi::kMfpEventError: {
      {
        std::lock_guard<std::mutex> lock(s->mu);
        s->snapshot.state = hy::VideoPlaybackState::Failed;
      }
      emit_state_unlocked(reg, *s, hy::VideoPlaybackState::Failed);
      const NvDirectEventSink sink = reg->sink();
      if (sink.emit_fn != nullptr && s->owner.surface_id != 0u) {
        (void)hy::VideoHostRegistration::pushError(sink, s->owner, s->session_id,
                                                   static_cast<int32_t>(hdr->hr_event),
                                                   "Media Foundation error event");
      }
      break;
    }
    default:
      break;
  }
}

constexpr abi::IMFPMediaPlayerCallbackVtbl kCallbackVtbl = {cb_qi, cb_addref, cb_release,
                                                            cb_on_event};

}  // namespace

void sync_progress_timer_locked(WinVideoSession& s) noexcept {
  if (s.timer_queue_timer != nullptr) {
    HANDLE old = std::exchange(s.timer_queue_timer, nullptr);
    (void)::DeleteTimerQueueTimer(nullptr, old, nullptr);
  }
  if (s.progress_throttle.enabled() && s.callback != nullptr) {
    auto* impl = reinterpret_cast<MfpCallbackImpl*>(s.callback);
    const DWORD period = static_cast<DWORD>(s.progress_throttle.interval_ms);
    (void)::CreateTimerQueueTimer(&s.timer_queue_timer, nullptr, &on_progress_timer,
                                  impl->timer_ctx, period, period, WT_EXECUTEDEFAULT);
  }
}

void ensure_mfplay_player_locked(const std::shared_ptr<WinVideoSession>& s, HWND hwnd) noexcept {
  if (s->player != nullptr || s->loader == nullptr) return;
  addref_loader(s->loader);
  auto* cb_impl = new MfpCallbackImpl{&kCallbackVtbl, 1, s, s->loader,
                                      new std::weak_ptr<WinVideoSession>(s)};
  abi::IMFPMediaPlayer* player = nullptr;
  const std::wstring wuri = utf8_to_wide(s->source_uri);
  const HRESULT hr = s->loader->create_player(
      wuri.empty() ? nullptr : wuri.c_str(), s->autoplay ? TRUE : FALSE,
      abi::kMfpOptionFreeThreadedCallback,
      reinterpret_cast<abi::IMFPMediaPlayerCallback*>(cb_impl), hwnd, &player);
  if (SUCCEEDED(hr) && player != nullptr) {
    s->player = player;
    s->callback = reinterpret_cast<abi::IMFPMediaPlayerCallback*>(cb_impl);
    (void)player->lpVtbl->SetVolume(player, s->snapshot.volume);
    (void)player->lpVtbl->SetMute(player, s->snapshot.muted ? TRUE : FALSE);
    (void)player->lpVtbl->SetAspectRatioMode(player, to_mf_aspect_mode(s->fit));
    sync_progress_timer_locked(*s);
  } else {
    cb_release(reinterpret_cast<abi::IMFPMediaPlayerCallback*>(cb_impl));
  }
}

}  // namespace nv::video_windows

#endif  // defined(_WIN32)
