#include <nv/app_lifecycle/provider.hpp>

#if defined(_WIN32)
#include <windows.h>
#include <wtsapi32.h>

#include <atomic>
#include <future>
#include <thread>

namespace nv::app_lifecycle {

constexpr UINT kMsgSyncShutdownBlock = WM_APP + 1;

class WindowsLifecycleHost final : public LifecycleCache {
 public:
  explicit WindowsLifecycleHost(NvDirectEventSink sink) : LifecycleCache(sink, make_caps()) {
    std::promise<void> ready;
    auto ready_future = ready.get_future();
    worker_ = std::jthread([this, p = std::move(ready)](std::stop_token token) mutable {
      run_message_loop(token, p);
    });
    ready_future.wait_for(std::chrono::seconds(2));
    emit_state(snapshot_);
  }

  ~WindowsLifecycleHost() override {
    worker_.request_stop();
    if (const HWND hwnd = hwnd_.load(std::memory_order_acquire)) {
      PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
    if (const DWORD tid = worker_tid_.load(std::memory_order_acquire)) {
      PostThreadMessageW(tid, WM_QUIT, 0, 0);
    }
    if (worker_.joinable()) worker_.join();
  }

  uint64_t registerUnloadGuard(NvSurfaceToken surface, std::string_view reason) override {
    const uint64_t id = LifecycleCache::registerUnloadGuard(surface, reason);
    request_sync_shutdown_block();
    return id;
  }

  bool unregisterUnloadGuard(NvSurfaceToken surface, uint64_t guard_id) override {
    const bool removed = LifecycleCache::unregisterUnloadGuard(surface, guard_id);
    if (removed) request_sync_shutdown_block();
    return removed;
  }

 private:
  static hybrid::LifecycleCapabilities make_caps() {
    hybrid::LifecycleCapabilities c{};
    c.supportsVisibility = true;
    c.supportsPageTransition = true;
    c.supportsBeforeUnload = true;
    return c;
  }

  void request_sync_shutdown_block() {
    if (const HWND hwnd = hwnd_.load(std::memory_order_acquire)) {
      PostMessageW(hwnd, kMsgSyncShutdownBlock, 0, 0);
    }
  }

  void apply_shutdown_block_on_window_thread(HWND hwnd) {
    if (has_active_unload_guards()) {
      const std::string utf8 = primary_unload_reason();
      std::wstring wide;
      if (!utf8.empty()) {
        const int n = MultiByteToWideChar(CP_UTF8, 0, utf8.data(), static_cast<int>(utf8.size()), nullptr, 0);
        if (n > 0) {
          wide.resize(static_cast<size_t>(n));
          MultiByteToWideChar(CP_UTF8, 0, utf8.data(), static_cast<int>(utf8.size()), wide.data(), n);
        }
      }
      if (wide.empty()) wide = L"Unsaved changes";
      ShutdownBlockReasonCreate(hwnd, wide.c_str());
    } else {
      ShutdownBlockReasonDestroy(hwnd);
    }
  }

  static LRESULT CALLBACK wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    auto* self = reinterpret_cast<WindowsLifecycleHost*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
    if (msg == WM_NCCREATE) {
      auto* cs = reinterpret_cast<CREATESTRUCTW*>(lp);
      SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(cs->lpCreateParams));
      return TRUE;
    }
    if (!self) return DefWindowProcW(hwnd, msg, wp, lp);
    switch (msg) {
      case kMsgSyncShutdownBlock:
        self->apply_shutdown_block_on_window_thread(hwnd);
        return 0;
      case WM_POWERBROADCAST:
        if (wp == PBT_APMSUSPEND) {
          self->transition(hybrid::AppState::Suspended, hybrid::VisibilityState::Hidden, true, hybrid::PageTransitionKind::PageHide, true);
        } else if (wp == PBT_APMRESUMEAUTOMATIC || wp == PBT_APMRESUMESUSPEND) {
          self->transition(hybrid::AppState::Active, hybrid::VisibilityState::Visible, true, hybrid::PageTransitionKind::PageShow, true);
        }
        return TRUE;
      case WM_WTSSESSION_CHANGE:
        if (wp == WTS_SESSION_LOCK) {
          self->transition(hybrid::AppState::Background, hybrid::VisibilityState::Hidden, true, hybrid::PageTransitionKind::PageHide, false);
        } else if (wp == WTS_SESSION_UNLOCK) {
          self->transition(hybrid::AppState::Active, hybrid::VisibilityState::Visible, true, hybrid::PageTransitionKind::PageShow, false);
        }
        return 0;
      case WM_QUERYENDSESSION:
        return self->has_active_unload_guards() ? FALSE : TRUE;
      case WM_ENDSESSION:
        if (wp) {
          self->transition(hybrid::AppState::Detached, hybrid::VisibilityState::Hidden, true, hybrid::PageTransitionKind::PageHide, false);
        }
        return 0;
      case WM_CLOSE:
        DestroyWindow(hwnd);
        return 0;
      case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
      default:
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
  }

  void run_message_loop(std::stop_token token, std::promise<void>& ready) {
    worker_tid_.store(GetCurrentThreadId(), std::memory_order_release);
    WNDCLASSEXW wc{};
    wc.cbSize = sizeof(wc);
    wc.lpfnWndProc = wnd_proc;
    wc.hInstance = GetModuleHandleW(nullptr);
    wc.lpszClassName = L"NvAppLifecycleHostHiddenTopWindow";
    RegisterClassExW(&wc);

    // Hidden top-level window (NOT HWND_MESSAGE) so broadcast WM_POWERBROADCAST fires.
    HWND hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, wc.lpszClassName, L"", WS_OVERLAPPED,
        0, 0, 0, 0, nullptr, nullptr, wc.hInstance, this);
    hwnd_.store(hwnd, std::memory_order_release);
    if (hwnd) {
      WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
      apply_shutdown_block_on_window_thread(hwnd);
    }
    ready.set_value();
    if (!hwnd) return;

    MSG msg{};
    while (!token.stop_requested() && GetMessageW(&msg, nullptr, 0, 0) > 0) {
      TranslateMessage(&msg);
      DispatchMessageW(&msg);
    }
    WTSUnRegisterSessionNotification(hwnd);
    ShutdownBlockReasonDestroy(hwnd);
    if (IsWindow(hwnd)) DestroyWindow(hwnd);
    hwnd_.store(nullptr, std::memory_order_release);
  }

  std::atomic<DWORD> worker_tid_{0};
  std::atomic<HWND> hwnd_{nullptr};
  std::jthread worker_;
};

std::unique_ptr<hybrid::AppLifecycleProvider> make_windows_host(NvDirectEventSink sink) {
  return std::make_unique<WindowsLifecycleHost>(sink);
}

}  // namespace nv::app_lifecycle
#else
namespace nv::app_lifecycle {
std::unique_ptr<hybrid::AppLifecycleProvider> make_windows_host(NvDirectEventSink sink) {
  hybrid::LifecycleCapabilities c{};
  c.supportsVisibility = true;
  c.supportsPageTransition = true;
  c.supportsBeforeUnload = true;
  return std::make_unique<LifecycleCache>(sink, c);
}
}  // namespace nv::app_lifecycle
#endif
