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

DWORD to_mf_aspect_mode(const nv::media_fit::Framing& framing) noexcept {
  if (!framing.is_plain() || framing.fit == NV_IMAGE_FIT_FILL || framing.fit == NV_IMAGE_FIT_COVER) {
    return abi::kMfVideoArModeNone;
  }
  return abi::kMfVideoArModePreservePicture;
}

void apply_mf_framing(abi::IMFPMediaPlayer* player, HWND parent_hwnd, HWND video_hwnd,
                      uint32_t nat_w, uint32_t nat_h,
                      const nv::media_fit::Framing& framing, bool is_attached) noexcept {
  if (player == nullptr) return;
  const bool has_child = (video_hwnd != nullptr && ::IsWindow(video_hwnd));
  if (!is_attached) {
    if (has_child) (void)::ShowWindow(video_hwnd, SW_HIDE);
    return;
  }
  RECT rc{};
  const bool has_parent = (parent_hwnd != nullptr && ::IsWindow(parent_hwnd) &&
                           ::GetClientRect(parent_hwnd, &rc) != FALSE);
  const int pw = has_parent ? static_cast<int>(rc.right - rc.left) : 0;
  const int ph = has_parent ? static_cast<int>(rc.bottom - rc.top) : 0;

  abi::MfNormalizedRect src_rect{0.0f, 0.0f, 1.0f, 1.0f};
  DWORD ar_mode = to_mf_aspect_mode(framing);
  if (nat_w > 0u && nat_h > 0u && pw > 0 && ph > 0) {
    const auto placed = nv::media_fit::compute_placement(
        0.0f, 0.0f, static_cast<float>(pw), static_cast<float>(ph),
        static_cast<float>(nat_w), static_cast<float>(nat_h), framing);
    if (!placed) {
      if (has_child) (void)::ShowWindow(video_hwnd, SW_HIDE);
      return;
    }
    const float fw = static_cast<float>(nat_w);
    const float fh = static_cast<float>(nat_h);
    src_rect.left = std::clamp(placed->src_x / fw, 0.0f, 1.0f);
    src_rect.top = std::clamp(placed->src_y / fh, 0.0f, 1.0f);
    src_rect.right = std::clamp((placed->src_x + placed->src_w) / fw, src_rect.left, 1.0f);
    src_rect.bottom = std::clamp((placed->src_y + placed->src_h) / fh, src_rect.top, 1.0f);
    if (has_child) {
      const int dx = static_cast<int>(std::lround(placed->dst_x));
      const int dy = static_cast<int>(std::lround(placed->dst_y));
      const int dw = std::max(1, static_cast<int>(std::lround(placed->dst_w)));
      const int dh = std::max(1, static_cast<int>(std::lround(placed->dst_h)));
      (void)::SetWindowPos(video_hwnd, nullptr, dx, dy, dw, dh, SWP_NOZORDER | SWP_NOACTIVATE);
      (void)::ShowWindow(video_hwnd, SW_SHOWNA);
      ar_mode = abi::kMfVideoArModeNone;
    }
  } else if (has_child && pw > 0 && ph > 0) {
    (void)::SetWindowPos(video_hwnd, nullptr, 0, 0, pw, ph, SWP_NOZORDER | SWP_NOACTIVATE);
    (void)::ShowWindow(video_hwnd, SW_SHOWNA);
  }
  (void)player->lpVtbl->SetVideoSourceRect(player, &src_rect);
  (void)player->lpVtbl->SetAspectRatioMode(player, ar_mode);
  (void)player->lpVtbl->UpdateVideo(player);
}

namespace {

struct VideoHwndSubclassCtx {
  WNDPROC orig_proc;
  std::weak_ptr<WinVideoSession> session;
};

void apply_presentation_on_ui_thread(const std::shared_ptr<WinVideoSession>& s,
                                     uint64_t expected_gen) noexcept {
  if (!s || s->closed.load(std::memory_order_acquire)) return;
  abi::IMFPMediaPlayer* player = nullptr;
  HWND parent_hwnd = nullptr;
  HWND video_hwnd = nullptr;
  uint32_t nat_w = 0u;
  uint32_t nat_h = 0u;
  nv::media_fit::Framing framing{NV_IMAGE_FIT_CONTAIN};
  bool attached = false;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    const uint64_t cur_gen = s->attach_gen.load(std::memory_order_acquire);
    attached = s->is_attached;
    video_hwnd = s->video_hwnd;
    parent_hwnd = s->bound_hwnd;
    if (!attached) {
      if (video_hwnd != nullptr && ::IsWindow(video_hwnd)) {
        (void)::ShowWindow(video_hwnd, SW_HIDE);
      }
      return;
    }
    if (expected_gen != 0u && cur_gen != expected_gen) return;
    player = addref_player_locked(*s);
    nat_w = s->snapshot.videoWidth;
    nat_h = s->snapshot.videoHeight;
    framing = s->framing;
  }
  if (player != nullptr) {
    apply_mf_framing(player, parent_hwnd, video_hwnd, nat_w, nat_h, framing, attached);
    player->lpVtbl->Release(player);
  }
}

LRESULT CALLBACK video_hwnd_wndproc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
  auto* ctx = reinterpret_cast<VideoHwndSubclassCtx*>(::GetWindowLongPtrW(hwnd, GWLP_USERDATA));
  if (msg == kMsgApplyPresentation && ctx != nullptr) {
    const uint64_t expected_gen =
        (static_cast<uint64_t>(static_cast<uint32_t>(lp)) << 32) |
        static_cast<uint64_t>(static_cast<uint32_t>(wp));
    if (auto s = ctx->session.lock()) {
      apply_presentation_on_ui_thread(s, expected_gen);
    }
    return 0;
  }
  WNDPROC orig = (ctx != nullptr) ? ctx->orig_proc : ::DefWindowProcW;
  if (msg == WM_NCDESTROY && ctx != nullptr) {
    (void)::SetWindowLongPtrW(hwnd, GWLP_WNDPROC, reinterpret_cast<LONG_PTR>(orig));
    (void)::SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    delete ctx;
  }
  return ::CallWindowProcW(orig, hwnd, msg, wp, lp);
}

}  // namespace

void dispatch_presentation_update(const std::shared_ptr<WinVideoSession>& s,
                                  uint64_t expected_gen) noexcept {
  if (!s) return;
  HWND video_hwnd = nullptr;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    video_hwnd = s->video_hwnd;
  }
  if (video_hwnd == nullptr || !::IsWindow(video_hwnd)) return;
  const DWORD owner_tid = ::GetWindowThreadProcessId(video_hwnd, nullptr);
  if (owner_tid == ::GetCurrentThreadId()) {
    apply_presentation_on_ui_thread(s, expected_gen);
  } else {
    const WPARAM lo = static_cast<WPARAM>(expected_gen & 0xFFFFFFFFu);
    const LPARAM hi = static_cast<LPARAM>((expected_gen >> 32) & 0xFFFFFFFFu);
    (void)::PostMessageW(video_hwnd, kMsgApplyPresentation, lo, hi);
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
  if (reg) vid::push_state(reg->sink(), owner, sid, next);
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
      uint64_t expected_gen = 0u;
      bool do_seek = false;
      uint64_t seek_ms = 0u;
      abi::IMFPMediaPlayer* player = hdr->player;
      if (player != nullptr) player->lpVtbl->AddRef(player);
      {
        std::lock_guard<std::mutex> lock(s->mu);
        vol = s->snapshot.volume;
        muted = s->snapshot.muted;
        rate = s->snapshot.playbackRate;
        expected_gen = s->attach_gen.load(std::memory_order_acquire);
        do_seek = std::exchange(s->has_pending_seek, false);
        seek_ms = s->pending_seek_ms;
        if (player == nullptr) player = addref_player_locked(*s);
      }
      PlayerMetrics m{};
      if (player != nullptr) {
        (void)player->lpVtbl->SetVolume(player, vol);
        (void)player->lpVtbl->SetMute(player, muted ? TRUE : FALSE);
        (void)player->lpVtbl->SetRate(player, rate);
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
      // Serialize HWND visibility & framing onto the owning UI thread with attach-generation fencing.
      dispatch_presentation_update(s, expected_gen);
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
  HWND old_video_hwnd = nullptr;
  std::string uri;
  float vol = 1.0f;
  bool muted = false;
  {
    std::lock_guard<std::mutex> lock(s->mu);
    if (s->closed.load(std::memory_order_acquire) || s->creating_player) return;
    if (s->player != nullptr) {
      if (s->bound_hwnd == hwnd && ::IsWindow(s->bound_hwnd)) {
        if (s->is_attached && s->video_hwnd != nullptr && ::IsWindow(s->video_hwnd)) {
          (void)::ShowWindow(s->video_hwnd, SW_SHOWNA);
        }
        return;
      }
      old_timer = std::exchange(s->timer_queue_timer, nullptr);
      old_player = std::exchange(s->player, nullptr);
      old_cb = std::exchange(s->callback, nullptr);
      old_video_hwnd = std::exchange(s->video_hwnd, nullptr);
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
  if (old_video_hwnd != nullptr && ::IsWindow(old_video_hwnd)) {
    (void)::DestroyWindow(old_video_hwnd);
  }

  RECT rc{};
  const bool has_rc = ::GetClientRect(hwnd, &rc) != FALSE;
  const int init_w = has_rc ? std::max(1, static_cast<int>(rc.right - rc.left)) : 1;
  const int init_h = has_rc ? std::max(1, static_cast<int>(rc.bottom - rc.top)) : 1;
  HWND video_hwnd = ::CreateWindowExW(
      0, L"STATIC", L"", WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
      0, 0, init_w, init_h, hwnd, nullptr, nullptr, nullptr);
  if (video_hwnd != nullptr) {
    auto* sub_ctx = new VideoHwndSubclassCtx{::DefWindowProcW, s};
    (void)::SetWindowLongPtrW(video_hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(sub_ctx));
    sub_ctx->orig_proc = reinterpret_cast<WNDPROC>(
        ::SetWindowLongPtrW(video_hwnd, GWLP_WNDPROC, reinterpret_cast<LONG_PTR>(&video_hwnd_wndproc)));
  }
  HWND target_hwnd = (video_hwnd != nullptr) ? video_hwnd : hwnd;

  auto* cb_impl = new MfpCallbackImpl{&kCallbackVtbl, 1, s};
  abi::IMFPMediaPlayer* player = nullptr;
  const HRESULT hr = create_player(nullptr, FALSE, abi::kMfpOptionFreeThreadedCallback,
                                   reinterpret_cast<abi::IMFPMediaPlayerCallback*>(cb_impl),
                                   target_hwnd, &player);
  if (FAILED(hr) || player == nullptr) {
    cb_release(reinterpret_cast<abi::IMFPMediaPlayerCallback*>(cb_impl));
    if (video_hwnd != nullptr && ::IsWindow(video_hwnd)) (void)::DestroyWindow(video_hwnd);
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
      s->video_hwnd = video_hwnd;
      uri = s->source_uri;
      vol = s->snapshot.volume;
      muted = s->snapshot.muted;
      local_ref = addref_player_locked(*s);
    }
  }
  if (discard) {
    (void)player->lpVtbl->Shutdown(player);
    player->lpVtbl->Release(player);
    cb_release(reinterpret_cast<abi::IMFPMediaPlayerCallback*>(cb_impl));
    if (video_hwnd != nullptr && ::IsWindow(video_hwnd)) (void)::DestroyWindow(video_hwnd);
    return;
  }
  (void)local_ref->lpVtbl->SetVolume(local_ref, vol);
  (void)local_ref->lpVtbl->SetMute(local_ref, muted ? TRUE : FALSE);
  const uint64_t expected_gen = s->attach_gen.load(std::memory_order_acquire);
  dispatch_presentation_update(s, expected_gen);
  if (!uri.empty()) {
    const std::wstring wuri = nv::host::utf8_to_wstring_lossy(uri);
    if (!wuri.empty()) {
      (void)local_ref->lpVtbl->CreateMediaItemFromURL(local_ref, wuri.c_str(), FALSE, 0u, nullptr);
    }
  }
  local_ref->lpVtbl->Release(local_ref);
  sync_progress_timer(s);
}

}  // namespace nv::video_windows

#endif  // defined(_WIN32)
