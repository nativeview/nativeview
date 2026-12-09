// Windows-only live OS runtime verification:
//   - Media Foundation (`mfplay.dll`) live COM `IMFPMediaPlayer` lifecycle on a real Win32 HWND
//   - Microsoft Edge WebView2 (`WebView2Loader.dll`) live `ICoreWebView2` init, HTML load, and JS eval
//   - RFC 8252 Winsock2 loopback HTTP callback & cancel (`nv_web_auth_win_*`)
//   - `Shell_NotifyIconW` over `HWND_MESSAGE` (`WindowsNotificationsHost`)
//   - COM STA `IFileOpenDialog` + `IFileDialogEvents` + `WM_CLOSE` cancel (`WinFilesystemHost`)
//   - `combase.dll` / `AssocQueryStringW` `mailto:` share probe (`nv_share_win_*`)
#include <winsock2.h>
#include <ws2tcpip.h>

#include "helpers.hpp"
#include "nv_host_modules.generated.h"

#include <nv/filesystem/windows/host.hpp>
#include <nv/windows/host_window.hpp>

#if defined(NV_MOD_NOTIFICATIONS) && NV_MOD_NOTIFICATIONS
#include <nv/notifications/windows/host.h>
#endif
#if defined(NV_MOD_SHARE) && NV_MOD_SHARE
#include <nv/share/windows/core.h>
#endif
#if defined(NV_MOD_VIDEO) && NV_MOD_VIDEO
#include <nv/video/nv_video_tables.generated.h>
#include <nv/video/windows/host.hpp>
#endif
#if defined(NV_MOD_WEBVIEW) && NV_MOD_WEBVIEW
#include <nv/webview/windows/host.hpp>
#endif

#include <objbase.h>

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdio>
#include <cstring>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

#if defined(NV_MOD_WEB_AUTH) && NV_MOD_WEB_AUTH
extern "C" {
struct NvWebAuthWinHost;
using nv_web_auth_win_done_cb = void (*)(void*, int32_t, uint8_t, const uint8_t*, size_t);
using nv_web_auth_win_launcher_cb = int32_t (*)(void*, const char*, uint16_t);
NvWebAuthWinHost* nv_web_auth_win_create(void);
void nv_web_auth_win_destroy(NvWebAuthWinHost*);
uint8_t nv_web_auth_win_can_authenticate(NvWebAuthWinHost*);
int32_t nv_web_auth_win_authenticate(NvWebAuthWinHost*, const uint8_t*, size_t, const uint8_t*,
                                     size_t, uint8_t, nv_web_auth_win_done_cb, void*);
int32_t nv_web_auth_win_cancel(NvWebAuthWinHost*);
void nv_web_auth_win_set_launcher(NvWebAuthWinHost*, nv_web_auth_win_launcher_cb, void*);
}
#endif

namespace {

using namespace nv::win;
using namespace nv::win::test;
namespace hy = nv::hybrid;

constexpr NvSurfaceToken kLiveSurf{410u, 1u};

void pump_msgs_brief() {
  MSG msg{};
  for (int i = 0; i < 200 && ::PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE); ++i) {
    ::TranslateMessage(&msg);
    ::DispatchMessageW(&msg);
  }
}

bool is_interactive_winsta() noexcept {
  HWINSTA station = ::GetProcessWindowStation();
  if (station == nullptr) return false;
  USEROBJECTFLAGS flags{};
  DWORD needed = 0u;
  if (!::GetUserObjectInformationW(station, UOI_FLAGS, &flags, sizeof(flags), &needed)) {
    return false;
  }
  return (flags.dwFlags & WSF_VISIBLE) != 0u;
}

#if defined(NV_MOD_VIDEO) && NV_MOD_VIDEO
void test_live_mfplay_video_com() {
  const HRESULT com_hr = ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);

  NvWinHostWindow window(
      WinHostWindowOptions{.title = "nv-mfplay-live", .width = 320, .height = 240, .quit_on_destroy = false});
  std::string err;
  NV_CHECK(window.create(::GetModuleHandleW(nullptr), &err));
  pump_msgs_brief();

  auto reg = nv::video_windows::create_isolated_registry();
  nv::video_windows::WinVideoHost host(reg);
  const hy::VideoCapabilities caps = host.capabilities(kLiveSurf);
  NV_CHECK(caps.supported);

  hy::VideoPlayerConfig cfg{};
  cfg.sourceUri = "https://example.com/sample.mp4";
  cfg.volume = 0.75f;
  cfg.playbackRate = 1.0f;
  cfg.progressIntervalMs = 0u;
  const uint32_t sid = host.createSession(kLiveSurf, cfg);
  NV_CHECK(sid != 0u && nv::video_windows::registry_session_count(reg) == 1u);

  // Attach to the real Win32 HWND -> instantiates live COM `IMFPMediaPlayer` via `MFPCreateMediaPlayer`.
  NV_CHECK(nv::video_windows::attach_session_hwnd(reg, sid, window.hwnd(), NV_VIDEO_RESIZE_MODE_CONTAIN));
  pump_msgs_brief();

  host.setVolume(kLiveSurf, sid, 0.4f);
  host.setMuted(kLiveSurf, sid, true);
  host.setPlaybackRate(kLiveSurf, sid, 1.25f);
  host.pause(kLiveSurf, sid);
  nv::video_windows::update_session_video(reg, sid, NV_VIDEO_RESIZE_MODE_COVER);
  pump_msgs_brief();

  const hy::VideoPlaybackSnapshot snap = host.playbackState(kLiveSurf, sid);
  NV_CHECK(snap.muted && snap.volume >= 0.39f && snap.volume <= 0.41f);
  NV_CHECK(snap.playbackRate >= 1.24f && snap.playbackRate <= 1.26f);

  nv::video_windows::detach_session_hwnd(reg, sid, window.hwnd());
  host.onSurfaceTeardown(kLiveSurf);
  NV_CHECK(nv::video_windows::registry_session_count(reg) == 0u);

  window.close();
  pump_msgs_brief();
  if (SUCCEEDED(com_hr)) ::CoUninitialize();
}
#endif

#if defined(NV_MOD_WEBVIEW) && NV_MOD_WEBVIEW
void test_live_webview2_com() {
  const HRESULT com_hr = ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);

  auto reg = nv::webview_windows::create_isolated_registry();
  nv::webview_windows::WinWebViewHost host(reg);
  const hy::WebViewCapabilities caps = host.capabilities(kLiveSurf);
  if (!caps.supported) {
    if (SUCCEEDED(com_hr)) ::CoUninitialize();
    return;
  }

  std::atomic<bool> saw_load_finish{false};
  const auto on_event = [](void* ctx, NvSurfaceToken, NvHostServiceId, uint32_t event_id,
                           uint32_t, const uint8_t*, size_t) noexcept -> int32_t {
    if (event_id == NV_MOD_WEB_VIEW_EVENT_LOAD_END) {
      static_cast<std::atomic<bool>*>(ctx)->store(true, std::memory_order_release);
    }
    return NV_MOD_OK;
  };
  host.set_event_sink(NvDirectEventSink{&saw_load_finish, on_event});

  NvWinHostWindow window(
      WinHostWindowOptions{.title = "nv-wv2-live", .width = 360, .height = 240, .quit_on_destroy = false});
  std::string err;
  NV_CHECK(window.create(::GetModuleHandleW(nullptr), &err));
  pump_msgs_brief();

  hy::WebViewConfig cfg{};
  cfg.initialUrl = "https://example.com";
  cfg.allowsBackForward = true;
  cfg.javascriptEnabled = true;
  const uint32_t sid = host.createSession(kLiveSurf, cfg);
  NV_CHECK(sid != 0u);

  host.loadHtml(kLiveSurf, sid, "<!doctype html><html><body><p id='nv'>ok</p></body></html>",
                std::nullopt);
  NV_CHECK(nv::webview_windows::attach_session_hwnd(reg, sid, window.hwnd(), 360, 240, true));

  // Pump Win32 messages until Edge WebView2 finishes environment + controller init and LoadFinish.
  const auto deadline = std::chrono::steady_clock::now() + std::chrono::seconds(15);
  while (!saw_load_finish.load(std::memory_order_acquire) &&
         std::chrono::steady_clock::now() < deadline) {
    pump_msgs_brief();
    ::Sleep(15u);
  }
  if (!saw_load_finish.load(std::memory_order_acquire)) {
    const auto nav_st = host.navigationState(kLiveSurf, sid);
    const std::string cur_url = host.currentUrl(kLiveSurf, sid);
    std::fprintf(stderr, "WebView2 live load timeout: isLoading=%d progress=%u url='%s'\n",
                 nav_st.isLoading ? 1 : 0, nav_st.progressBps, cur_url.c_str());
  }
  NV_CHECK(saw_load_finish.load(std::memory_order_acquire));

  // Execute live JavaScript inside Microsoft Edge WebView2 and verify result `"2"`.
  std::mutex eval_mu;
  bool eval_done = false;
  int32_t eval_status = -999;
  std::string eval_result;
  host.evaluateScript(kLiveSurf, 77u, sid, "1 + 1", [&](int32_t st, std::string json) {
    std::lock_guard<std::mutex> lock(eval_mu);
    eval_status = st;
    eval_result = std::move(json);
    eval_done = true;
  });

  const auto eval_deadline = std::chrono::steady_clock::now() + std::chrono::seconds(10);
  while (std::chrono::steady_clock::now() < eval_deadline) {
    pump_msgs_brief();
    {
      std::lock_guard<std::mutex> lock(eval_mu);
      if (eval_done) break;
    }
    ::Sleep(15u);
  }
  {
    std::lock_guard<std::mutex> lock(eval_mu);
    NV_CHECK(eval_done && eval_status == NV_MOD_OK && eval_result == "2");
  }

  nv::webview_windows::update_session_bounds(reg, sid, 400, 300, true);
  nv::webview_windows::detach_session_hwnd(reg, sid, window.hwnd());
  host.onSurfaceTeardown(kLiveSurf);
  NV_CHECK(nv::webview_windows::registry_session_count(reg) == 0u);

  window.close();
  pump_msgs_brief();
  if (SUCCEEDED(com_hr)) ::CoUninitialize();
  std::printf("live Edge WebView2 COM + JS eval ('1 + 1' == '2'): ok\n");
}
#endif

#if defined(NV_MOD_WEB_AUTH) && NV_MOD_WEB_AUTH
void test_live_web_auth_loopback() {
  NvWebAuthWinHost* host = nv_web_auth_win_create();
  NV_CHECK(host != nullptr);
  NV_CHECK(nv_web_auth_win_can_authenticate(host) == 1u);

  struct DoneState {
    std::mutex mu;
    std::condition_variable cv;
    bool done = false;
    int32_t status = -999;
    uint8_t outcome = 0u;
    std::string callback_url;
  } st;

  const auto on_done = [](void* ctx, int32_t status, uint8_t outcome, const uint8_t* url,
                          size_t url_len) noexcept {
    auto* s = static_cast<DoneState*>(ctx);
    {
      std::lock_guard<std::mutex> lock(s->mu);
      s->status = status;
      s->outcome = outcome;
      if (url != nullptr && url_len > 0u) {
        s->callback_url.assign(reinterpret_cast<const char*>(url), url_len);
      }
      s->done = true;
    }
    s->cv.notify_all();
  };

  // Real Winsock2 TCP client connecting to the ephemeral RFC 8252 loopback port.
  struct LauncherCtx {
    std::atomic<bool> http_200{false};
    std::thread client_thread;
  } lctx;

  const auto launcher = [](void* ctx, const char*, uint16_t port) noexcept -> int32_t {
    auto* lc = static_cast<LauncherCtx*>(ctx);
    lc->client_thread = std::thread([lc, port]() {
      SOCKET s = ::socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
      if (s == INVALID_SOCKET) return;
      sockaddr_in addr{};
      addr.sin_family = AF_INET;
      addr.sin_port = htons(port);
      addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
      if (::connect(s, reinterpret_cast<const sockaddr*>(&addr), sizeof(addr)) == 0) {
        static constexpr char kReq[] =
            "GET /callback?code=win11_live&state=s42 HTTP/1.1\r\n"
            "Host: 127.0.0.1\r\n"
            "Connection: close\r\n\r\n";
        (void)::send(s, kReq, static_cast<int>(sizeof(kReq) - 1u), 0);
        char buf[512]{};
        const int n = ::recv(s, buf, static_cast<int>(sizeof(buf) - 1u), 0);
        if (n > 0 && std::strstr(buf, "200 OK") != nullptr) {
          lc->http_200.store(true, std::memory_order_release);
        }
      }
      ::closesocket(s);
    });
    return NV_MOD_OK;
  };

  nv_web_auth_win_set_launcher(host, launcher, &lctx);
  static constexpr char kAuthUrl[] =
      "https://auth.example.com/authorize?client_id=nv&redirect_uri=http%3A%2F%2F127.0.0.1%2Fcallback";
  static constexpr char kScheme[] = "http";
  static constexpr char kCustomScheme[] = "nvapp";
  NV_CHECK(nv_web_auth_win_authenticate(
               host, reinterpret_cast<const uint8_t*>(kAuthUrl), sizeof(kAuthUrl) - 1u,
               reinterpret_cast<const uint8_t*>(kCustomScheme), sizeof(kCustomScheme) - 1u, 1u,
               on_done, &st) == NV_MOD_UNSUPPORTED);
  const int32_t rc = nv_web_auth_win_authenticate(
      host, reinterpret_cast<const uint8_t*>(kAuthUrl), sizeof(kAuthUrl) - 1u,
      reinterpret_cast<const uint8_t*>(kScheme), sizeof(kScheme) - 1u, 1u, on_done, &st);
  NV_CHECK(rc == NV_MOD_OK);

  {
    std::unique_lock<std::mutex> lock(st.mu);
    NV_CHECK(st.cv.wait_for(lock, std::chrono::seconds(5), [&] { return st.done; }));
    NV_CHECK(st.status == NV_MOD_OK && st.outcome == 1u);
    NV_CHECK(st.callback_url.find("code=win11_live") != std::string::npos);
    NV_CHECK(st.callback_url.find("state=s42") != std::string::npos);
  }
  if (lctx.client_thread.joinable()) lctx.client_thread.join();
  NV_CHECK(lctx.http_200.load(std::memory_order_acquire));

  // Verify live `nv_web_auth_win_cancel` wakes the Winsock2 worker and reports Cancelled (2).
  DoneState cancel_st;
  const auto noop_launcher = [](void*, const char*, uint16_t) noexcept -> int32_t { return NV_MOD_OK; };
  nv_web_auth_win_set_launcher(host, noop_launcher, nullptr);
  NV_CHECK(nv_web_auth_win_authenticate(
               host, reinterpret_cast<const uint8_t*>(kAuthUrl), sizeof(kAuthUrl) - 1u,
               reinterpret_cast<const uint8_t*>(kScheme), sizeof(kScheme) - 1u, 0u, on_done,
               &cancel_st) == NV_MOD_OK);
  NV_CHECK(nv_web_auth_win_cancel(host) == NV_MOD_OK);
  {
    std::unique_lock<std::mutex> lock(cancel_st.mu);
    NV_CHECK(cancel_st.cv.wait_for(lock, std::chrono::seconds(5), [&] { return cancel_st.done; }));
    NV_CHECK((cancel_st.status == NV_MOD_OK || cancel_st.status == NV_MOD_CANCELLED) &&
             cancel_st.outcome == 2u);
  }

  nv_web_auth_win_destroy(host);
}
#endif

#if defined(NV_MOD_NOTIFICATIONS) && NV_MOD_NOTIFICATIONS
void test_live_notifications_shell_notify_icon() {
  nv::notifications::windows::WindowsNotificationsHost host;
  const hy::NotificationPermission perm = host.checkPermission(kLiveSurf);
  NV_CHECK(hy::is_valid_NotificationPermission(static_cast<uint8_t>(perm)));

  hy::NotificationRequest req{};
  req.id = "nv-win11-live-qa";
  req.title = "NativeView QA";
  req.body = "Live Shell_NotifyIconW verification";
  req.urgency = hy::NotificationUrgency::Low;
  req.silent = true;
  host.scheduleOrShow(kLiveSurf, req);
  host.cancelNotification(kLiveSurf, "nv-win11-live-qa");
  host.cancelAll(kLiveSurf);
}
#endif

void test_live_filesystem_com_dialog_cancel() {
  if (!is_interactive_winsta()) return;
  nv::filesystem_win::WinFilesystemHost fs;
  std::mutex mu;
  std::condition_variable cv;
  bool done = false;
  int32_t status = -999;

  hy::FilePickerOptions opts{};
  opts.title = "NV Live COM Cancel QA";
  fs.pickFiles(kLiveSurf, 9001u, opts, [&](int32_t st, std::vector<std::string>) {
    {
      std::lock_guard<std::mutex> lock(mu);
      status = st;
      done = true;
    }
    cv.notify_all();
  });

  // Allow the COM STA thread to instantiate & advise `IFileOpenDialog`, then cancel via `WM_CLOSE`.
  ::Sleep(250u);
  fs.cancel(kLiveSurf, 9001u);

  std::unique_lock<std::mutex> lock(mu);
  NV_CHECK(cv.wait_for(lock, std::chrono::seconds(5), [&] { return done; }));
  NV_CHECK(status == NV_MOD_CANCELLED || status == NV_MOD_OK);
}

#if defined(NV_MOD_SHARE) && NV_MOD_SHARE
void test_live_share_probe() {
  NvShareWinHost* host = nv_share_win_create();
  NV_CHECK(host != nullptr);
  uint8_t can_headless = 99u;
  NV_CHECK(nv_share_win_can_share(host, &can_headless) == NV_SHARE_WIN_OK);
  NV_CHECK(can_headless == 0u || can_headless == 1u);

  // With a visible active HWND on the current thread + interactive desktop, `combase.dll`
  // WinRT `DataTransferManagerInterop` reports `can_share == 1`.
  if (is_interactive_winsta()) {
    NvWinHostWindow window(
        WinHostWindowOptions{.title = "nv-share-live", .width = 240, .height = 160, .quit_on_destroy = false});
    std::string err;
    NV_CHECK(window.create(::GetModuleHandleW(nullptr), &err));
    ::ShowWindow(window.hwnd(), SW_SHOWNOACTIVATE);
    ::SetActiveWindow(window.hwnd());
    pump_msgs_brief();
    uint8_t can_win = 0u;
    NV_CHECK(nv_share_win_can_share(host, &can_win) == NV_SHARE_WIN_OK);
    if (::GetActiveWindow() == window.hwnd() || ::GetForegroundWindow() == window.hwnd()) {
      NV_CHECK(can_win == 1u);
    }
    window.close();
    pump_msgs_brief();
  }

  NvShareWinPayload bad{};
  static constexpr char kBadUrl[] = "javascript:alert(1)";
  bad.url = reinterpret_cast<const uint8_t*>(kBadUrl);
  bad.url_len = sizeof(kBadUrl) - 1u;
  NvShareWinResult res{};
  NV_CHECK(nv_share_win_share(host, &bad, &res) == NV_SHARE_WIN_INVALID_ARG);

  NvShareWinPayload file_payload{};
  static constexpr char kPath[] = "C:\\Temp\\sample.txt";
  const uint8_t* ptrs[1] = {reinterpret_cast<const uint8_t*>(kPath)};
  const size_t lens[1] = {sizeof(kPath) - 1u};
  file_payload.file_ptrs = ptrs;
  file_payload.file_lens = lens;
  file_payload.file_count = 1u;
  NV_CHECK(nv_share_win_share(host, &file_payload, &res) == NV_SHARE_WIN_UNSUPPORTED);
  nv_share_win_destroy(host);
}
#endif

}  // namespace

void nv_test_win_runtime_os_live() {
#if defined(NV_MOD_VIDEO) && NV_MOD_VIDEO
  test_live_mfplay_video_com();
#endif
#if defined(NV_MOD_WEBVIEW) && NV_MOD_WEBVIEW
  test_live_webview2_com();
#endif
#if defined(NV_MOD_WEB_AUTH) && NV_MOD_WEB_AUTH
  test_live_web_auth_loopback();
#endif
#if defined(NV_MOD_NOTIFICATIONS) && NV_MOD_NOTIFICATIONS
  test_live_notifications_shell_notify_icon();
#endif
  test_live_filesystem_com_dialog_cancel();
#if defined(NV_MOD_SHARE) && NV_MOD_SHARE
  test_live_share_probe();
#endif
}
