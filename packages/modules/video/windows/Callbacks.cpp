// Win32 Media Foundation (`mfplay.dll`) COM callback, dynamic loader, and progress timer.
#include "Internal.hpp"

#include <nv/video/validation.hpp>

#include <climits>
#include <utility>

#if defined(_WIN32)

namespace nv::video_windows {

namespace hy = nv::hybrid;
namespace vid = nv::video_cxx;

abi::MfpCreateMediaPlayerFn get_mfplay_create_player() noexcept {
  static const abi::MfpCreateMediaPlayerFn kFn = []() noexcept -> abi::MfpCreateMediaPlayerFn {
    HMODULE mod = ::LoadLibraryW(L"mfplay.dll");
    if (mod == nullptr) return nullptr;
    FARPROC raw = ::GetProcAddress(mod, "MFPCreateMediaPlayer");
    if (raw == nullptr) {
      ::FreeLibrary(mod);
      return nullptr;
    }
    // Pin DLL for process lifetime so COM callbacks never self-unload inside Release().
    HMODULE pinned = nullptr;
    (void)::GetModuleHandleExW(
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
        reinterpret_cast<LPCWSTR>(raw), &pinned);
    abi::MfpCreateMediaPlayerFn fn = nullptr;
    std::memcpy(&fn, &raw, sizeof(raw));
    return fn;
  }();
  return kFn;
}

std::wstring utf8_to_wide(std::string_view s) {
  if (s.empty() || s.size() > static_cast<size_t>(INT_MAX)) return {};
  const int slen = static_cast<int>(s.size());
  const int needed = ::MultiByteToWideChar(CP_UTF8, 0, s.data(), slen, nullptr, 0);
  if (needed <= 0) return {};
  std::wstring out(static_cast<size_t>(needed), L'\0');
  const int written = ::MultiByteToWideChar(CP_UTF8, 0, s.data(), slen, out.data(), needed);
  if (written <= 0) return {};
  out.resize(static_cast<size_t>(written));
  return out;
}

DWORD to_mf_aspect_mode(uint32_t fit) noexcept {
  switch (fit) {
    case NV_VIDEO_RESIZE_MODE_FILL: return abi::kMfVideoArModeNone;
    case NV_VIDEO_RESIZE_MODE_COVER: return abi::kMfVideoArModeNonLinearStretch;
    default: return abi::kMfVideoArModePreservePicture;
  }
}

PlayerMetrics query_player_metrics_unlocked(abi::IMFPMediaPlayer* player) noexcept {
  PlayerMetrics m{};
  if (player == nullptr) return m;
  PROPVARIANT pv;
  ::PropVariantInit(&pv);
  if (SUCCEEDED(player->lpVtbl->GetPosition(player, abi::kMfpPositionType100Ns, &pv)) &&
      pv.vt == VT_I8) {
    m.has_pos = true;
    m.position_ms = vid::hns_to_clamped_ms(pv.hVal.QuadPart);
  }
  ::PropVariantClear(&pv);

  ::PropVariantInit(&pv);
  if (SUCCEEDED(player->lpVtbl->GetDuration(player, abi::kMfpPositionType100Ns, &pv)) &&
      pv.vt == VT_I8) {
    m.has_dur = true;
    m.duration_ms = vid::hns_to_clamped_ms(pv.hVal.QuadPart);
  }
  ::PropVariantClear(&pv);

  SIZE native_sz{0, 0};
  SIZE ar_sz{0, 0};
  if (SUCCEEDED(player->lpVtbl->GetNativeVideoSize(player, &native_sz, &ar_sz))) {
    if (native_sz.cx > 0 && native_sz.cy > 0) {
      m.has_size = true;
      m.width = static_cast<uint32_t>(native_sz.cx);
      m.height = static_cast<uint32_t>(native_sz.cy);
    }
  }
  return m;
}

void apply_metrics_locked(WinVideoSession& s, const PlayerMetrics& m) noexcept {
  if (m.has_pos) s.snapshot.positionMs = m.position_ms;
  if (m.has_dur) s.snapshot.durationMs = m.duration_ms;
  if (m.has_size) {
    s.snapshot.videoWidth = m.width;
    s.snapshot.videoHeight = m.height;
  }
}

namespace {

void emit_state_unlocked(const std::shared_ptr<WinVideoRegistry>& reg, NvSurfaceToken owner,
                         uint32_t sid, hy::VideoPlaybackState next) noexcept {
  if (!reg || owner.surface_id == 0u) return;
  const NvDirectEventSink sink = reg->sink();
  if (sink.emit_fn != nullptr) {
    (void)hy::VideoHostRegistration::pushStateChanged(sink, owner, sid, next);
  }
}

void CALLBACK on_progress_timer(PVOID param, BOOLEAN) {
  auto* raw_weak = static_cast<std::weak_ptr<WinVideoSession>*>(param);
  if (raw_weak == nullptr) return;
  auto s = raw_weak->lock();
  if (!s || s->closed.load(std::memory_order_acquire)) return;

  abi::IMFPMediaPlayer* player = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    if (!s->progress_throttle.enabled() || s->player == nullptr) return;
    player = addref_player_locked(*s);
  }
  const PlayerMetrics m = query_player_metrics_unlocked(player);
  player->lpVtbl->Release(player);

  uint64_t pos = 0u;
  uint64_t dur = 0u;
  uint64_t buf = 0u;
  NvSurfaceToken owner{};
  uint32_t sid = 0u;
  std::shared_ptr<WinVideoRegistry> reg;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    if (s->closed.load(std::memory_order_acquire) || !s->progress_throttle.enabled()) return;
    apply_metrics_locked(*s, m);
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
  if (rc == 0u) delete self;
  return rc;
}

void STDMETHODCALLTYPE cb_on_event(abi::IMFPMediaPlayerCallback* base, abi::MfpEventHeader* hdr) {
  auto* self = reinterpret_cast<MfpCallbackImpl*>(base);
  if (hdr == nullptr) return;
  auto s = self->session.lock();
  if (!s || s->closed.load(std::memory_order_acquire)) return;
  auto reg = s->registry.lock();
  if (!reg) return;

  NvSurfaceToken owner{};
  uint32_t sid = 0u;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    // Ignore stale events from a previously shut-down player after HWND recreation.
    if (s->player != nullptr && hdr->player != nullptr && s->player != hdr->player) return;
    owner = s->owner;
    sid = s->session_id;
  }

  if (FAILED(hdr->hr_event)) {
    {
      std::lock_guard<std::mutex> lock(s->mu);
      s->snapshot.state = hy::VideoPlaybackState::Failed;
    }
    emit_state_unlocked(reg, owner, sid, hy::VideoPlaybackState::Failed);
    const NvDirectEventSink sink = reg->sink();
    if (sink.emit_fn != nullptr && owner.surface_id != 0u) {
      (void)hy::VideoHostRegistration::pushError(sink, owner, sid,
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
      float vol = 1.0f;
      bool muted = false;
      float rate = 1.0f;
      uint32_t fit = NV_VIDEO_RESIZE_MODE_CONTAIN;
      bool do_seek = false;
      uint64_t seek_ms = 0u;
      abi::IMFPMediaPlayer* player = hdr->player;
      if (player != nullptr) player->lpVtbl->AddRef(player);
      {
        std::lock_guard<std::mutex> lock(s->mu);
        vol = s->snapshot.volume;
        muted = s->snapshot.muted;
        rate = s->snapshot.playbackRate;
        fit = s->fit;
        do_seek = std::exchange(s->has_pending_seek, false);
        seek_ms = s->pending_seek_ms;
        if (player == nullptr) player = addref_player_locked(*s);
      }
      PlayerMetrics m{};
      if (player != nullptr) {
        (void)player->lpVtbl->SetVolume(player, vol);
        (void)player->lpVtbl->SetMute(player, muted ? TRUE : FALSE);
        (void)player->lpVtbl->SetRate(player, rate);
        (void)player->lpVtbl->SetAspectRatioMode(player, to_mf_aspect_mode(fit));
        if (do_seek) {
          PROPVARIANT pv;
          ::PropVariantInit(&pv);
          pv.vt = VT_I8;
          pv.hVal.QuadPart = vid::ms_to_clamped_hns(seek_ms);
          (void)player->lpVtbl->SetPosition(player, abi::kMfpPositionType100Ns, &pv);
        }
        m = query_player_metrics_unlocked(player);
      }
      uint64_t dur = 0u;
      uint32_t w = 0u;
      uint32_t h = 0u;
      bool emit_ready = false;
      bool should_play = false;
      hy::VideoPlaybackState next = hy::VideoPlaybackState::Ready;
      {
        std::lock_guard<std::mutex> lock(s->mu);
        apply_metrics_locked(*s, m);
        dur = s->snapshot.durationMs;
        w = s->snapshot.videoWidth;
        h = s->snapshot.videoHeight;
        const bool pending_play = std::exchange(s->pending_play, false);
        if (!s->ready_emitted) {
          s->ready_emitted = true;
          emit_ready = true;
          should_play = s->autoplay || pending_play;
          next = should_play ? hy::VideoPlaybackState::Playing : hy::VideoPlaybackState::Ready;
          s->snapshot.state = next;
        } else if (pending_play) {
          should_play = true;
        }
      }
      if (emit_ready) {
        const NvDirectEventSink sink = reg->sink();
        if (sink.emit_fn != nullptr && owner.surface_id != 0u) {
          (void)hy::VideoHostRegistration::pushReady(sink, owner, sid, dur, w, h);
        }
        emit_state_unlocked(reg, owner, sid, next);
      }
      if (player != nullptr) {
        if (should_play) (void)player->lpVtbl->Play(player);
        player->lpVtbl->Release(player);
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
      if (changed) emit_state_unlocked(reg, owner, sid, hy::VideoPlaybackState::Playing);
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
      if (changed) emit_state_unlocked(reg, owner, sid, hy::VideoPlaybackState::Paused);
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
        emit_state_unlocked(reg, owner, sid, hy::VideoPlaybackState::Ended);
        const NvDirectEventSink sink = reg->sink();
        if (sink.emit_fn != nullptr && owner.surface_id != 0u) {
          (void)hy::VideoHostRegistration::pushEnded(sink, owner, sid);
        }
      }
      break;
    }
    case abi::kMfpEventError: {
      {
        std::lock_guard<std::mutex> lock(s->mu);
        s->snapshot.state = hy::VideoPlaybackState::Failed;
      }
      emit_state_unlocked(reg, owner, sid, hy::VideoPlaybackState::Failed);
      const NvDirectEventSink sink = reg->sink();
      if (sink.emit_fn != nullptr && owner.surface_id != 0u) {
        (void)hy::VideoHostRegistration::pushError(sink, owner, sid,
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

void sync_progress_timer(const std::shared_ptr<WinVideoSession>& s) noexcept {
  if (!s) return;
  HANDLE old = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    old = std::exchange(s->timer_queue_timer, nullptr);
  }
  // Wait for every in-flight timer callback outside `s->mu` so `timer_ctx` cannot UAF.
  if (old != nullptr) {
    (void)::DeleteTimerQueueTimer(nullptr, old, INVALID_HANDLE_VALUE);
  }
  std::lock_guard<std::mutex> lock(s->mu);
  if (s->closed.load(std::memory_order_acquire) || !s->progress_throttle.enabled() ||
      s->player == nullptr || s->timer_queue_timer != nullptr) {
    return;
  }
  if (s->timer_ctx == nullptr) {
    s->timer_ctx = new std::weak_ptr<WinVideoSession>(s);
  }
  const DWORD period = static_cast<DWORD>(s->progress_throttle.interval_ms);
  (void)::CreateTimerQueueTimer(&s->timer_queue_timer, nullptr, &on_progress_timer, s->timer_ctx,
                                period, period, WT_EXECUTEDEFAULT);
}

void ensure_mfplay_player(const std::shared_ptr<WinVideoSession>& s, HWND hwnd) noexcept {
  const abi::MfpCreateMediaPlayerFn create_player = get_mfplay_create_player();
  if (!s || create_player == nullptr || hwnd == nullptr || !::IsWindow(hwnd)) return;

  HANDLE old_timer = nullptr;
  abi::IMFPMediaPlayer* old_player = nullptr;
  abi::IMFPMediaPlayerCallback* old_cb = nullptr;
  std::string uri;
  float vol = 1.0f;
  bool muted = false;
  uint32_t fit = NV_VIDEO_RESIZE_MODE_CONTAIN;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    if (s->closed.load(std::memory_order_acquire) || s->creating_player) return;
    if (s->player != nullptr) {
      if (s->bound_hwnd == hwnd && ::IsWindow(s->bound_hwnd)) return;
      // Re-attaching to a new HWND after DestroyWindow: tear down the old player and restore state.
      old_timer = std::exchange(s->timer_queue_timer, nullptr);
      old_player = std::exchange(s->player, nullptr);
      old_cb = std::exchange(s->callback, nullptr);
      s->bound_hwnd = nullptr;
      if (s->snapshot.state == hy::VideoPlaybackState::Playing) s->pending_play = true;
      if (s->snapshot.positionMs > 0u && !s->has_pending_seek) {
        s->has_pending_seek = true;
        s->pending_seek_ms = s->snapshot.positionMs;
      }
    }
    s->creating_player = true;
    uri = s->source_uri;
    vol = s->snapshot.volume;
    muted = s->snapshot.muted;
    fit = s->fit;
  }

  if (old_timer != nullptr) {
    (void)::DeleteTimerQueueTimer(nullptr, old_timer, INVALID_HANDLE_VALUE);
  }
  if (old_player != nullptr) {
    (void)old_player->lpVtbl->Shutdown(old_player);
    old_player->lpVtbl->Release(old_player);
  }
  if (old_cb != nullptr) {
    old_cb->lpVtbl->Release(old_cb);
  }

  auto* cb_impl = new MfpCallbackImpl{&kCallbackVtbl, 1, s};
  abi::IMFPMediaPlayer* player = nullptr;
  // Pass `pwszURL = nullptr` so `MFPCreateMediaPlayer` never blocks the UI thread on synchronous
  // media I/O and never fails player creation when the initial URL is unreachable; load the source
  // asynchronously via `CreateMediaItemFromURL(..., FALSE, ...)` below.
  const HRESULT hr = create_player(nullptr, FALSE, abi::kMfpOptionFreeThreadedCallback,
                                   reinterpret_cast<abi::IMFPMediaPlayerCallback*>(cb_impl), hwnd,
                                   &player);
  if (FAILED(hr) || player == nullptr) {
    cb_release(reinterpret_cast<abi::IMFPMediaPlayerCallback*>(cb_impl));
    std::lock_guard<std::mutex> lock(s->mu);
    s->creating_player = false;
    return;
  }

  bool discard = false;
  abi::IMFPMediaPlayer* local_ref = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    s->creating_player = false;
    if (s->closed.load(std::memory_order_acquire) || s->host_hwnd != hwnd || s->player != nullptr) {
      discard = true;
    } else {
      s->player = player;
      s->callback = reinterpret_cast<abi::IMFPMediaPlayerCallback*>(cb_impl);
      s->bound_hwnd = hwnd;
      uri = s->source_uri;
      vol = s->snapshot.volume;
      muted = s->snapshot.muted;
      fit = s->fit;
      local_ref = addref_player_locked(*s);
    }
  }
  if (discard) {
    (void)player->lpVtbl->Shutdown(player);
    player->lpVtbl->Release(player);
    cb_release(reinterpret_cast<abi::IMFPMediaPlayerCallback*>(cb_impl));
    return;
  }
  (void)local_ref->lpVtbl->SetVolume(local_ref, vol);
  (void)local_ref->lpVtbl->SetMute(local_ref, muted ? TRUE : FALSE);
  (void)local_ref->lpVtbl->SetAspectRatioMode(local_ref, to_mf_aspect_mode(fit));
  (void)local_ref->lpVtbl->UpdateVideo(local_ref);
  if (!uri.empty()) {
    const std::wstring wuri = utf8_to_wide(uri);
    if (!wuri.empty()) {
      (void)local_ref->lpVtbl->CreateMediaItemFromURL(local_ref, wuri.c_str(), FALSE, 0u, nullptr);
    }
  }
  local_ref->lpVtbl->Release(local_ref);
  sync_progress_timer(s);
}

}  // namespace nv::video_windows

#endif  // defined(_WIN32)
